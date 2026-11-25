//! The VP8 key-frame encoder (RFC 6386), written to land near libwebp's sizes and quality at the same settings:
//! an analysis of each macroblock's susceptibility, segments chosen by k-means with their own quantizers (spatial
//! noise shaping) and filter levels, intra mode decisions by distortion or by rate and distortion, optional
//! trellis quantization, token probabilities fitted to the frame, and the boolean coder. Reconstruction uses the
//! decoder's own prediction and transform code ([`vp8`](super::vp8)), so prediction always matches what a decoder
//! sees. Only integers are used: the bytes are the same on every machine and for every thread count (the analysis,
//! the macroblock loop as a wavefront of rows, the token counts and the auto filter's levels run in parallel).

use super::lanes::{self, at16};
use super::vp8::{
    self, edge_mode, filter_info, pred16, pred4_px, pred8, wht, Probs, AC_TABLE, BANDS, BMODE_PROBS, BPS, CATS,
    COEF_PROBS, COEF_UPDATE, DC_PRED, DC_TABLE, H_PRED, ORG, TM_PRED, V_PRED, ZIGZAG,
};
#[cfg(test)]
use super::vp8::{code, transform};
use super::vp8_filter::{self, FInfo};
use super::vp8_tables::LEVELS_FROM_DELTA;
use crate::imaging::{ImagingError, Runner};
use std::sync::OnceLock;

/// The largest quantized level written (libwebp's limit; the token tree reaches 2 114).
const MAX_LEVEL: u32 = 2047;
/// Distortion is scaled by this before the rate (times lambda) is added.
const DISTO_MULT: i64 = 256;
/// The rate charged to a mode whose block is nearly flat (about a bit).
const FLAT_PENALTY: i64 = 140;

/// What to encode with: the lossy options, checked, with quality in 1/256 steps.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Params {
    /// Quality 0 to 100 in 1/256 steps (0 to 25 600).
    pub(crate) quality: u32,
    pub(crate) effort: u8,
    pub(crate) filter_strength: u8,
    pub(crate) strong: bool,
    pub(crate) sharpness: u8,
    pub(crate) auto_filter: bool,
    pub(crate) segments: u8,
    pub(crate) sns: u8,
    pub(crate) partitions: u8,
}

/// The source planes, padded to whole macroblocks by repeating the last column and row.
pub(crate) struct Source {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) mbw: usize,
    pub(crate) mbh: usize,
    /// Luma, `mbw * 16` bytes per row, `mbh * 16` rows.
    pub(crate) y: Vec<u8>,
    /// Chroma, `mbw * 8` bytes per row, `mbh * 8` rows.
    pub(crate) u: Vec<u8>,
    pub(crate) v: Vec<u8>,
}

// ------------------------------------------------------------------------------------------------------------
// fixed-point maths (log2 and exp2 with 32 fraction bits)

fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let mut x = 1u128 << (128 - n.leading_zeros()).div_ceil(2);
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// log2 of `x / 2^32` (x > 0), with 32 fraction bits.
pub(crate) fn log2_q32(x: u64) -> i64 {
    let n = 63 - x.leading_zeros() as i64;
    let mut m = (x as u128) << (62 - n);
    let mut frac = 0i64;
    for i in (0..32).rev() {
        m = (m * m) >> 62;
        if m >= 2 << 62 {
            m >>= 1;
            frac |= 1 << i;
        }
    }
    ((n - 32) << 32) + frac
}

/// 2^(y / 2^32) for y <= 0, with 32 fraction bits.
pub(crate) fn exp2_q32(y: i64) -> u64 {
    let k = y >> 32;
    let f = (y & 0xFFFF_FFFF) as u64;
    let mut t = isqrt(2u128 << 124);
    let mut r = 1u128 << 62;
    for i in 1..=32 {
        if f >> (32 - i) & 1 == 1 {
            r = (r * t) >> 62;
        }
        t = isqrt(t << 62);
    }
    let shift = 30 - k;
    if shift >= 128 {
        0
    } else {
        (r >> shift) as u64
    }
}

/// The cost in 1/256 bits of a symbol of probability `k / 256` (k 1 to 256).
fn costs() -> &'static [u16; 257] {
    static T: OnceLock<[u16; 257]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0u16; 257];
        for (k, v) in t.iter_mut().enumerate().skip(1) {
            let l = log2_q32((k as u64) << 32);
            let c = ((8i64 << 32) - l) * 256;
            *v = ((c + (1 << 31)) >> 32) as u16;
        }
        t[0] = t[1];
        t
    })
}

/// The cost of coding `bit` at probability `p` (of a zero), in 1/256 bits.
#[inline(always)]
fn bit_cost(t: &[u16; 257], p: u8, bit: bool) -> u32 {
    t[if bit { 256 - p as usize } else { p as usize }] as u32
}

// ------------------------------------------------------------------------------------------------------------
// the boolean encoder (RFC 6386 section 7.3)

pub(crate) struct BoolEnc {
    out: Vec<u8>,
    range: u32,
    bottom: u32,
    bit_count: i32,
}

impl BoolEnc {
    pub(crate) fn new() -> BoolEnc {
        BoolEnc { out: Vec::new(), range: 255, bottom: 0, bit_count: 24 }
    }

    fn carry(&mut self) {
        let mut i = self.out.len();
        while i > 0 && self.out[i - 1] == 255 {
            self.out[i - 1] = 0;
            i -= 1;
        }
        if i > 0 {
            self.out[i - 1] += 1;
        }
    }

    /// One bit at probability `prob` / 256 of a zero. The renormalization shifts all its bits at once: the bits
    /// that leave the top of `bottom` are carries into the bytes written (one `carry` each, as RFC 6386's loop
    /// does bit by bit), and a byte goes out when `bit_count` runs out (4k4b2).
    #[inline(always)]
    pub(crate) fn put(&mut self, prob: u8, bit: bool) {
        let split = 1 + (((self.range - 1) * prob as u32) >> 8);
        if bit {
            self.bottom = self.bottom.wrapping_add(split);
            self.range -= split;
        } else {
            self.range = split;
        }
        let shift = self.range.leading_zeros().saturating_sub(24) as i32;
        if shift == 0 {
            return;
        }
        self.range <<= shift;
        let mut left = shift;
        if left >= self.bit_count {
            let k = self.bit_count;
            self.shift_out(k);
            self.out.push((self.bottom >> 24) as u8);
            self.bottom &= (1 << 24) - 1;
            left -= k;
            self.bit_count = 8;
        }
        if left > 0 {
            self.shift_out(left);
            self.bit_count -= left;
        }
    }

    /// Shifts `bottom` left by `k` (1 to 8) bits, carrying once for each bit set that leaves its top.
    #[inline(always)]
    fn shift_out(&mut self, k: i32) {
        let gone = self.bottom >> (32 - k);
        if gone != 0 {
            for _ in 0..gone.count_ones() {
                self.carry();
            }
        }
        self.bottom = ((self.bottom as u64) << k) as u32;
    }

    fn flag(&mut self, b: bool) {
        self.put(128, b);
    }

    /// `v` in `n` bits, most significant first.
    fn lit(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            self.put(128, (v >> i) & 1 == 1);
        }
    }

    /// A magnitude in `n` bits, then its sign.
    fn signed(&mut self, v: i32, n: u32) {
        self.lit(v.unsigned_abs(), n);
        self.flag(v < 0);
    }

    /// An optional signed value: a flag, then the value when it is not zero.
    fn opt_signed(&mut self, v: i32, n: u32) {
        self.flag(v != 0);
        if v != 0 {
            self.signed(v, n);
        }
    }

    /// Ends the data (RFC 6386's flush).
    pub(crate) fn finish(mut self) -> Vec<u8> {
        let c = self.bit_count;
        let mut v = self.bottom;
        if v & (1 << (32 - c)) != 0 {
            self.carry();
        }
        v <<= c & 7;
        for _ in 0..(c >> 3) {
            v <<= 8;
        }
        for _ in 0..4 {
            self.out.push((v >> 24) as u8);
            v <<= 8;
        }
        self.out
    }
}

// ------------------------------------------------------------------------------------------------------------
// tokens: one routine walks a block's levels, the sinks write, count or cost them

trait Sink {
    /// A bit coded with the frame's probability `i` at (band, context).
    fn coded(&mut self, band: usize, ctx: usize, i: usize, bit: bool);
    /// A bit at a fixed probability.
    fn fixed(&mut self, p: u8, bit: bool);
}

/// Walks the levels of one block (coding order) from position `first` with context `ctx0`; returns the
/// position after the last non-zero level (`first` when there is none), as the decoder counts.
#[inline]
fn tokens<S: Sink>(s: &mut S, ctx0: usize, first: usize, lv: &[i16; 16]) -> usize {
    let Some(last) = (first..16).rev().find(|&n| lv[n] != 0) else {
        s.coded(BANDS[first], ctx0, 0, false);
        return first;
    };
    let mut ctx = ctx0;
    let mut eob_ok = true;
    for (n, &l) in lv.iter().enumerate().take(last + 1).skip(first) {
        let b = BANDS[n];
        if eob_ok {
            s.coded(b, ctx, 0, true);
        }
        let v = l.unsigned_abs() as u32;
        if v == 0 {
            s.coded(b, ctx, 1, false);
            ctx = 0;
            eob_ok = false;
            continue;
        }
        s.coded(b, ctx, 1, true);
        if v == 1 {
            s.coded(b, ctx, 2, false);
            ctx = 1;
        } else {
            s.coded(b, ctx, 2, true);
            large(s, b, ctx, v);
            ctx = 2;
        }
        s.fixed(128, l < 0);
        eob_ok = true;
    }
    if last < 15 {
        s.coded(BANDS[last + 1], ctx, 0, false);
    }
    last + 1
}

/// The bits of a level of 2 or more.
#[inline]
fn large<S: Sink>(s: &mut S, b: usize, ctx: usize, v: u32) {
    if v <= 4 {
        s.coded(b, ctx, 3, false);
        if v == 2 {
            s.coded(b, ctx, 4, false);
        } else {
            s.coded(b, ctx, 4, true);
            s.coded(b, ctx, 5, v == 4);
        }
    } else if v <= 10 {
        s.coded(b, ctx, 3, true);
        s.coded(b, ctx, 6, false);
        if v <= 6 {
            s.coded(b, ctx, 7, false);
            s.fixed(159, v == 6);
        } else {
            s.coded(b, ctx, 7, true);
            s.fixed(165, (v - 7) >> 1 == 1);
            s.fixed(145, (v - 7) & 1 == 1);
        }
    } else {
        s.coded(b, ctx, 3, true);
        s.coded(b, ctx, 6, true);
        let cat = if v <= 18 {
            0
        } else if v <= 34 {
            1
        } else if v <= 66 {
            2
        } else {
            3
        };
        s.coded(b, ctx, 8, cat >> 1 == 1);
        s.coded(b, ctx, 9 + (cat >> 1), cat & 1 == 1);
        let extra = v - (3 + (8 << cat));
        let ps = CATS[cat];
        for (k, &p) in ps.iter().enumerate() {
            s.fixed(p, (extra >> (ps.len() - 1 - k)) & 1 == 1);
        }
    }
}

struct Writer<'a> {
    e: &'a mut BoolEnc,
    p: &'a [[[u8; 11]; 3]; 8],
}

impl Sink for Writer<'_> {
    #[inline(always)]
    fn coded(&mut self, band: usize, ctx: usize, i: usize, bit: bool) {
        self.e.put(self.p[band][ctx][i], bit);
    }
    #[inline(always)]
    fn fixed(&mut self, p: u8, bit: bool) {
        self.e.put(p, bit);
    }
}

/// Token counts: `[band][ctx][i][bit]`.
type Counts = [[[[u32; 2]; 11]; 3]; 8];

struct Counter<'a> {
    c: &'a mut Counts,
}

impl Sink for Counter<'_> {
    #[inline(always)]
    fn coded(&mut self, band: usize, ctx: usize, i: usize, bit: bool) {
        self.c[band][ctx][i][bit as usize] += 1;
    }
    #[inline(always)]
    fn fixed(&mut self, _: u8, _: bool) {}
}

#[cfg(test)]
struct Coster<'a> {
    t: &'a [u16; 257],
    p: &'a [[[u8; 11]; 3]; 8],
    bits: u32,
}

#[cfg(test)]
impl Sink for Coster<'_> {
    #[inline(always)]
    fn coded(&mut self, band: usize, ctx: usize, i: usize, bit: bool) {
        self.bits += bit_cost(self.t, self.p[band][ctx][i], bit);
    }
    #[inline(always)]
    fn fixed(&mut self, p: u8, bit: bool) {
        self.bits += bit_cost(self.t, p, bit);
    }
}

/// Costs at one probability set (band and context ignored).
struct PCost<'a> {
    t: &'a [u16; 257],
    p: &'a [u8; 11],
    bits: u32,
}

impl Sink for PCost<'_> {
    #[inline(always)]
    fn coded(&mut self, _: usize, _: usize, i: usize, bit: bool) {
        self.bits += bit_cost(self.t, self.p[i], bit);
    }
    #[inline(always)]
    fn fixed(&mut self, p: u8, bit: bool) {
        self.bits += bit_cost(self.t, p, bit);
    }
}

/// Precomputed token costs for a set of probabilities: per type, band and context, the cost of the end-of-block
/// bit (`more[..][0]` for the end, `[1]` for more) and of each level's value bits with its sign (levels 0 to 67;
/// above 67, the cost at 67 plus the extra bits of category 6 beyond it).
///
/// `pmore` and `pos` hold the same costs by coding position rather than band (4j2b), so the rate loops index
/// them without the band table; a value cost fits 16 bits (at most 18 boolean decisions of 2 048 / 256 bits).
struct LevelCosts {
    value: Box<[[[[u32; 68]; 3]; 8]; 4]>,
    pmore: [[[[u32; 2]; 3]; 17]; 4],
    pos: Box<[[[[u16; 68]; 3]; 16]; 4]>,
}

impl LevelCosts {
    fn new(probs: &Probs, t: &[u16; 257]) -> LevelCosts {
        let mut more = [[[[0u32; 2]; 3]; 8]; 4];
        let mut value = Box::new([[[[0u32; 68]; 3]; 8]; 4]);
        for ty in 0..4 {
            for b in 0..8 {
                for c in 0..3 {
                    let p = &probs[ty][b][c];
                    more[ty][b][c] = [bit_cost(t, p[0], false), bit_cost(t, p[0], true)];
                    for (v, out) in value[ty][b][c].iter_mut().enumerate() {
                        *out = value_cost(t, p, v as u32);
                    }
                }
            }
        }
        let mut pmore = [[[[0u32; 2]; 3]; 17]; 4];
        let mut pos = Box::new([[[[0u16; 68]; 3]; 16]; 4]);
        for ty in 0..4 {
            for n in 0..17 {
                pmore[ty][n] = more[ty][BANDS[n]];
                if n < 16 {
                    for c in 0..3 {
                        for (o, &v) in pos[ty][n][c].iter_mut().zip(&value[ty][BANDS[n]][c]) {
                            *o = v as u16;
                        }
                    }
                }
            }
        }
        LevelCosts { value, pmore, pos }
    }

    /// [`level`](Self::level) by coding position `n`.
    #[inline(always)]
    fn level_at(&self, t: &[u16; 257], ty: usize, n: usize, c: usize, v: u32) -> u32 {
        if v < 68 {
            self.pos[ty][n][c][v as usize] as u32
        } else {
            self.level(t, ty, BANDS[n], c, v)
        }
    }

    /// The cost of level `v`'s value bits (from the zero-or-not bit, with its sign).
    #[inline(always)]
    fn level(&self, t: &[u16; 257], ty: usize, b: usize, c: usize, v: u32) -> u32 {
        if v < 68 {
            self.value[ty][b][c][v as usize]
        } else {
            let extra = v - 67;
            let ps = CATS[3];
            let mut bits = self.value[ty][b][c][67];
            for (k, &p) in ps.iter().enumerate() {
                let bit = (extra >> (ps.len() - 1 - k)) & 1 == 1;
                // the table's entry at 67 holds zero extra bits
                bits = bits + bit_cost(t, p, bit) - bit_cost(t, p, false);
            }
            bits
        }
    }
}

/// The cost of a level's value bits (from the zero-or-not bit, with its sign) at probabilities `p`.
fn value_cost(t: &[u16; 257], p: &[u8; 11], level: u32) -> u32 {
    if level == 0 {
        return bit_cost(t, p[1], false);
    }
    let mut c = PCost { t, p, bits: bit_cost(t, p[1], true) + 256 };
    if level == 1 {
        c.bits += bit_cost(t, p[2], false);
    } else {
        c.bits += bit_cost(t, p[2], true);
        large(&mut c, 0, 0, level);
    }
    c.bits
}

// ------------------------------------------------------------------------------------------------------------
// transforms and quantization

/// libwebp's forward 4x4 transform of `src - pred` (both 4 x 4, `ss` and `ps` bytes per row), raster order:
/// the scalar reference of [`lanes::fdct`].
#[cfg(test)]
fn fdct(src: &[u8], ss: usize, pred: &[u8], ps: usize) -> [i32; 16] {
    let mut t = [0i32; 16];
    for i in 0..4 {
        let d = |k: usize| src[i * ss + k] as i32 - pred[i * ps + k] as i32;
        let (d0, d1, d2, d3) = (d(0), d(1), d(2), d(3));
        let a0 = d0 + d3;
        let a1 = d1 + d2;
        let a2 = d1 - d2;
        let a3 = d0 - d3;
        t[4 * i] = (a0 + a1) * 8;
        t[4 * i + 1] = (a2 * 2217 + a3 * 5352 + 1812) >> 9;
        t[4 * i + 2] = (a0 - a1) * 8;
        t[4 * i + 3] = (a3 * 2217 - a2 * 5352 + 937) >> 9;
    }
    let mut o = [0i32; 16];
    for i in 0..4 {
        let a0 = t[i] + t[12 + i];
        let a1 = t[4 + i] + t[8 + i];
        let a2 = t[4 + i] - t[8 + i];
        let a3 = t[i] - t[12 + i];
        o[i] = (a0 + a1 + 7) >> 4;
        o[4 + i] = ((a2 * 2217 + a3 * 5352 + 12000) >> 16) + (a3 != 0) as i32;
        o[8 + i] = (a0 - a1 + 7) >> 4;
        o[12 + i] = (a3 * 2217 - a2 * 5352 + 51000) >> 16;
    }
    o
}

/// The forward Walsh-Hadamard transform of the 16 luma DCs (raster order of blocks).
fn fwht(dc: &[i32; 16]) -> [i32; 16] {
    let mut t = [0i32; 16];
    for i in 0..4 {
        let r = &dc[4 * i..4 * i + 4];
        let a0 = r[0] + r[2];
        let a1 = r[1] + r[3];
        let a2 = r[1] - r[3];
        let a3 = r[0] - r[2];
        t[4 * i] = a0 + a1;
        t[4 * i + 1] = a3 + a2;
        t[4 * i + 2] = a3 - a2;
        t[4 * i + 3] = a0 - a1;
    }
    let mut o = [0i32; 16];
    for i in 0..4 {
        let a0 = t[i] + t[8 + i];
        let a1 = t[4 + i] + t[12 + i];
        let a2 = t[4 + i] - t[12 + i];
        let a3 = t[i] - t[8 + i];
        o[i] = (a0 + a1) >> 1;
        o[4 + i] = (a3 + a2) >> 1;
        o[8 + i] = (a3 - a2) >> 1;
        o[12 + i] = (a0 - a1) >> 1;
    }
    o
}

/// A quantizer for one kind of block, per raster position.
#[derive(Clone, Copy, Default)]
struct Matrix {
    q: [u32; 16],
    iq: [u32; 16],
    bias: [u32; 16],
    zthresh: [u32; 16],
    sharpen: [u32; 16],
}

const QFIX: u32 = 17;
/// libwebp's rounding biases ([DC, AC]) for luma, the luma DCs (Y2) and chroma.
const BIAS: [[u32; 2]; 3] = [[96, 110], [96, 108], [110, 115]];
/// Sharpening of the higher frequencies of luma (raster order), in 1/2048 of the step.
const SHARPEN: [u32; 16] = [0, 30, 60, 90, 30, 60, 90, 90, 60, 90, 90, 90, 90, 90, 90, 90];

impl Matrix {
    /// From the DC and AC steps; `kind` 0 luma, 1 Y2, 2 chroma. Returns it with the average step.
    fn new(dc: i32, ac: i32, kind: usize) -> (Matrix, i64) {
        let mut m = Matrix::default();
        let mut sum = 0i64;
        for j in 0..16 {
            let q = if j == 0 { dc } else { ac } as u32;
            m.q[j] = q;
            m.iq[j] = (1 << QFIX) / q;
            m.bias[j] = BIAS[kind][(j > 0) as usize] << (QFIX - 8);
            m.zthresh[j] = ((1 << QFIX) - 1 - m.bias[j]) / m.iq[j];
            m.sharpen[j] = if kind == 0 { (SHARPEN[j] * q) >> 11 } else { 0 };
            sum += q as i64;
        }
        (m, (sum + 8) >> 4)
    }

    /// Its values for the lane kernels.
    #[inline(always)]
    fn lanes(&self) -> lanes::Quant<'_> {
        lanes::Quant { iq: &self.iq, bias: &self.bias, zthresh: &self.zthresh, sharpen: &self.sharpen }
    }

    /// Quantizes raster-order coefficients from position `first` (coding order) into levels in coding order:
    /// the scalar reference of [`lanes::quantize`].
    #[cfg(test)]
    fn quantize(&self, c: &[i32; 16], first: usize) -> [i16; 16] {
        let mut out = [0i16; 16];
        for (n, o) in out.iter_mut().enumerate().skip(first) {
            let j = ZIGZAG[n];
            let coeff = c[j].unsigned_abs() + self.sharpen[j];
            if coeff > self.zthresh[j] {
                let level = ((coeff * self.iq[j] + self.bias[j]) >> QFIX).min(MAX_LEVEL) as i16;
                *o = if c[j] < 0 { -level } else { level };
            }
        }
        out
    }
}

/// Dequantizes levels (coding order) into raster-order coefficients as the decoder does (wrapping to 16 bits):
/// the scalar reference of [`lanes::dequant`].
#[cfg(test)]
fn dequant(lv: &[i16; 16], dq: [i32; 2], first: usize, out: &mut [i16]) {
    for n in first..16 {
        out[ZIGZAG[n]] = (lv[n] as i32).wrapping_mul(dq[(n > 0) as usize]) as i16;
    }
}

/// The decoder's transform code of a block: the position after its last level and its DC.
#[cfg(test)]
fn block_code(lv: &[i16; 16], first: usize, c: &[i16]) -> u32 {
    let nz = (first..16).rev().find(|&n| lv[n] != 0).map_or(first, |n| n + 1);
    code(nz, c[0] != 0)
}

/// A block's transform code (`dc`: its dequantized DC), as the decoder's [`code`] of the position after its last
/// level: 3 with a level past position 2, else 2 with one past position 0, else whether the DC is non-zero.
#[inline(always)]
fn code_of(lv: &[i16; 16], first: usize, dc: i16) -> u32 {
    debug_assert!(first <= 1);
    let any = |r: &[i16]| r.iter().fold(0i16, |a, &v| a | v) != 0;
    if any(&lv[3..]) {
        3
    } else if any(&lv[1..3]) {
        2
    } else {
        (dc != 0) as u32
    }
}

/// Whether at most `limit` AC levels are non-zero over `blocks`.
fn is_flat(blocks: &[[i16; 16]], limit: usize) -> bool {
    let mut n = 0;
    for b in blocks {
        n += b[1..].iter().map(|&v| (v != 0) as usize).sum::<usize>();
        if n > limit {
            return false;
        }
    }
    true
}

// ------------------------------------------------------------------------------------------------------------
// segments

/// One segment's quantizers and lambdas.
#[derive(Clone, Copy, Default)]
struct Seg {
    quant: i32,
    fstrength: i32,
    alpha: i32,
    beta: i32,
    y1: Matrix,
    y2: Matrix,
    uv: Matrix,
    /// The decoder's dequantization factors [DC, AC].
    dq_y1: [i32; 2],
    dq_y2: [i32; 2],
    dq_uv: [i32; 2],
    lambda_i4: i64,
    lambda_i16: i64,
    lambda_uv: i64,
    lambda_mode: i64,
    lambda_tr_i4: i64,
    lambda_tr_i16: i64,
    min_disto: i64,
    i4_penalty: i64,
    max_edge: i32,
}

/// The quantizer deltas of the frame header: luma DC, Y2 DC, Y2 AC, chroma DC, chroma AC.
#[derive(Clone, Copy, Default)]
struct Deltas {
    uv_dc: i32,
    uv_ac: i32,
}

fn clipi(v: i32, lo: i32, hi: i32) -> i32 {
    v.clamp(lo, hi)
}

impl Seg {
    fn setup(&mut self, d: Deltas) {
        let q = self.quant;
        let c = |v: i32, m: i32| v.clamp(0, m) as usize;
        self.dq_y1 = [DC_TABLE[c(q, 127)] as i32, AC_TABLE[c(q, 127)] as i32];
        let y2ac = (AC_TABLE[c(q, 127)] as i32 * 101581) >> 16;
        self.dq_y2 = [DC_TABLE[c(q, 127)] as i32 * 2, y2ac.max(8)];
        self.dq_uv = [DC_TABLE[c(q + d.uv_dc, 117)] as i32, AC_TABLE[c(q + d.uv_ac, 127)] as i32];
        let (y1, q_i4) = Matrix::new(self.dq_y1[0], self.dq_y1[1], 0);
        let (y2, q_i16) = Matrix::new(self.dq_y2[0], self.dq_y2[1], 1);
        let (uv, q_uv) = Matrix::new(self.dq_uv[0], self.dq_uv[1], 2);
        (self.y1, self.y2, self.uv) = (y1, y2, uv);
        self.lambda_i4 = ((3 * q_i4 * q_i4) >> 7).max(1);
        self.lambda_i16 = (3 * q_i16 * q_i16).max(1);
        self.lambda_uv = ((3 * q_uv * q_uv) >> 6).max(1);
        self.lambda_mode = ((q_i4 * q_i4) >> 7).max(1);
        self.lambda_tr_i4 = ((7 * q_i4 * q_i4) >> 3).max(1);
        self.lambda_tr_i16 = ((q_i16 * q_i16) >> 2).max(1);
        self.min_disto = 20 * self.dq_y1[0] as i64;
        self.i4_penalty = 1000 * q_i4 * q_i4;
    }
}

/// libwebp's quality curve: quality (1/256 steps) to the base compression, 32 fraction bits (0 to 1).
fn base_compression(quality: u32) -> u64 {
    // c = q / 100; linear = c < 0.75 ? c * 2 / 3 : 2 * c - 1; then its cube root
    let (num, den) =
        if quality < 75 * 256 { (quality as u64 * 2, 3 * 25600u64) } else { (quality as u64 * 2 - 25600, 25600u64) };
    if num == 0 {
        return 0;
    }
    let lin = (num << 32) / den;
    exp2_q32(log2_q32(lin) / 3)
}

/// The quantizer index of a segment of susceptibility `alpha` (-127 to 127).
fn segment_quant(c_base: u64, sns: u8, alpha: i32) -> i32 {
    if c_base == 0 {
        return 127;
    }
    // expn = 1 - 0.9 * sns / 100 / 128 * alpha
    let expn = (1i64 << 32) - ((9 * sns as i64 * alpha as i64) << 32) / 128_000;
    let l = log2_q32(c_base);
    let c = exp2_q32(((l as i128 * expn as i128) >> 32) as i64).min(1 << 32);
    let q = (127 * ((1u64 << 32) - c)) >> 32;
    clipi(q as i32, 0, 127)
}

// ------------------------------------------------------------------------------------------------------------
// analysis

const MAX_ALPHA: i32 = 255;

/// A block's susceptibility from its coefficients: libwebp's histogram of `|coeff| >> 3` (clipped at 31).
fn histogram_alpha(dist: &[u32; 32]) -> i32 {
    let mut max = 0;
    let mut last = 1;
    for (k, &v) in dist.iter().enumerate() {
        if v > 0 {
            max = max.max(v);
            last = k as i32;
        }
    }
    if max > 1 {
        2 * MAX_ALPHA * last / max as i32
    } else {
        0
    }
}

fn add_histogram(dist: &mut [u32; 32], c: &[i32; 16]) {
    for &v in c {
        dist[((v.unsigned_abs() >> 3) as usize).min(31)] += 1;
    }
}

/// The source block with the source's own edges around it (as libwebp's analysis predicts): luma work buffer
/// and the two chroma ones.
fn source_work(src: &Source, mbx: usize, mby: usize) -> ([u8; BPS * 17], [u8; BPS * 9], [u8; BPS * 9]) {
    let mut wy = [0u8; BPS * 17];
    let mut wu = [0u8; BPS * 9];
    let mut wv = [0u8; BPS * 9];
    let ys = src.mbw * 16;
    let uvs = src.mbw * 8;
    for (w, plane, s, n) in
        [(&mut wy[..], &src.y, ys, 16usize), (&mut wu[..], &src.u, uvs, 8), (&mut wv[..], &src.v, uvs, 8)]
    {
        // top row and top-left
        if mby == 0 {
            w[ORG - BPS - 1..ORG - BPS + n].fill(127);
        } else {
            let r = (mby * n - 1) * s + mbx * n;
            w[ORG - BPS..ORG - BPS + n].copy_from_slice(&plane[r..r + n]);
            w[ORG - BPS - 1] = if mbx == 0 { 129 } else { plane[r - 1] };
        }
        for j in 0..n {
            let r = (mby * n + j) * s + mbx * n;
            w[ORG + j * BPS - 1] = if mbx == 0 { 129 } else { plane[r - 1] };
            w[ORG + j * BPS..ORG + j * BPS + n].copy_from_slice(&plane[r..r + n]);
        }
        if mby == 0 && mbx > 0 {
            w[ORG - BPS - 1] = 127;
        }
    }
    (wy, wu, wv)
}

/// What the analysis found for one macroblock.
#[derive(Clone, Copy)]
struct Found {
    /// The mixed susceptibility (0 to 255).
    alpha: i32,
    /// The chroma susceptibility.
    uv_alpha: i32,
    /// The chroma mode of the smaller susceptibility (DC or TM).
    uv_mode: u8,
    /// The quick texture test's choice of 4x4 modes (efforts 0 and 1).
    i4: bool,
}

/// One macroblock's analysis; `luma` measures the luma susceptibility (else 0, as libwebp's efforts 0 and 1),
/// `quality` (whole) sets the texture test.
fn analyze_mb(src: &Source, mbx: usize, mby: usize, luma: bool, quality: u32) -> Found {
    let (wy, wu, wv) = source_work(src, mbx, mby);
    // the texture test: 16x16 when the 4x4 blocks' sums vary little
    let mut m = 0u64;
    let mut m2 = 0u64;
    for b in 0..16 {
        let o = ORG + (b >> 2) * 4 * BPS + (b & 3) * 4;
        let dc: u64 = (0..4).map(|j| wy[o + j * BPS..o + j * BPS + 4].iter().map(|&v| v as u64).sum::<u64>()).sum();
        m += dc;
        m2 += dc * dc;
    }
    let threshold = 8 + 9 * quality as u64 / 100;
    let i4 = threshold * m2 >= m * m;
    let mut best = -1;
    if luma {
        let mut p = wy;
        for m in [DC_PRED, TM_PRED] {
            pred16(&mut p, ORG, edge_mode(mbx, mby, m));
            let mut dist = [0u32; 32];
            for b in 0..16 {
                let o = at16(ORG, b);
                add_histogram(&mut dist, &lanes::fdct(&wy[o..], BPS, &p[o..], BPS));
            }
            best = best.max(histogram_alpha(&dist));
        }
    } else {
        best = 0;
    }
    let mut best_uv = -1;
    let mut smallest = (i32::MAX, DC_PRED);
    let (mut pu, mut pv) = (wu, wv);
    for m in [DC_PRED, TM_PRED] {
        pred8(&mut pu, ORG, edge_mode(mbx, mby, m));
        pred8(&mut pv, ORG, edge_mode(mbx, mby, m));
        let mut dist = [0u32; 32];
        for (w, p) in [(&wu, &pu), (&wv, &pv)] {
            for b in 0..4 {
                let o = ORG + (b >> 1) * 4 * BPS + (b & 1) * 4;
                add_histogram(&mut dist, &lanes::fdct(&w[o..], BPS, &p[o..], BPS));
            }
        }
        let a = histogram_alpha(&dist);
        best_uv = best_uv.max(a);
        if a < smallest.0 {
            smallest = (a, m);
        }
    }
    let mixed = (3 * best + best_uv + 2) >> 2;
    Found { alpha: clipi(MAX_ALPHA - mixed, 0, MAX_ALPHA), uv_alpha: best_uv, uv_mode: smallest.1, i4 }
}

/// Segments by k-means over the susceptibilities; returns each macroblock's segment, the centres' alphas and
/// betas.
fn assign_segments(alphas: &[i32], nb: usize) -> (Vec<u8>, Vec<(i32, i32)>) {
    let mut hist = [0i64; 256];
    for &a in alphas {
        hist[a as usize] += 1;
    }
    let min_a = (0..256).find(|&a| hist[a] != 0).unwrap_or(0) as i32;
    let max_a = (0..256).rev().find(|&a| hist[a] != 0).unwrap_or(0).max(min_a as usize) as i32;
    let range = max_a - min_a;
    let mut centers: Vec<i32> = (0..nb).map(|k| min_a + ((2 * k as i32 + 1) * range) / (2 * nb as i32)).collect();
    let mut map = [0usize; 256];
    let mut weighted = 0i64;
    for _ in 0..6 {
        let mut accum = vec![0i64; nb];
        let mut dist = vec![0i64; nb];
        let mut n = 0;
        for a in min_a..=max_a {
            if hist[a as usize] != 0 {
                while n + 1 < nb && (a - centers[n + 1]).abs() < (a - centers[n]).abs() {
                    n += 1;
                }
                map[a as usize] = n;
                dist[n] += a as i64 * hist[a as usize];
                accum[n] += hist[a as usize];
            }
        }
        let mut displaced = 0;
        weighted = 0;
        let mut total = 0i64;
        for k in 0..nb {
            if accum[k] != 0 {
                let c = ((dist[k] + accum[k] / 2) / accum[k]) as i32;
                displaced += (centers[k] - c).abs();
                centers[k] = c;
                weighted += c as i64 * accum[k];
                total += accum[k];
            }
        }
        weighted = (weighted + total / 2) / total.max(1);
        if displaced < 5 {
            break;
        }
    }
    let segs = alphas.iter().map(|&a| map[a as usize] as u8).collect();
    let mut lo = centers[0];
    let mut hi = centers[0];
    if nb > 1 {
        for &c in &centers {
            lo = lo.min(c);
            hi = hi.max(c);
        }
    }
    if hi == lo {
        hi = lo + 1;
    }
    let mid = weighted as i32;
    let ab = centers
        .iter()
        .map(|&c| (clipi(255 * (c - mid) / (hi - lo), -127, 127), clipi(255 * (c - lo) / (hi - lo), 0, 255)))
        .collect();
    (segs, ab)
}

fn levels_from_delta(sharpness: u8, delta: i32) -> i32 {
    LEVELS_FROM_DELTA[sharpness as usize][delta.clamp(0, 63) as usize] as i32
}

// ------------------------------------------------------------------------------------------------------------
// mode costs

/// The fixed costs of the modes (with the 4x4-or-16x16 bit): 16x16 and chroma modes by number, 4x4 modes by
/// [top][left][mode].
struct ModeCosts {
    i16: [u32; 4],
    uv: [u32; 4],
    i4: Box<[[[u32; 10]; 10]; 10]>,
    i4_flag: u32,
}

fn mode_costs() -> &'static ModeCosts {
    static T: OnceLock<ModeCosts> = OnceLock::new();
    T.get_or_init(|| {
        let t = costs();
        let c = |bits: &[(u8, bool)]| bits.iter().map(|&(p, b)| bit_cost(t, p, b)).sum::<u32>();
        let mut i16 = [0; 4];
        i16[DC_PRED as usize] = c(&[(145, true), (156, false), (163, false)]);
        i16[V_PRED as usize] = c(&[(145, true), (156, false), (163, true)]);
        i16[H_PRED as usize] = c(&[(145, true), (156, true), (128, false)]);
        i16[TM_PRED as usize] = c(&[(145, true), (156, true), (128, true)]);
        let mut uv = [0; 4];
        uv[DC_PRED as usize] = c(&[(142, false)]);
        uv[V_PRED as usize] = c(&[(142, true), (114, false)]);
        uv[H_PRED as usize] = c(&[(142, true), (114, true), (183, false)]);
        uv[TM_PRED as usize] = c(&[(142, true), (114, true), (183, true)]);
        let mut i4 = Box::new([[[0u32; 10]; 10]; 10]);
        for (top, a) in i4.iter_mut().enumerate() {
            for (left, b) in a.iter_mut().enumerate() {
                let p = &BMODE_PROBS[top][left];
                for (m, v) in b.iter_mut().enumerate() {
                    *v = bmode_bits(m as u8).iter().map(|&(i, bit)| bit_cost(t, p[i], bit)).sum();
                }
            }
        }
        ModeCosts { i16, uv, i4, i4_flag: bit_cost(t, 145, false) }
    })
}

/// The tree bits (probability index, bit) of a 4x4 mode.
fn bmode_bits(m: u8) -> &'static [(usize, bool)] {
    match m {
        0 => &[(0, false)],
        1 => &[(0, true), (1, false)],
        2 => &[(0, true), (1, true), (2, false)],
        3 => &[(0, true), (1, true), (2, true), (3, false), (4, false)],
        4 => &[(0, true), (1, true), (2, true), (3, false), (4, true), (5, false)],
        5 => &[(0, true), (1, true), (2, true), (3, false), (4, true), (5, true)],
        6 => &[(0, true), (1, true), (2, true), (3, true), (6, false)],
        7 => &[(0, true), (1, true), (2, true), (3, true), (6, true), (7, false)],
        8 => &[(0, true), (1, true), (2, true), (3, true), (6, true), (7, true), (8, false)],
        _ => &[(0, true), (1, true), (2, true), (3, true), (6, true), (7, true), (8, true)],
    }
}

// ------------------------------------------------------------------------------------------------------------
// the macroblock loop

/// One macroblock as chosen: modes, segment, levels.
#[derive(Clone, Copy)]
struct MbOut {
    seg: u8,
    i4: bool,
    /// The 16 4x4 modes, or the 16x16 mode in the first.
    modes: [u8; 16],
    uv: u8,
    /// Every level zero.
    zero: bool,
    /// A non-zero transform code (the loop filter's inner edges).
    coded: bool,
}

/// The levels of a macroblock in coding order: 16 luma blocks, 4 U, 4 V, then Y2.
type Levels = [[i16; 16]; 25];

/// Non-zero contexts: luma columns or rows 0..4, U 4..6, V 6..8, Y2 8.
type Nz = [bool; 9];

/// Work buffers laid out as the decoder's.
#[derive(Clone)]
struct Work {
    y: [u8; BPS * 17],
    u: [u8; BPS * 9],
    v: [u8; BPS * 9],
}

/// A 4x4 block reconstructed in `N` modes: levels, reconstructions (4 bytes per row), whether each code is
/// non-zero, and each one's squared error against the source.
struct I4Modes<const N: usize> {
    levels: [[i16; 16]; N],
    rec: [[u8; 16]; N],
    coded: [bool; N],
    dist: [i64; N],
}

/// The result of reconstructing one candidate.
#[derive(Clone, Copy, Default)]
struct Score {
    d: i64,
    r: i64,
    h: i64,
    score: i64,
}

impl Score {
    fn set(&mut self, lambda: i64) {
        self.score = (self.r + self.h) * lambda + DISTO_MULT * self.d;
    }
}

struct Enc<'a> {
    src: &'a Source,
    p: Params,
    segs: [Seg; 4],
    deltas: Deltas,
    nseg: usize,
    seg_of: Vec<u8>,
    /// The analysis's choices per macroblock (efforts 0 and 1): 4x4 modes, and the chroma mode.
    pre: Vec<(bool, u8)>,
    /// Probabilities the rate is estimated with.
    rd_probs: Probs,
    /// Token costs at `rd_probs`.
    lc: LevelCosts,
    costs: &'static [u16; 257],
    /// The reconstruction, padded like the source.
    rec_y: Vec<u8>,
    rec_u: Vec<u8>,
    rec_v: Vec<u8>,
    mbs: Vec<MbOut>,
    levels: Vec<Levels>,
}

/// Which token probabilities a frame updates.
type Updates = [[[[bool; 11]; 3]; 8]; 4];

/// Tops sent between rows over channels (the tests check the wavefront really ran).
#[cfg(test)]
static TOPS_SENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One macroblock row's encoding state (4j2b2): its work buffers, left contexts and modes, the current
/// macroblock's top contexts and modes, and what the row has made. Each row starts from a fresh one, so a row's
/// bytes do not depend on which thread encoded it or what that thread did before.
struct Row {
    w: Work,
    nz_t_cur: Nz,
    nz_l: Nz,
    intra_l: [u8; 4],
    /// Each segment's largest edge the 16x16 modes found.
    max_edge: [i32; 4],
    mbs: Vec<MbOut>,
    levels: Vec<Levels>,
}

impl Row {
    fn new(mbw: usize) -> Row {
        Row {
            w: Work { y: [0; BPS * 17], u: [0; BPS * 9], v: [0; BPS * 9] },
            nz_t_cur: [false; 9],
            nz_l: [false; 9],
            intra_l: [DC_PRED; 4],
            max_edge: [0; 4],
            mbs: Vec::with_capacity(mbw),
            levels: Vec::with_capacity(mbw),
        }
    }
}

/// What a macroblock leaves the one below it: its bottom row of pixels, its contexts and its bottom 4x4 modes.
#[derive(Clone, Copy)]
struct Top {
    y: [u8; 16],
    u: [u8; 8],
    v: [u8; 8],
    nz: Nz,
    intra: [u8; 4],
}

impl Top {
    /// Above the first row: no pixels (the prologue fills those), contexts off, DC modes.
    const NONE: Top = Top { y: [0; 16], u: [0; 8], v: [0; 8], nz: [false; 9], intra: [DC_PRED; 4] };
}

/// What the macroblocks above and above right left (none on the first row; no above right in the last column).
type Above<'a> = Option<(&'a Top, Option<&'a Top>)>;

/// One macroblock row of the reconstruction: 16 rows of luma, 8 of each chroma plane.
struct RowRec<'a> {
    y: &'a mut [u8],
    u: &'a mut [u8],
    v: &'a mut [u8],
}

fn sse16(a: &[u8], sa: usize, b: &[u8], sb: usize) -> i64 {
    lanes::sse::<16, 16>(a, sa, b, sb)
}

fn sse8(a: &[u8], sa: usize, b: &[u8], sb: usize) -> i64 {
    lanes::sse::<8, 8>(a, sa, b, sb)
}

/// The rate and distortion choice levels.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rd {
    /// Distortion only.
    None,
    /// Rate and distortion.
    Basic,
    /// And trellis quantization of the final choice.
    Trellis,
    /// And trellis quantization while choosing.
    TrellisAll,
}

/// A candidate's luma: levels, reconstruction and transform codes.
struct LumaOut {
    levels: [[i16; 16]; 16],
    y2: [i16; 16],
    /// The 16 x 16 reconstruction, 16 bytes per row.
    rec: [u8; 256],
    coded: bool,
}

impl<'a> Enc<'a> {
    fn new(src: &'a Source, p: Params) -> Enc<'a> {
        let (mbw, mbh) = (src.mbw, src.mbh);
        Enc {
            src,
            p,
            segs: [Seg::default(); 4],
            deltas: Deltas::default(),
            nseg: 1,
            seg_of: vec![0; mbw * mbh],
            pre: Vec::new(),
            rd_probs: COEF_PROBS,
            lc: LevelCosts::new(&COEF_PROBS, costs()),
            costs: costs(),
            rec_y: vec![0; src.y.len()],
            rec_u: vec![0; src.u.len()],
            rec_v: vec![0; src.v.len()],
            mbs: Vec::with_capacity(mbw * mbh),
            levels: Vec::with_capacity(mbw * mbh),
        }
    }

    fn rd(&self) -> Rd {
        match self.p.effort {
            0..=2 => Rd::None,
            3 | 4 => Rd::Basic,
            5 => Rd::Trellis,
            _ => Rd::TrellisAll,
        }
    }

    /// The rate of a block's tokens, 1/256 bits. Each position's context and end-of-block bit follow from the
    /// level before it, so the terms are independent (no chain through the loop).
    #[inline]
    fn block_rate(&self, t: usize, ctx0: usize, first: usize, lv: &[i16; 16]) -> i64 {
        let lc = &self.lc;
        let Some(last) = lv[first..].iter().rposition(|&v| v != 0).map(|n| n + first) else {
            return lc.pmore[t][first][ctx0][0] as i64;
        };
        let tc = self.costs;
        let pm = &lc.pmore[t];
        let mut sum = pm[first][ctx0][1] + lc.level_at(tc, t, first, ctx0, lv[first].unsigned_abs() as u32);
        for n in first + 1..=last {
            let p = lv[n - 1].unsigned_abs() as u32;
            let ctx = p.min(2) as usize;
            let v = lv[n].unsigned_abs() as u32;
            sum += pm[n][ctx][1] * (p != 0) as u32 + lc.level_at(tc, t, n, ctx, v);
        }
        if last < 15 {
            let ctx = (lv[last].unsigned_abs() as usize).min(2);
            sum += pm[last + 1][ctx][0];
        }
        sum as i64
    }

    /// Trellis quantization of one block (raster coefficients) from position `first`: levels in coding order.
    fn trellis(&self, c: &[i32; 16], m: &Matrix, t: usize, ctx0: usize, first: usize, lambda: i64) -> [i16; 16] {
        let lc = &self.lc;
        let tc = self.costs;
        let mut out = [0i16; 16];
        let thresh = (m.q[1] * m.q[1] / 4) as i64;
        let mut last = first as isize - 1;
        for n in (first..16).rev() {
            let v = c[ZIGZAG[n]] as i64;
            if v * v > thresh {
                last = n as isize;
                break;
            }
        }
        if last < first as isize {
            return out;
        }
        let last = if last < 15 { last as usize + 1 } else { 15 };
        // best[n][class] = (score, level, previous class); class 0 zero, 1 one, 2 larger
        const DEAD: i64 = i64::MAX / 4;
        let mut best = [[(DEAD, 0i16, 0u8); 3]; 16];
        let pm = &lc.pmore[t];
        let mut best_end = pm[first][ctx0][0] as i64 * lambda;
        let mut end: Option<(usize, usize)> = None;
        for n in first..=last {
            // the predecessors' scores, contexts and end-of-block bits: at `first` only the start (context
            // `ctx0`, recorded as class 0); a dead one stays at or above DEAD whatever is added, so it never wins
            let (prev, ctxs, eob) = if n == first {
                ([0, DEAD, DEAD], [ctx0, 0, 0], [1u32, 0, 0])
            } else {
                let b = &best[n - 1];
                ([b[0].0, b[1].0, b[2].0], [0, 1, 2], [0u32, 1, 1])
            };
            let more = &pm[n];
            let j = ZIGZAG[n];
            let sign = c[j] < 0;
            let coeff0 = (c[j].unsigned_abs() + m.sharpen[j]) as i64;
            let level0 = ((coeff0 as u64 * m.iq[j] as u64) >> QFIX).min(MAX_LEVEL as u64) as i64;
            let thresh_level =
                ((coeff0 as u64 * m.iq[j] as u64 + (0x80 << (QFIX - 8))) >> QFIX).min(MAX_LEVEL as u64) as i64;
            let mut cands = [0i64, level0, level0 + 1];
            let ncand = if level0 == 0 { 2 } else { 3 };
            if level0 == 0 {
                cands[1] = 1;
            }
            for &level in &cands[..ncand] {
                if level > thresh_level {
                    continue;
                }
                let err = coeff0 - level * m.q[j] as i64;
                let delta = 16 * (err * err - coeff0 * coeff0);
                let class = level.min(2) as usize;
                // the best predecessor (the first of equals)
                let mut found = (DEAD, 0u8);
                for (pc, ((&ctx, &e), &p)) in ctxs.iter().zip(&eob).zip(&prev).enumerate() {
                    let rate = more[ctx][1] * e + lc.level_at(tc, t, n, ctx, level as u32);
                    let s = p + rate as i64 * lambda;
                    if s < found.0 {
                        found = (s, pc as u8);
                    }
                }
                if found.0 >= DEAD {
                    continue;
                }
                let s = found.0 + DISTO_MULT * delta;
                let lv = if sign { -level } else { level } as i16;
                if s < best[n][class].0 {
                    best[n][class] = (s, lv, found.1);
                }
            }
            for (class, &(s, _, _)) in best[n].iter().enumerate().skip(1) {
                if s >= DEAD {
                    continue;
                }
                let e = if n < 15 { pm[n + 1][class][0] as i64 * lambda } else { 0 };
                if s + e < best_end {
                    best_end = s + e;
                    end = Some((n, class));
                }
            }
        }
        if let Some((mut n, mut class)) = end {
            loop {
                let (_, lv, prev) = best[n][class];
                out[n] = lv;
                if n == first {
                    break;
                }
                class = prev as usize;
                n -= 1;
            }
        }
        out
    }

    /// Sets up the work buffers' edges for a macroblock, as the decoder does.
    fn prologue(&self, r: &mut Row, mbx: usize, mby: usize, above: Above) {
        let w = &mut r.w;
        if mbx == 0 {
            for j in 0..16 {
                w.y[ORG + j * BPS - 1] = 129;
            }
            for j in 0..8 {
                w.u[ORG + j * BPS - 1] = 129;
                w.v[ORG + j * BPS - 1] = 129;
            }
            if mby > 0 {
                w.y[ORG - BPS - 1] = 129;
                w.u[ORG - BPS - 1] = 129;
                w.v[ORG - BPS - 1] = 129;
            } else {
                w.y[ORG - BPS - 1..ORG - BPS + 20].fill(127);
                w.u[ORG - BPS - 1..ORG - BPS + 8].fill(127);
                w.v[ORG - BPS - 1..ORG - BPS + 8].fill(127);
            }
        } else {
            for j in 0..17 {
                let o = ORG + j * BPS - BPS;
                w.y.copy_within(o + 12..o + 16, o - 4);
            }
            for j in 0..9 {
                let o = ORG + j * BPS - BPS;
                w.u.copy_within(o + 4..o + 8, o - 4);
                w.v.copy_within(o + 4..o + 8, o - 4);
            }
        }
        // the top-right pixels the 4x4 modes see
        let tr = ORG - BPS + 16;
        if let Some((top, right)) = above {
            w.y[ORG - BPS..ORG - BPS + 16].copy_from_slice(&top.y);
            w.u[ORG - BPS..ORG - BPS + 8].copy_from_slice(&top.u);
            w.v[ORG - BPS..ORG - BPS + 8].copy_from_slice(&top.v);
            match right {
                Some(r) => w.y[tr..tr + 4].copy_from_slice(&r.y[..4]),
                None => w.y[tr..tr + 4].fill(top.y[15]),
            }
        }
        for k in 1..4 {
            w.y.copy_within(tr..tr + 4, tr + 4 * k * BPS);
        }
    }

    /// Reconstructs the luma of a 16x16 mode from its prediction (`pred`, a work buffer whose 16 x 16 interior
    /// holds it): levels, the reconstruction (16 bytes per row), and whether any transform code is non-zero.
    fn luma16(&self, r: &Row, src: &[u8; 256], pred: &[u8; BPS * 17], seg: &Seg, trellis: bool) -> LumaOut {
        let mut cs = [[0i32; 16]; 16];
        let mut dcs = [0i32; 16];
        for (b, (c, dc)) in cs.iter_mut().zip(dcs.iter_mut()).enumerate() {
            *c = lanes::fdct(&src[(b >> 2) * 64 + (b & 3) * 4..], 16, &pred[at16(ORG, b)..], BPS);
            *dc = c[0];
        }
        let y2 = lanes::quantize(&fwht(&dcs), &seg.y2.lanes(), 0, MAX_LEVEL);
        let mut levels = [[0i16; 16]; 16];
        if trellis {
            let mut tn = [r.nz_t_cur[0], r.nz_t_cur[1], r.nz_t_cur[2], r.nz_t_cur[3]];
            let mut ln = [r.nz_l[0], r.nz_l[1], r.nz_l[2], r.nz_l[3]];
            for (b, lv) in levels.iter_mut().enumerate() {
                let (x, y) = (b & 3, b >> 2);
                *lv = self.trellis(&cs[b], &seg.y1, 0, tn[x] as usize + ln[y] as usize, 1, seg.lambda_tr_i16);
                let nz = lv[1..].iter().any(|&v| v != 0);
                tn[x] = nz;
                ln[y] = nz;
            }
        } else {
            let q = seg.y1.lanes();
            for (lv, c) in levels.iter_mut().zip(&cs) {
                *lv = lanes::quantize(c, &q, 1, MAX_LEVEL);
            }
        }
        // reconstruct as the decoder
        let mut dc = [0i16; 16];
        lanes::dequant(&y2, seg.dq_y2, 0, &mut dc);
        let mut coeffs = [0i16; 384];
        wht(&dc, &mut coeffs);
        let mut coded = false;
        let mut rec = [0u8; 256];
        for (b, lv) in levels.iter().enumerate() {
            let mut c = [0i16; 16];
            c[0] = coeffs[b * 16];
            lanes::dequant(lv, seg.dq_y1, 1, &mut c);
            let k = code_of(lv, 1, c[0]);
            coded |= k != 0;
            let r = lanes::recon(k, &c, &pred[at16(ORG, b)..], BPS);
            let o = (b >> 2) * 64 + (b & 3) * 4;
            for j in 0..4 {
                rec[o + 16 * j..o + 16 * j + 4].copy_from_slice(&r[4 * j..4 * j + 4]);
            }
        }
        LumaOut { levels, y2, rec, coded }
    }

    /// The rate of a 16x16 candidate's luma tokens with the current contexts.
    fn luma16_rate(&self, r: &Row, l: &LumaOut) -> i64 {
        let mut rate = self.block_rate(1, r.nz_t_cur[8] as usize + r.nz_l[8] as usize, 0, &l.y2);
        let mut tn = [r.nz_t_cur[0], r.nz_t_cur[1], r.nz_t_cur[2], r.nz_t_cur[3]];
        let mut ln = [r.nz_l[0], r.nz_l[1], r.nz_l[2], r.nz_l[3]];
        for (b, lv) in l.levels.iter().enumerate() {
            let (x, y) = (b & 3, b >> 2);
            rate += self.block_rate(0, tn[x] as usize + ln[y] as usize, 1, lv);
            let nz = lv[1..].iter().any(|&v| v != 0);
            tn[x] = nz;
            ln[y] = nz;
        }
        rate
    }

    /// Reconstructs the 4x4 block `b` of the work buffer (whose edges hold what came before) in each of
    /// `modes`: levels, reconstructions (4 bytes per row), whether each code is non-zero, and each one's squared
    /// error against the source block `s` (4 bytes per row). `trellis` is the context to quantize with the trellis
    /// from (else plain quantization).
    fn luma4<const N: usize>(
        &self,
        r: &Row,
        s: &[u8; 16],
        b: usize,
        modes: &[u8; N],
        seg: &Seg,
        trellis: Option<usize>,
    ) -> I4Modes<N> {
        let o = at16(ORG, b);
        let q = seg.y1.lanes();
        let mut out = I4Modes { levels: [[0; 16]; N], rec: [[0; 16]; N], coded: [false; N], dist: [0; N] };
        for (m, &mode) in modes.iter().enumerate() {
            let px = pred4_px(&r.w.y, o, mode);
            let p: &[u8; 16] = px.as_flattened().try_into().expect("16 pixels");
            let c = lanes::fdct(s, 4, p, 4);
            let lv = if let Some(ctx) = trellis {
                self.trellis(&c, &seg.y1, 3, ctx, 0, seg.lambda_tr_i4)
            } else {
                lanes::quantize(&c, &q, 0, MAX_LEVEL)
            };
            let mut co = [0i16; 16];
            lanes::dequant(&lv, seg.dq_y1, 0, &mut co);
            let k = code_of(&lv, 0, co[0]);
            let rec = lanes::recon(k, &co, p, 4);
            out.coded[m] = k != 0;
            out.dist[m] = lanes::sse::<4, 4>(s, 4, &rec, 4);
            out.levels[m] = lv;
            out.rec[m] = rec;
        }
        out
    }

    /// Reconstructs the chroma of a mode from its predictions (`pu`, `pv`: work buffers whose 8 x 8 interiors
    /// hold them): levels (4 U then 4 V), the reconstructions (8 bytes per row), whether any code is non-zero.
    fn chroma(
        &self,
        su: &[u8; 64],
        sv: &[u8; 64],
        pu: &[u8; BPS * 9],
        pv: &[u8; BPS * 9],
        seg: &Seg,
    ) -> ([[i16; 16]; 8], [u8; 64], [u8; 64], bool) {
        let q = seg.uv.lanes();
        let mut levels = [[0i16; 16]; 8];
        let mut rec = [[0u8; 64]; 2];
        let mut coded = false;
        for (ch, (s, p)) in [(su, pu), (sv, pv)].into_iter().enumerate() {
            for b in 0..4 {
                let so = (b >> 1) * 32 + (b & 1) * 4;
                let o = ORG + (b >> 1) * 4 * BPS + (b & 1) * 4;
                let c = lanes::fdct(&s[so..], 8, &p[o..], BPS);
                let lv = lanes::quantize(&c, &q, 0, MAX_LEVEL);
                let mut co = [0i16; 16];
                lanes::dequant(&lv, seg.dq_uv, 0, &mut co);
                let k = code_of(&lv, 0, co[0]);
                coded |= k != 0;
                let r = lanes::recon(k, &co, &p[o..], BPS);
                for j in 0..4 {
                    rec[ch][so + 8 * j..so + 8 * j + 4].copy_from_slice(&r[4 * j..4 * j + 4]);
                }
                levels[4 * ch + b] = lv;
            }
        }
        (levels, rec[0], rec[1], coded)
    }

    fn chroma_rate(&self, r: &Row, levels: &[[i16; 16]; 8]) -> i64 {
        let mut rate = 0;
        for ch in 0..2 {
            let mut tn = [r.nz_t_cur[4 + 2 * ch], r.nz_t_cur[5 + 2 * ch]];
            let mut ln = [r.nz_l[4 + 2 * ch], r.nz_l[5 + 2 * ch]];
            for b in 0..4 {
                let (x, y) = (b & 1, b >> 1);
                let lv = &levels[4 * ch + b];
                rate += self.block_rate(2, tn[x] as usize + ln[y] as usize, 0, lv);
                let nz = lv.iter().any(|&v| v != 0);
                tn[x] = nz;
                ln[y] = nz;
            }
        }
        rate
    }

    /// Encodes one macroblock: chooses its modes, reconstructs it and records its levels.
    /// Encodes the macroblock at (`mbx`, `mby`) of row state `r`, given what the macroblocks above and above
    /// right left (none on the first row), into the row's reconstruction `rec`; returns what it leaves the
    /// macroblock below.
    fn encode_mb(&self, r: &mut Row, mbx: usize, mby: usize, above: Above, rec: &mut RowRec) -> Top {
        let mbw = self.src.mbw;
        let t0 = above.map_or(Top::NONE, |(t, _)| *t);
        r.nz_t_cur = t0.nz;
        self.prologue(r, mbx, mby, above);
        let si = self.seg_of[mby * mbw + mbx] as usize;
        let seg = self.segs[si];
        let (ys, uvs) = (mbw * 16, mbw * 8);
        let mut sy = [0u8; 256];
        let mut su = [0u8; 64];
        let mut sv = [0u8; 64];
        for j in 0..16 {
            let o = (mby * 16 + j) * ys + mbx * 16;
            sy[j * 16..j * 16 + 16].copy_from_slice(&self.src.y[o..o + 16]);
        }
        for j in 0..8 {
            let o = (mby * 8 + j) * uvs + mbx * 8;
            su[j * 8..j * 8 + 8].copy_from_slice(&self.src.u[o..o + 8]);
            sv[j * 8..j * 8 + 8].copy_from_slice(&self.src.v[o..o + 8]);
        }
        let rd = self.rd();
        let mc = mode_costs();
        let flat_src = sy.iter().all(|&v| v == sy[0]);
        let mut levels: Levels = [[0; 16]; 25];
        let mut modes = [0u8; 16];
        let mut i4 = false;
        let mut luma_coded = false;
        let top_modes = t0.intra;
        let ctx_mode = |modes: &[u8; 16], b: usize| -> (usize, usize) {
            let top = if b < 4 { top_modes[b] } else { modes[b - 4] };
            let left = if b & 3 == 0 { r.intra_l[b >> 2] } else { modes[b - 1] };
            (top as usize, left as usize)
        };
        // the 4 x 4 source blocks (4 bytes per row)
        let mut blocks = [[0u8; 16]; 16];
        for (b, blk) in blocks.iter_mut().enumerate() {
            for j in 0..4 {
                let r = ((b >> 2) * 4 + j) * 16 + (b & 3) * 4;
                blk[4 * j..4 * j + 4].copy_from_slice(&sy[r..r + 4]);
            }
        }
        // one work buffer the 16x16 predictions are made in (they overwrite only its interior)
        let mut p16 = r.w.y;
        let put4 = |w: &mut [u8; BPS * 17], b: usize, rec: &[u8; 16]| {
            let o = ORG + (b >> 2) * 4 * BPS + (b & 3) * 4;
            for j in 0..4 {
                w[o + j * BPS..o + j * BPS + 4].copy_from_slice(&rec[4 * j..4 * j + 4]);
            }
        };
        let luma16_out: Option<LumaOut>;
        if rd == Rd::None {
            let mut best = (i64::MAX, DC_PRED);
            for m in [DC_PRED, TM_PRED, V_PRED, H_PRED] {
                pred16(&mut p16, ORG, edge_mode(mbx, mby, m));
                let s = sse16(&sy, 16, &p16[ORG..], BPS) * DISTO_MULT + mc.i16[m as usize] as i64 * 106;
                if s < best.0 {
                    best = (s, m);
                }
            }
            let mut mode16 = best.1;
            // efforts 0 and 1: the analysis chose 4x4 or 16x16; effort 2 tries both
            let pre_i4 = self.p.effort <= 1 && self.pre[mby * mbw + mbx].0;
            let mut try_i4 = self.p.effort >= 2 || pre_i4;
            if !pre_i4 && (mbx == 0 || mby == 0) && flat_src {
                mode16 = if mbx == 0 { DC_PRED } else { V_PRED };
                try_i4 = false;
            }
            if pre_i4 {
                best.0 = i64::MAX;
            }
            if try_i4 {
                let mut score = if pre_i4 { 0 } else { seg.i4_penalty };
                let mut lv4 = [[0i16; 16]; 16];
                let mut ok = true;
                let mut coded = false;
                for (b, s) in blocks.iter().enumerate() {
                    let (top, left) = ctx_mode(&modes, b);
                    let o = ORG + (b >> 2) * 4 * BPS + (b & 3) * 4;
                    let mut bm = (i64::MAX, 0u8);
                    for m in 0..10u8 {
                        let px = pred4_px(&r.w.y, o, m);
                        let mut d = 0i64;
                        for (j, row) in px.iter().enumerate() {
                            for (i, &v) in row.iter().enumerate() {
                                let e = s[j * 4 + i] as i32 - v as i32;
                                d += (e * e) as i64;
                            }
                        }
                        let sc = d * DISTO_MULT + mc.i4[top][left][m as usize] as i64 * 11;
                        if sc < bm.0 {
                            bm = (sc, m);
                        }
                    }
                    score += bm.0;
                    if score >= best.0 {
                        ok = false;
                        break;
                    }
                    modes[b] = bm.1;
                    let q = self.luma4(r, s, b, &[bm.1], &seg, None);
                    put4(&mut r.w.y, b, &q.rec[0]);
                    lv4[b] = q.levels[0];
                    coded |= q.coded[0];
                }
                if ok {
                    i4 = true;
                    levels[..16].copy_from_slice(&lv4);
                    luma_coded = coded;
                }
            }
            luma16_out = if i4 {
                None
            } else {
                pred16(&mut p16, ORG, edge_mode(mbx, mby, mode16));
                Some(self.luma16(r, &sy, &p16, &seg, false))
            };
            if !i4 {
                modes = [mode16; 16];
            }
        } else {
            let trellis_all = rd == Rd::TrellisAll;
            let mut best: Option<(Score, u8, LumaOut)> = None;
            let mut flat = flat_src;
            for m in [DC_PRED, TM_PRED, V_PRED, H_PRED] {
                pred16(&mut p16, ORG, edge_mode(mbx, mby, m));
                let l = self.luma16(r, &sy, &p16, &seg, trellis_all);
                let mut sc = Score {
                    d: sse16(&sy, 16, &l.rec, 16),
                    h: mc.i16[m as usize] as i64,
                    r: self.luma16_rate(r, &l),
                    score: 0,
                };
                if flat {
                    flat = is_flat(&l.levels, 0);
                    if flat {
                        sc.d *= 2;
                    }
                }
                sc.set(seg.lambda_i16);
                if best.as_ref().is_none_or(|b| sc.score < b.0.score) {
                    best = Some((sc, m, l));
                }
            }
            let (mut s16, mode16, l16) = best.expect("four modes tried");
            s16.set(seg.lambda_mode);
            if l16.y2.iter().any(|&v| v != 0)
                && l16.levels.iter().all(|b| b[1..].iter().all(|&v| v == 0))
                && s16.d > seg.min_disto
            {
                let e = [1usize, 2, 4].iter().map(|&k| l16.y2[k].unsigned_abs() as i32).max().unwrap_or(0);
                let me = &mut r.max_edge[si];
                *me = (*me).max(e);
            }
            // the 4x4 modes
            let mut total = Score { h: mc.i4_flag as i64, ..Score::default() };
            total.set(seg.lambda_mode);
            let mut tn = [r.nz_t_cur[0], r.nz_t_cur[1], r.nz_t_cur[2], r.nz_t_cur[3]];
            let mut ln = [r.nz_l[0], r.nz_l[1], r.nz_l[2], r.nz_l[3]];
            let mut lv4 = [[0i16; 16]; 16];
            let mut ok = true;
            let mut coded = false;
            const ALL: [u8; 10] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
            for (b, s) in blocks.iter().enumerate() {
                let (top, left) = ctx_mode(&modes, b);
                let (x, y) = (b & 3, b >> 2);
                let ctx = tn[x] as usize + ln[y] as usize;
                let all = self.luma4(r, s, b, &ALL, &seg, trellis_all.then_some(ctx));
                let mut bb: Option<(Score, usize)> = None;
                for m in 0..10 {
                    let lv = &all.levels[m];
                    let mut sc = Score {
                        d: all.dist[m],
                        h: mc.i4[top][left][m] as i64,
                        r: if m > 0 && is_flat(std::slice::from_ref(lv), 3) { FLAT_PENALTY } else { 0 },
                        score: 0,
                    };
                    sc.set(seg.lambda_i4);
                    if let Some(b) = &bb {
                        if sc.score >= b.0.score {
                            continue;
                        }
                    }
                    sc.r += self.block_rate(3, ctx, 0, lv);
                    sc.set(seg.lambda_i4);
                    if bb.as_ref().is_none_or(|b| sc.score < b.0.score) {
                        bb = Some((sc, m));
                    }
                }
                let (mut sc, m) = bb.expect("ten modes tried");
                sc.set(seg.lambda_mode);
                total.d += sc.d;
                total.r += sc.r;
                total.h += sc.h;
                total.score += sc.score;
                if total.score >= s16.score {
                    ok = false;
                    break;
                }
                put4(&mut r.w.y, b, &all.rec[m]);
                modes[b] = m as u8;
                lv4[b] = all.levels[m];
                coded |= all.coded[m];
                let nz = lv4[b].iter().any(|&v| v != 0);
                tn[x] = nz;
                ln[y] = nz;
            }
            if ok {
                i4 = true;
                if rd == Rd::Trellis {
                    // quantize the choice again with the trellis, in order
                    let mut tn = [r.nz_t_cur[0], r.nz_t_cur[1], r.nz_t_cur[2], r.nz_t_cur[3]];
                    let mut ln = [r.nz_l[0], r.nz_l[1], r.nz_l[2], r.nz_l[3]];
                    coded = false;
                    for (b, s) in blocks.iter().enumerate() {
                        let (x, y) = (b & 3, b >> 2);
                        let ctx = tn[x] as usize + ln[y] as usize;
                        let q = self.luma4(r, s, b, &[modes[b]], &seg, Some(ctx));
                        put4(&mut r.w.y, b, &q.rec[0]);
                        lv4[b] = q.levels[0];
                        coded |= q.coded[0];
                        let nz = lv4[b].iter().any(|&v| v != 0);
                        tn[x] = nz;
                        ln[y] = nz;
                    }
                }
                levels[..16].copy_from_slice(&lv4);
                luma_coded = coded;
                luma16_out = None;
            } else {
                modes = [mode16; 16];
                luma16_out = Some(if rd == Rd::Trellis {
                    pred16(&mut p16, ORG, edge_mode(mbx, mby, mode16));
                    self.luma16(r, &sy, &p16, &seg, true)
                } else {
                    l16
                });
            }
        }
        if let Some(l) = luma16_out {
            for j in 0..16 {
                r.w.y[ORG + j * BPS..ORG + j * BPS + 16].copy_from_slice(&l.rec[16 * j..16 * j + 16]);
            }
            levels[..16].copy_from_slice(&l.levels);
            levels[24] = l.y2;
            luma_coded = l.coded;
        }
        // chroma: predictions made in one pair of work buffers (only their interiors change)
        let mut pu = r.w.u;
        let mut pv = r.w.v;
        let uv_mode = if self.p.effort == 0 {
            self.pre[mby * mbw + mbx].1
        } else if rd == Rd::None {
            let mut best = (i64::MAX, DC_PRED);
            for m in [DC_PRED, TM_PRED, V_PRED, H_PRED] {
                let e = edge_mode(mbx, mby, m);
                pred8(&mut pu, ORG, e);
                pred8(&mut pv, ORG, e);
                let d = sse8(&su, 8, &pu[ORG..], BPS) + sse8(&sv, 8, &pv[ORG..], BPS);
                let s = d * DISTO_MULT + mc.uv[m as usize] as i64 * 120;
                if s < best.0 {
                    best = (s, m);
                }
            }
            best.1
        } else {
            let mut best = (i64::MAX, DC_PRED);
            for m in [DC_PRED, TM_PRED, V_PRED, H_PRED] {
                let e = edge_mode(mbx, mby, m);
                pred8(&mut pu, ORG, e);
                pred8(&mut pv, ORG, e);
                let (lv, ru, rv, _) = self.chroma(&su, &sv, &pu, &pv, &seg);
                let mut sc = Score {
                    d: sse8(&su, 8, &ru, 8) + sse8(&sv, 8, &rv, 8),
                    h: mc.uv[m as usize] as i64,
                    r: self.chroma_rate(r, &lv),
                    score: 0,
                };
                if m > 0 && is_flat(&lv, 2) {
                    sc.r += FLAT_PENALTY * 8;
                }
                sc.set(seg.lambda_uv);
                if sc.score < best.0 {
                    best = (sc.score, m);
                }
            }
            best.1
        };
        let e = edge_mode(mbx, mby, uv_mode);
        pred8(&mut pu, ORG, e);
        pred8(&mut pv, ORG, e);
        let (lv, ru, rv, uv_coded) = self.chroma(&su, &sv, &pu, &pv, &seg);
        for j in 0..8 {
            r.w.u[ORG + j * BPS..ORG + j * BPS + 8].copy_from_slice(&ru[8 * j..8 * j + 8]);
            r.w.v[ORG + j * BPS..ORG + j * BPS + 8].copy_from_slice(&rv[8 * j..8 * j + 8]);
        }
        levels[16..24].copy_from_slice(&lv);
        // contexts, as the decoder updates them
        let mut out = Top { nz: t0.nz, intra: t0.intra, ..Top::NONE };
        let t = &mut out.nz;
        if !i4 {
            let dc = levels[24].iter().any(|&v| v != 0);
            t[8] = dc;
            r.nz_l[8] = dc;
        }
        let first = if i4 { 0 } else { 1 };
        for b in 0..16 {
            let nz = levels[b][first..].iter().any(|&v| v != 0);
            t[b & 3] = nz;
            r.nz_l[b >> 2] = nz;
        }
        for ch in 0..2 {
            for b in 0..4 {
                let nz = levels[16 + 4 * ch + b].iter().any(|&v| v != 0);
                t[4 + 2 * ch + (b & 1)] = nz;
                r.nz_l[4 + 2 * ch + (b >> 1)] = nz;
            }
        }
        if i4 {
            for c in 0..4 {
                out.intra[c] = modes[12 + c];
                r.intra_l[c] = modes[4 * c + 3];
            }
        } else {
            out.intra = [modes[0]; 4];
            r.intra_l = [modes[0]; 4];
        }
        // out to the reconstruction, and the rows the next macroblock row predicts from
        let w = &r.w;
        for j in 0..16 {
            let o = j * ys + mbx * 16;
            rec.y[o..o + 16].copy_from_slice(&w.y[ORG + j * BPS..ORG + j * BPS + 16]);
        }
        for j in 0..8 {
            let o = j * uvs + mbx * 8;
            rec.u[o..o + 8].copy_from_slice(&w.u[ORG + j * BPS..ORG + j * BPS + 8]);
            rec.v[o..o + 8].copy_from_slice(&w.v[ORG + j * BPS..ORG + j * BPS + 8]);
        }
        out.y.copy_from_slice(&w.y[ORG + 15 * BPS..ORG + 15 * BPS + 16]);
        out.u.copy_from_slice(&w.u[ORG + 7 * BPS..ORG + 7 * BPS + 8]);
        out.v.copy_from_slice(&w.v[ORG + 7 * BPS..ORG + 7 * BPS + 8]);
        let zero = levels.iter().all(|b| b.iter().all(|&v| v == 0));
        r.mbs.push(MbOut { seg: si as u8, i4, modes, uv: uv_mode, zero, coded: luma_coded || uv_coded });
        r.levels.push(levels);
        out
    }

    /// Encodes macroblock row `mby` into `rec`: `above()` gives what the row above's macroblocks left, in order
    /// (waiting for each when another thread is making it; `None` when that row gave up, and so does this one),
    /// `below` takes what this row's macroblocks leave.
    fn encode_row(
        &self,
        mby: usize,
        mut above: impl FnMut() -> Option<Top>,
        mut below: impl FnMut(Top),
        mut rec: RowRec,
    ) -> Option<Row> {
        let mbw = self.src.mbw;
        let mut r = Row::new(mbw);
        let mut tops: Vec<Top> = Vec::with_capacity(mbw);
        for mbx in 0..mbw {
            let t = if mby == 0 {
                None
            } else {
                // this macroblock's top, and its top right's (the next one) when there is one
                let want = (mbx + 2).min(mbw);
                while tops.len() < want {
                    tops.push(above()?);
                }
                Some((&tops[mbx], tops.get(mbx + 1).filter(|_| mbx + 1 < mbw)))
            };
            let out = self.encode_mb(&mut r, mbx, mby, t, &mut rec);
            below(out);
        }
        Some(r)
    }

    /// Runs the macroblock loop from a fresh state on `runner`'s threads, as a wavefront: rows are taken in
    /// order, and row r encodes macroblock x once row r - 1 has made x and x + 1 (their tops go over a channel).
    /// Every macroblock is encoded from the same inputs whatever the thread count, so the bytes are the same.
    fn run(&mut self, runner: &Runner) -> Result<(), ImagingError> {
        let (mbw, mbh) = (self.src.mbw, self.src.mbh);
        let (ys, uvs) = (mbw * 16, mbw * 8);
        let mut rec_y = std::mem::take(&mut self.rec_y);
        let mut rec_u = std::mem::take(&mut self.rec_u);
        let mut rec_v = std::mem::take(&mut self.rec_v);
        let recs: Vec<RowRec> = rec_y
            .chunks_mut(16 * ys)
            .zip(rec_u.chunks_mut(8 * uvs))
            .zip(rec_v.chunks_mut(8 * uvs))
            .map(|((y, u), v)| RowRec { y, u, v })
            .collect();
        let threads = runner.threads().min(mbh);
        let rows = if threads <= 1 {
            let mut prev: Vec<Top> = Vec::new();
            let mut rows = Vec::with_capacity(mbh);
            for (mby, rec) in recs.into_iter().enumerate() {
                if runner.cancelled() {
                    return Err(ImagingError::cancelled());
                }
                let mut cur = Vec::with_capacity(mbw);
                let mut it = prev.iter().copied();
                let row = self.encode_row(mby, || it.next(), |t| cur.push(t), rec);
                rows.push(row.expect("the row above is whole"));
                prev = cur;
            }
            rows
        } else {
            self.wavefront(runner, threads, recs)?
        };
        self.rec_y = rec_y;
        self.rec_u = rec_u;
        self.rec_v = rec_v;
        self.mbs.clear();
        self.levels.clear();
        for s in &mut self.segs {
            s.max_edge = 0;
        }
        for r in rows {
            for (s, &e) in self.segs.iter_mut().zip(&r.max_edge) {
                s.max_edge = s.max_edge.max(e);
            }
            self.mbs.extend(r.mbs);
            self.levels.extend(r.levels);
        }
        Ok(())
    }

    /// The rows on `threads` scoped threads (see [`run`](Self::run)).
    fn wavefront(&self, runner: &Runner, threads: usize, recs: Vec<RowRec>) -> Result<Vec<Row>, ImagingError> {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::mpsc::{channel, Receiver, Sender};
        use std::sync::Mutex;
        let mbh = self.src.mbh;
        // channel k carries row k's tops to row k + 1
        let mut txs: Vec<Option<Sender<Top>>> = Vec::with_capacity(mbh);
        let mut rxs: Vec<Option<Receiver<Top>>> = vec![None];
        for _ in 0..mbh {
            let (tx, rx) = channel();
            txs.push(Some(tx));
            rxs.push(Some(rx));
        }
        txs[mbh - 1] = None;
        // a row's parts, taken by whichever thread takes the row
        type Parts<'r> = (RowRec<'r>, Option<Sender<Top>>, Option<Receiver<Top>>);
        let slots: Vec<Mutex<Option<Parts>>> =
            recs.into_iter().zip(txs).zip(rxs).map(|((rec, tx), rx)| Mutex::new(Some((rec, tx, rx)))).collect();
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let (slots, next, stop) = (&slots, &next, &stop);
        let parts: Vec<Vec<(usize, Row)>> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    s.spawn(move || {
                        let mut mine = Vec::new();
                        loop {
                            let mby = next.fetch_add(1, Ordering::Relaxed);
                            if mby >= mbh {
                                break;
                            }
                            let part = slots[mby].lock().unwrap_or_else(|e| e.into_inner()).take();
                            let (rec, tx, rx) = part.expect("each row once");
                            if runner.cancelled() {
                                stop.store(true, Ordering::Relaxed);
                            }
                            if stop.load(Ordering::Relaxed) {
                                // dropping the row's sender lets the row below give up too
                                continue;
                            }
                            let above = || rx.as_ref().and_then(|rx| rx.recv().ok());
                            let below = |t: Top| {
                                if let Some(tx) = &tx {
                                    #[cfg(test)]
                                    TOPS_SENT.fetch_add(1, Ordering::Relaxed);
                                    // the row below may have stopped; nothing to do then
                                    let _ = tx.send(t);
                                }
                            };
                            match self.encode_row(mby, above, below, rec) {
                                Some(row) => mine.push((mby, row)),
                                None => stop.store(true, Ordering::Relaxed),
                            }
                        }
                        mine
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
        });
        if stop.load(Ordering::Relaxed) {
            return Err(ImagingError::cancelled());
        }
        let mut all: Vec<(usize, Row)> = parts.into_iter().flatten().collect();
        all.sort_by_key(|(i, _)| *i);
        Ok(all.into_iter().map(|(_, r)| r).collect())
    }

    /// Walks every coded block's tokens in order (contexts as the decoder keeps them), skipping macroblocks
    /// with no levels when `skip` is used.
    fn walk(&self, skip: bool, f: impl FnMut(usize, usize, usize, usize, &[i16; 16])) {
        let mut nz_t = vec![[false; 9]; self.src.mbw];
        self.walk_rows(skip, 0..self.src.mbh, &mut nz_t, f);
    }

    /// [`walk`](Self::walk) over the macroblock rows `rows`, from the top contexts `nz_t` (left as the last row
    /// leaves them).
    fn walk_rows(
        &self,
        skip: bool,
        rows: std::ops::Range<usize>,
        nz_t: &mut [Nz],
        mut f: impl FnMut(usize, usize, usize, usize, &[i16; 16]),
    ) {
        let mbw = self.src.mbw;
        for mby in rows {
            let mut l = [false; 9];
            for (mbx, t) in nz_t.iter_mut().enumerate() {
                let i = mby * mbw + mbx;
                let (mb, lv) = (&self.mbs[i], &self.levels[i]);
                if skip && mb.zero {
                    if !mb.i4 {
                        t[8] = false;
                        l[8] = false;
                    }
                    for k in 0..8 {
                        t[k] = false;
                        l[k] = false;
                    }
                    continue;
                }
                let first = if mb.i4 {
                    0
                } else {
                    f(i, 1, t[8] as usize + l[8] as usize, 0, &lv[24]);
                    let nz = lv[24].iter().any(|&v| v != 0);
                    t[8] = nz;
                    l[8] = nz;
                    1
                };
                let ty = if mb.i4 { 3 } else { 0 };
                for (b, blk) in lv.iter().enumerate().take(16) {
                    let (x, y) = (b & 3, b >> 2);
                    f(i, ty, t[x] as usize + l[y] as usize, first, blk);
                    let nz = blk[first..].iter().any(|&v| v != 0);
                    t[x] = nz;
                    l[y] = nz;
                }
                for ch in 0..2 {
                    for b in 0..4 {
                        let (x, y) = (4 + 2 * ch + (b & 1), 4 + 2 * ch + (b >> 1));
                        let blk = &lv[16 + 4 * ch + b];
                        f(i, 2, t[x] as usize + l[y] as usize, 0, blk);
                        let nz = blk.iter().any(|&v| v != 0);
                        t[x] = nz;
                        l[y] = nz;
                    }
                }
            }
        }
    }

    /// The skip probability, if the skip flag pays.
    fn skip_prob(&self) -> Option<u8> {
        let total = self.mbs.len() as u64;
        let nb = self.mbs.iter().filter(|m| m.zero).count() as u64;
        let p = ((total - nb) * 255).checked_div(total).map_or(255, |v| v as u8);
        (p < 250).then_some(p)
    }

    /// The token probabilities fitted to the frame (an update kept wherever it saves bits) and whether each was
    /// updated.
    ///
    /// The tokens are counted in bands of rows on `runner`'s threads (a pass without tokens finds the contexts
    /// each band starts from); counts add up the same in any order.
    fn fit_probs(&self, skip: bool, runner: &Runner) -> Result<(Probs, Updates), ImagingError> {
        let (mbw, mbh) = (self.src.mbw, self.src.mbh);
        let nbands = (2 * runner.threads()).clamp(1, mbh);
        let band = mbh.div_ceil(nbands);
        let mut starts = Vec::with_capacity(nbands);
        let mut nz = vec![[false; 9]; mbw];
        for b0 in (0..mbh).step_by(band) {
            starts.push(nz.clone());
            if starts.len() < nbands {
                self.walk_rows(skip, b0..(b0 + band).min(mbh), &mut nz, |_, _, _, _, _| {});
            }
        }
        type Counts = [[[[[u32; 2]; 11]; 3]; 8]; 4];
        let parts: Vec<Box<Counts>> = runner.items(starts.len(), |k| {
            let mut c: Box<Counts> = Box::new([[[[[0u32; 2]; 11]; 3]; 8]; 4]);
            let mut nz = starts[k].clone();
            let b0 = k * band;
            self.walk_rows(skip, b0..(b0 + band).min(mbh), &mut nz, |_, t, ctx, first, lv| {
                tokens(&mut Counter { c: &mut c[t] }, ctx, first, lv);
            });
            Ok(c)
        })?;
        let mut counts = [[[[[0u32; 2]; 11]; 3]; 8]; 4];
        for part in &parts {
            let all = part.iter().flatten().flatten().flatten().flatten();
            for (a, b) in counts.iter_mut().flatten().flatten().flatten().flatten().zip(all) {
                *a += b;
            }
        }
        let tc = self.costs;
        let mut probs = COEF_PROBS;
        let mut upd = [[[[false; 11]; 3]; 8]; 4];
        for t in 0..4 {
            for b in 0..8 {
                for c in 0..3 {
                    for i in 0..11 {
                        let [n0, n1] = counts[t][b][c][i];
                        let total = n0 + n1;
                        let old = COEF_PROBS[t][b][c][i];
                        let up = COEF_UPDATE[t][b][c][i];
                        let new = if n1 == 0 { 255 } else { (255 - n1 as u64 * 255 / total as u64).max(1) as u8 };
                        let cost = |p: u8| {
                            n1 as u64 * bit_cost(tc, p, true) as u64 + n0 as u64 * bit_cost(tc, p, false) as u64
                        };
                        let old_cost = cost(old) + bit_cost(tc, up, false) as u64;
                        let new_cost = cost(new) + bit_cost(tc, up, true) as u64 + 8 * 256;
                        if old_cost > new_cost {
                            probs[t][b][c][i] = new;
                            upd[t][b][c][i] = true;
                        }
                    }
                }
            }
        }
        Ok((probs, upd))
    }

    /// The loop filter's levels per segment chosen by trying them on the reconstruction (auto filter): the level
    /// with the smallest luma error against the source, per segment.
    ///
    /// The levels are tried on `runner`'s threads (each on its own copy) and compared in order afterwards.
    fn auto_filter(&mut self, filter_type: u8, runner: &Runner) -> Result<(), ImagingError> {
        let (mbw, mbh) = (self.src.mbw, self.src.mbh);
        let sharp = self.p.sharpness as i32;
        let levels: Vec<i32> = (0..=63).step_by(3).chain(std::iter::once(63)).collect();
        let errs = runner.items(levels.len(), |k| {
            let level = levels[k];
            let mut err = [0i64; 4];
            let mut yuv = vp8::Yuv { y: self.rec_y.clone(), u: Vec::new(), v: Vec::new(), ys: mbw * 16, uvs: mbw * 8 };
            if level > 0 {
                yuv.u = self.rec_u.clone();
                yuv.v = self.rec_v.clone();
                for mby in 0..mbh {
                    let fi: Vec<FInfo> = (0..mbw)
                        .map(|mbx| {
                            let mb = &self.mbs[mby * mbw + mbx];
                            let mut f = filter_info(level, sharp, mb.i4);
                            f.inner |= mb.coded;
                            f
                        })
                        .collect();
                    vp8_filter::row(filter_type, &fi, mby, &mut yuv);
                }
            }
            let ys = mbw * 16;
            for mby in 0..mbh {
                for mbx in 0..mbw {
                    let o = mby * 16 * ys + mbx * 16;
                    let s = self.mbs[mby * mbw + mbx].seg as usize;
                    err[s] += sse16(&self.src.y[o..], ys, &yuv.y[o..], ys);
                }
            }
            Ok(err)
        })?;
        let mut best = [(i64::MAX, 0i32); 4];
        for (err, &level) in errs.iter().zip(&levels) {
            for (b, &e) in best.iter_mut().zip(err).take(self.nseg) {
                if e < b.0 {
                    *b = (e, level);
                }
            }
        }
        for (s, b) in self.segs.iter_mut().zip(&best).take(self.nseg) {
            s.fstrength = b.1;
        }
        Ok(())
    }

    /// Writes the frame.
    fn write(
        &self,
        skip: Option<u8>,
        probs: &Probs,
        upd: &[[[[bool; 11]; 3]; 8]; 4],
        (filter_type, level): (u8, i32),
        runner: &Runner,
    ) -> Result<Vec<u8>, ImagingError> {
        let (mbw, mbh) = (self.src.mbw, self.src.mbh);
        let mut h = BoolEnc::new();
        h.flag(false); // colour space
        h.flag(false); // clamping type
        let multi = self.nseg > 1;
        h.flag(multi);
        let mut map_probs = [255u8; 3];
        if multi {
            let mut n = [0u64; 4];
            for mb in &self.mbs {
                n[mb.seg as usize] += 1;
            }
            let gp = |a: u64, b: u64| (255 * a + (a + b) / 2).checked_div(a + b).map_or(255, |v| v as u8);
            map_probs = [gp(n[0] + n[1], n[2] + n[3]), gp(n[0], n[1]), gp(n[2], n[3])];
            let update_map = map_probs.iter().any(|&p| p != 255);
            h.flag(update_map); // update the map
            h.flag(true); // update the data
            h.flag(true); // absolute values
            for s in &self.segs {
                h.opt_signed(s.quant, 7);
            }
            for s in &self.segs {
                h.opt_signed(s.fstrength, 6);
            }
            if update_map {
                for &p in &map_probs {
                    h.flag(p != 255);
                    if p != 255 {
                        h.lit(p as u32, 8);
                    }
                }
            } else {
                map_probs = [255; 3];
            }
        }
        h.flag(filter_type == 1);
        h.lit(level as u32, 6);
        h.lit(self.p.sharpness as u32, 3);
        h.flag(false); // no filter deltas
        h.lit(self.p.partitions as u32, 2);
        h.lit(self.segs[0].quant as u32, 7);
        for d in [0, 0, 0, self.deltas.uv_dc, self.deltas.uv_ac] {
            h.opt_signed(d, 4);
        }
        h.flag(false); // refresh entropy probabilities
        for t in 0..4 {
            for b in 0..8 {
                for c in 0..3 {
                    for i in 0..11 {
                        h.put(COEF_UPDATE[t][b][c][i], upd[t][b][c][i]);
                        if upd[t][b][c][i] {
                            h.lit(probs[t][b][c][i] as u32, 8);
                        }
                    }
                }
            }
        }
        h.flag(skip.is_some());
        if let Some(p) = skip {
            h.lit(p as u32, 8);
        }
        // the modes
        let mut intra_t = vec![DC_PRED; 4 * mbw];
        for mby in 0..mbh {
            let mut left = [DC_PRED; 4];
            for mbx in 0..mbw {
                let mb = &self.mbs[mby * mbw + mbx];
                if multi && map_probs != [255; 3] {
                    let s = mb.seg;
                    h.put(map_probs[0], s >= 2);
                    if s < 2 {
                        h.put(map_probs[1], s == 1);
                    } else {
                        h.put(map_probs[2], s == 3);
                    }
                }
                if let Some(p) = skip {
                    h.put(p, mb.zero);
                }
                h.put(145, !mb.i4);
                let top = &mut intra_t[4 * mbx..4 * mbx + 4];
                if !mb.i4 {
                    let m = mb.modes[0];
                    match m {
                        DC_PRED => {
                            h.put(156, false);
                            h.put(163, false);
                        }
                        V_PRED => {
                            h.put(156, false);
                            h.put(163, true);
                        }
                        H_PRED => {
                            h.put(156, true);
                            h.put(128, false);
                        }
                        _ => {
                            h.put(156, true);
                            h.put(128, true);
                        }
                    }
                    top.fill(m);
                    left.fill(m);
                } else {
                    for (r, l) in left.iter_mut().enumerate() {
                        let mut ctx_l = *l;
                        for (c, t) in top.iter_mut().enumerate() {
                            let m = mb.modes[4 * r + c];
                            let p = &BMODE_PROBS[*t as usize][ctx_l as usize];
                            for &(i, bit) in bmode_bits(m) {
                                h.put(p[i], bit);
                            }
                            *t = m;
                            ctx_l = m;
                        }
                        *l = ctx_l;
                    }
                }
                match mb.uv {
                    DC_PRED => h.put(142, false),
                    V_PRED => {
                        h.put(142, true);
                        h.put(114, false);
                    }
                    H_PRED => {
                        h.put(142, true);
                        h.put(114, true);
                        h.put(183, false);
                    }
                    _ => {
                        h.put(142, true);
                        h.put(114, true);
                        h.put(183, true);
                    }
                }
            }
        }
        let first = h.finish();
        if first.len() >= 1 << 19 {
            return Err(ImagingError::limit(format!(
                "the image's modes take {} bytes, over the 524 287 that VP8's first partition can hold",
                first.len()
            )));
        }
        // the tokens, by macroblock rows into the partitions
        let np = 1usize << self.p.partitions;
        let parts: Vec<Vec<u8>> = if runner.threads() > 1 && mbh > 1 {
            self.write_tokens_on_threads(skip.is_some(), probs, np, runner)?
        } else {
            let mut parts: Vec<BoolEnc> = (0..np).map(|_| BoolEnc::new()).collect();
            self.walk(skip.is_some(), |i, t, ctx, first, lv| {
                let mby = i / mbw;
                let e = &mut parts[mby & (np - 1)];
                tokens(&mut Writer { e, p: &probs[t] }, ctx, first, lv);
            });
            parts.into_iter().map(BoolEnc::finish).collect()
        };
        let mut out = Vec::with_capacity(10 + first.len() + parts.iter().map(Vec::len).sum::<usize>() + 3 * np);
        let profile = match filter_type {
            0 => 2,
            1 => 1,
            _ => 0,
        };
        let tag = (profile << 1) | (1 << 4) | ((first.len() as u32) << 5);
        out.extend_from_slice(&tag.to_le_bytes()[..3]);
        out.extend_from_slice(&[0x9D, 0x01, 0x2A]);
        out.extend_from_slice(&(self.src.width as u16).to_le_bytes());
        out.extend_from_slice(&(self.src.height as u16).to_le_bytes());
        out.extend_from_slice(&first);
        for p in &parts[..np - 1] {
            if p.len() >= 1 << 24 {
                return Err(ImagingError::limit("a VP8 token partition would be over 16 MB: use more partitions"));
            }
            out.extend_from_slice(&(p.len() as u32).to_le_bytes()[..3]);
        }
        for p in &parts {
            out.extend_from_slice(p);
        }
        Ok(out)
    }
}

impl Enc<'_> {
    /// The token partitions on threads: the rows' tokens are walked on the runner (from each row's top contexts,
    /// found by a pass without tokens) into lists of (probability, bit), a group of rows at a time, and each
    /// partition's boolean coder, on a thread of its own, codes its rows' lists in order. The same bits as walking
    /// and coding in one go.
    fn write_tokens_on_threads(
        &self,
        skip: bool,
        probs: &Probs,
        np: usize,
        runner: &Runner,
    ) -> Result<Vec<Vec<u8>>, ImagingError> {
        #[cfg(test)]
        TOKENS_ON_THREADS.with(|n| n.set(n.get() + 1));
        let (mbw, mbh) = (self.src.mbw, self.src.mbh);
        // each row's top contexts
        let mut tops: Vec<Vec<Nz>> = Vec::with_capacity(mbh);
        let mut nz = vec![[false; 9]; mbw];
        for mby in 0..mbh {
            tops.push(nz.clone());
            if mby + 1 < mbh {
                self.walk_rows(skip, mby..mby + 1, &mut nz, |_, _, _, _, _| {});
            }
        }
        let walkers = runner.with_threads(runner.threads().saturating_sub(np).max(1));
        let group = 4 * walkers.threads();
        std::thread::scope(|s| {
            let mut senders = Vec::with_capacity(np);
            let mut coders = Vec::with_capacity(np);
            for _ in 0..np {
                let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u16>>(2 * group);
                senders.push(tx);
                coders.push(s.spawn(move || {
                    let mut e = BoolEnc::new();
                    for list in rx {
                        for &v in &list {
                            e.put((v >> 1) as u8, v & 1 == 1);
                        }
                    }
                    e.finish()
                }));
            }
            let run = || -> Result<(), ImagingError> {
                for g0 in (0..mbh).step_by(group) {
                    let rows = g0..(g0 + group).min(mbh);
                    let lists = walkers.items(rows.len(), |k| {
                        let mby = g0 + k;
                        let mut nz = tops[mby].clone();
                        let mut list = Vec::new();
                        self.walk_rows(skip, mby..mby + 1, &mut nz, |_, t, ctx, first, lv| {
                            tokens(&mut Record { out: &mut list, p: &probs[t] }, ctx, first, lv);
                        });
                        Ok(list)
                    })?;
                    for (k, list) in lists.into_iter().enumerate() {
                        // a coder that stopped has panicked: its join below says so
                        let _ = senders[(g0 + k) & (np - 1)].send(list);
                    }
                }
                Ok(())
            };
            let r = run();
            drop(senders);
            let parts: Vec<Vec<u8>> =
                coders.into_iter().map(|c| c.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect();
            r.map(|_| parts)
        })
    }
}

/// Records the bits as (probability, bit) pairs, `prob << 1 | bit`, for a coder elsewhere.
struct Record<'a> {
    out: &'a mut Vec<u16>,
    p: &'a [[[u8; 11]; 3]; 8],
}

impl Sink for Record<'_> {
    #[inline(always)]
    fn coded(&mut self, band: usize, ctx: usize, i: usize, bit: bool) {
        self.out.push(((self.p[band][ctx][i] as u16) << 1) | bit as u16);
    }
    #[inline(always)]
    fn fixed(&mut self, p: u8, bit: bool) {
        self.out.push(((p as u16) << 1) | bit as u16);
    }
}

#[cfg(test)]
thread_local! {
    /// How many frames wrote their tokens on threads.
    pub(crate) static TOKENS_ON_THREADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The encoded frame; the reconstruction before loop filtering (padded planes) for tests.
pub(crate) struct Encoded {
    pub(crate) data: Vec<u8>,
    #[cfg(test)]
    pub(crate) rec: (Vec<u8>, Vec<u8>, Vec<u8>),
}

/// Encodes a key frame (`p` checked by the caller). The analysis and the macroblock loop run on `runner`'s
/// threads.
pub(crate) fn encode(src: &Source, p: &Params, runner: &Runner) -> Result<Encoded, ImagingError> {
    let (mbw, mbh) = (src.mbw, src.mbh);
    let total = mbw * mbh;
    let mut e = Enc::new(src, *p);
    let want = p.segments.clamp(1, 4) as usize;
    // analysis
    let (seg_of, ab, uv_alpha) = if want > 1 || p.effort <= 1 {
        let luma = p.effort >= 2;
        let quality = p.quality / 256;
        let rows = runner
            .items(mbh, |mby| Ok((0..mbw).map(|mbx| analyze_mb(src, mbx, mby, luma, quality)).collect::<Vec<_>>()))?;
        let all: Vec<Found> = rows.into_iter().flatten().collect();
        let alphas: Vec<i32> = all.iter().map(|a| a.alpha).collect();
        let uv: i64 = all.iter().map(|a| a.uv_alpha as i64).sum();
        let (seg_of, ab) = assign_segments(&alphas, want);
        e.pre = all.iter().map(|a| (a.i4, a.uv_mode)).collect();
        (seg_of, ab, (uv / total as i64) as i32)
    } else {
        (vec![0u8; total], vec![(0, 0)], 0)
    };
    // quantizers
    let c_base = base_compression(p.quality);
    let mut segs = [Seg::default(); 4];
    for (k, s) in segs.iter_mut().enumerate() {
        let (a, b) = ab.get(k).copied().unwrap_or(ab[0]);
        s.alpha = a;
        s.beta = b;
        s.quant = if k < ab.len() { segment_quant(c_base, p.sns, a) } else { segment_quant(c_base, p.sns, ab[0].0) };
    }
    let sns = p.sns as i32;
    let uv_ac = clipi((uv_alpha - 64) * 10 / 70 * sns / 100, -4, 6);
    let uv_dc = clipi(-4 * sns / 100, -15, 15);
    e.deltas = Deltas { uv_dc, uv_ac };
    // filter strengths
    let level0 = 5 * p.filter_strength as i32;
    for s in &mut segs {
        let qstep = AC_TABLE[s.quant.clamp(0, 127) as usize] as i32 >> 2;
        let base = levels_from_delta(p.sharpness, qstep);
        let f = base * level0 / (256 + s.beta);
        s.fstrength = if f < 2 { 0 } else { f.min(63) };
    }
    // equal segments merged
    let mut nseg = ab.len().min(want);
    let mut seg_of = seg_of;
    if nseg > 1 {
        let mut map = [0u8, 1, 2, 3];
        let mut fin = 1usize;
        for s1 in 1..nseg {
            let found =
                (0..fin).find(|&s2| segs[s2].quant == segs[s1].quant && segs[s2].fstrength == segs[s1].fstrength);
            match found {
                Some(s2) => map[s1] = s2 as u8,
                None => {
                    segs[fin] = segs[s1];
                    map[s1] = fin as u8;
                    fin += 1;
                }
            }
        }
        if fin < nseg {
            for s in &mut seg_of {
                *s = map[*s as usize];
            }
            nseg = fin;
        }
    }
    for k in nseg..4 {
        segs[k] = segs[nseg - 1];
    }
    for s in &mut segs {
        s.setup(e.deltas);
    }
    e.segs = segs;
    e.nseg = nseg;
    e.seg_of = seg_of;
    // the macroblocks (twice at effort 6: the second time with the rates of the first's probabilities)
    e.run(runner)?;
    if p.effort >= 6 {
        let (probs, _) = e.fit_probs(e.skip_prob().is_some(), runner)?;
        e.lc = LevelCosts::new(&probs, e.costs);
        e.rd_probs = probs;
        e.run(runner)?;
    }
    // the loop filter
    let filter_type = if p.strong { 2 } else { 1 };
    if p.auto_filter {
        e.auto_filter(filter_type, runner)?;
    } else if p.filter_strength > 0 {
        for s in &mut e.segs[..nseg] {
            let delta = (s.max_edge * s.dq_y2[1]) >> 3;
            s.fstrength = s.fstrength.max(levels_from_delta(p.sharpness, delta));
        }
    }
    let level = e.segs[..nseg].iter().map(|s| s.fstrength).max().unwrap_or(0);
    let filter_type = if level == 0 { 0 } else { filter_type };
    let skip = e.skip_prob();
    let (probs, upd) = e.fit_probs(skip.is_some(), runner)?;
    let data = e.write(skip, &probs, &upd, (filter_type, level), runner)?;
    Ok(Encoded {
        data,
        #[cfg(test)]
        rec: (e.rec_y, e.rec_u, e.rec_v),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::webp::webp_fix::{photo, Rng};
    use crate::imaging::Limits;

    #[test]
    fn bool_encoder_matches_the_decoder() {
        let mut r = Rng(5);
        let bits: Vec<(u8, bool)> = (0..20_000)
            .map(|_| {
                let p = (r.below(255) + 1) as u8;
                (p, r.below(256) >= p as u32)
            })
            .collect();
        let mut e = BoolEnc::new();
        for &(p, b) in &bits {
            e.put(p, b);
        }
        let data = e.finish();
        let mut d = vp8::Bool::new(&data, 0);
        for (i, &(p, b)) in bits.iter().enumerate() {
            assert_eq!(d.bit(p), b, "bit {i}");
        }
    }

    #[test]
    fn fixed_point_log_and_exp() {
        for x in [1u64, 3, 1 << 20, 123_456_789, 1 << 31, (1 << 32) - 1, 1 << 32] {
            let want = (x as f64 / 4294967296.0).log2();
            let got = log2_q32(x) as f64 / 4294967296.0;
            assert!((want - got).abs() < 1e-8, "log2 {x}: {got} {want}");
        }
        for y in [0i64, -1, -(1 << 31), -(3 << 32) - 12345, -(40 << 32)] {
            let want = (y as f64 / 4294967296.0).exp2();
            let got = exp2_q32(y) as f64 / 4294967296.0;
            assert!((want - got).abs() < 1e-8, "exp2 {y}: {got} {want}");
        }
        let t = costs();
        assert_eq!((t[256], t[128], t[1]), (0, 256, 2048));
    }

    #[test]
    fn quality_curve_follows_libwebps() {
        // libwebp's formula in double precision
        let reference = |q: f64, sns: f64, alpha: f64| -> i32 {
            let c = q / 100.0;
            let lin = if c < 0.75 { c * 2.0 / 3.0 } else { 2.0 * c - 1.0 };
            let base = lin.powf(1.0 / 3.0);
            let expn = 1.0 - 0.9 * sns / 100.0 / 128.0 * alpha;
            ((127.0 * (1.0 - base.powf(expn))) as i32).clamp(0, 127)
        };
        let mut off = 0;
        let mut n = 0;
        for q in 0..=100u32 {
            let cb = base_compression(q * 256);
            for sns in [0u8, 50, 100] {
                for alpha in [-127i32, -40, 0, 33, 127] {
                    let (got, want) = (segment_quant(cb, sns, alpha), reference(q as f64, sns as f64, alpha as f64));
                    assert!((got - want).abs() <= 1, "q {q} sns {sns} alpha {alpha}: {got} {want}");
                    off += (got != want) as u32;
                    n += 1;
                }
            }
        }
        assert!(off * 200 < n, "{off} of {n} differ by one");
    }

    #[test]
    fn transforms_invert_with_the_decoders() {
        let mut r = Rng(9);
        for _ in 0..2000 {
            let src: Vec<u8> = (0..16).map(|_| r.below(256) as u8).collect();
            let pred: Vec<u8> = (0..16).map(|_| r.below(256) as u8).collect();
            let c = fdct(&src, 4, &pred, 4);
            let mut w = [0u8; BPS * 4];
            for j in 0..4 {
                w[j * BPS..j * BPS + 4].copy_from_slice(&pred[4 * j..4 * j + 4]);
            }
            let ci: Vec<i16> = c.iter().map(|&v| v as i16).collect();
            transform(3, &ci, &mut w, 0);
            for j in 0..4 {
                for i in 0..4 {
                    let d = w[j * BPS + i] as i32 - src[4 * j + i] as i32;
                    assert!(d.abs() <= 1, "{d}");
                }
            }
            let dc: [i32; 16] = std::array::from_fn(|_| r.below(4081) as i32 - 2040);
            let f = fwht(&dc);
            let fi: [i16; 16] = std::array::from_fn(|k| f[k] as i16);
            let mut out = [0i16; 384];
            wht(&fi, &mut out);
            for (b, &v) in dc.iter().enumerate() {
                assert!((out[16 * b] as i32 - v).abs() <= 1, "{} {v}", out[16 * b]);
            }
        }
    }

    #[test]
    fn vector_kernels_equal_the_scalar_ones() {
        let mut r = Rng(21);
        for round in 0..3000usize {
            // residuals, sometimes at the extremes
            let ext = round.is_multiple_of(5);
            let px = |r: &mut Rng| if ext { [0u8, 255][r.below(2) as usize] } else { r.below(256) as u8 };
            let src: Vec<u8> = (0..4 * 40).map(|_| px(&mut r)).collect();
            let pred: Vec<u8> = (0..4 * 24).map(|_| px(&mut r)).collect();
            let c = lanes::fdct(&src, 40, &pred, 24);
            assert_eq!(c, fdct(&src, 40, &pred, 24));
            // quantization of those and of random large coefficients, at every step
            let q = round % 128;
            let kind = round % 3;
            let (m, _) = Matrix::new(DC_TABLE[q] as i32 * if kind == 1 { 2 } else { 1 }, AC_TABLE[q] as i32, kind);
            let big: [i32; 16] = std::array::from_fn(|_| r.below(2 * 32000 + 1) as i32 - 32000);
            for c in [&c, &big] {
                for first in [0, 1] {
                    assert_eq!(lanes::quantize(c, &m.lanes(), first, MAX_LEVEL), m.quantize(c, first));
                }
            }
            // dequantization and the inverse transform, as the decoder's (levels up to the limit, wrapping)
            let dq = [r.below(400) as i32 + 4, r.below(400) as i32 + 4];
            let keep = [16, 1, 2, 3, 0][round % 5];
            let lv: [i16; 16] = std::array::from_fn(|n| match r.below(4) {
                _ if n >= keep => 0,
                0 => (r.below(4095) as i32 - 2047) as i16,
                1 => (r.below(9) as i32 - 4) as i16,
                _ => 0,
            });
            for first in [0, 1] {
                let dc0 = r.below(65536) as u16 as i16;
                let (mut got, mut want) = ([0i16; 16], [0i16; 16]);
                got[0] = dc0;
                want[0] = dc0;
                lanes::dequant(&lv, dq, first, &mut got);
                dequant(&lv, dq, first, &mut want);
                assert_eq!(got, want);
                let mut w = [0u8; BPS * 4];
                for j in 0..4 {
                    w[j * BPS..j * BPS + 4].copy_from_slice(&pred[24 * j..24 * j + 4]);
                }
                let k = block_code(&lv, first, &want);
                assert_eq!(k, code_of(&lv, first, want[0]));
                transform(k, &want, &mut w, 0);
                for rec in [lanes::idct_add(&got, &pred, 24), lanes::recon(k, &got, &pred, 24)] {
                    for (kk, &v) in rec.iter().enumerate() {
                        assert_eq!(v, w[(kk >> 2) * BPS + (kk & 3)], "position {kk}");
                    }
                }
            }
            // squared errors
            let a: Vec<u8> = (0..40 * 17).map(|_| px(&mut r)).collect();
            let b: Vec<u8> = (0..24 * 17).map(|_| px(&mut r)).collect();
            let naive = |w: usize, h: usize| -> i64 {
                let mut s = 0i64;
                for j in 0..h {
                    for (x, y) in a[j * 40..j * 40 + w].iter().zip(&b[j * 24..j * 24 + w]) {
                        s += (*x as i64 - *y as i64).pow(2);
                    }
                }
                s
            };
            assert_eq!(sse16(&a, 40, &b, 24), naive(16, 16));
            assert_eq!(sse8(&a, 40, &b, 24), naive(8, 8));
            assert_eq!(lanes::sse::<4, 4>(&a, 40, &b, 24), naive(4, 4));
        }
    }

    #[test]
    fn level_costs_equal_the_token_walk() {
        let src = Source { width: 16, height: 16, mbw: 1, mbh: 1, y: vec![0; 256], u: vec![0; 64], v: vec![0; 64] };
        let e = Enc::new(
            &src,
            Params {
                quality: 75 * 256,
                effort: 4,
                filter_strength: 60,
                strong: true,
                sharpness: 0,
                auto_filter: false,
                segments: 4,
                sns: 50,
                partitions: 0,
            },
        );
        let mut r = Rng(3);
        for i in 0..5000 {
            let mut lv = [0i16; 16];
            let n = r.below(17) as usize;
            for _ in 0..n {
                let k = r.below(16) as usize;
                let big = if r.below(10) == 0 { 2047 } else { 40 };
                lv[k] = (r.below(2 * big + 1) as i32 - big as i32) as i16;
            }
            let (t, first, ctx) = (i % 4, if i % 4 == 0 { 1 } else { 0 }, (i / 4) % 3);
            if first == 1 {
                lv[0] = 0;
            }
            let mut c = Coster { t: e.costs, p: &e.rd_probs[t], bits: 0 };
            tokens(&mut c, ctx, first, &lv);
            assert_eq!(e.block_rate(t, ctx, first, &lv), c.bits as i64, "{lv:?}");
        }
    }

    /// Tokens walked on threads and coded per partition give the one-thread frame, for every partition count.
    #[test]
    fn tokens_on_threads_give_the_one_thread_frame() {
        let src = source(150, 110, 9);
        for partitions in 0..4u8 {
            for effort in [0u8, 4] {
                let p = Params {
                    quality: 75 * 256,
                    effort,
                    filter_strength: 50,
                    strong: true,
                    sharpness: 0,
                    auto_filter: false,
                    segments: 4,
                    sns: 50,
                    partitions,
                };
                let one = encode(&src, &p, &Runner::new(1)).unwrap().data;
                let before = TOKENS_ON_THREADS.with(|n| n.get());
                for threads in [2, 3, 6] {
                    assert!(encode(&src, &p, &Runner::new(threads)).unwrap().data == one, "{partitions} {threads}");
                }
                assert_eq!(TOKENS_ON_THREADS.with(|n| n.get()), before + 3);
            }
        }
    }

    /// RFC 6386's boolean encoder as it was written before 4k4b2, one shift at a time.
    struct BoolRef(BoolEnc);

    impl BoolRef {
        fn put(&mut self, prob: u8, bit: bool) {
            let e = &mut self.0;
            let split = 1 + (((e.range - 1) * prob as u32) >> 8);
            if bit {
                e.bottom = e.bottom.wrapping_add(split);
                e.range -= split;
            } else {
                e.range = split;
            }
            let shift = e.range.leading_zeros().saturating_sub(24);
            for _ in 0..shift {
                if e.bottom & (1 << 31) != 0 {
                    e.carry();
                }
                e.bottom <<= 1;
                e.bit_count -= 1;
                if e.bit_count == 0 {
                    e.out.push((e.bottom >> 24) as u8);
                    e.bottom &= (1 << 24) - 1;
                    e.bit_count = 8;
                }
            }
            e.range <<= shift;
        }
    }

    /// The bulk renormalization writes what the bit-by-bit one wrote, on streams of every kind: skewed and even
    /// probabilities, runs of unlikely bits (carries through runs of 0xFF), short and long.
    #[test]
    fn the_boolean_writer_matches_the_bit_by_bit_one() {
        let mut rng = Rng(11);
        for case in 0..400u32 {
            let n = [1, 2, 7, 100, 5000, 60_000][case as usize % 6];
            let (mut a, mut b) = (BoolEnc::new(), BoolRef(BoolEnc::new()));
            for i in 0..n {
                let prob = match case % 5 {
                    0 => 1 + (rng.next_u32() % 255) as u8,
                    1 => [1u8, 255, 128, 2, 254][i % 5],
                    2 => 255,
                    3 => 1,
                    _ => 200,
                };
                let bit = match case % 4 {
                    0 => rng.next_u32() & 1 == 1,
                    1 => prob < 128,
                    2 => !rng.next_u32().is_multiple_of(16),
                    _ => i % 3 == 0,
                };
                a.put(prob, bit);
                b.put(prob, bit);
            }
            assert_eq!(a.finish(), b.0.finish(), "case {case}");
        }
    }

    fn source(w: u32, h: u32, seed: u64) -> Source {
        let img = photo(w, h, false, seed);
        let r = crate::imaging::Raster::from_bytes(w, h, crate::imaging::PixelFormat::RGBA8, &img.rgba()).unwrap();
        crate::imaging::webp::csp::convert(&r, false, &Runner::new(1)).unwrap().0
    }

    #[test]
    fn reconstruction_is_what_the_decoder_gives() {
        for (w, h) in [(40, 33), (16, 16), (97, 20)] {
            let src = source(w, h, (w + h) as u64);
            for effort in 0..=6 {
                for (segments, partitions) in [(1, 0), (4, 2)] {
                    let p = Params {
                        quality: (30 + 10 * effort as u32) * 256,
                        effort,
                        filter_strength: 0,
                        strong: true,
                        sharpness: 0,
                        auto_filter: false,
                        segments,
                        sns: 50,
                        partitions,
                    };
                    let e = encode(&src, &p, &Runner::new(1)).unwrap();
                    let d = vp8::decode(&e.data, 0, &Limits::default(), true, &mut Vec::new()).unwrap();
                    assert!(d.damage.is_none());
                    assert_eq!((d.width, d.height), (w, h));
                    assert!(d.y == e.rec.0 && d.u == e.rec.1 && d.v == e.rec.2, "{w} x {h}, effort {effort}");
                }
            }
        }
    }

    #[test]
    fn the_wavefront_gives_the_same_bytes_on_any_thread_count() {
        use std::sync::atomic::Ordering;
        // tall and short, one macroblock wide, fewer columns than threads, odd sizes
        for (w, h) in [(160, 120), (16, 200), (200, 16), (40, 72), (33, 47), (1, 1)] {
            let src = source(w, h, (3 * w + h) as u64);
            for effort in 0..=6 {
                let p = Params {
                    quality: (25 + 11 * effort as u32) * 256,
                    effort,
                    filter_strength: 40,
                    strong: effort.is_multiple_of(2),
                    sharpness: effort % 3,
                    auto_filter: effort == 3,
                    segments: 4,
                    sns: 60,
                    partitions: effort % 4,
                };
                let one = encode(&src, &p, &Runner::new(1)).unwrap();
                for threads in 2..=8 {
                    let before = TOPS_SENT.load(Ordering::Relaxed);
                    let e = encode(&src, &p, &Runner::new(threads)).unwrap();
                    assert!(e.data == one.data, "{w} x {h}, effort {effort}, {threads} threads");
                    assert!(e.rec == one.rec);
                    if h > 16 {
                        assert!(TOPS_SENT.load(Ordering::Relaxed) > before, "the rows passed tops over channels");
                    }
                }
            }
        }
    }

    #[test]
    fn colour_conversion_is_the_same_in_bands() {
        use crate::imaging::webp::csp::convert;
        use crate::imaging::{PixelFormat, Raster};
        for (w, h, alpha) in [(300, 270, false), (77, 65, true), (5, 200, true), (1, 1, false), (530, 40, true)] {
            let img = photo(w, h, alpha, w as u64);
            let r = Raster::from_bytes(w, h, PixelFormat::RGBA8, &img.rgba()).unwrap();
            let (a, pa) = convert(&r, false, &Runner::new(1)).unwrap();
            assert_eq!(pa.is_some(), alpha);
            for threads in [2, 3, 8] {
                let (b, pb) = convert(&r, false, &Runner::new(threads)).unwrap();
                assert!(a.y == b.y && a.u == b.u && a.v == b.v && pa == pb, "{w} x {h}, {threads} threads");
            }
            // an RGB raster is read as opaque RGBA
            if !alpha {
                let rgb = Raster::from_bytes(w, h, PixelFormat::RGB8, &img.rgb()).unwrap();
                let (b, pb) = convert(&rgb, false, &Runner::new(3)).unwrap();
                assert!(a.y == b.y && a.u == b.u && a.v == b.v && pb.is_none(), "{w} x {h} RGB");
            }
        }
    }

    #[test]
    fn a_cancelled_wavefront_stops() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;
        let src = source(64, 640, 9);
        let p = Params {
            quality: 75 * 256,
            effort: 4,
            filter_strength: 0,
            strong: true,
            sharpness: 0,
            auto_filter: false,
            segments: 1,
            sns: 50,
            partitions: 0,
        };
        for threads in [1, 4] {
            let stop = Arc::new(AtomicBool::new(true));
            let r = Runner::new(threads).with_cancel(stop);
            assert!(encode(&src, &p, &r).is_err(), "{threads} threads");
        }
    }

    #[test]
    fn trellis_spends_no_more_than_plain_quantization() {
        // on the same modes, the trellis's levels cost at most as much rate plus distortion as plain levels
        let src = Source { width: 16, height: 16, mbw: 1, mbh: 1, y: vec![0; 256], u: vec![0; 64], v: vec![0; 64] };
        let e = Enc::new(
            &src,
            Params {
                quality: 60 * 256,
                effort: 6,
                filter_strength: 0,
                strong: true,
                sharpness: 0,
                auto_filter: false,
                segments: 1,
                sns: 0,
                partitions: 0,
            },
        );
        let mut seg = Seg { quant: 40, ..Seg::default() };
        seg.setup(Deltas::default());
        let mut r = Rng(17);
        let lambda = seg.lambda_tr_i4;
        let score = |c: &[i32; 16], lv: &[i16; 16]| -> i64 {
            let d: i64 = (0..16)
                .map(|n| {
                    let j = ZIGZAG[n];
                    let err = (c[j].unsigned_abs() + seg.y1.sharpen[j]) as i64
                        - lv[n].unsigned_abs() as i64 * seg.y1.q[j] as i64;
                    16 * err * err
                })
                .sum();
            e.block_rate(3, 0, 0, lv) * lambda + DISTO_MULT * d
        };
        for _ in 0..500 {
            let c: [i32; 16] = std::array::from_fn(|k| (r.below(600) as i32 - 300) / (1 + k as i32 / 3));
            let plain = seg.y1.quantize(&c, 0);
            let t = e.trellis(&c, &seg.y1, 3, 0, 0, lambda);
            assert!(score(&c, &t) <= score(&c, &plain), "{c:?}");
        }
    }
}

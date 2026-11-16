//! A test-side VP8 key-frame writer (independent of the library's decoder), written from RFC 6386: a boolean
//! encoder, the frame header (segments with their map and absolute or delta values, the loop-filter header with
//! sharpness and mode/reference deltas, 1 to 8 token partitions, quantizer deltas, coefficient probability updates,
//! the skip flag), intra modes with their contexts and tokens, all from [`Frame`] as given, macroblock by
//! macroblock. It also reconstructs what it writes, the RFC's way (the whole frame predicted and transformed
//! first, then the loop filter over it in macroblock order), and converts the result to RGB as libwebp does
//! (fancy or point upsampling), so tests can compare a decode with the writer's own picture. [`Stats`] tells what
//! a frame really used. [`encode`] is a small closed-loop encoder (mode choice by SAD, a forward transform and a
//! plain quantizer) for photo-like test files; [`alph`] builds `ALPH` chunks.
//!
//! The including test must also declare `mod webp_fix;` (for [`Img`] and the VP8L writer used by `ALPH`).

#![allow(dead_code)]

use crate::webp_fix::{self, Img};

// ----------------------------------------------------------------------------------------------------------
// the boolean encoder (RFC 6386 section 7.3)

#[derive(Default)]
pub struct BoolEnc {
    out: Vec<u8>,
    range: u32,
    bottom: u32,
    bit_count: i32,
}

impl BoolEnc {
    pub fn new() -> BoolEnc {
        BoolEnc { out: Vec::new(), range: 255, bottom: 0, bit_count: 24 }
    }

    fn add_one(&mut self) {
        let mut i = self.out.len();
        while i > 0 && self.out[i - 1] == 255 {
            self.out[i - 1] = 0;
            i -= 1;
        }
        self.out[i - 1] += 1;
    }

    pub fn put(&mut self, prob: u8, bit: bool) {
        let split = 1 + (((self.range - 1) * prob as u32) >> 8);
        if bit {
            self.bottom = self.bottom.wrapping_add(split);
            self.range -= split;
        } else {
            self.range = split;
        }
        while self.range < 128 {
            self.range <<= 1;
            if self.bottom & (1 << 31) != 0 {
                self.add_one();
            }
            self.bottom <<= 1;
            self.bit_count -= 1;
            if self.bit_count == 0 {
                self.out.push((self.bottom >> 24) as u8);
                self.bottom &= (1 << 24) - 1;
                self.bit_count = 8;
            }
        }
    }

    pub fn flag(&mut self, b: bool) {
        self.put(128, b);
    }

    /// `v` in `n` bits, most significant first.
    pub fn lit(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            self.put(128, (v >> i) & 1 == 1);
        }
    }

    /// A magnitude in `n` bits, then the sign.
    pub fn signed(&mut self, v: i32, n: u32) {
        self.lit(v.unsigned_abs(), n);
        self.flag(v < 0);
    }

    /// Ends the data (32 zero bits, so a reader never runs past the end).
    pub fn finish(mut self) -> Vec<u8> {
        for _ in 0..32 {
            self.put(128, false);
        }
        self.out
    }
}

// ----------------------------------------------------------------------------------------------------------
// what a frame holds

/// The 16x16 luma prediction (DC, TM, V, H as 0..3) or the sixteen 4x4 modes (0..9: DC, TM, VE, HE, RD, VR,
/// LD, VL, HD, HU), in raster order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Luma {
    I16(u8),
    I4([u8; 16]),
}

pub const DC: u8 = 0;
pub const TM: u8 = 1;
pub const V: u8 = 2;
pub const H: u8 = 3;

/// One macroblock: its segment, skip flag, modes and quantized levels in coding (zigzag) order: blocks 0..15
/// luma, 16..19 U, 20..23 V, 24 the second-order luma DCs (16x16 modes only; luma position 0 is then unused).
#[derive(Clone, Debug)]
pub struct Mb {
    pub seg: u8,
    pub skip: bool,
    pub y: Luma,
    pub uv: u8,
    pub levels: [[i32; 16]; 25],
}

impl Mb {
    pub fn new(y: Luma, uv: u8) -> Mb {
        Mb { seg: 0, skip: false, y, uv, levels: [[0; 16]; 25] }
    }
    pub fn i4(&self) -> bool {
        matches!(self.y, Luma::I4(_))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Segs {
    pub update_map: bool,
    /// Write the quantizer and filter values (else libwebp's defaults: absolute zero).
    pub update_data: bool,
    pub absolute: bool,
    pub q: [i32; 4],
    pub lf: [i32; 4],
    /// The map's tree probabilities (255 is written as "not updated").
    pub probs: [u8; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Deltas {
    /// Write the values (else zero).
    pub update: bool,
    pub refs: [Option<i32>; 4],
    pub modes: [Option<i32>; 4],
}

#[derive(Clone, Debug, Default)]
pub struct Filt {
    pub simple: bool,
    pub level: u8,
    pub sharpness: u8,
    pub deltas: Option<Deltas>,
}

/// Coefficient probabilities: the defaults, given updates, or fitted to the frame's tokens.
#[derive(Clone, Debug, Default)]
pub enum Probs {
    #[default]
    Default,
    Updates(Vec<([usize; 4], u8)>),
    Fit,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    /// Macroblocks in raster order, `w.div_ceil(16) * h.div_ceil(16)` of them.
    pub mbs: Vec<Mb>,
    pub segs: Option<Segs>,
    pub filt: Filt,
    /// log2 of the number of token partitions (0..3).
    pub parts: u8,
    /// The base quantizer index and the deltas for Y1 DC, Y2 DC, Y2 AC, UV DC, UV AC.
    pub q: i32,
    pub dq: [i32; 5],
    pub probs: Probs,
    pub skip_prob: Option<u8>,
    /// The version (profile) in the frame tag.
    pub version: u8,
}

impl Frame {
    /// A frame of `w` x `h` with every macroblock `mb`.
    pub fn uniform(w: u32, h: u32, mb: Mb) -> Frame {
        let n = (w.div_ceil(16) * h.div_ceil(16)) as usize;
        Frame {
            w,
            h,
            mbs: vec![mb; n],
            segs: None,
            filt: Filt::default(),
            parts: 0,
            q: 40,
            dq: [0; 5],
            probs: Probs::Default,
            skip_prob: None,
            version: 0,
        }
    }
    pub fn mbw(&self) -> usize {
        self.w.div_ceil(16) as usize
    }
    pub fn mbh(&self) -> usize {
        self.h.div_ceil(16) as usize
    }
}

/// What a frame used.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub ymodes: [u32; 4],
    pub bmodes: [u32; 10],
    pub uvmodes: [u32; 4],
    pub segs: [u32; 4],
    pub skipped: u32,
    /// Tokens: ZERO, ONE, TWO, THREE, FOUR, the categories 1..6 (5-6, 7-10, 11-18, 19-34, 35-66, 67+), and EOB.
    pub tokens: [u32; 12],
    /// Dequantized coefficients that did not fit 16 bits (wrapped, as libwebp stores them).
    pub wrapped: u32,
    pub prob_updates: u32,
    /// Filter applications: simple, normal with high edge variance, inner (4-tap), macroblock edge (6-tap).
    pub filtered: [u32; 4],
    /// Filter levels used (after segments and deltas), per level.
    pub levels: Vec<u32>,
    pub partitions: usize,
}

// ----------------------------------------------------------------------------------------------------------
// writing

const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
const CATS: [(&[u8], i32); 4] = [
    (&[173, 148, 140], 11),
    (&[176, 155, 140, 135], 19),
    (&[180, 157, 141, 134, 130], 35),
    (&[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129], 67),
];
/// The largest level a token can carry.
pub const MAX_LEVEL: i32 = 67 + 2047;

type P4 = [[[[u8; 11]; 3]; 8]; 4];

/// Where token bits go: a probability's index (for the coefficient tables) or none (fixed probabilities).
trait Sink {
    fn bit(&mut self, idx: Option<[usize; 3]>, i: usize, prob: u8, b: bool);
}

struct Enc<'a> {
    e: &'a mut BoolEnc,
    probs: &'a P4,
}

impl Sink for Enc<'_> {
    fn bit(&mut self, idx: Option<[usize; 3]>, i: usize, prob: u8, b: bool) {
        let p = match idx {
            Some([t, bb, c]) => self.probs[t][bb][c][i],
            None => prob,
        };
        self.e.put(p, b);
    }
}

struct Count<'a>(&'a mut [[[[[u32; 2]; 11]; 3]; 8]; 4]);

impl Sink for Count<'_> {
    fn bit(&mut self, idx: Option<[usize; 3]>, i: usize, _: u8, b: bool) {
        if let Some([t, bb, c]) = idx {
            self.0[t][bb][c][i][b as usize] += 1;
        }
    }
}

/// Codes one block's levels from position `first` with type `t` and context `ctx`; returns whether a level was
/// coded (the context flag for the neighbours).
fn put_block(s: &mut dyn Sink, t: usize, ctx: usize, first: usize, lv: &[i32; 16], st: &mut Stats) -> bool {
    let last = (first..16).rev().find(|&n| lv[n] != 0);
    let mut ctx = ctx;
    let mut after_zero = false;
    let mut n = first;
    while n < 16 {
        let idx = Some([t, BANDS[n], ctx]);
        if !after_zero {
            let more = last.is_some_and(|l| n <= l);
            s.bit(idx, 0, 0, more);
            if !more {
                st.tokens[11] += 1;
                break;
            }
        }
        let v = lv[n].unsigned_abs() as i32;
        assert!(v <= MAX_LEVEL, "level {v} too large");
        if v == 0 {
            s.bit(idx, 1, 0, false);
            st.tokens[0] += 1;
            after_zero = true;
            ctx = 0;
            n += 1;
            continue;
        }
        s.bit(idx, 1, 0, true);
        if v == 1 {
            s.bit(idx, 2, 0, false);
            st.tokens[1] += 1;
            ctx = 1;
        } else {
            s.bit(idx, 2, 0, true);
            ctx = 2;
            if v <= 4 {
                s.bit(idx, 3, 0, false);
                if v == 2 {
                    s.bit(idx, 4, 0, false);
                } else {
                    s.bit(idx, 4, 0, true);
                    s.bit(idx, 5, 0, v == 4);
                }
                st.tokens[v as usize] += 1;
            } else {
                s.bit(idx, 3, 0, true);
                if v <= 10 {
                    s.bit(idx, 6, 0, false);
                    if v <= 6 {
                        s.bit(idx, 7, 0, false);
                        s.bit(None, 0, 159, v == 6);
                        st.tokens[5] += 1;
                    } else {
                        s.bit(idx, 7, 0, true);
                        s.bit(None, 0, 165, (v - 7) >> 1 == 1);
                        s.bit(None, 0, 145, (v - 7) & 1 == 1);
                        st.tokens[6] += 1;
                    }
                } else {
                    s.bit(idx, 6, 0, true);
                    let cat = CATS.iter().rposition(|c| v >= c.1).unwrap();
                    s.bit(idx, 8, 0, cat >= 2);
                    s.bit(idx, 9 + (cat >= 2) as usize, 0, cat & 1 == 1);
                    let (ps, base) = CATS[cat];
                    let e = v - base;
                    for (k, &p) in ps.iter().enumerate() {
                        s.bit(None, 0, p, (e >> (ps.len() - 1 - k)) & 1 == 1);
                    }
                    st.tokens[7 + cat] += 1;
                }
            }
        }
        s.bit(None, 0, 128, lv[n] < 0);
        after_zero = false;
        n += 1;
    }
    last.is_some()
}

/// The above/left "has levels" flags of the token contexts.
#[derive(Clone, Copy, Default)]
struct Ctx {
    y: [bool; 4],
    u: [bool; 2],
    v: [bool; 2],
    dc: bool,
}

/// Codes every macroblock's tokens into `sinks` (one per partition, by row).
fn put_tokens(f: &Frame, sinks: &mut [&mut dyn Sink], st: &mut Stats) {
    let (mbw, mbh) = (f.mbw(), f.mbh());
    let mut top = vec![Ctx::default(); mbw];
    for mby in 0..mbh {
        let s = &mut *sinks[mby % sinks.len()];
        let mut left = Ctx::default();
        for (mbx, t) in top.iter_mut().enumerate() {
            let mb = &f.mbs[mby * mbw + mbx];
            if f.skip_prob.is_some() && mb.skip {
                assert!(mb.levels.iter().all(|b| b.iter().all(|&l| l == 0)), "skipped macroblock with levels");
                for c in [&mut left, t] {
                    c.y = [false; 4];
                    c.u = [false; 2];
                    c.v = [false; 2];
                    if !mb.i4() {
                        c.dc = false;
                    }
                }
                continue;
            }
            let first = if mb.i4() {
                0
            } else {
                let nz = put_block(s, 1, left.dc as usize + t.dc as usize, 0, &mb.levels[24], st);
                left.dc = nz;
                t.dc = nz;
                1
            };
            let ty = if mb.i4() { 3 } else { 0 };
            for r in 0..4 {
                for c in 0..4 {
                    let nz = put_block(s, ty, left.y[r] as usize + t.y[c] as usize, first, &mb.levels[4 * r + c], st);
                    left.y[r] = nz;
                    t.y[c] = nz;
                }
            }
            for (k, (tc, lc)) in [(&mut t.u, &mut left.u), (&mut t.v, &mut left.v)].into_iter().enumerate() {
                for (r, lr) in lc.iter_mut().enumerate() {
                    for (c, tcc) in tc.iter_mut().enumerate() {
                        let lv = &mb.levels[16 + 4 * k + 2 * r + c];
                        let nz = put_block(s, 2, *lr as usize + *tcc as usize, 0, lv, st);
                        *lr = nz;
                        *tcc = nz;
                    }
                }
            }
        }
    }
}

/// The 4x4 mode tree: the bits for each mode (with the index of their probability).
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

/// Writes the frame: the `VP8 ` chunk payload, the writer's reconstruction (filtered) and what was used.
pub fn write(f: &Frame) -> (Vec<u8>, Recon, Stats) {
    let (mbw, mbh) = (f.mbw(), f.mbh());
    assert_eq!(f.mbs.len(), mbw * mbh);
    let mut st = Stats { partitions: 1 << f.parts, ..Stats::default() };
    // probabilities
    let mut probs = COEF_PROBS;
    let mut updates: Vec<([usize; 4], u8)> = Vec::new();
    match &f.probs {
        Probs::Default => {}
        Probs::Updates(u) => updates = u.clone(),
        Probs::Fit => {
            let mut counts = Box::new([[[[[0u32; 2]; 11]; 3]; 8]; 4]);
            let mut c = Count(&mut counts);
            put_tokens(f, &mut [&mut c], &mut Stats::default());
            for t in 0..4 {
                for b in 0..8 {
                    for x in 0..3 {
                        for i in 0..11 {
                            let [n0, n1] = counts[t][b][x][i];
                            if n0 + n1 > 0 {
                                let p =
                                    ((256 * n0 as u64 + (n0 + n1) as u64 / 2) / (n0 + n1) as u64).clamp(1, 255) as u8;
                                if p != COEF_PROBS[t][b][x][i] {
                                    updates.push(([t, b, x, i], p));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for &([t, b, c, i], p) in &updates {
        probs[t][b][c][i] = p;
    }
    // partition 0: the header
    let mut e = BoolEnc::new();
    e.flag(false); // colour space
    e.flag(false); // clamping type
    e.flag(f.segs.is_some());
    if let Some(s) = &f.segs {
        e.flag(s.update_map);
        e.flag(s.update_data);
        if s.update_data {
            e.flag(s.absolute);
            for &q in &s.q {
                e.flag(q != 0);
                if q != 0 {
                    e.signed(q, 7);
                }
            }
            for &l in &s.lf {
                e.flag(l != 0);
                if l != 0 {
                    e.signed(l, 6);
                }
            }
        }
        if s.update_map {
            for &p in &s.probs {
                e.flag(p != 255);
                if p != 255 {
                    e.lit(p as u32, 8);
                }
            }
        }
    }
    e.flag(f.filt.simple);
    e.lit(f.filt.level as u32, 6);
    e.lit(f.filt.sharpness as u32, 3);
    e.flag(f.filt.deltas.is_some());
    if let Some(d) = &f.filt.deltas {
        e.flag(d.update);
        if d.update {
            for v in d.refs.iter().chain(&d.modes) {
                e.flag(v.is_some());
                if let Some(v) = v {
                    e.signed(*v, 6);
                }
            }
        }
    }
    e.lit(f.parts as u32, 2);
    e.lit(f.q as u32, 7);
    for &d in &f.dq {
        e.flag(d != 0);
        if d != 0 {
            e.signed(d, 4);
        }
    }
    e.flag(false); // refresh entropy probabilities
    for (t, ut) in COEF_UPDATE.iter().enumerate() {
        for (b, ub) in ut.iter().enumerate() {
            for (c, uc) in ub.iter().enumerate() {
                for (i, &up) in uc.iter().enumerate() {
                    let u = updates.iter().find(|x| x.0 == [t, b, c, i]);
                    e.put(up, u.is_some());
                    if let Some(u) = u {
                        e.lit(u.1 as u32, 8);
                        st.prob_updates += 1;
                    }
                }
            }
        }
    }
    e.flag(f.skip_prob.is_some());
    if let Some(p) = f.skip_prob {
        e.lit(p as u32, 8);
    }
    // partition 0: the modes
    let mut above = vec![0u8; 4 * mbw];
    for mby in 0..mbh {
        let mut left = [0u8; 4];
        for mbx in 0..mbw {
            let mb = &f.mbs[mby * mbw + mbx];
            if let Some(s) = f.segs.as_ref().filter(|s| s.update_map) {
                let sg = mb.seg as usize;
                e.put(s.probs[0], sg >= 2);
                e.put(s.probs[1 + (sg >= 2) as usize], sg & 1 == 1);
            }
            if let Some(p) = f.skip_prob {
                e.put(p, mb.skip);
                st.skipped += mb.skip as u32;
            }
            st.segs[if f.segs.as_ref().is_some_and(|s| s.update_map) { mb.seg as usize } else { 0 }] += 1;
            let a = &mut above[4 * mbx..4 * mbx + 4];
            match mb.y {
                Luma::I16(m) => {
                    e.put(145, true);
                    e.put(156, m == TM || m == H);
                    if m == TM || m == H {
                        e.put(128, m == TM);
                    } else {
                        e.put(163, m == V);
                    }
                    a.fill(m);
                    left.fill(m);
                    st.ymodes[m as usize] += 1;
                }
                Luma::I4(ms) => {
                    e.put(145, false);
                    for r in 0..4 {
                        for c in 0..4 {
                            let m = ms[4 * r + c];
                            let p = &BMODE_PROBS[a[c] as usize][left[r] as usize];
                            for &(i, b) in bmode_bits(m) {
                                e.put(p[i], b);
                            }
                            a[c] = m;
                            left[r] = m;
                            st.bmodes[m as usize] += 1;
                        }
                    }
                }
            }
            let m = mb.uv;
            e.put(142, m != DC);
            if m != DC {
                e.put(114, m != V);
                if m != V {
                    e.put(183, m == TM);
                }
            }
            st.uvmodes[m as usize] += 1;
        }
    }
    let first = e.finish();
    // the token partitions
    let n = 1usize << f.parts;
    let mut encs: Vec<BoolEnc> = (0..n).map(|_| BoolEnc::new()).collect();
    {
        let mut sinks: Vec<Enc> = encs.iter_mut().map(|e| Enc { e, probs: &probs }).collect();
        let mut refs: Vec<&mut dyn Sink> = sinks.iter_mut().map(|s| s as &mut dyn Sink).collect();
        put_tokens(f, &mut refs, &mut st);
    }
    let parts: Vec<Vec<u8>> = encs.into_iter().map(|e| e.finish()).collect();
    // the chunk
    let mut out = Vec::new();
    let tag = (f.version as u32) << 1 | 1 << 4 | (first.len() as u32) << 5;
    out.extend_from_slice(&tag.to_le_bytes()[..3]);
    out.extend_from_slice(&[0x9D, 0x01, 0x2A]);
    out.extend_from_slice(&(f.w as u16).to_le_bytes());
    out.extend_from_slice(&(f.h as u16).to_le_bytes());
    out.extend_from_slice(&first);
    for p in &parts[..n - 1] {
        out.extend_from_slice(&(p.len() as u32).to_le_bytes()[..3]);
    }
    for p in &parts {
        out.extend_from_slice(p);
    }
    let rec = reconstruct(f, &mut st);
    (out, rec, st)
}

// ----------------------------------------------------------------------------------------------------------
// reconstruction (RFC 6386 sections 12, 14 and 15)

/// The reconstructed planes, padded to whole macroblocks.
#[derive(Clone, Debug)]
pub struct Recon {
    pub w: u32,
    pub h: u32,
    pub ys: usize,
    pub uvs: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

impl Recon {
    pub fn new(w: u32, h: u32) -> Recon {
        let (mbw, mbh) = (w.div_ceil(16) as usize, h.div_ceil(16) as usize);
        Recon {
            w,
            h,
            ys: mbw * 16,
            uvs: mbw * 8,
            y: vec![0; mbw * mbh * 256],
            u: vec![0; mbw * mbh * 64],
            v: vec![0; mbw * mbh * 64],
        }
    }
}

const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];

/// The dequantization factors of one segment: Y1, Y2 and UV, each (DC, AC). libwebp adds each component's delta
/// to the segment's index before clamping (libvpx clamps the segment's index first; they differ only for indices
/// out of range).
pub fn dequant(f: &Frame, seg: usize) -> [[i32; 2]; 3] {
    let q = match &f.segs {
        Some(s) if s.update_data => s.q[seg] + if s.absolute { 0 } else { f.q },
        Some(_) => 0,
        None => f.q,
    };
    let ix = |d: i32, max: i32| (q + d).clamp(0, max) as usize;
    let [y1dc, y2dc, y2ac, uvdc, uvac] = f.dq;
    let y2a = AC_TABLE[ix(y2ac, 127)] as i32 * 155 / 100;
    [
        [DC_TABLE[ix(y1dc, 127)] as i32, AC_TABLE[ix(0, 127)] as i32],
        [DC_TABLE[ix(y2dc, 127)] as i32 * 2, y2a.max(8)],
        [(DC_TABLE[ix(uvdc, 127)] as i32).min(132), AC_TABLE[ix(uvac, 127)] as i32],
    ]
}

/// The loop filter level of a macroblock (libwebp's order: segment value, then the deltas, one clamp at the end).
pub fn filter_level(f: &Frame, mb: &Mb) -> i32 {
    let seg = if f.segs.as_ref().is_some_and(|s| s.update_map) { mb.seg as usize } else { 0 };
    let mut l = match &f.segs {
        Some(s) if s.update_data => s.lf[seg] + if s.absolute { 0 } else { f.filt.level as i32 },
        Some(_) => 0,
        None => f.filt.level as i32,
    };
    if let Some(d) = &f.filt.deltas {
        if d.update {
            l += d.refs[0].unwrap_or(0);
            if mb.i4() {
                l += d.modes[0].unwrap_or(0);
            }
        }
    }
    l.clamp(0, 63)
}

/// The RFC's inverse DCT, added to `pred` (a 4x4 block). The arithmetic wraps as 32-bit C does (only
/// coefficients that wrapped to 16 bits get there; libwebp's SIMD versions differ from its C code for them).
fn idct_add(c: &[i32; 16], pred: &mut [[u8; 4]; 4]) {
    const C1: i32 = 20091;
    const S1: i32 = 35468;
    let m1 = |v: i32| v.wrapping_add(v.wrapping_mul(C1) >> 16);
    let m2 = |v: i32| v.wrapping_mul(S1) >> 16;
    let mut t = [0i32; 16];
    for i in 0..4 {
        let ip = |k: usize| c[i + 4 * k];
        let a1 = ip(0).wrapping_add(ip(2));
        let b1 = ip(0).wrapping_sub(ip(2));
        let c1 = m2(ip(1)).wrapping_sub(m1(ip(3)));
        let d1 = m1(ip(1)).wrapping_add(m2(ip(3)));
        t[i] = a1.wrapping_add(d1);
        t[12 + i] = a1.wrapping_sub(d1);
        t[4 + i] = b1.wrapping_add(c1);
        t[8 + i] = b1.wrapping_sub(c1);
    }
    for (r, row) in pred.iter_mut().enumerate() {
        let ip = |k: usize| t[4 * r + k];
        let a1 = ip(0).wrapping_add(ip(2)).wrapping_add(4);
        let b1 = ip(0).wrapping_sub(ip(2)).wrapping_add(4);
        let c1 = m2(ip(1)).wrapping_sub(m1(ip(3)));
        let d1 = m1(ip(1)).wrapping_add(m2(ip(3)));
        let o =
            [a1.wrapping_add(d1) >> 3, b1.wrapping_add(c1) >> 3, b1.wrapping_sub(c1) >> 3, a1.wrapping_sub(d1) >> 3];
        for (p, d) in row.iter_mut().zip(o) {
            *p = (*p as i32).wrapping_add(d).clamp(0, 255) as u8;
        }
    }
}

/// The RFC's inverse WHT: the 16 luma DCs, in raster order of the blocks.
fn iwht(c: &[i32; 16]) -> [i32; 16] {
    let mut t = [0i32; 16];
    for i in 0..4 {
        let a1 = c[i] + c[12 + i];
        let b1 = c[4 + i] + c[8 + i];
        let c1 = c[4 + i] - c[8 + i];
        let d1 = c[i] - c[12 + i];
        t[i] = a1 + b1;
        t[4 + i] = c1 + d1;
        t[8 + i] = a1 - b1;
        t[12 + i] = d1 - c1;
    }
    let mut o = [0i32; 16];
    for r in 0..4 {
        let a1 = t[4 * r] + t[4 * r + 3];
        let b1 = t[4 * r + 1] + t[4 * r + 2];
        let c1 = t[4 * r + 1] - t[4 * r + 2];
        let d1 = t[4 * r] - t[4 * r + 3];
        o[4 * r] = (a1 + b1 + 3) >> 3;
        o[4 * r + 1] = (c1 + d1 + 3) >> 3;
        o[4 * r + 2] = (a1 - b1 + 3) >> 3;
        o[4 * r + 3] = (d1 - c1 + 3) >> 3;
    }
    o
}

/// A level times its factor as libwebp keeps it: wrapped to 16 bits.
fn deq(l: i32, q: i32, st: &mut Stats) -> i32 {
    let v = l * q;
    if v != v as i16 as i32 {
        st.wrapped += 1;
    }
    v as i16 as i32
}

/// The dequantized coefficients of a block in raster order.
fn coefs(lv: &[i32; 16], q: [i32; 2], st: &mut Stats) -> [i32; 16] {
    let mut c = [0i32; 16];
    for (n, &l) in lv.iter().enumerate() {
        c[ZIGZAG[n]] = deq(l, q[(n > 0) as usize], st);
    }
    c
}

fn avg2(a: i32, b: i32) -> u8 {
    ((a + b + 1) >> 1) as u8
}

fn avg3(a: i32, b: i32, c: i32) -> u8 {
    ((a + 2 * b + c + 2) >> 2) as u8
}

/// A 4x4 prediction from the edge as RFC 6386 section 12.3 lays it out: `e[0..4]` the left column from the
/// bottom (L, K, J, I), `e[4]` the corner, `e[5..13]` above and above-right (A..H); `b[row][col]`.
fn pred4(m: u8, e: &[i32; 13]) -> [[u8; 4]; 4] {
    let (l, k, j, i, x) = (e[0], e[1], e[2], e[3], e[4]);
    let a = |n: usize| e[5 + n];
    let left = [i, j, k, l];
    let mut b = [[0u8; 4]; 4];
    match m {
        0 => {
            let s: i32 = (0..4).map(|n| a(n) + left[n]).sum();
            b = [[((s + 4) >> 3) as u8; 4]; 4];
        }
        1 => {
            for (r, row) in b.iter_mut().enumerate() {
                for (c, p) in row.iter_mut().enumerate() {
                    *p = (left[r] + a(c) - x).clamp(0, 255) as u8;
                }
            }
        }
        2 => {
            for row in b.iter_mut() {
                for (c, p) in row.iter_mut().enumerate() {
                    *p = avg3(if c == 0 { x } else { a(c - 1) }, a(c), a(c + 1));
                }
            }
        }
        3 => {
            let v = [avg3(x, i, j), avg3(i, j, k), avg3(j, k, l), avg3(k, l, l)];
            for (row, v) in b.iter_mut().zip(v) {
                *row = [v; 4];
            }
        }
        4 => {
            for (r, row) in b.iter_mut().enumerate() {
                for (c, p) in row.iter_mut().enumerate() {
                    let n = 4 + c - r;
                    *p = avg3(e[n - 1], e[n], e[n + 1]);
                }
            }
        }
        5 => {
            b[3][0] = avg3(e[1], e[2], e[3]);
            b[2][0] = avg3(e[2], e[3], e[4]);
            b[3][1] = avg3(e[3], e[4], e[5]);
            b[1][0] = b[3][1];
            b[2][1] = avg2(e[4], e[5]);
            b[0][0] = b[2][1];
            b[3][2] = avg3(e[4], e[5], e[6]);
            b[1][1] = b[3][2];
            b[2][2] = avg2(e[5], e[6]);
            b[0][1] = b[2][2];
            b[3][3] = avg3(e[5], e[6], e[7]);
            b[1][2] = b[3][3];
            b[2][3] = avg2(e[6], e[7]);
            b[0][2] = b[2][3];
            b[1][3] = avg3(e[6], e[7], e[8]);
            b[0][3] = avg2(e[7], e[8]);
        }
        6 => {
            for (r, row) in b.iter_mut().enumerate() {
                for (c, p) in row.iter_mut().enumerate() {
                    let n = r + c;
                    *p = avg3(a(n), a(n + 1), a((n + 2).min(7)));
                }
            }
        }
        7 => {
            b[0][0] = avg2(a(0), a(1));
            b[1][0] = avg3(a(0), a(1), a(2));
            b[2][0] = avg2(a(1), a(2));
            b[0][1] = b[2][0];
            b[1][1] = avg3(a(1), a(2), a(3));
            b[3][0] = b[1][1];
            b[2][1] = avg2(a(2), a(3));
            b[0][2] = b[2][1];
            b[3][1] = avg3(a(2), a(3), a(4));
            b[1][2] = b[3][1];
            b[2][2] = avg2(a(3), a(4));
            b[0][3] = b[2][2];
            b[3][2] = avg3(a(3), a(4), a(5));
            b[1][3] = b[3][2];
            b[2][3] = avg3(a(4), a(5), a(6));
            b[3][3] = avg3(a(5), a(6), a(7));
        }
        8 => {
            b[3][0] = avg2(l, k);
            b[3][1] = avg3(l, k, j);
            b[2][0] = avg2(k, j);
            b[3][2] = b[2][0];
            b[2][1] = avg3(k, j, i);
            b[3][3] = b[2][1];
            b[2][2] = avg2(j, i);
            b[1][0] = b[2][2];
            b[2][3] = avg3(j, i, x);
            b[1][1] = b[2][3];
            b[1][2] = avg2(i, x);
            b[0][0] = b[1][2];
            b[1][3] = avg3(i, x, a(0));
            b[0][1] = b[1][3];
            b[0][2] = avg3(x, a(0), a(1));
            b[0][3] = avg3(a(0), a(1), a(2));
        }
        _ => {
            b[0][0] = avg2(i, j);
            b[0][1] = avg3(i, j, k);
            b[0][2] = avg2(j, k);
            b[1][0] = b[0][2];
            b[0][3] = avg3(j, k, l);
            b[1][1] = b[0][3];
            b[1][2] = avg2(k, l);
            b[2][0] = b[1][2];
            b[1][3] = avg3(k, l, l);
            b[2][1] = b[1][3];
            b[2][2] = l as u8;
            b[2][3] = l as u8;
            b[3] = [l as u8; 4];
        }
    }
    b
}

/// The edges of macroblock (mbx, mby) in the unfiltered planes, with the RFC's rules: above row 127 on the top
/// row, left column 129 on the left, the corner 127 on the top row and 129 elsewhere on the left; luma above-right
/// beyond the last column repeats the last pixel of the row above. `above[0]` is the corner.
fn edges(p: &[u8], s: usize, x0: usize, y0: usize, n: usize, right: usize, last_col: bool) -> (Vec<i32>, Vec<i32>) {
    let at = |x: usize, y: usize| p[y * s + x] as i32;
    let mut above = vec![0i32; 1 + n + right];
    let mut left = vec![0i32; n];
    above[0] = if y0 == 0 {
        127
    } else if x0 == 0 {
        129
    } else {
        at(x0 - 1, y0 - 1)
    };
    for k in 0..n + right {
        above[1 + k] = if y0 == 0 {
            127
        } else if k >= n && last_col {
            at(x0 + n - 1, y0 - 1)
        } else {
            at(x0 + k, y0 - 1)
        };
    }
    for (j, l) in left.iter_mut().enumerate() {
        *l = if x0 == 0 { 129 } else { at(x0 - 1, y0 + j) };
    }
    (above, left)
}

/// A 16x16 or 8x8 prediction (`n` 16 or 8) with the DC mode's edge variants.
fn pred_n(m: u8, above: &[i32], left: &[i32], n: usize, top: bool, lft: bool) -> Vec<u8> {
    let mut b = vec![0u8; n * n];
    let sh = if n == 16 { 4 } else { 3 };
    for r in 0..n {
        for c in 0..n {
            b[r * n + c] = match m {
                DC => {
                    let st: i32 = above[1..=n].iter().sum();
                    let sl: i32 = left.iter().sum();
                    (match (top, lft) {
                        (true, true) => (st + sl + (1 << sh)) >> (sh + 1),
                        (true, false) => (st + (1 << (sh - 1))) >> sh,
                        (false, true) => (sl + (1 << (sh - 1))) >> sh,
                        (false, false) => 128,
                    }) as u8
                }
                TM => (left[r] + above[1 + c] - above[0]).clamp(0, 255) as u8,
                V => above[1 + c] as u8,
                _ => left[r] as u8,
            };
        }
    }
    b
}

/// The transform code of a block, as a decoder derives it from the tokens read (for the inner-edge rule).
fn code(lv: &[i32; 16], first: usize, dc: i32) -> u32 {
    let nz = (first..16).rev().find(|&n| lv[n] != 0).map_or(first, |l| l + 1);
    if nz > 3 {
        3
    } else if nz > 1 {
        2
    } else {
        (dc != 0) as u32
    }
}

/// The segment a macroblock's values come from.
fn seg_of(f: &Frame, mb: &Mb) -> usize {
    if f.segs.as_ref().is_some_and(|s| s.update_map) {
        mb.seg as usize
    } else {
        0
    }
}

/// The edge of 4x4 block (r, c) of the macroblock at (x0, y0) for [`pred4`], from the macroblock's edges and the
/// blocks already reconstructed.
fn edge4(rec: &Recon, x0: usize, y0: usize, r: usize, c: usize, above: &[i32], left: &[i32]) -> [i32; 13] {
    let px = |x: usize, y: usize| rec.y[(y0 + y) * rec.ys + x0 + x] as i32;
    let mut e = [0i32; 13];
    for j in 0..4 {
        e[3 - j] = if c == 0 { left[4 * r + j] } else { px(4 * c - 1, 4 * r + j) };
    }
    e[4] = match (r, c) {
        (0, 0) => above[0],
        (0, _) => above[4 * c],
        (_, 0) => left[4 * r - 1],
        _ => px(4 * c - 1, 4 * r - 1),
    };
    for n in 0..8 {
        let x = 4 * c + n;
        e[5 + n] = if r == 0 {
            above[1 + x]
        } else if x < 16 {
            px(x, 4 * r - 1)
        } else {
            above[1 + x]
        };
    }
    e
}

/// Reconstructs macroblock `i` of `f` into `rec` (unfiltered); returns whether its inner edges are filtered.
pub fn recon_mb(rec: &mut Recon, f: &Frame, i: usize, st: &mut Stats) -> bool {
    let mbw = f.mbw();
    let (mbx, mby) = (i % mbw, i / mbw);
    let mb = &f.mbs[i];
    let dq = dequant(f, seg_of(f, mb));
    let (x0, y0) = (mbx * 16, mby * 16);
    let skipped = f.skip_prob.is_some() && mb.skip;
    let lv = |b: usize| if skipped { [0; 16] } else { mb.levels[b] };
    let mut any = false;
    let (above, left) = edges(&rec.y, rec.ys, x0, y0, 16, 4, mbx + 1 == mbw);
    match mb.y {
        Luma::I16(m) => {
            let pred = pred_n(m, &above, &left, 16, mby > 0, mbx > 0);
            let dcs = iwht(&coefs(&lv(24), dq[1], st));
            for (b, &dc) in dcs.iter().enumerate() {
                let (r, c) = (b / 4, b % 4);
                let mut co = coefs(&lv(b), dq[0], st);
                co[0] = dc as i16 as i32;
                any |= code(&lv(b), 1, co[0]) != 0;
                let mut blk = [[0u8; 4]; 4];
                for (y, row) in blk.iter_mut().enumerate() {
                    for (x, p) in row.iter_mut().enumerate() {
                        *p = pred[(4 * r + y) * 16 + 4 * c + x];
                    }
                }
                idct_add(&co, &mut blk);
                for (y, row) in blk.iter().enumerate() {
                    let o = (y0 + 4 * r + y) * rec.ys + x0 + 4 * c;
                    rec.y[o..o + 4].copy_from_slice(row);
                }
            }
        }
        Luma::I4(ms) => {
            for (b, &m) in ms.iter().enumerate() {
                let (r, c) = (b / 4, b % 4);
                let e = edge4(rec, x0, y0, r, c, &above, &left);
                let mut blk = pred4(m, &e);
                let co = coefs(&lv(b), dq[0], st);
                any |= code(&lv(b), 0, co[0]) != 0;
                idct_add(&co, &mut blk);
                for (y, row) in blk.iter().enumerate() {
                    let o = (y0 + 4 * r + y) * rec.ys + x0 + 4 * c;
                    rec.y[o..o + 4].copy_from_slice(row);
                }
            }
        }
    }
    for k in 0..2 {
        let plane = if k == 0 { &mut rec.u } else { &mut rec.v };
        let (above, left) = edges(plane, rec.uvs, mbx * 8, mby * 8, 8, 0, false);
        let pred = pred_n(mb.uv, &above, &left, 8, mby > 0, mbx > 0);
        for b in 0..4 {
            let (r, c) = (b / 2, b % 2);
            let l = lv(16 + 4 * k + b);
            let co = coefs(&l, dq[2], st);
            any |= code(&l, 0, co[0]) != 0;
            let mut blk = [[0u8; 4]; 4];
            for (y, row) in blk.iter_mut().enumerate() {
                for (x, p) in row.iter_mut().enumerate() {
                    *p = pred[(4 * r + y) * 8 + 4 * c + x];
                }
            }
            idct_add(&co, &mut blk);
            for (y, row) in blk.iter().enumerate() {
                let o = (mby * 8 + 4 * r + y) * rec.uvs + mbx * 8 + 4 * c;
                plane[o..o + 4].copy_from_slice(row);
            }
        }
    }
    mb.i4() || any
}

/// Reconstructs the frame and runs the loop filter over it.
pub fn reconstruct(f: &Frame, st: &mut Stats) -> Recon {
    let mut rec = Recon::new(f.w, f.h);
    let inner: Vec<bool> = (0..f.mbs.len()).map(|i| recon_mb(&mut rec, f, i, st)).collect();
    loop_filter(&mut rec, f, &inner, st);
    rec
}

// the loop filters, the RFC's way (signed values, clamped to [-128, 127])

fn c8(v: i32) -> i32 {
    v.clamp(-128, 127)
}

struct Edge<'a> {
    p: &'a mut [u8],
    i: usize,
    s: usize,
}

impl Edge<'_> {
    /// The signed value at offset `k` across the edge (-4..3; 0 is q0).
    fn g(&self, k: isize) -> i32 {
        self.p[(self.i as isize + k * self.s as isize) as usize] as i32 - 128
    }
    fn set(&mut self, k: isize, v: i32) {
        self.p[(self.i as isize + k * self.s as isize) as usize] = (c8(v) + 128) as u8;
    }
    fn common_adjust(&mut self, outer: bool) -> i32 {
        let (p1, p0, q0, q1) = (self.g(-2), self.g(-1), self.g(0), self.g(1));
        let a = c8((if outer { c8(p1 - q1) } else { 0 }) + 3 * (q0 - p0));
        let b = c8(a + 3) >> 3;
        let a = c8(a + 4) >> 3;
        self.set(0, q0 - a);
        self.set(-1, p0 + b);
        a
    }
    fn simple_ok(&self, e: i32) -> bool {
        let (p1, p0, q0, q1) = (self.g(-2), self.g(-1), self.g(0), self.g(1));
        (p0 - q0).abs() * 2 + ((p1 - q1).abs() >> 1) <= e
    }
    fn normal_ok(&self, il: i32, e: i32) -> bool {
        let v: Vec<i32> = (-4..4).map(|k| self.g(k)).collect();
        let (p3, p2, p1, p0, q0, q1, q2, q3) = (v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]);
        self.simple_ok(e)
            && (p3 - p2).abs() <= il
            && (p2 - p1).abs() <= il
            && (p1 - p0).abs() <= il
            && (q1 - q0).abs() <= il
            && (q2 - q1).abs() <= il
            && (q3 - q2).abs() <= il
    }
    fn hev(&self, t: i32) -> bool {
        (self.g(-2) - self.g(-1)).abs() > t || (self.g(1) - self.g(0)).abs() > t
    }
}

/// Filters `n` pixels along an edge: `i` the first q0, `s` the step across, `along` the step along.
fn edge(p: &mut [u8], i: usize, (s, along, n): (usize, usize, usize), kind: u8, lim: [i32; 3], st: &mut Stats) {
    let [e, il, hev] = lim;
    for k in 0..n {
        let mut ed = Edge { p: &mut *p, i: i + k * along, s };
        match kind {
            0 => {
                if ed.simple_ok(e) {
                    ed.common_adjust(true);
                    st.filtered[0] += 1;
                }
            }
            1 => {
                // subblock edge
                if ed.normal_ok(il, e) {
                    let hv = ed.hev(hev);
                    let (p1, q1) = (ed.g(-2), ed.g(1));
                    let a = (ed.common_adjust(hv) + 1) >> 1;
                    if !hv {
                        ed.set(1, q1 - a);
                        ed.set(-2, p1 + a);
                        st.filtered[2] += 1;
                    } else {
                        st.filtered[1] += 1;
                    }
                }
            }
            _ => {
                // macroblock edge
                if ed.normal_ok(il, e) {
                    if !ed.hev(hev) {
                        let (p2, p1, p0, q0, q1, q2) = (ed.g(-3), ed.g(-2), ed.g(-1), ed.g(0), ed.g(1), ed.g(2));
                        let w = c8(c8(p1 - q1) + 3 * (q0 - p0));
                        let a = c8((27 * w + 63) >> 7);
                        ed.set(0, q0 - a);
                        ed.set(-1, p0 + a);
                        let a = c8((18 * w + 63) >> 7);
                        ed.set(1, q1 - a);
                        ed.set(-2, p1 + a);
                        let a = c8((9 * w + 63) >> 7);
                        ed.set(2, q2 - a);
                        ed.set(-3, p2 + a);
                        st.filtered[3] += 1;
                    } else {
                        ed.common_adjust(true);
                        st.filtered[1] += 1;
                    }
                }
            }
        }
    }
}

/// The loop filter over the whole frame, macroblock by macroblock (libwebp: no filtering when the frame's level
/// is 0, whatever the segments say).
fn loop_filter(rec: &mut Recon, f: &Frame, inner: &[bool], st: &mut Stats) {
    if f.filt.level == 0 {
        return;
    }
    let mbw = f.mbw();
    let sharp = f.filt.sharpness as i32;
    for (i, mb) in f.mbs.iter().enumerate() {
        let (mbx, mby) = (i % mbw, i / mbw);
        let level = filter_level(f, mb);
        if st.levels.len() <= level as usize {
            st.levels.resize(level as usize + 1, 0);
        }
        st.levels[level as usize] += 1;
        if level == 0 {
            continue;
        }
        let mut il = level;
        if sharp > 0 {
            il >>= if sharp > 4 { 2 } else { 1 };
            il = il.min(9 - sharp);
        }
        let il = il.max(1);
        let hev = if level >= 40 {
            2
        } else if level >= 15 {
            1
        } else {
            0
        };
        let mbl = [(level + 2) * 2 + il, il, hev];
        let sbl = [level * 2 + il, il, hev];
        let (ys, uvs) = (rec.ys, rec.uvs);
        let yo = mby * 16 * ys + mbx * 16;
        let uo = mby * 8 * uvs + mbx * 8;
        if f.filt.simple {
            if mbx > 0 {
                edge(&mut rec.y, yo, (1, ys, 16), 0, mbl, st);
            }
            if inner[i] {
                for k in 1..4 {
                    edge(&mut rec.y, yo + 4 * k, (1, ys, 16), 0, sbl, st);
                }
            }
            if mby > 0 {
                edge(&mut rec.y, yo, (ys, 1, 16), 0, mbl, st);
            }
            if inner[i] {
                for k in 1..4 {
                    edge(&mut rec.y, yo + 4 * k * ys, (ys, 1, 16), 0, sbl, st);
                }
            }
        } else {
            if mbx > 0 {
                edge(&mut rec.y, yo, (1, ys, 16), 2, mbl, st);
                edge(&mut rec.u, uo, (1, uvs, 8), 2, mbl, st);
                edge(&mut rec.v, uo, (1, uvs, 8), 2, mbl, st);
            }
            if inner[i] {
                for k in 1..4 {
                    edge(&mut rec.y, yo + 4 * k, (1, ys, 16), 1, sbl, st);
                }
                edge(&mut rec.u, uo + 4, (1, uvs, 8), 1, sbl, st);
                edge(&mut rec.v, uo + 4, (1, uvs, 8), 1, sbl, st);
            }
            if mby > 0 {
                edge(&mut rec.y, yo, (ys, 1, 16), 2, mbl, st);
                edge(&mut rec.u, uo, (uvs, 1, 8), 2, mbl, st);
                edge(&mut rec.v, uo, (uvs, 1, 8), 2, mbl, st);
            }
            if inner[i] {
                for k in 1..4 {
                    edge(&mut rec.y, yo + 4 * k * ys, (ys, 1, 16), 1, sbl, st);
                }
                edge(&mut rec.u, uo + 4 * uvs, (uvs, 1, 8), 1, sbl, st);
                edge(&mut rec.v, uo + 4 * uvs, (uvs, 1, 8), 1, sbl, st);
            }
        }
    }
}

// ----------------------------------------------------------------------------------------------------------
// to RGB, as libwebp does it

fn clip_yuv(v: i32) -> u8 {
    if v < 0 {
        0
    } else if v >= 256 << 6 {
        255
    } else {
        (v >> 6) as u8
    }
}

/// libwebp's integer YUV to RGB.
pub fn yuv_rgb(y: u8, u: u8, v: u8) -> [u8; 3] {
    let m = |a: u8, c: i32| (a as i32 * c) >> 8;
    [
        clip_yuv(m(y, 19077) + m(v, 26149) - 14234),
        clip_yuv(m(y, 19077) - m(u, 6419) - m(v, 13320) + 8708),
        clip_yuv(m(y, 19077) + m(u, 33050) - 17685),
    ]
}

/// The chroma of output pixel `x` from the nearer chroma row `n` (weight 3) and the other `f`, libwebp's fancy
/// upsampling written out per sample (its two roundings kept).
fn fancy_at(n: &[u8], f: &[u8], x: usize, w: usize) -> u8 {
    let (n, f) = (|i: usize| n[i] as i32, |i: usize| f[i] as i32);
    let last = (w - 1) / 2;
    let v = if x == 0 {
        (3 * n(0) + f(0) + 2) >> 2
    } else if x % 2 == 1 {
        let k = x.div_ceil(2);
        if k > last {
            (3 * n(k - 1) + f(k - 1) + 2) >> 2
        } else {
            let diag = (n(k - 1) + 3 * n(k) + 3 * f(k - 1) + f(k) + 8) >> 3;
            (diag + n(k - 1)) >> 1
        }
    } else {
        let k = x / 2;
        let diag = (3 * n(k - 1) + n(k) + f(k - 1) + 3 * f(k) + 8) >> 3;
        (diag + n(k)) >> 1
    };
    v as u8
}

/// The reconstruction as RGB bytes (`w * h * 3`), with fancy upsampling or point sampling; only the first `rows`
/// rows (the rest zero), upsampled as if the image ended there.
pub fn rgb_rows(rec: &Recon, fancy: bool, rows: u32) -> Vec<u8> {
    let (w, h) = (rec.w as usize, rec.h as usize);
    let rows = rows as usize;
    let mut out = vec![0u8; w * h * 3];
    let crow = |p: &[u8], k: usize| p[k * rec.uvs..k * rec.uvs + w.div_ceil(2)].to_vec();
    for y in 0..rows {
        let (nk, fk) = if !fancy {
            (y / 2, y / 2)
        } else if y == 0 {
            (0, 0)
        } else if y % 2 == 1 {
            if y + 1 == rows {
                ((y - 1) / 2, (y - 1) / 2)
            } else {
                ((y - 1) / 2, y.div_ceil(2))
            }
        } else {
            (y / 2, y / 2 - 1)
        };
        let (un, uf, vn, vf) = (crow(&rec.u, nk), crow(&rec.u, fk), crow(&rec.v, nk), crow(&rec.v, fk));
        for x in 0..w {
            let (u, v) =
                if fancy { (fancy_at(&un, &uf, x, w), fancy_at(&vn, &vf, x, w)) } else { (un[x / 2], vn[x / 2]) };
            let p = yuv_rgb(rec.y[y * rec.ys + x], u, v);
            out[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&p);
        }
    }
    out
}

/// The whole reconstruction as RGB.
pub fn rgb(rec: &Recon, fancy: bool) -> Vec<u8> {
    rgb_rows(rec, fancy, rec.h)
}

/// RGB plus an alpha plane as RGBA.
pub fn with_alpha(rgb: &[u8], a: &[u8]) -> Vec<u8> {
    rgb.chunks(3).zip(a).flat_map(|(p, &a)| [p[0], p[1], p[2], a]).collect()
}

// ----------------------------------------------------------------------------------------------------------
// a small encoder for photo-like test files

#[derive(Clone, Debug)]
pub struct EncOpts {
    pub q: i32,
    /// Try 4x4 modes.
    pub i4: bool,
    /// Four segments by activity, with delta quantizers and filter levels.
    pub segments: bool,
    pub filt: Filt,
    pub parts: u8,
    /// Fit the coefficient probabilities to the frame (else the defaults).
    pub fit: bool,
    /// Use the skip flag for macroblocks without levels.
    pub skip: bool,
}

impl Default for EncOpts {
    fn default() -> Self {
        EncOpts {
            q: 40,
            i4: true,
            segments: false,
            filt: Filt { simple: false, level: 20, sharpness: 0, deltas: None },
            parts: 0,
            fit: true,
            skip: true,
        }
    }
}

/// libwebp's forward 4x4 transform of `d` (source minus prediction, raster order).
fn fdct(d: &[i32; 16]) -> [i32; 16] {
    let mut t = [0i32; 16];
    for i in 0..4 {
        let r = &d[4 * i..4 * i + 4];
        let a0 = r[0] + r[3];
        let a1 = r[1] + r[2];
        let a2 = r[1] - r[2];
        let a3 = r[0] - r[3];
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

/// The forward WHT of the 16 luma DCs (the inverse of the decoder's, up to rounding).
fn fwht(dc: &[i32; 16]) -> [i32; 16] {
    const M: [[i32; 4]; 4] = [[1, 1, 1, 1], [1, 1, -1, -1], [1, -1, -1, 1], [1, -1, 1, -1]];
    let mut t = [[0i32; 4]; 4];
    for (r, tr) in t.iter_mut().enumerate() {
        for (c, v) in tr.iter_mut().enumerate() {
            *v = (0..4).map(|k| M[r][k] * dc[4 * k + c]).sum();
        }
    }
    let mut o = [0i32; 16];
    for r in 0..4 {
        for c in 0..4 {
            let s: i32 = (0..4).map(|k| t[r][k] * M[k][c]).sum();
            o[4 * r + c] = if s >= 0 { (s + 1) >> 1 } else { -((-s + 1) >> 1) };
        }
    }
    o
}

fn quant(c: i32, q: i32, dz: i32) -> i32 {
    let v = (c.abs() + q / dz) / q;
    (if c < 0 { -v } else { v }).clamp(-MAX_LEVEL, MAX_LEVEL)
}

/// Levels in coding order from raster-order coefficients.
fn levels_of(c: &[i32; 16], q: [i32; 2], from: usize) -> [i32; 16] {
    let mut l = [0i32; 16];
    for n in from..16 {
        l[n] = quant(c[ZIGZAG[n]], q[(n > 0) as usize], if n == 0 { 2 } else { 3 });
    }
    l
}

/// The source as padded Y, U, V planes (BT.601, chroma averaged over 2 x 2).
fn planes_of(img: &Img) -> Recon {
    let mut p = Recon::new(img.w, img.h);
    let (w, h) = (img.w as usize, img.h as usize);
    let at = |x: usize, y: usize| {
        let v = img.px[y.min(h - 1) * w + x.min(w - 1)];
        ((v >> 16 & 0xFF) as i32, (v >> 8 & 0xFF) as i32, (v & 0xFF) as i32)
    };
    for y in 0..p.y.len() / p.ys {
        for x in 0..p.ys {
            let (r, g, b) = at(x, y);
            p.y[y * p.ys + x] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
        }
    }
    for y in 0..p.u.len() / p.uvs {
        for x in 0..p.uvs {
            let (mut su, mut sv) = (0, 0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (r, g, b) = at(2 * x + dx, 2 * y + dy);
                su += ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                sv += ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
            }
            p.u[y * p.uvs + x] = ((su + 2) / 4).clamp(0, 255) as u8;
            p.v[y * p.uvs + x] = ((sv + 2) / 4).clamp(0, 255) as u8;
        }
    }
    p
}

fn sad(a: &[u8], b: &[u8]) -> u32 {
    a.iter().zip(b).map(|(&x, &y)| (x as i32 - y as i32).unsigned_abs()).sum()
}

/// A closed-loop encoding of `img`: for each macroblock the best 16x16 mode (and, with `i4`, the best 4x4 modes
/// when they win clearly) and chroma mode by SAD against the reconstruction so far.
pub fn encode(img: &Img, o: &EncOpts) -> Frame {
    let src = planes_of(img);
    let mut f = Frame::uniform(img.w, img.h, Mb::new(Luma::I16(DC), DC));
    f.q = o.q;
    f.filt = o.filt.clone();
    f.parts = o.parts;
    f.probs = if o.fit { Probs::Fit } else { Probs::Default };
    f.skip_prob = o.skip.then_some(200);
    let (mbw, mbh) = (f.mbw(), f.mbh());
    if o.segments {
        // by activity: the sum of absolute horizontal differences, in quartiles
        let act: Vec<u32> = (0..mbw * mbh)
            .map(|i| {
                let (x0, y0) = ((i % mbw) * 16, (i / mbw) * 16);
                (0..16)
                    .flat_map(|y| (1..16).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        let a = src.y[(y0 + y) * src.ys + x0 + x] as i32;
                        let b = src.y[(y0 + y) * src.ys + x0 + x - 1] as i32;
                        (a - b).unsigned_abs()
                    })
                    .sum()
            })
            .collect();
        let mut sorted = act.clone();
        sorted.sort_unstable();
        let cut = |k: usize| sorted[(sorted.len() * k / 4).min(sorted.len() - 1)];
        for (mb, &a) in f.mbs.iter_mut().zip(&act) {
            mb.seg = (1..4).filter(|&k| a >= cut(k)).count() as u8;
        }
        f.segs = Some(Segs {
            update_map: true,
            update_data: true,
            absolute: false,
            q: [-8, -3, 3, 8],
            lf: [-4, 0, 4, 8],
            probs: [128, 128, 128],
        });
    }
    let mut rec = Recon::new(img.w, img.h);
    let mut st = Stats::default();
    for i in 0..mbw * mbh {
        let (mbx, mby) = (i % mbw, i / mbw);
        let (x0, y0) = (mbx * 16, mby * 16);
        let dq = dequant(&f, seg_of(&f, &f.mbs[i]));
        let s16: Vec<u8> = (0..256).map(|k| src.y[(y0 + k / 16) * src.ys + x0 + k % 16]).collect();
        let (above, left) = edges(&rec.y, rec.ys, x0, y0, 16, 4, mbx + 1 == mbw);
        // 16x16
        let (best16, cost16) = (0..4u8)
            .map(|m| (m, sad(&pred_n(m, &above, &left, 16, mby > 0, mbx > 0), &s16)))
            .min_by_key(|&(m, c)| (c, m))
            .unwrap();
        let mut mb = Mb { seg: f.mbs[i].seg, ..Mb::new(Luma::I16(best16), DC) };
        let pred = pred_n(best16, &above, &left, 16, mby > 0, mbx > 0);
        let mut dcs = [0i32; 16];
        for (b, (dc, lv)) in dcs.iter_mut().zip(mb.levels.iter_mut()).enumerate() {
            let (r, c) = (b / 4, b % 4);
            let mut d = [0i32; 16];
            for (k, dv) in d.iter_mut().enumerate() {
                let (y, x) = (4 * r + k / 4, 4 * c + k % 4);
                *dv = s16[y * 16 + x] as i32 - pred[y * 16 + x] as i32;
            }
            let co = fdct(&d);
            *dc = co[0];
            *lv = levels_of(&co, dq[0], 1);
        }
        mb.levels[24] = levels_of(&fwht(&dcs), dq[1], 0);
        // chroma
        let mut cbest = (u32::MAX, DC);
        for m in 0..4u8 {
            let mut c = 0;
            for (sp, rp) in [(&src.u, &rec.u), (&src.v, &rec.v)] {
                let (a, l) = edges(rp, rec.uvs, mbx * 8, mby * 8, 8, 0, false);
                let p = pred_n(m, &a, &l, 8, mby > 0, mbx > 0);
                let s: Vec<u8> = (0..64).map(|k| sp[(mby * 8 + k / 8) * src.uvs + mbx * 8 + k % 8]).collect();
                c += sad(&p, &s);
            }
            if c < cbest.0 {
                cbest = (c, m);
            }
        }
        mb.uv = cbest.1;
        for k in 0..2 {
            let (sp, rp) = if k == 0 { (&src.u, &rec.u) } else { (&src.v, &rec.v) };
            let (a, l) = edges(rp, rec.uvs, mbx * 8, mby * 8, 8, 0, false);
            let p = pred_n(mb.uv, &a, &l, 8, mby > 0, mbx > 0);
            for b in 0..4 {
                let (r, c) = (b / 2, b % 2);
                let mut d = [0i32; 16];
                for (n, dv) in d.iter_mut().enumerate() {
                    let (y, x) = (4 * r + n / 4, 4 * c + n % 4);
                    *dv = sp[(mby * 8 + y) * src.uvs + mbx * 8 + x] as i32 - p[y * 8 + x] as i32;
                }
                mb.levels[16 + 4 * k + b] = levels_of(&fdct(&d), dq[2], 0);
            }
        }
        // 4x4, block by block on a trial reconstruction
        if o.i4 {
            let mut trial = rec.clone();
            let mut ms = [0u8; 16];
            let mut lv4 = [[0i32; 16]; 16];
            let mut cost4 = 0;
            for b in 0..16 {
                let (r, c) = (b / 4, b % 4);
                let e = edge4(&trial, x0, y0, r, c, &above, &left);
                let sb: Vec<u8> = (0..16).map(|k| s16[(4 * r + k / 4) * 16 + 4 * c + k % 4]).collect();
                let (m, cst) =
                    (0..10u8).map(|m| (m, sad(&pred4(m, &e).concat(), &sb))).min_by_key(|&(m, cst)| (cst, m)).unwrap();
                cost4 += cst;
                ms[b] = m;
                let mut blk = pred4(m, &e);
                let mut d = [0i32; 16];
                for (k, dv) in d.iter_mut().enumerate() {
                    *dv = sb[k] as i32 - blk[k / 4][k % 4] as i32;
                }
                lv4[b] = levels_of(&fdct(&d), dq[0], 0);
                idct_add(&coefs(&lv4[b], dq[0], &mut st), &mut blk);
                for (y, row) in blk.iter().enumerate() {
                    let o = (y0 + 4 * r + y) * trial.ys + x0 + 4 * c;
                    trial.y[o..o + 4].copy_from_slice(row);
                }
            }
            if cost4 * 5 < cost16 * 4 {
                mb.y = Luma::I4(ms);
                mb.levels[..16].copy_from_slice(&lv4);
                mb.levels[24] = [0; 16];
            }
        }
        mb.skip = o.skip && mb.levels.iter().all(|b| b.iter().all(|&l| l == 0));
        f.mbs[i] = mb;
        recon_mb(&mut rec, &f, i, &mut st);
    }
    f
}

// ----------------------------------------------------------------------------------------------------------
// ALPH chunks and files

/// libwebp's forward alpha filters (1 horizontal, 2 vertical, 3 gradient).
pub fn alpha_filter(a: &[u8], w: usize, filter: u8) -> Vec<u8> {
    if filter == 0 {
        return a.to_vec();
    }
    let mut o = vec![0u8; a.len()];
    for (y, row) in a.chunks(w).enumerate() {
        let prev = if y > 0 { Some(&a[(y - 1) * w..y * w]) } else { None };
        for x in 0..w {
            let pred = match (prev, filter) {
                (None, _) => {
                    if x == 0 {
                        0
                    } else {
                        row[x - 1]
                    }
                }
                (Some(p), 1) => {
                    if x == 0 {
                        p[0]
                    } else {
                        row[x - 1]
                    }
                }
                (Some(p), 2) => p[x],
                (Some(p), _) => {
                    if x == 0 {
                        p[0]
                    } else {
                        (row[x - 1] as i32 + p[x] as i32 - p[x - 1] as i32).clamp(0, 255) as u8
                    }
                }
            };
            o[y * w + x] = row[x].wrapping_sub(pred);
        }
    }
    o
}

/// An `ALPH` payload: `method` 0 (raw) or 1 (VP8L with `opts`), `filter` 0..3, `pre` the pre-processing bits.
pub fn alph(a: &[u8], w: u32, h: u32, method: u8, filter: u8, pre: u8, opts: &webp_fix::Opts) -> Vec<u8> {
    let f = alpha_filter(a, w as usize, filter);
    let mut out = vec![method | (filter << 2) | (pre << 4)];
    if method == 0 {
        out.extend_from_slice(&f);
    } else {
        let img = Img::new(w, h, |x, y| 0xFF00_0000 | (f[(y * w + x) as usize] as u32) << 8);
        let (s, _) = webp_fix::vp8l(&img, opts);
        out.extend_from_slice(&s[5..]);
    }
    out
}

/// A simple lossy file.
pub fn lossy(payload: &[u8]) -> Vec<u8> {
    webp_fix::riff(&[(b"VP8 ", payload)])
}

/// An extended lossy file with alpha.
pub fn lossy_alpha(payload: &[u8], alph: &[u8], w: u32, h: u32) -> Vec<u8> {
    let x = webp_fix::vp8x(webp_fix::ALPHA, w, h);
    webp_fix::riff(&[(b"VP8X", &x), (b"ALPH", alph), (b"VP8 ", payload)])
}

// ----------------------------------------------------------------------------------------------------------
// tables (RFC 6386)

#[rustfmt::skip]
pub static COEF_PROBS: [[[[u8; 11]; 3]; 8]; 4] = [[[[128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128], [128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128], [128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128]], [[253, 136, 254, 255, 228, 219, 128, 128, 128, 128, 128], [189, 129, 242, 255, 227, 213, 255, 219, 128, 128, 128], [106, 126, 227, 252, 214, 209, 255, 255, 128, 128, 128]], [[1, 98, 248, 255, 236, 226, 255, 255, 128, 128, 128], [181, 133, 238, 254, 221, 234, 255, 154, 128, 128, 128], [78, 134, 202, 247, 198, 180, 255, 219, 128, 128, 128]], [[1, 185, 249, 255, 243, 255, 128, 128, 128, 128, 128], [184, 150, 247, 255, 236, 224, 128, 128, 128, 128, 128], [77, 110, 216, 255, 236, 230, 128, 128, 128, 128, 128]], [[1, 101, 251, 255, 241, 255, 128, 128, 128, 128, 128], [170, 139, 241, 252, 236, 209, 255, 255, 128, 128, 128], [37, 116, 196, 243, 228, 255, 255, 255, 128, 128, 128]], [[1, 204, 254, 255, 245, 255, 128, 128, 128, 128, 128], [207, 160, 250, 255, 238, 128, 128, 128, 128, 128, 128], [102, 103, 231, 255, 211, 171, 128, 128, 128, 128, 128]], [[1, 152, 252, 255, 240, 255, 128, 128, 128, 128, 128], [177, 135, 243, 255, 234, 225, 128, 128, 128, 128, 128], [80, 129, 211, 255, 194, 224, 128, 128, 128, 128, 128]], [[1, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128], [246, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128], [255, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128]]], [[[198, 35, 237, 223, 193, 187, 162, 160, 145, 155, 62], [131, 45, 198, 221, 172, 176, 220, 157, 252, 221, 1], [68, 47, 146, 208, 149, 167, 221, 162, 255, 223, 128]], [[1, 149, 241, 255, 221, 224, 255, 255, 128, 128, 128], [184, 141, 234, 253, 222, 220, 255, 199, 128, 128, 128], [81, 99, 181, 242, 176, 190, 249, 202, 255, 255, 128]], [[1, 129, 232, 253, 214, 197, 242, 196, 255, 255, 128], [99, 121, 210, 250, 201, 198, 255, 202, 128, 128, 128], [23, 91, 163, 242, 170, 187, 247, 210, 255, 255, 128]], [[1, 200, 246, 255, 234, 255, 128, 128, 128, 128, 128], [109, 178, 241, 255, 231, 245, 255, 255, 128, 128, 128], [44, 130, 201, 253, 205, 192, 255, 255, 128, 128, 128]], [[1, 132, 239, 251, 219, 209, 255, 165, 128, 128, 128], [94, 136, 225, 251, 218, 190, 255, 255, 128, 128, 128], [22, 100, 174, 245, 186, 161, 255, 199, 128, 128, 128]], [[1, 182, 249, 255, 232, 235, 128, 128, 128, 128, 128], [124, 143, 241, 255, 227, 234, 128, 128, 128, 128, 128], [35, 77, 181, 251, 193, 211, 255, 205, 128, 128, 128]], [[1, 157, 247, 255, 236, 231, 255, 255, 128, 128, 128], [121, 141, 235, 255, 225, 227, 255, 255, 128, 128, 128], [45, 99, 188, 251, 195, 217, 255, 224, 128, 128, 128]], [[1, 1, 251, 255, 213, 255, 128, 128, 128, 128, 128], [203, 1, 248, 255, 255, 128, 128, 128, 128, 128, 128], [137, 1, 177, 255, 224, 255, 128, 128, 128, 128, 128]]], [[[253, 9, 248, 251, 207, 208, 255, 192, 128, 128, 128], [175, 13, 224, 243, 193, 185, 249, 198, 255, 255, 128], [73, 17, 171, 221, 161, 179, 236, 167, 255, 234, 128]], [[1, 95, 247, 253, 212, 183, 255, 255, 128, 128, 128], [239, 90, 244, 250, 211, 209, 255, 255, 128, 128, 128], [155, 77, 195, 248, 188, 195, 255, 255, 128, 128, 128]], [[1, 24, 239, 251, 218, 219, 255, 205, 128, 128, 128], [201, 51, 219, 255, 196, 186, 128, 128, 128, 128, 128], [69, 46, 190, 239, 201, 218, 255, 228, 128, 128, 128]], [[1, 191, 251, 255, 255, 128, 128, 128, 128, 128, 128], [223, 165, 249, 255, 213, 255, 128, 128, 128, 128, 128], [141, 124, 248, 255, 255, 128, 128, 128, 128, 128, 128]], [[1, 16, 248, 255, 255, 128, 128, 128, 128, 128, 128], [190, 36, 230, 255, 236, 255, 128, 128, 128, 128, 128], [149, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128]], [[1, 226, 255, 128, 128, 128, 128, 128, 128, 128, 128], [247, 192, 255, 128, 128, 128, 128, 128, 128, 128, 128], [240, 128, 255, 128, 128, 128, 128, 128, 128, 128, 128]], [[1, 134, 252, 255, 255, 128, 128, 128, 128, 128, 128], [213, 62, 250, 255, 255, 128, 128, 128, 128, 128, 128], [55, 93, 255, 128, 128, 128, 128, 128, 128, 128, 128]], [[128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128], [128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128], [128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128]]], [[[202, 24, 213, 235, 186, 191, 220, 160, 240, 175, 255], [126, 38, 182, 232, 169, 184, 228, 174, 255, 187, 128], [61, 46, 138, 219, 151, 178, 240, 170, 255, 216, 128]], [[1, 112, 230, 250, 199, 191, 247, 159, 255, 255, 128], [166, 109, 228, 252, 211, 215, 255, 174, 128, 128, 128], [39, 77, 162, 232, 172, 180, 245, 178, 255, 255, 128]], [[1, 52, 220, 246, 198, 199, 249, 220, 255, 255, 128], [124, 74, 191, 243, 183, 193, 250, 221, 255, 255, 128], [24, 71, 130, 219, 154, 170, 243, 182, 255, 255, 128]], [[1, 182, 225, 249, 219, 240, 255, 224, 128, 128, 128], [149, 150, 226, 252, 216, 205, 255, 171, 128, 128, 128], [28, 108, 170, 242, 183, 194, 254, 223, 255, 255, 128]], [[1, 81, 230, 252, 204, 203, 255, 192, 128, 128, 128], [123, 102, 209, 247, 188, 196, 255, 233, 128, 128, 128], [20, 95, 153, 243, 164, 173, 255, 203, 128, 128, 128]], [[1, 222, 248, 255, 216, 213, 128, 128, 128, 128, 128], [168, 175, 246, 252, 235, 205, 255, 255, 128, 128, 128], [47, 116, 215, 255, 211, 212, 255, 255, 128, 128, 128]], [[1, 121, 236, 253, 212, 214, 255, 255, 128, 128, 128], [141, 84, 213, 252, 201, 202, 255, 219, 128, 128, 128], [42, 80, 160, 240, 162, 185, 255, 205, 128, 128, 128]], [[1, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128], [244, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128], [238, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128]]]];
#[rustfmt::skip]
pub static COEF_UPDATE: [[[[u8; 11]; 3]; 8]; 4] = [[[[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[176, 246, 255, 255, 255, 255, 255, 255, 255, 255, 255], [223, 241, 252, 255, 255, 255, 255, 255, 255, 255, 255], [249, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 244, 252, 255, 255, 255, 255, 255, 255, 255, 255], [234, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 246, 254, 255, 255, 255, 255, 255, 255, 255, 255], [239, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 248, 254, 255, 255, 255, 255, 255, 255, 255, 255], [251, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [251, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 254, 253, 255, 254, 255, 255, 255, 255, 255, 255], [250, 255, 254, 255, 254, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]]], [[[217, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [225, 252, 241, 253, 255, 255, 254, 255, 255, 255, 255], [234, 250, 241, 250, 253, 255, 253, 254, 255, 255, 255]], [[255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [223, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [238, 253, 254, 254, 255, 255, 255, 255, 255, 255, 255]], [[255, 248, 254, 255, 255, 255, 255, 255, 255, 255, 255], [249, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 253, 255, 255, 255, 255, 255, 255, 255, 255, 255], [247, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [252, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 254, 253, 255, 255, 255, 255, 255, 255, 255, 255], [250, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]]], [[[186, 251, 250, 255, 255, 255, 255, 255, 255, 255, 255], [234, 251, 244, 254, 255, 255, 255, 255, 255, 255, 255], [251, 251, 243, 253, 254, 255, 254, 255, 255, 255, 255]], [[255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [236, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [251, 253, 253, 254, 254, 255, 255, 255, 255, 255, 255]], [[255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [254, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]]], [[[248, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [250, 254, 252, 254, 255, 255, 255, 255, 255, 255, 255], [248, 254, 249, 253, 255, 255, 255, 255, 255, 255, 255]], [[255, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255], [246, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255], [252, 254, 251, 254, 254, 255, 255, 255, 255, 255, 255]], [[255, 254, 252, 255, 255, 255, 255, 255, 255, 255, 255], [248, 254, 253, 255, 255, 255, 255, 255, 255, 255, 255], [253, 255, 254, 254, 255, 255, 255, 255, 255, 255, 255]], [[255, 251, 254, 255, 255, 255, 255, 255, 255, 255, 255], [245, 251, 254, 255, 255, 255, 255, 255, 255, 255, 255], [253, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 251, 253, 255, 255, 255, 255, 255, 255, 255, 255], [252, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 252, 255, 255, 255, 255, 255, 255, 255, 255, 255], [249, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 253, 255, 255, 255, 255, 255, 255, 255, 255], [250, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]]]];
#[rustfmt::skip]
pub static BMODE_PROBS: [[[u8; 9]; 10]; 10] = [[[231, 120, 48, 89, 115, 113, 120, 152, 112], [152, 179, 64, 126, 170, 118, 46, 70, 95], [175, 69, 143, 80, 85, 82, 72, 155, 103], [56, 58, 10, 171, 218, 189, 17, 13, 152], [114, 26, 17, 163, 44, 195, 21, 10, 173], [121, 24, 80, 195, 26, 62, 44, 64, 85], [144, 71, 10, 38, 171, 213, 144, 34, 26], [170, 46, 55, 19, 136, 160, 33, 206, 71], [63, 20, 8, 114, 114, 208, 12, 9, 226], [81, 40, 11, 96, 182, 84, 29, 16, 36]], [[134, 183, 89, 137, 98, 101, 106, 165, 148], [72, 187, 100, 130, 157, 111, 32, 75, 80], [66, 102, 167, 99, 74, 62, 40, 234, 128], [41, 53, 9, 178, 241, 141, 26, 8, 107], [74, 43, 26, 146, 73, 166, 49, 23, 157], [65, 38, 105, 160, 51, 52, 31, 115, 128], [104, 79, 12, 27, 217, 255, 87, 17, 7], [87, 68, 71, 44, 114, 51, 15, 186, 23], [47, 41, 14, 110, 182, 183, 21, 17, 194], [66, 45, 25, 102, 197, 189, 23, 18, 22]], [[88, 88, 147, 150, 42, 46, 45, 196, 205], [43, 97, 183, 117, 85, 38, 35, 179, 61], [39, 53, 200, 87, 26, 21, 43, 232, 171], [56, 34, 51, 104, 114, 102, 29, 93, 77], [39, 28, 85, 171, 58, 165, 90, 98, 64], [34, 22, 116, 206, 23, 34, 43, 166, 73], [107, 54, 32, 26, 51, 1, 81, 43, 31], [68, 25, 106, 22, 64, 171, 36, 225, 114], [34, 19, 21, 102, 132, 188, 16, 76, 124], [62, 18, 78, 95, 85, 57, 50, 48, 51]], [[193, 101, 35, 159, 215, 111, 89, 46, 111], [60, 148, 31, 172, 219, 228, 21, 18, 111], [112, 113, 77, 85, 179, 255, 38, 120, 114], [40, 42, 1, 196, 245, 209, 10, 25, 109], [88, 43, 29, 140, 166, 213, 37, 43, 154], [61, 63, 30, 155, 67, 45, 68, 1, 209], [100, 80, 8, 43, 154, 1, 51, 26, 71], [142, 78, 78, 16, 255, 128, 34, 197, 171], [41, 40, 5, 102, 211, 183, 4, 1, 221], [51, 50, 17, 168, 209, 192, 23, 25, 82]], [[138, 31, 36, 171, 27, 166, 38, 44, 229], [67, 87, 58, 169, 82, 115, 26, 59, 179], [63, 59, 90, 180, 59, 166, 93, 73, 154], [40, 40, 21, 116, 143, 209, 34, 39, 175], [47, 15, 16, 183, 34, 223, 49, 45, 183], [46, 17, 33, 183, 6, 98, 15, 32, 183], [57, 46, 22, 24, 128, 1, 54, 17, 37], [65, 32, 73, 115, 28, 128, 23, 128, 205], [40, 3, 9, 115, 51, 192, 18, 6, 223], [87, 37, 9, 115, 59, 77, 64, 21, 47]], [[104, 55, 44, 218, 9, 54, 53, 130, 226], [64, 90, 70, 205, 40, 41, 23, 26, 57], [54, 57, 112, 184, 5, 41, 38, 166, 213], [30, 34, 26, 133, 152, 116, 10, 32, 134], [39, 19, 53, 221, 26, 114, 32, 73, 255], [31, 9, 65, 234, 2, 15, 1, 118, 73], [75, 32, 12, 51, 192, 255, 160, 43, 51], [88, 31, 35, 67, 102, 85, 55, 186, 85], [56, 21, 23, 111, 59, 205, 45, 37, 192], [55, 38, 70, 124, 73, 102, 1, 34, 98]], [[125, 98, 42, 88, 104, 85, 117, 175, 82], [95, 84, 53, 89, 128, 100, 113, 101, 45], [75, 79, 123, 47, 51, 128, 81, 171, 1], [57, 17, 5, 71, 102, 57, 53, 41, 49], [38, 33, 13, 121, 57, 73, 26, 1, 85], [41, 10, 67, 138, 77, 110, 90, 47, 114], [115, 21, 2, 10, 102, 255, 166, 23, 6], [101, 29, 16, 10, 85, 128, 101, 196, 26], [57, 18, 10, 102, 102, 213, 34, 20, 43], [117, 20, 15, 36, 163, 128, 68, 1, 26]], [[102, 61, 71, 37, 34, 53, 31, 243, 192], [69, 60, 71, 38, 73, 119, 28, 222, 37], [68, 45, 128, 34, 1, 47, 11, 245, 171], [62, 17, 19, 70, 146, 85, 55, 62, 70], [37, 43, 37, 154, 100, 163, 85, 160, 1], [63, 9, 92, 136, 28, 64, 32, 201, 85], [75, 15, 9, 9, 64, 255, 184, 119, 16], [86, 6, 28, 5, 64, 255, 25, 248, 1], [56, 8, 17, 132, 137, 255, 55, 116, 128], [58, 15, 20, 82, 135, 57, 26, 121, 40]], [[164, 50, 31, 137, 154, 133, 25, 35, 218], [51, 103, 44, 131, 131, 123, 31, 6, 158], [86, 40, 64, 135, 148, 224, 45, 183, 128], [22, 26, 17, 131, 240, 154, 14, 1, 209], [45, 16, 21, 91, 64, 222, 7, 1, 197], [56, 21, 39, 155, 60, 138, 23, 102, 213], [83, 12, 13, 54, 192, 255, 68, 47, 28], [85, 26, 85, 85, 128, 128, 32, 146, 171], [18, 11, 7, 63, 144, 171, 4, 4, 246], [35, 27, 10, 146, 174, 171, 12, 26, 128]], [[190, 80, 35, 99, 180, 80, 126, 54, 45], [85, 126, 47, 87, 176, 51, 41, 20, 32], [101, 75, 128, 139, 118, 146, 116, 128, 85], [56, 41, 15, 176, 236, 85, 37, 9, 62], [71, 30, 17, 119, 118, 255, 17, 18, 138], [101, 38, 60, 138, 55, 70, 43, 26, 142], [146, 36, 19, 30, 171, 255, 97, 27, 20], [138, 45, 61, 62, 219, 1, 81, 188, 64], [32, 41, 20, 117, 151, 142, 20, 21, 163], [112, 19, 12, 61, 195, 128, 48, 4, 24]]];
#[rustfmt::skip]
pub static DC_TABLE: [u8; 128] = [4, 5, 6, 7, 8, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 17, 18, 19, 20, 20, 21, 21, 22, 22, 23, 23, 24, 25, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 91, 93, 95, 96, 98, 100, 101, 102, 104, 106, 108, 110, 112, 114, 116, 118, 122, 124, 126, 128, 130, 132, 134, 136, 138, 140, 143, 145, 148, 151, 154, 157];
#[rustfmt::skip]
pub static AC_TABLE: [u16; 128] = [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 60, 62, 64, 66, 68, 70, 72, 74, 76, 78, 80, 82, 84, 86, 88, 90, 92, 94, 96, 98, 100, 102, 104, 106, 108, 110, 112, 114, 116, 119, 122, 125, 128, 131, 134, 137, 140, 143, 146, 149, 152, 155, 158, 161, 164, 167, 170, 173, 177, 181, 185, 189, 193, 197, 201, 205, 209, 213, 217, 221, 225, 229, 234, 239, 245, 249, 254, 259, 264, 269, 274, 279, 284];

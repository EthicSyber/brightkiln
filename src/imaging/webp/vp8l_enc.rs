//! Writing VP8L streams (RFC 9649, section 3): the transforms (subtract green, predictor, cross colour, colour
//! indexing with pixel bundling), LZ77 back-references with a hash-chain match finder and a cost-model parse,
//! the colour cache, the meta prefix-code image (clustered histograms) and length-limited canonical prefix codes.
//!
//! Everything here is chosen from the pixels and an effort level; the decoder in [`super::vp8l`] reads it back.
//! The predictor functions are the decoder's own ([`super::transform::predict_any`]), so the residuals are exact
//! by construction.

use super::encode::{EncodeStats, Force, TransformKind};
use super::transform::predict_any;
use super::vp8l::{CL_ORDER, HASH, PLANE};
use crate::compress::huffman::{rev_codes, LenBuilder};
use crate::imaging::{ImagingError, Runner};

/// Literal values of each channel.
const LITERALS: usize = 256;
/// Length prefix codes, after the literals in the green alphabet.
const LENGTH_CODES: usize = 24;
/// Distance prefix codes.
const DISTANCE_CODES: usize = 40;
/// The longest back-reference.
const MAX_LEN: usize = 4096;
/// The farthest back-reference (the largest distance code is 2^20 - 1, of which 120 are short codes).
const MAX_DIST: usize = (1 << 20) - 120;
/// The most histograms (tiles) the meta prefix image may have before its blocks are made larger.
const MAX_TILES: usize = 2600;
/// The most prefix-code groups written.
const MAX_GROUPS: usize = 256;

// ---------------------------------------------------------------------------------------------------------------
// Bits

/// An LSB-first bit writer.
pub(crate) struct BitW {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitW {
    pub(crate) fn new() -> BitW {
        BitW { out: Vec::new(), acc: 0, n: 0 }
    }

    /// Writes the low `bits` bits of `v` (at most 32; `v` must fit).
    #[inline(always)]
    pub(crate) fn put(&mut self, v: u32, bits: u32) {
        debug_assert!(bits <= 32 && (bits == 32 || v >> bits == 0));
        self.acc |= (v as u64) << self.n;
        self.n += bits;
        if self.n >= 32 {
            self.out.extend_from_slice(&(self.acc as u32).to_le_bytes());
            self.acc >>= 32;
            self.n -= 32;
        }
    }

    /// Bits written so far.
    pub(crate) fn bits(&self) -> u64 {
        self.out.len() as u64 * 8 + self.n as u64
    }

    /// Appends every bit of `other`.
    fn append(&mut self, other: &BitW) {
        for &b in &other.out {
            self.put(b as u32, 8);
        }
        let mut acc = other.acc;
        let mut n = other.n;
        while n > 0 {
            let k = n.min(16);
            self.put((acc & ((1 << k) - 1)) as u32, k);
            acc >>= k;
            n -= k;
        }
    }

    /// The bytes, the last one padded with zero bits.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        while self.n > 0 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n = self.n.saturating_sub(8);
        }
        self.out
    }
}

/// The prefix symbol of `v` (from 1), its extra bit count and the extra bits' value.
#[inline(always)]
fn prefix(v: u32) -> (u32, u32, u32) {
    let d = v - 1;
    if d < 4 {
        return (d, 0, 0);
    }
    let hb = 31 - d.leading_zeros();
    let second = (d >> (hb - 1)) & 1;
    let extra = hb - 1;
    (2 * hb + second, extra, d & ((1 << extra) - 1))
}

/// Short distance codes by (dy, dx + 8), 0 where there is none.
fn plane_lut() -> [[u8; 17]; 8] {
    let mut t = [[0u8; 17]; 8];
    for (k, &(dx, dy)) in PLANE.iter().enumerate() {
        t[dy as usize][(dx + 8) as usize] = k as u8 + 1;
    }
    t
}

/// The distance code (from 1) for a back-reference `d` pixels back in an image `xs` pixels wide.
fn dist_code(d: usize, xs: usize, lut: &[[u8; 17]; 8]) -> u32 {
    let mut best = 0u32;
    for (dy, row) in lut.iter().enumerate() {
        let dx = d as i64 - (dy * xs) as i64;
        if !(-8..=8).contains(&dx) {
            continue;
        }
        let c = row[(dx + 8) as usize];
        if c != 0 && ((dy * xs) as i64 + dx).max(1) as usize == d && (best == 0 || (c as u32) < best) {
            best = c as u32;
        }
    }
    if best != 0 {
        best
    } else {
        d as u32 + 120
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Entropy estimates

/// `n * log2(n)` for small `n`.
fn flog_table() -> &'static [f32] {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| (0..4096u32).map(|n| if n == 0 { 0.0 } else { n as f32 * (n as f32).log2() }).collect())
}

#[inline(always)]
fn flog(t: &[f32], n: u32) -> f32 {
    if (n as usize) < t.len() {
        t[n as usize]
    } else {
        let f = n as f64;
        (f * f.log2()) as f32
    }
}

/// Shannon bits of a histogram.
fn shannon(t: &[f32], h: &[u32]) -> f32 {
    let mut s = 0.0f32;
    let mut n = 0u32;
    for &f in h {
        if f > 0 {
            s += flog(t, f);
            n += f;
        }
    }
    flog(t, n) - s
}

/// An estimate of the bits one prefix code over `h` takes: its data and its header.
fn est_code(t: &[f32], h: &[u32]) -> f32 {
    let mut s = 0.0f32;
    let mut n = 0u32;
    let mut nnz = 0u32;
    let mut first = usize::MAX;
    let mut last = 0usize;
    let mut zero_runs = 0u32;
    let mut prev_zero = true;
    for (i, &f) in h.iter().enumerate() {
        if f > 0 {
            s += flog(t, f);
            n += f;
            nnz += 1;
            first = first.min(i);
            last = i;
            prev_zero = false;
        } else if !prev_zero {
            zero_runs += 1;
            prev_zero = true;
        }
    }
    match nnz {
        0 => 4.0,
        1 => {
            if first < 256 {
                if first < 2 {
                    4.0
                } else {
                    11.0
                }
            } else {
                30.0
            }
        }
        2 if last < 256 => 19.0 + n as f32,
        _ => flog(t, n) - s + 30.0 + nnz as f32 * 3.2 + zero_runs as f32 * 5.0,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Prefix codes

/// How one prefix code is written.
#[derive(Clone, Debug)]
enum Form {
    /// One or two symbols below 256.
    Simple { syms: [u16; 2], n: u8 },
    /// Code lengths, run-length coded, with their own code.
    Normal {
        cl: [u8; 19],
        ncl: usize,
        /// (token, extra bits value)
        tokens: Vec<(u8, u8)>,
        /// The token count written, when not all are.
        max: Option<usize>,
    },
}

/// A prefix code ready to write: its form, header size and each symbol's (reversed) code and length (length 0 for
/// a single-symbol code, which takes no bits).
#[derive(Clone, Debug)]
struct Code {
    form: Form,
    header: u32,
    lens: Vec<u8>,
    codes: Vec<u16>,
}

/// Run-length tokens of code lengths (16 repeats the previous non-zero length, 17 and 18 repeat zeros).
fn tokens(lens: &[u8], out: &mut Vec<(u8, u8)>) {
    out.clear();
    let mut prev = 8u8;
    let mut i = 0;
    while i < lens.len() {
        let v = lens[i];
        let mut j = i;
        while j < lens.len() && lens[j] == v {
            j += 1;
        }
        let mut n = j - i;
        if v == 0 {
            while n >= 11 {
                let k = n.min(138);
                out.push((18, (k - 11) as u8));
                n -= k;
            }
            if n >= 3 {
                out.push((17, (n - 3) as u8));
                n = 0;
            }
            for _ in 0..n {
                out.push((0, 0));
            }
        } else {
            if v != prev {
                out.push((v, 0));
                prev = v;
                n -= 1;
            }
            while n >= 3 {
                let k = n.min(6);
                out.push((16, (k - 3) as u8));
                n -= k;
            }
            for _ in 0..n {
                out.push((v, 0));
            }
        }
        i = j;
    }
}

const TOKEN_EXTRA: [u32; 19] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 7];

/// Bits to write `max` as a token count: 1 + 3 + the value's bits.
fn max_bits(max: usize) -> (u32, u32) {
    let v = (max - 2) as u32;
    let mut k = 0u32;
    while k < 7 && v >= 1 << (2 + 2 * k) {
        k += 1;
    }
    (k, 2 + 2 * k)
}

/// Builds codes from histograms, reusing its scratch space.
struct Coder {
    runner: Runner,
    lb: LenBuilder,
    lb19: LenBuilder,
    toks: Vec<(u8, u8)>,
}

impl Coder {
    fn new(runner: &Runner) -> Coder {
        Coder {
            runner: runner.clone(),
            lb: LenBuilder::new(LITERALS + LENGTH_CODES + (1 << 11)),
            lb19: LenBuilder::new(19),
            toks: Vec::new(),
        }
    }

    /// The best way to write a code for `h`.
    fn code(&mut self, h: &[u32]) -> Code {
        let mut used = [0usize; 3];
        let mut nnz = 0;
        for (i, &f) in h.iter().enumerate() {
            if f > 0 {
                if nnz < 3 {
                    used[nnz] = i;
                }
                nnz += 1;
            }
        }
        let n = h.len();
        if nnz == 0 || (nnz <= 2 && used[nnz - 1] < 256) {
            let syms = if nnz == 0 { [0, 0] } else { [used[0] as u16, used[nnz.max(1) - 1] as u16] };
            let k = nnz.max(1);
            let header = 3 + if syms[0] < 2 { 1 } else { 8 } + if k == 2 { 8 } else { 0 };
            let mut lens = vec![0u8; n];
            let mut codes = vec![0u16; n];
            if k == 2 {
                lens[used[0]] = 1;
                lens[used[1]] = 1;
                codes[used[1]] = 1;
            }
            return Code { form: Form::Simple { syms, n: k as u8 }, header, lens, codes };
        }
        let mut lens = vec![0u8; n];
        let mut toks = std::mem::take(&mut self.toks);
        let (header, cl, ncl, max) = if nnz == 1 {
            lens[used[0]] = 1;
            tokens(&lens, &mut toks);
            self.header(&mut toks)
        } else {
            self.lb.build(h, 15, &mut lens);
            tokens(&lens, &mut toks);
            let mut best = self.header(&mut toks);
            let mut best_total = best.0 as u64 + lens.iter().zip(h).map(|(&l, &f)| l as u64 * f as u64).sum::<u64>();
            // counts evened out in runs, for code lengths that run-length code better
            let mut alt = vec![0u8; n];
            let mut sm = Vec::new();
            for tol in [0.2f32, 0.5] {
                smooth(h, tol, &mut sm);
                self.lb.build(&sm, 15, &mut alt);
                let mut t2 = Vec::new();
                tokens(&alt, &mut t2);
                let hd = self.header(&mut t2);
                let total = hd.0 as u64 + alt.iter().zip(h).map(|(&l, &f)| l as u64 * f as u64).sum::<u64>();
                if total < best_total {
                    best_total = total;
                    best = hd;
                    lens.copy_from_slice(&alt);
                    toks = t2;
                }
            }
            best
        };
        let mut codes = vec![0u16; n];
        rev_codes(&lens, &mut codes);
        if nnz == 1 {
            lens[used[0]] = 0;
        }
        let tokens = toks.clone();
        self.toks = toks;
        Code { form: Form::Normal { cl, ncl, tokens, max }, header, lens, codes }
    }
}

impl Coder {
    /// The cheapest way to write the tokens `toks` (truncating them when a token count is written): the header
    /// bits, the code-length code, its length count and the token count.
    fn header(&mut self, toks: &mut Vec<(u8, u8)>) -> (u32, [u8; 19], usize, Option<usize>) {
        let keep = toks.iter().rposition(|&(t, _)| t != 0 && t != 17 && t != 18).map_or(0, |i| i + 1);
        let mut best: Option<(u32, [u8; 19], usize, Option<usize>)> = None;
        for cut in [toks.len(), keep] {
            if (cut < toks.len() && cut < 2) || (best.is_some() && cut == toks.len()) {
                continue;
            }
            let mut f = [0u32; 19];
            for &(t, _) in &toks[..cut] {
                f[t as usize] += 1;
            }
            let mut cl = [0u8; 19];
            self.lb19.build(&f, 7, &mut cl);
            let ncl = CL_ORDER.iter().rposition(|&i| cl[i] != 0).map_or(0, |i| i + 1).max(4);
            let mut bits = 1 + 4 + 3 * ncl as u32 + 1;
            if cut < toks.len() {
                bits += 3 + max_bits(cut).1;
            }
            for &(t, _) in &toks[..cut] {
                bits += cl[t as usize] as u32 + TOKEN_EXTRA[t as usize];
            }
            if best.as_ref().is_none_or(|b| bits < b.0) {
                best = Some((bits, cl, ncl, (cut < toks.len()).then_some(cut)));
            }
        }
        let best = best.expect("a full token list always works");
        if let Some(m) = best.3 {
            toks.truncate(m);
        }
        best
    }
}

/// `h` with runs of similar non-zero counts (within `tol` of their mean) set to the mean.
fn smooth(h: &[u32], tol: f32, out: &mut Vec<u32>) {
    out.clear();
    out.extend_from_slice(h);
    let n = h.len();
    let mut i = 0;
    while i < n {
        if h[i] == 0 {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut sum = 0u64;
        while j < n && h[j] != 0 {
            let k = (j - i) as u64;
            if k > 0 {
                let mean = sum as f32 / k as f32;
                if (h[j] as f32 - mean).abs() > tol * mean + 1.0 {
                    break;
                }
            }
            sum += h[j] as u64;
            j += 1;
        }
        if j - i >= 4 {
            let mean = ((sum as f32 / (j - i) as f32).round() as u32).max(1);
            out[i..j].fill(mean);
        }
        i = j.max(i + 1);
    }
}

/// Bits of `h`'s data under `c`.
fn data_bits(c: &Code, h: &[u32]) -> u64 {
    c.lens.iter().zip(h).map(|(&l, &f)| l as u64 * f as u64).sum()
}

fn write_code(bw: &mut BitW, c: &Code) {
    match &c.form {
        Form::Simple { syms, n } => {
            bw.put(1, 1);
            bw.put(*n as u32 - 1, 1);
            if syms[0] < 2 {
                bw.put(0, 1);
                bw.put(syms[0] as u32, 1);
            } else {
                bw.put(1, 1);
                bw.put(syms[0] as u32, 8);
            }
            if *n == 2 {
                bw.put(syms[1] as u32, 8);
            }
        }
        Form::Normal { cl, ncl, tokens, max } => {
            bw.put(0, 1);
            bw.put(*ncl as u32 - 4, 4);
            for &i in &CL_ORDER[..*ncl] {
                bw.put(cl[i] as u32, 3);
            }
            let mut clc = [0u16; 19];
            rev_codes(cl, &mut clc);
            match max {
                Some(m) => {
                    let (k, nb) = max_bits(*m);
                    bw.put(1, 1);
                    bw.put(k, 3);
                    bw.put((*m - 2) as u32, nb);
                }
                None => bw.put(0, 1),
            }
            for &(t, e) in tokens {
                bw.put(clc[t as usize] as u32, cl[t as usize] as u32);
                bw.put(e as u32, TOKEN_EXTRA[t as usize]);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Histograms

/// Symbol counts of the five codes of one group.
#[derive(Clone)]
struct Histo {
    g: Vec<u32>,
    r: Vec<u32>,
    b: Vec<u32>,
    a: Vec<u32>,
    d: Vec<u32>,
}

impl Histo {
    fn new(cache_bits: u32) -> Histo {
        let cache = if cache_bits > 0 { 1 << cache_bits } else { 0 };
        Histo {
            g: vec![0; LITERALS + LENGTH_CODES + cache],
            r: vec![0; 256],
            b: vec![0; 256],
            a: vec![0; 256],
            d: vec![0; DISTANCE_CODES],
        }
    }

    fn parts(&self) -> [&[u32]; 5] {
        [&self.g, &self.r, &self.b, &self.a, &self.d]
    }

    fn clear(&mut self) {
        for v in [&mut self.g, &mut self.r, &mut self.b, &mut self.a, &mut self.d] {
            v.fill(0);
        }
    }

    #[inline(always)]
    fn add(&mut self, r: &Ref) {
        match r.len {
            0 => {
                let p = r.v;
                self.g[((p >> 8) & 0xFF) as usize] += 1;
                self.r[((p >> 16) & 0xFF) as usize] += 1;
                self.b[(p & 0xFF) as usize] += 1;
                self.a[(p >> 24) as usize] += 1;
            }
            CACHE => self.g[LITERALS + LENGTH_CODES + r.v as usize] += 1,
            len => {
                self.g[LITERALS + prefix(len).0 as usize] += 1;
                self.d[prefix(r.v).0 as usize] += 1;
            }
        }
    }

    fn merge(&mut self, o: &Histo) {
        for (a, b) in
            [(&mut self.g, &o.g), (&mut self.r, &o.r), (&mut self.b, &o.b), (&mut self.a, &o.a), (&mut self.d, &o.d)]
        {
            for (x, y) in a.iter_mut().zip(b) {
                *x += y;
            }
        }
    }

    fn total(&self) -> u64 {
        self.g.iter().map(|&v| v as u64).sum()
    }

    fn est(&self, t: &[f32]) -> f32 {
        self.parts().iter().map(|h| est_code(t, h)).sum::<f32>() + self.extra_bits() as f32
    }

    /// Extra bits of the length and distance codes (the same whatever the codes).
    fn extra_bits(&self) -> u64 {
        let l: u64 = (0..LENGTH_CODES).map(|s| self.g[LITERALS + s] as u64 * extra_of(s) as u64).sum();
        l + (0..DISTANCE_CODES).map(|s| self.d[s] as u64 * extra_of(s) as u64).sum::<u64>()
    }
}

/// The extra bit count of prefix symbol `s`.
fn extra_of(s: usize) -> u32 {
    if s < 4 {
        0
    } else {
        (s as u32 - 2) >> 1
    }
}

/// Estimated bits of `a` and `b` merged.
fn est_pair(t: &[f32], a: &Histo, b: &Histo, tmp: &mut Vec<u32>) -> f32 {
    let mut s = 0.0;
    for (x, y) in a.parts().iter().zip(b.parts()) {
        tmp.clear();
        tmp.extend(x.iter().zip(y).map(|(p, q)| p + q));
        s += est_code(t, tmp);
    }
    s + (a.extra_bits() + b.extra_bits()) as f32
}

// ---------------------------------------------------------------------------------------------------------------
// References

/// A cache symbol's marker in [`Ref::len`].
const CACHE: u32 = u32::MAX;

/// One symbol of an entropy-coded image: a literal (`len` 0, `v` the ARGB pixel), a cache index (`len`
/// [`CACHE`], `v` the key) or a back-reference (`len` pixels, `v` its distance code).
#[derive(Clone, Copy, Debug)]
struct Ref {
    len: u32,
    v: u32,
}

impl Ref {
    fn pixels(&self) -> usize {
        match self.len {
            0 | CACHE => 1,
            n => n as usize,
        }
    }
}

/// How references are found.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LzCfg {
    /// Hash-chain candidates tried per pixel (0: only the pixel to the left and the one above).
    depth: u32,
    /// The farthest distance tried, in pixels.
    window: usize,
    /// No back-references at all.
    off: bool,
    /// Lazy matching (greedy otherwise).
    lazy: bool,
    /// Cost-model parses after the greedy one.
    passes: u32,
    /// Every length up to this is tried in a parse (and the longest).
    k: usize,
    /// A match at least this long is taken without a parse inside it.
    skip: usize,
    /// Cache sizes tried (none when 0; up to this many bits otherwise).
    cache: u32,
}

impl LzCfg {
    pub(crate) fn for_effort(e: u8, xs: usize) -> LzCfg {
        let w = |s: u32| (xs << s).clamp(1 << 12, MAX_DIST);
        match e {
            0 => {
                LzCfg { off: false, depth: 8, window: xs.max(1) << 4, lazy: false, passes: 0, k: 0, skip: 0, cache: 0 }
            }
            1 => LzCfg { off: false, depth: 8, window: w(4), lazy: false, passes: 0, k: 0, skip: 0, cache: 10 },
            2 => LzCfg { off: false, depth: 16, window: w(4), lazy: false, passes: 0, k: 0, skip: 0, cache: 10 },
            3 => LzCfg { off: false, depth: 24, window: w(6), lazy: true, passes: 0, k: 0, skip: 0, cache: 10 },
            4 => LzCfg { off: false, depth: 32, window: w(6), lazy: true, passes: 0, k: 0, skip: 0, cache: 10 },
            5 => LzCfg { off: false, depth: 40, window: w(8), lazy: true, passes: 1, k: 16, skip: 512, cache: 10 },
            6 => LzCfg { off: false, depth: 64, window: w(8), lazy: true, passes: 1, k: 24, skip: 512, cache: 10 },
            7 => {
                LzCfg { off: false, depth: 128, window: MAX_DIST, lazy: true, passes: 2, k: 32, skip: 1024, cache: 10 }
            }
            8 => {
                LzCfg { off: false, depth: 256, window: MAX_DIST, lazy: true, passes: 2, k: 48, skip: 2048, cache: 10 }
            }
            _ => {
                LzCfg { off: false, depth: 1024, window: MAX_DIST, lazy: true, passes: 2, k: 64, skip: 4096, cache: 10 }
            }
        }
    }

    /// Settings for a transform's small sub-image.
    fn sub(e: u8) -> LzCfg {
        LzCfg {
            off: false,
            depth: if e == 0 { 0 } else { 32 },
            window: MAX_DIST,
            lazy: e >= 3,
            passes: 0,
            k: 0,
            skip: 0,
            cache: 10,
        }
    }
}

/// A vector of `n` copies of `v`, or a limit error.
fn alloc<T: Clone>(n: usize, v: T) -> Result<Vec<T>, ImagingError> {
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
    out.resize(n, v);
    Ok(out)
}

/// The best match at each pixel: (distance, length), length 0 for none.
struct Matches {
    dist: Vec<u32>,
    len: Vec<u16>,
}

const HASH_BITS: u32 = 18;

#[inline(always)]
fn pair_hash(a: u32, b: u32) -> usize {
    let h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77).rotate_left(13);
    (h.wrapping_mul(0xC2B2_AE3D) >> (32 - HASH_BITS)) as usize
}

/// How many pixels from `a` and `b` on are equal (at most `max`).
#[inline(always)]
fn match_len(px: &[u32], a: usize, b: usize, max: usize) -> usize {
    let mut n = 0;
    while n < max && px[a + n] == px[b + n] {
        n += 1;
    }
    n
}

/// A rough cost of a distance code, for choosing between matches of the same length.
fn dist_cost(code: u32) -> u32 {
    let (s, e, _) = prefix(code);
    e * 2 + s / 4
}

/// Finds the best match at every pixel (or, with `every` false, leaves that to [`find_at`]).
struct Finder<'a> {
    px: &'a [u32],
    xs: usize,
    cfg: LzCfg,
    head: Vec<i32>,
    prev: Vec<i32>,
    lut: [[u8; 17]; 8],
}

impl<'a> Finder<'a> {
    fn new(px: &'a [u32], xs: usize, cfg: LzCfg) -> Result<Finder<'a>, ImagingError> {
        let n = px.len();
        let mut f = Finder {
            px,
            xs,
            cfg,
            head: if cfg.depth > 0 { alloc(1 << HASH_BITS, -1i32)? } else { Vec::new() },
            prev: if cfg.depth > 0 { alloc(n, -1i32)? } else { Vec::new() },
            lut: plane_lut(),
        };
        if cfg.depth > 0 && n >= 2 {
            for i in 0..n - 1 {
                let h = pair_hash(px[i], px[i + 1]);
                f.prev[i] = f.head[h];
                f.head[h] = i as i32;
            }
        }
        Ok(f)
    }

    /// The best (distance, length) at pixel `i`: the longest match, the cheapest distance among equals.
    fn find(&self, i: usize) -> (usize, usize) {
        self.find_from(i, (0, 0))
    }

    /// [`Finder::find`], knowing that the match `prev` (distance, length) was found at pixel `i - 1`.
    fn find_from(&self, i: usize, prev: (usize, usize)) -> (usize, usize) {
        let px = self.px;
        let n = px.len();
        let max = (n - i).min(MAX_LEN);
        if max < 2 || self.cfg.off {
            return (0, 0);
        }
        let (mut bd, mut bl, mut bc) = (0usize, 0usize, u32::MAX);
        let consider = |d: usize, l: usize, bd: &mut usize, bl: &mut usize, bc: &mut u32| {
            if l < 2 || l < *bl {
                return;
            }
            let c = dist_cost(dist_code(d, self.xs, &self.lut));
            if l > *bl || c < *bc {
                *bd = d;
                *bl = l;
                *bc = c;
            }
        };
        // the match at the pixel before, one shorter, extended
        let known = |d: usize| if prev.0 == d && prev.1 > 1 { (prev.1 - 1).min(max) } else { 0 };
        let ext = |d: usize| {
            let k = known(d);
            k + match_len(px, i - d + k, i + k, max - k)
        };
        if prev.1 > 2 && prev.0 != 1 && prev.0 != self.xs && prev.0 <= i {
            consider(prev.0, ext(prev.0), &mut bd, &mut bl, &mut bc);
        }
        if i >= 1 {
            consider(1, ext(1), &mut bd, &mut bl, &mut bc);
        }
        if i >= self.xs && self.xs > 1 {
            consider(self.xs, ext(self.xs), &mut bd, &mut bl, &mut bc);
        }
        if self.cfg.depth > 0 && bl < max {
            let mut c = self.prev[i];
            let mut tries = self.cfg.depth;
            let good = if self.cfg.depth >= 1024 {
                MAX_LEN
            } else if self.cfg.depth >= 128 {
                256
            } else {
                64
            };
            while c >= 0 && tries > 0 && bl < good {
                let j = c as usize;
                let d = i - j;
                if d > self.cfg.window {
                    break;
                }
                tries -= 1;
                if d != 1 && d != self.xs && d != prev.0 && (bl == 0 || (bl < max && px[j + bl] == px[i + bl])) {
                    let l = match_len(px, j, i, max);
                    consider(d, l, &mut bd, &mut bl, &mut bc);
                }
                c = self.prev[j];
            }
        }
        (bd, bl)
    }

    /// A finder over the same pixels without the hash chains (set them yourself).
    fn clone_shallow(&self) -> Finder<'a> {
        Finder { px: self.px, xs: self.xs, cfg: self.cfg, head: Vec::new(), prev: Vec::new(), lut: self.lut }
    }

    /// The best match at every pixel, in fixed spans (each starting without a hint, so the result does not
    /// depend on the thread count).
    fn all(&self, runner: &Runner) -> Result<Matches, ImagingError> {
        const SPAN: usize = 1 << 16;
        let n = self.px.len();
        let parts = runner.items(n.div_ceil(SPAN), |k| {
            let (a, b) = (k * SPAN, ((k + 1) * SPAN).min(n));
            let mut out = Vec::with_capacity(b - a);
            let mut prev = (0, 0);
            for i in a..b {
                let (d, l) = self.find_from(i, prev);
                prev = (d, l);
                out.push((d as u32, l as u16));
            }
            Ok(out)
        })?;
        let mut m = Matches { dist: Vec::new(), len: Vec::new() };
        m.dist.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
        m.len.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
        for p in parts {
            for (d, l) in p {
                m.dist.push(d);
                m.len.push(l);
            }
        }
        Ok(m)
    }
}

/// Greedy (or lazy) references.
fn greedy(f: &Finder, find: impl Fn(usize) -> (usize, usize), refs: &mut Vec<Ref>) {
    let px = f.px;
    let n = px.len();
    refs.clear();
    let mut i = 0;
    let mut pending: Option<(usize, usize)> = None;
    while i < n {
        let (d, l) = match pending.take() {
            Some(m) => m,
            None => find(i),
        };
        if l >= 3 || (l == 2 && d == 1) {
            if f.cfg.lazy && l < 32 && i + 1 < n {
                let (d2, l2) = find(i + 1);
                if l2 > l + 1 && l2 >= 3 {
                    refs.push(Ref { len: 0, v: px[i] });
                    i += 1;
                    pending = Some((d2, l2));
                    continue;
                }
            }
            refs.push(Ref { len: l as u32, v: dist_code(d, f.xs, &f.lut) });
            i += l;
        } else {
            refs.push(Ref { len: 0, v: px[i] });
            i += 1;
        }
    }
}

#[inline(always)]
fn cache_key(p: u32, bits: u32) -> u32 {
    p.wrapping_mul(HASH) >> (32 - bits)
}

/// Turns literals found in a `bits`-bit colour cache into cache symbols (and cache symbols back into literals with
/// `bits` 0).
fn apply_cache(refs: &mut [Ref], px: &[u32], bits: u32) {
    let mut cache = vec![0u32; if bits > 0 { 1 << bits } else { 0 }];
    let mut p = 0;
    for r in refs.iter_mut() {
        match r.len {
            0 | CACHE => {
                let v = px[p];
                if bits > 0 {
                    let k = cache_key(v, bits);
                    *r = if cache[k as usize] == v { Ref { len: CACHE, v: k } } else { Ref { len: 0, v } };
                    cache[k as usize] = v;
                } else {
                    *r = Ref { len: 0, v };
                }
                p += 1;
            }
            n => {
                if bits > 0 {
                    for &v in &px[p..p + n as usize] {
                        cache[cache_key(v, bits) as usize] = v;
                    }
                }
                p += n as usize;
            }
        }
    }
}

/// The cache size (0 for none) that makes `refs` smallest under one group, up to `max` bits. On several threads
/// each size is counted on its own ([`cache_histo`], the same histograms); on one, all sizes in one pass.
fn choose_cache(refs: &[Ref], px: &[u32], max: u32, runner: &Runner) -> Result<(u32, f32), ImagingError> {
    if max == 0 {
        return Ok((0, cache_cost(refs, px, 0)));
    }
    let t = flog_table();
    if runner.threads() > 1 {
        #[cfg(test)]
        CACHE_BY_SIZE.with(|n| n.set(n.get() + 1));
        let costs = runner.items(max as usize + 1, |b| Ok(cache_histo(refs, px, b as u32).est(t)))?;
        let mut best = (f32::INFINITY, 0);
        for (b, &c) in costs.iter().enumerate() {
            if c < best.0 {
                best = (c, b as u32);
            }
        }
        return Ok((best.1, best.0));
    }
    // the symbols no cache changes, counted once
    let mut base = Histo::new(0);
    for r in refs {
        if r.len != 0 && r.len != CACHE {
            base.add(r);
        }
    }
    let mut caches: Vec<Vec<u32>> = (1..=max).map(|b| vec![0u32; 1 << b]).collect();
    let mut hists: Vec<Histo> = (0..=max)
        .map(|b| {
            let mut h = Histo::new(b);
            h.g[LITERALS..LITERALS + LENGTH_CODES].copy_from_slice(&base.g[LITERALS..LITERALS + LENGTH_CODES]);
            h.d.copy_from_slice(&base.d);
            h
        })
        .collect();
    let mut p = 0;
    for r in refs {
        match r.len {
            0 | CACHE => {
                let v = px[p];
                let lit = Ref { len: 0, v };
                hists[0].add(&lit);
                for b in 1..=max {
                    let c = &mut caches[b as usize - 1];
                    let k = cache_key(v, b) as usize;
                    if c[k] == v {
                        hists[b as usize].g[LITERALS + LENGTH_CODES + k] += 1;
                    } else {
                        hists[b as usize].add(&lit);
                        c[k] = v;
                    }
                }
                p += 1;
            }
            n => {
                for &v in &px[p..p + n as usize] {
                    for b in 1..=max {
                        caches[b as usize - 1][cache_key(v, b) as usize] = v;
                    }
                }
                p += n as usize;
            }
        }
    }
    let mut best = (f32::INFINITY, 0);
    for (b, h) in hists.iter().enumerate() {
        let c = h.est(t);
        if c < best.0 {
            best = (c, b as u32);
        }
    }
    Ok((best.1, best.0))
}

#[cfg(test)]
thread_local! {
    /// How many cache choices counted each size on its own.
    pub(crate) static CACHE_BY_SIZE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many images wrote their symbols in pieces on threads.
    pub(crate) static SYMBOLS_IN_PIECES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The histogram of `refs` with a `b`-bit cache (0 for none), counted as [`choose_cache`] counts all sizes at once:
/// the symbols no cache changes, then each literal as a cache hit or a literal.
fn cache_histo(refs: &[Ref], px: &[u32], b: u32) -> Histo {
    let mut h = Histo::new(b);
    let mut cache = vec![0u32; if b > 0 { 1 << b } else { 0 }];
    let mut p = 0;
    for r in refs {
        match r.len {
            0 | CACHE => {
                let v = px[p];
                if b > 0 {
                    let k = cache_key(v, b) as usize;
                    if cache[k] == v {
                        h.g[LITERALS + LENGTH_CODES + k] += 1;
                    } else {
                        h.add(&Ref { len: 0, v });
                        cache[k] = v;
                    }
                } else {
                    h.add(&Ref { len: 0, v });
                }
                p += 1;
            }
            n => {
                h.add(r);
                if b > 0 {
                    for &v in &px[p..p + n as usize] {
                        cache[cache_key(v, b) as usize] = v;
                    }
                }
                p += n as usize;
            }
        }
    }
    h
}

/// The estimated bits of `refs` under one group with a `bits`-bit cache.
fn cache_cost(refs: &[Ref], px: &[u32], bits: u32) -> f32 {
    let mut r = refs.to_vec();
    apply_cache(&mut r, px, bits);
    let mut h = Histo::new(bits);
    for x in &r {
        h.add(x);
    }
    h.est(flog_table())
}

/// Per-symbol costs from a histogram, for the parse.
struct CostModel {
    lit: [Vec<f32>; 4],
    len: Vec<f32>,
    dist: Vec<f32>,
    cache: Vec<f32>,
}

fn costs_of(h: &[u32]) -> Vec<f32> {
    let n: u64 = h.iter().map(|&v| v as u64).sum();
    let ln = (n.max(1) as f32).log2();
    h.iter().map(|&f| if f > 0 { ln - (f as f32).log2() } else { ln + 3.0 }).collect()
}

impl CostModel {
    fn new(h: &Histo, cache_bits: u32) -> CostModel {
        let g = costs_of(&h.g);
        let lens = &g[LITERALS..LITERALS + LENGTH_CODES];
        let len = (0..=MAX_LEN as u32)
            .map(|l| {
                if l == 0 {
                    return 0.0;
                }
                let (s, e, _) = prefix(l);
                lens[s as usize] + e as f32
            })
            .collect();
        CostModel {
            lit: [g[..256].to_vec(), costs_of(&h.r), costs_of(&h.b), costs_of(&h.a)],
            len,
            dist: costs_of(&h.d),
            cache: if cache_bits > 0 { g[LITERALS + LENGTH_CODES..].to_vec() } else { Vec::new() },
        }
    }

    #[inline(always)]
    fn literal(&self, p: u32) -> f32 {
        self.lit[0][((p >> 8) & 0xFF) as usize]
            + self.lit[1][((p >> 16) & 0xFF) as usize]
            + self.lit[2][(p & 0xFF) as usize]
            + self.lit[3][(p >> 24) as usize]
    }

    #[inline(always)]
    fn distance(&self, code: u32) -> f32 {
        let (s, e, _) = prefix(code);
        self.dist[s as usize] + e as f32
    }
}

/// A cost-model parse: the cheapest references under `cm`, given the best match at each pixel.
fn parse(
    px: &[u32],
    xs: usize,
    m: &Matches,
    cm: &CostModel,
    cache_bits: u32,
    cfg: &LzCfg,
    refs: &mut Vec<Ref>,
) -> Result<(), ImagingError> {
    let n = px.len();
    let lut = plane_lut();
    let mut cost = alloc(n + 1, f32::INFINITY)?;
    // how each pixel was reached: length 0 for a literal or cache symbol, and the distance of a match
    let mut how_len = alloc(n + 1, 0u16)?;
    let mut how_dist = alloc(n + 1, 0u32)?;
    let mut cache = vec![0u32; if cache_bits > 0 { 1 << cache_bits } else { 0 }];
    cost[0] = 0.0;
    let mut i = 0;
    // runs of equal pixels to the left and above, which the match finder may not report at full length
    while i < n {
        let c = cost[i];
        let p = px[i];
        let lc = if cache_bits > 0 {
            let k = cache_key(p, cache_bits) as usize;
            let hit = cache[k] == p;
            cache[k] = p;
            if hit {
                cm.cache[k]
            } else {
                cm.literal(p)
            }
        } else {
            cm.literal(p)
        };
        if c + lc < cost[i + 1] {
            cost[i + 1] = c + lc;
            how_len[i + 1] = 0;
        }
        let (d, l) = (m.dist[i] as usize, m.len[i] as usize);
        if l >= 2 {
            let code = dist_code(d, xs, &lut);
            let dc = cm.distance(code);
            if l >= cfg.skip {
                // a long match: take it whole
                let t = c + dc + cm.len[l];
                if t < cost[i + l] {
                    cost[i + l] = t;
                    how_len[i + l] = l as u16;
                    how_dist[i + l] = d as u32;
                }
                if cache_bits > 0 {
                    for &v in &px[i + 1..i + l] {
                        cache[cache_key(v, cache_bits) as usize] = v;
                    }
                }
                i += l;
                continue;
            }
            let top = l.min(cfg.k);
            for k in 2..=top {
                let t = c + dc + cm.len[k];
                if t < cost[i + k] {
                    cost[i + k] = t;
                    how_len[i + k] = k as u16;
                    how_dist[i + k] = d as u32;
                }
            }
            if l > top {
                let t = c + dc + cm.len[l];
                if t < cost[i + l] {
                    cost[i + l] = t;
                    how_len[i + l] = l as u16;
                    how_dist[i + l] = d as u32;
                }
            }
        }
        i += 1;
    }
    // walk back from the end
    refs.clear();
    let mut i = n;
    while i > 0 {
        let l = how_len[i] as usize;
        if l == 0 || cost[i].is_infinite() {
            refs.push(Ref { len: 0, v: px[i - 1] });
            i -= 1;
        } else {
            refs.push(Ref { len: l as u32, v: dist_code(how_dist[i] as usize, xs, &lut) });
            i -= l;
        }
    }
    refs.reverse();
    Ok(())
}

/// References for `px` (`xs` per row), with the colour cache chosen; returns the cache bits.
fn references(
    px: &[u32],
    xs: usize,
    cfg: &LzCfg,
    force_cache: Option<u8>,
    refs: &mut Vec<Ref>,
    runner: &Runner,
) -> Result<u32, ImagingError> {
    let choose = |refs: &[Ref]| -> Result<u32, ImagingError> {
        Ok(match force_cache {
            Some(b) => b.min(11) as u32,
            None => choose_cache(refs, px, cfg.cache, runner)?.0,
        })
    };
    refs.clear();
    refs.extend(px.iter().map(|&v| Ref { len: 0, v }));
    if cfg.off {
        let bits = choose(refs)?;
        apply_cache(refs, px, bits);
        return Ok(bits);
    }
    // the hash-chain matches first (they set the cache size the others are compared at), then literals only and
    // runs (the pixel to the left or above): the cheapest is kept
    let f = Finder::new(px, xs, *cfg)?;
    let m = if cfg.passes > 0 && px.len() > 1 { Some(f.all(runner)?) } else { None };
    let mut alt = Vec::new();
    match &m {
        Some(m) => greedy(&f, |i| (m.dist[i] as usize, m.len[i] as usize), &mut alt),
        None => greedy(&f, |i| f.find(i), &mut alt),
    }
    let bits = choose(&alt)?;
    // literals only, the matches, and runs (the pixel to the left or above), compared in that order
    let mut runs = Vec::new();
    if cfg.depth > 0 {
        let rf = Finder { cfg: LzCfg { depth: 0, ..*cfg }, ..f.clone_shallow() };
        greedy(&rf, |i| rf.find(i), &mut runs);
    }
    let sets: [&[Ref]; 3] = [refs, &alt, &runs];
    let n = if cfg.depth > 0 { 3 } else { 2 };
    let costs = runner.items(n, |k| Ok(cache_cost(sets[k], px, bits)))?;
    let mut cost = costs[0];
    if costs[1] < cost {
        cost = costs[1];
        std::mem::swap(refs, &mut alt);
    }
    if n == 3 && costs[2] < cost {
        cost = costs[2];
        std::mem::swap(refs, &mut runs);
    }
    drop(f);
    if let Some(m) = m {
        for _ in 0..cfg.passes {
            apply_cache(refs, px, bits);
            let mut h = Histo::new(bits);
            for r in refs.iter() {
                h.add(r);
            }
            let cm = CostModel::new(&h, bits);
            parse(px, xs, &m, &cm, bits, cfg, &mut alt)?;
            let c = cache_cost(&alt, px, bits);
            if c < cost {
                cost = c;
                std::mem::swap(refs, &mut alt);
            } else {
                break;
            }
        }
    }
    let bits = choose(refs)?;
    apply_cache(refs, px, bits);
    Ok(bits)
}

// ---------------------------------------------------------------------------------------------------------------
// The meta prefix-code image

/// Blocks of the meta prefix image: `1 << bits` pixels, made larger until there are at most [`MAX_TILES`].
fn histo_bits(method: u8, palette: bool, w: usize, h: usize) -> u32 {
    let mut b = (if palette { 9i32 } else { 7 } - method as i32).clamp(2, 9) as u32;
    while b < 9 && w.div_ceil(1 << b) * h.div_ceil(1 << b) > MAX_TILES {
        b += 1;
    }
    b
}

/// The histogram of each block's symbols (by the block of each symbol's first pixel).
fn tile_histos(refs: &[Ref], xs: usize, bits: u32, tw: usize, nt: usize, cache_bits: u32) -> Vec<Histo> {
    let mut hs: Vec<Histo> = (0..nt).map(|_| Histo::new(cache_bits)).collect();
    let mut p = 0;
    for r in refs {
        let (x, y) = (p % xs, p / xs);
        hs[(y >> bits) * tw + (x >> bits)].add(r);
        p += r.pixels();
    }
    hs
}

/// A small deterministic random number generator for the cluster search.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

/// Groups the blocks' histograms into clusters; returns each block's cluster and the clusters' histograms.
fn cluster(tiles: &[Histo], effort: u8) -> (Vec<u16>, Vec<Histo>) {
    let t = flog_table();
    let mut tmp = Vec::new();
    // every non-empty block starts as its own cluster
    let mut cl: Vec<Histo> = Vec::new();
    let mut cost: Vec<f32> = Vec::new();
    let mut of: Vec<usize> = vec![usize::MAX; tiles.len()];
    for (i, h) in tiles.iter().enumerate() {
        if h.total() > 0 {
            of[i] = cl.len();
            cost.push(h.est(t));
            cl.push(h.clone());
        }
    }
    if cl.is_empty() {
        return (vec![0; tiles.len()], vec![tiles[0].clone()]);
    }
    let mut alive: Vec<bool> = vec![true; cl.len()];
    let mut redirect: Vec<usize> = (0..cl.len()).collect();
    let merge = |a: usize, b: usize, cl: &mut Vec<Histo>, alive: &mut Vec<bool>, redirect: &mut Vec<usize>| {
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        let (x, y) = cl.split_at_mut(hi);
        x[lo].merge(&y[0]);
        alive[hi] = false;
        redirect[hi] = lo;
    };
    // 1. blocks of similar entropy, in bins, merged where that pays
    let count = |alive: &[bool]| alive.iter().filter(|&&a| a).count();
    if count(&alive) > 64 {
        let per: Vec<[f32; 3]> = cl
            .iter()
            .map(|h| {
                let n = h.total().max(1) as f32;
                [shannon(t, &h.g) / n, shannon(t, &h.r) / n, shannon(t, &h.b) / n]
            })
            .collect();
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &per {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let q = |v: f32, k: usize| {
            let span = hi[k] - lo[k];
            if span <= 0.0 {
                0
            } else {
                (((v - lo[k]) / span) * 4.0).min(3.0) as usize
            }
        };
        let mut bin_of: Vec<usize> = vec![usize::MAX; 64];
        for i in 0..cl.len() {
            let bin = q(per[i][0], 0) * 16 + q(per[i][1], 1) * 4 + q(per[i][2], 2);
            let j = bin_of[bin];
            if j == usize::MAX {
                bin_of[bin] = i;
                continue;
            }
            let c = est_pair(t, &cl[j], &cl[i], &mut tmp);
            if c <= cost[j] + cost[i] {
                merge(j, i, &mut cl, &mut alive, &mut redirect);
                cost[j] = c;
            } else {
                bin_of[bin] = i;
            }
        }
    }
    // 2. the best of a few random pairs while there are many clusters (merged anyway after a while)
    let mut rng = Lcg(1);
    let cap = if effort >= 7 { 128 } else { 64 };
    let mut tries = 0usize;
    let mut ids: Vec<usize> = (0..cl.len()).filter(|&i| alive[i]).collect();
    while ids.len() > cap {
        tries += 1;
        let mut best = (f32::NEG_INFINITY, 0, 0, 0.0);
        for _ in 0..8 {
            let (a, b) = (rng.below(ids.len()), rng.below(ids.len()));
            if a == b {
                continue;
            }
            let c = est_pair(t, &cl[ids[a]], &cl[ids[b]], &mut tmp);
            let g = cost[ids[a]] + cost[ids[b]] - c;
            if g > best.0 {
                best = (g, a, b, c);
            }
        }
        if best.0 == f32::NEG_INFINITY || (best.0 < 0.0 && tries < 2 * cl.len()) {
            continue;
        }
        let (_, a, b, c) = best;
        let (x, y) = (ids[a], ids[b]);
        merge(x, y, &mut cl, &mut alive, &mut redirect);
        cost[x.min(y)] = c;
        ids.swap_remove(if x < y { b } else { a });
    }
    // 3. the best pair while merging pays (and there are too many clusters to write)
    let ids: Vec<usize> = (0..cl.len()).filter(|&i| alive[i]).collect();
    let k = ids.len();
    let mut gain = vec![f32::NEG_INFINITY; k * k];
    for x in 0..k {
        for y in x + 1..k {
            gain[x * k + y] = cost[ids[x]] + cost[ids[y]] - est_pair(t, &cl[ids[x]], &cl[ids[y]], &mut tmp);
        }
    }
    let mut live = vec![true; k];
    let mut left = k;
    loop {
        let mut best = (f32::NEG_INFINITY, 0, 0);
        for x in 0..k {
            if !live[x] {
                continue;
            }
            for y in x + 1..k {
                if live[y] && gain[x * k + y] > best.0 {
                    best = (gain[x * k + y], x, y);
                }
            }
        }
        if best.0 <= 0.0 && left <= MAX_GROUPS {
            break;
        }
        if best.0 == f32::NEG_INFINITY {
            break;
        }
        let (_, x, y) = best;
        let (a, b) = (ids[x], ids[y]);
        let c = cost[a] + cost[b] - best.0;
        merge(a, b, &mut cl, &mut alive, &mut redirect);
        cost[a.min(b)] = c;
        live[y] = false;
        left -= 1;
        for (z, &lz) in live.iter().enumerate() {
            if lz && z != x {
                let (p, q) = if z < x { (z, x) } else { (x, z) };
                gain[p * k + q] = cost[ids[p]] + cost[ids[q]] - est_pair(t, &cl[ids[p]], &cl[ids[q]], &mut tmp);
            }
        }
    }
    let root = |mut i: usize, redirect: &[usize]| {
        while redirect[i] != i {
            i = redirect[i];
        }
        i
    };
    let groups: Vec<usize> = (0..cl.len()).filter(|&i| alive[i]).collect();
    let mut index = vec![0u16; cl.len()];
    for (g, &i) in groups.iter().enumerate() {
        index[i] = g as u16;
    }
    let mut assign: Vec<u16> = vec![u16::MAX; tiles.len()];
    for (b, &o) in of.iter().enumerate() {
        if o != usize::MAX {
            assign[b] = index[root(o, &redirect)];
        }
    }
    // 4. each block to the cluster it costs least in
    if groups.len() > 1 && effort >= 5 {
        let cls: Vec<&Histo> = groups.iter().map(|&i| &cl[i]).collect();
        let totals: Vec<[u32; 5]> = cls.iter().map(|c| c.parts().map(|p| p.iter().sum())).collect();
        let mut sp = Sparse::default();
        for (b, h) in tiles.iter().enumerate() {
            if h.total() == 0 {
                continue;
            }
            sp.fill(h);
            let mut best = (f32::INFINITY, assign[b]);
            for (g, c) in cls.iter().enumerate() {
                let d = add_cost(t, c, &totals[g], &sp);
                if d < best.0 {
                    best = (d, g as u16);
                }
            }
            assign[b] = best.1;
        }
    }
    // empty blocks follow the block before them
    let mut last = 0u16;
    for a in assign.iter_mut() {
        if *a == u16::MAX {
            *a = last;
        } else {
            last = *a;
        }
    }
    // the clusters' histograms from the blocks, numbered in order of first use
    let mut num = vec![u16::MAX; groups.len()];
    let mut n = 0u16;
    for a in assign.iter_mut() {
        if num[*a as usize] == u16::MAX {
            num[*a as usize] = n;
            n += 1;
        }
        *a = num[*a as usize];
    }
    let mut empty = tiles[0].clone();
    empty.clear();
    let mut out: Vec<Histo> = vec![empty; n as usize];
    for (b, h) in tiles.iter().enumerate() {
        out[assign[b] as usize].merge(h);
    }
    (assign, out)
}

/// A histogram's non-zero counts.
#[derive(Default)]
struct Sparse {
    parts: [Vec<(u16, u32)>; 5],
    n: [u32; 5],
}

impl Sparse {
    fn fill(&mut self, h: &Histo) {
        for (k, p) in h.parts().iter().enumerate() {
            self.parts[k].clear();
            self.n[k] = 0;
            for (i, &f) in p.iter().enumerate() {
                if f > 0 {
                    self.parts[k].push((i as u16, f));
                    self.n[k] += f;
                }
            }
        }
    }
}

/// The Shannon bits that adding `h` to `c` (whose totals are `cn`) adds.
fn add_cost(t: &[f32], c: &Histo, cn: &[u32; 5], h: &Sparse) -> f32 {
    let mut s = 0.0;
    for (k, x) in c.parts().iter().enumerate() {
        let mut d = 0.0;
        for &(i, b) in &h.parts[k] {
            let a = x[i as usize];
            d += flog(t, a + b) - flog(t, a);
        }
        s += flog(t, cn[k] + h.n[k]) - flog(t, cn[k]) - d;
    }
    s
}

// ---------------------------------------------------------------------------------------------------------------
// Entropy-coded images

/// What an entropy-coded image was written with.
#[derive(Clone, Copy, Debug, Default)]
struct ImgStats {
    cache_bits: u32,
    entropy_bits: u32,
    groups: u32,
    literals: u64,
    backrefs: u64,
    short_distances: u64,
    cache_hits: u64,
    simple_codes: u32,
}

/// How to write one entropy-coded image.
#[derive(Clone, Copy, Debug)]
struct ImgCfg {
    lz: LzCfg,
    /// The meta prefix image's block bits (main images only; `None` for one group).
    meta: Option<u32>,
    effort: u8,
    force_cache: Option<u8>,
    /// Write the meta image even when one group would be smaller.
    force_meta: bool,
}

/// A meta prefix image ready to write: its block bits, the image itself, each block's group, the groups' codes
/// and histograms.
type Chosen = (u32, BitW, Vec<u16>, Vec<GroupCodes>, Vec<Histo>);

/// The codes of one group.
struct GroupCodes {
    c: [Code; 5],
}

fn group_codes(h: &Histo, coder: &mut Coder) -> GroupCodes {
    GroupCodes { c: [coder.code(&h.g), coder.code(&h.r), coder.code(&h.b), coder.code(&h.a), coder.code(&h.d)] }
}

fn group_bits(g: &GroupCodes, h: &Histo) -> u64 {
    g.c.iter().zip(h.parts()).map(|(c, p)| c.header as u64 + data_bits(c, p)).sum::<u64>() + h.extra_bits()
}

/// Writes the entropy-coded image `px` (`xs` per row) after its transforms: the cache size, the meta prefix image
/// (when `main`), the codes and the pixels.
fn entropy_image(
    bw: &mut BitW,
    px: &[u32],
    xs: usize,
    main: bool,
    cfg: &ImgCfg,
    coder: &mut Coder,
) -> Result<ImgStats, ImagingError> {
    let ys = px.len() / xs;
    let mut refs = Vec::new();
    let cache_bits = references(px, xs, &cfg.lz, cfg.force_cache, &mut refs, &coder.runner)?;
    let mut single = Histo::new(cache_bits);
    for r in &refs {
        single.add(r);
    }
    let one = group_codes(&single, coder);
    let one_bits = group_bits(&one, &single) + 1;
    // the meta prefix image, when it pays
    let mut chosen: Option<Chosen> = None;
    if let (true, Some(bits)) = (main, cfg.meta) {
        let (tw, th) = (xs.div_ceil(1 << bits), ys.div_ceil(1 << bits));
        let tiles = tile_histos(&refs, xs, bits, tw, tw * th, cache_bits);
        let (assign, groups) = cluster(&tiles, cfg.effort);
        if groups.len() > 1 || cfg.force_meta {
            let map: Vec<u32> = assign.iter().map(|&g| (g as u32) << 8).collect();
            let mut sub = BitW::new();
            let scfg = ImgCfg { lz: LzCfg::sub(cfg.effort), meta: None, force_cache: None, force_meta: false, ..*cfg };
            entropy_image(&mut sub, &map, tw, false, &scfg, coder)?;
            let codes: Vec<GroupCodes> = groups.iter().map(|h| group_codes(h, coder)).collect();
            let bits_all: u64 = 4 + sub.bits() + codes.iter().zip(&groups).map(|(c, h)| group_bits(c, h)).sum::<u64>();
            if bits_all < one_bits || cfg.force_meta {
                chosen = Some((bits, sub, assign, codes, groups));
            }
        }
    }
    let mut st = ImgStats { cache_bits, groups: 1, ..Default::default() };
    if cache_bits > 0 {
        bw.put(1, 1);
        bw.put(cache_bits, 4);
    } else {
        bw.put(0, 1);
    }
    let (codes, tw, mbits, assign) = match &chosen {
        Some((bits, sub, assign, codes, _)) => {
            bw.put(1, 1);
            bw.put(bits - 2, 3);
            bw.append(sub);
            st.entropy_bits = *bits;
            st.groups = codes.len() as u32;
            (&codes[..], xs.div_ceil(1 << bits), *bits, &assign[..])
        }
        None => {
            if main {
                bw.put(0, 1);
            }
            (std::slice::from_ref(&one), 1, 31, &[0u16][..])
        }
    };
    for g in codes {
        for c in &g.c {
            if matches!(c.form, Form::Simple { .. }) {
                st.simple_codes += 1;
            }
            write_code(bw, c);
        }
    }
    // the symbols: in pieces on several threads (each into its own writer, appended in order), else in one go
    let emit = |rs: &[Ref], mut p: usize, bw: &mut BitW, st: &mut ImgStats| {
        for r in rs {
            let (x, y) = (p % xs, p / xs);
            let g = if mbits == 31 { &codes[0] } else { &codes[assign[(y >> mbits) * tw + (x >> mbits)] as usize] };
            let [cg, cr, cb, ca, cd] = &g.c;
            match r.len {
                0 => {
                    let v = r.v;
                    let gs = ((v >> 8) & 0xFF) as usize;
                    let rs = ((v >> 16) & 0xFF) as usize;
                    let bs = (v & 0xFF) as usize;
                    let a = (v >> 24) as usize;
                    bw.put(cg.codes[gs] as u32, cg.lens[gs] as u32);
                    bw.put(cr.codes[rs] as u32, cr.lens[rs] as u32);
                    bw.put(cb.codes[bs] as u32, cb.lens[bs] as u32);
                    bw.put(ca.codes[a] as u32, ca.lens[a] as u32);
                    st.literals += 1;
                }
                CACHE => {
                    let s = LITERALS + LENGTH_CODES + r.v as usize;
                    bw.put(cg.codes[s] as u32, cg.lens[s] as u32);
                    st.cache_hits += 1;
                }
                len => {
                    let (s, e, ev) = prefix(len);
                    let s = LITERALS + s as usize;
                    bw.put(cg.codes[s] as u32, cg.lens[s] as u32);
                    bw.put(ev, e);
                    let (s, e, ev) = prefix(r.v);
                    bw.put(cd.codes[s as usize] as u32, cd.lens[s as usize] as u32);
                    bw.put(ev, e);
                    st.backrefs += 1;
                    if r.v <= 120 {
                        st.short_distances += 1;
                    }
                }
            }
            p += r.pixels();
        }
    };
    const PIECE: usize = 1 << 16;
    if coder.runner.threads() > 1 && refs.len() > 2 * PIECE {
        #[cfg(test)]
        SYMBOLS_IN_PIECES.with(|n| n.set(n.get() + 1));
        let mut starts = Vec::with_capacity(refs.len().div_ceil(PIECE));
        let mut p = 0;
        for (k, r) in refs.iter().enumerate() {
            if k.is_multiple_of(PIECE) {
                starts.push(p);
            }
            p += r.pixels();
        }
        let parts = coder.runner.items(starts.len(), |k| {
            let (mut b, mut s) = (BitW::new(), ImgStats::default());
            emit(&refs[k * PIECE..((k + 1) * PIECE).min(refs.len())], starts[k], &mut b, &mut s);
            Ok((b, s))
        })?;
        for (b, s) in parts {
            bw.append(&b);
            st.literals += s.literals;
            st.cache_hits += s.cache_hits;
            st.backrefs += s.backrefs;
            st.short_distances += s.short_distances;
        }
    } else {
        emit(&refs, 0, bw, &mut st);
    }
    Ok(st)
}

// ---------------------------------------------------------------------------------------------------------------
// Transforms

/// Subtracts the bytes of `b` from those of `a`, each on its own (wrapping).
#[inline(always)]
fn sub(a: u32, b: u32) -> u32 {
    let ag = 0x00FF_00FFu32.wrapping_add(a & 0xFF00_FF00).wrapping_sub(b & 0xFF00_FF00);
    let rb = 0xFF00_FF00u32.wrapping_add(a & 0x00FF_00FF).wrapping_sub(b & 0x00FF_00FF);
    (ag & 0xFF00_FF00) | (rb & 0x00FF_00FF)
}

/// Subtract green on one pixel.
#[inline(always)]
fn sub_green(p: u32) -> u32 {
    let g = (p >> 8) & 0xFF;
    (p & 0xFF00_FF00) | ((p & 0x00FF_00FF).wrapping_sub((g << 16) | g).wrapping_add(0x0100_0100) & 0x00FF_00FF)
}

/// What predicts pixel `i` (at `x`, `y`) of `px` (`w` per row) under `mode`, as the decoder sees it.
#[inline(always)]
fn predict_at(px: &[u32], w: usize, i: usize, x: usize, y: usize, mode: u8) -> u32 {
    if y == 0 {
        if x == 0 {
            0xFF00_0000
        } else {
            px[i - 1]
        }
    } else if x == 0 {
        px[i - w]
    } else {
        predict_any(mode, px[i - 1], px[i - w], px[i - w - 1], px[i - w + 1])
    }
}

/// The residual of pixel `p` against `pred`; for a pixel with alpha 0 (unless `exact`), the colour that makes the
/// red, green and blue residuals zero.
#[inline(always)]
fn residual(p: u32, pred: u32, exact: bool) -> u32 {
    if !exact && p >> 24 == 0 {
        sub(p & 0xFF00_0000, pred & 0xFF00_0000)
    } else {
        sub(p, pred)
    }
}

/// Bits that adding `h` (`nh` counts) to `acc` (`na` counts) adds.
#[inline(always)]
fn combined(t: &[f32], acc: &[u32; 256], na: u32, h: &[u32; 256], nh: u32) -> f32 {
    let mut d = 0.0;
    for (&a, &b) in acc.iter().zip(h.iter()) {
        if b > 0 {
            d += flog(t, a + b) - flog(t, a);
        }
    }
    flog(t, na + nh) - flog(t, na) - d
}

/// Tile rows analysed together (each band on its own, so the result does not depend on the thread count).
const BAND: usize = 8;

/// The predictor mode of each `1 << bits` block of `px` (`w` x `h`), chosen from `modes`.
fn choose_modes(
    px: &[u32],
    w: usize,
    h: usize,
    bits: u32,
    modes: &[u8],
    exact: bool,
    runner: &Runner,
) -> Result<Vec<u8>, ImagingError> {
    let (bw, bh) = (w.div_ceil(1 << bits), h.div_ceil(1 << bits));
    if modes.len() == 1 {
        return Ok(vec![modes[0]; bw * bh]);
    }
    let t = flog_table();
    let bands = runner.items(bh.div_ceil(BAND), |band| {
        let mut out = Vec::with_capacity(bw * BAND);
        let mut acc = [[0u32; 256]; 4];
        let mut na = 0u32;
        let mut hist = vec![[[0u32; 256]; 4]; modes.len()];
        for ty in band * BAND..((band + 1) * BAND).min(bh) {
            for tx in 0..bw {
                for hm in hist.iter_mut() {
                    for c in hm.iter_mut() {
                        c.fill(0);
                    }
                }
                let (x0, y0) = (tx << bits, ty << bits);
                let (x1, y1) = ((x0 + (1 << bits)).min(w), (y0 + (1 << bits)).min(h));
                let mut n = 0u32;
                for y in y0.max(1)..y1 {
                    for x in x0.max(1)..x1 {
                        let i = y * w + x;
                        let (l, tp, tl, tr) = (px[i - 1], px[i - w], px[i - w - 1], px[i - w + 1]);
                        for (k, &m) in modes.iter().enumerate() {
                            let r = residual(px[i], predict_any(m, l, tp, tl, tr), exact);
                            let hm = &mut hist[k];
                            hm[0][(r >> 24) as usize] += 1;
                            hm[1][((r >> 16) & 0xFF) as usize] += 1;
                            hm[2][((r >> 8) & 0xFF) as usize] += 1;
                            hm[3][(r & 0xFF) as usize] += 1;
                        }
                        n += 1;
                    }
                }
                let mut best = (f32::INFINITY, 0usize);
                if n > 0 {
                    for (k, hm) in hist.iter().enumerate() {
                        let c: f32 = (0..4).map(|ch| combined(t, &acc[ch], na, &hm[ch], n)).sum();
                        if c < best.0 {
                            best = (c, k);
                        }
                    }
                    for (a, hh) in acc.iter_mut().zip(&hist[best.1]) {
                        for (x, y) in a.iter_mut().zip(hh.iter()) {
                            *x += y;
                        }
                    }
                    na += n;
                }
                out.push(modes[best.1]);
            }
        }
        Ok(out)
    })?;
    Ok(bands.into_iter().flatten().collect())
}

/// Replaces `px` with its residuals under the predictor `modes` (and, unless `exact`, gives pixels with alpha 0
/// the colour predicted for them).
fn predict_image(px: &mut [u32], w: usize, h: usize, bits: u32, modes: &[u8], exact: bool, used: &mut [u32; 14]) {
    let bw = w.div_ceil(1 << bits);
    for &m in modes {
        used[(m as usize).min(13)] += 1;
    }
    // residuals from the end, so each pixel's neighbours are still the image's own (or, without `exact`, the
    // colour given to a transparent pixel, which a first pass sets in scan order)
    if !exact {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if px[i] >> 24 == 0 {
                    let pred = predict_at(px, w, i, x, y, modes[(y >> bits) * bw + (x >> bits)]);
                    px[i] = (px[i] & 0xFF00_0000) | (pred & 0x00FF_FFFF);
                }
            }
        }
    }
    for i in (0..w * h).rev() {
        let (x, y) = (i % w, i / w);
        let pred = predict_at(px, w, i, x, y, modes[(y >> bits) * bw + (x >> bits)]);
        px[i] = sub(px[i], pred);
    }
}

#[inline(always)]
fn delta(m: i32, c: u32) -> i32 {
    (m * (c as u8 as i8 as i32)) >> 5
}

/// Steps from the best of `starts` toward lower `eval` until no step of at least 1 helps.
fn search(mut eval: impl FnMut(i32) -> f32, starts: &[i32], max_step: i32) -> i32 {
    let mut best = starts[0];
    let mut bc = eval(best);
    for &s in &starts[1..] {
        if s != best {
            let c = eval(s);
            if c < bc {
                best = s;
                bc = c;
            }
        }
    }
    let mut step = max_step;
    let mut rounds = 0;
    while step >= 1 && rounds < 40 {
        rounds += 1;
        let mut moved = false;
        for cand in [best - step, best + step] {
            if (-128..=127).contains(&cand) {
                let c = eval(cand);
                if c < bc {
                    best = cand;
                    bc = c;
                    moved = true;
                }
            }
        }
        if !moved {
            step /= 2;
        }
    }
    best
}

/// The cross-colour multipliers of each `1 << bits` block of the residuals `px` (packed as the stream stores them).
fn choose_colour(
    px: &[u32],
    w: usize,
    h: usize,
    bits: u32,
    effort: u8,
    runner: &Runner,
) -> Result<Vec<u32>, ImagingError> {
    let (bw, bh) = (w.div_ceil(1 << bits), h.div_ceil(1 << bits));
    let t = flog_table();
    let max_step = if effort >= 5 { 32 } else { 16 };
    let bands = runner.items(bh.div_ceil(BAND), |band| {
        let mut out: Vec<[i32; 3]> = Vec::with_capacity(bw * BAND);
        let (mut acc_r, mut acc_b) = ([0u32; 256], [0u32; 256]);
        let (mut nr, mut nb) = (0u32, 0u32);
        let mut tile: Vec<(u32, u32, u32)> = Vec::with_capacity(1 << (2 * bits));
        let mut hist = [0u32; 256];
        let y_first = band * BAND;
        for ty in y_first..((band + 1) * BAND).min(bh) {
            for tx in 0..bw {
                tile.clear();
                let (x0, y0) = (tx << bits, ty << bits);
                for y in y0..(y0 + (1 << bits)).min(h) {
                    for &p in &px[y * w + x0..y * w + (x0 + (1 << bits)).min(w)] {
                        tile.push(((p >> 8) & 0xFF, (p >> 16) & 0xFF, p & 0xFF));
                    }
                }
                let n = tile.len() as u32;
                let left = if tx > 0 { out[out.len() - 1] } else { [0; 3] };
                let top = if ty > y_first { out[out.len() - bw] } else { [0; 3] };
                let bias = |m: i32, k: usize| if m == left[k] || m == top[k] { 0.0 } else { 1.5 };
                let red = |m: i32, hist: &mut [u32; 256]| {
                    hist.fill(0);
                    for &(g, r, _) in &tile {
                        hist[((r as i32 - delta(m, g)) & 0xFF) as usize] += 1;
                    }
                };
                let g2r = search(
                    |m| {
                        red(m, &mut hist);
                        combined(t, &acc_r, nr, &hist, n) + bias(m, 0)
                    },
                    &[0, left[0], top[0]],
                    max_step,
                );
                let blue = |m1: i32, m2: i32, hist: &mut [u32; 256]| {
                    hist.fill(0);
                    for &(g, r, b) in &tile {
                        hist[((b as i32 - delta(m1, g) - delta(m2, r)) & 0xFF) as usize] += 1;
                    }
                };
                let mut g2b = search(
                    |m| {
                        blue(m, 0, &mut hist);
                        combined(t, &acc_b, nb, &hist, n) + bias(m, 1)
                    },
                    &[0, left[1], top[1]],
                    max_step,
                );
                let r2b = search(
                    |m| {
                        blue(g2b, m, &mut hist);
                        combined(t, &acc_b, nb, &hist, n) + bias(m, 2)
                    },
                    &[0, left[2], top[2]],
                    max_step,
                );
                if effort >= 7 {
                    g2b = search(
                        |m| {
                            blue(m, r2b, &mut hist);
                            combined(t, &acc_b, nb, &hist, n) + bias(m, 1)
                        },
                        &[g2b],
                        4,
                    );
                }
                red(g2r, &mut hist);
                for (a, h) in acc_r.iter_mut().zip(hist.iter()) {
                    *a += h;
                }
                blue(g2b, r2b, &mut hist);
                for (a, h) in acc_b.iter_mut().zip(hist.iter()) {
                    *a += h;
                }
                nr += n;
                nb += n;
                out.push([g2r, g2b, r2b]);
            }
        }
        Ok(out)
    })?;
    Ok(bands
        .into_iter()
        .flatten()
        .map(|[a, b, c]| 0xFF00_0000 | ((c as u8 as u32) << 16) | ((b as u8 as u32) << 8) | a as u8 as u32)
        .collect())
}

/// Applies the cross-colour transform `mult` to the residuals `px`.
fn apply_colour(px: &mut [u32], w: usize, bits: u32, mult: &[u32]) {
    let bw = w.div_ceil(1 << bits);
    for (y, row) in px.chunks_mut(w).enumerate() {
        for (x, p) in row.iter_mut().enumerate() {
            let m = mult[(y >> bits) * bw + (x >> bits)];
            let (g2r, g2b, r2b) = (m as u8 as i8 as i32, (m >> 8) as u8 as i8 as i32, (m >> 16) as u8 as i8 as i32);
            let v = *p;
            let (g, r, b) = ((v >> 8) & 0xFF, (v >> 16) & 0xFF, v & 0xFF);
            let nr = (r as i32 - delta(g2r, g)) as u32 & 0xFF;
            let nb = (b as i32 - delta(g2b, g) - delta(r2b, r)) as u32 & 0xFF;
            *p = (v & 0xFF00_FF00) | (nr << 16) | nb;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The whole stream

/// A palette (ARGB) and each pixel's index.
type Pal<'a> = Option<(&'a [u32], &'a [u8])>;

/// The transform sets tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Direct,
    SubGreen,
    Spatial,
    SpatialSubGreen,
    Palette,
    PaletteSpatial,
}

/// The image to write: ARGB pixels, or palette indices with the palette (ARGB) for an indexed raster.
pub(crate) enum Pixels<'a> {
    Argb(&'a [u32]),
    Indexed(&'a [u8], &'a [u32]),
}

/// Everything the stream is written with.
pub(crate) struct Settings {
    pub(crate) effort: u8,
    pub(crate) exact: bool,
    pub(crate) reduce: bool,
    pub(crate) alpha: bool,
    pub(crate) force: Force,
}

/// libwebp-style method numbers of the effort levels (they set block sizes).
const METHOD: [u8; 10] = [0, 1, 2, 3, 3, 4, 4, 4, 5, 6];

/// A palette of at most 256 colours and each pixel's index, sorted by value.
fn find_palette(px: &[u32]) -> Option<(Vec<u32>, Vec<u8>)> {
    // open addressing over 1024 slots
    let mut keys = [0u32; 1024];
    let mut used = [false; 1024];
    let mut colours = Vec::new();
    let slot = |p: u32| (p.wrapping_mul(0x9E37_79B1) >> 22) as usize;
    for &p in px {
        let mut s = slot(p);
        loop {
            if !used[s] {
                if colours.len() == 256 {
                    return None;
                }
                used[s] = true;
                keys[s] = p;
                colours.push(p);
                break;
            }
            if keys[s] == p {
                break;
            }
            s = (s + 1) & 1023;
        }
    }
    colours.sort_unstable();
    let mut idx = [0u8; 1024];
    for (i, &c) in colours.iter().enumerate() {
        let mut s = slot(c);
        while keys[s] != c {
            s = (s + 1) & 1023;
        }
        idx[s] = i as u8;
    }
    let ix = px
        .iter()
        .map(|&p| {
            let mut s = slot(p);
            while keys[s] != p {
                s = (s + 1) & 1023;
            }
            idx[s]
        })
        .collect();
    Some((colours, ix))
}

/// The bundling bits for a palette of `n` colours.
fn wbits_for(n: usize) -> u32 {
    match n {
        0..=2 => 3,
        3..=4 => 2,
        5..=16 => 1,
        _ => 0,
    }
}

/// Indices packed `1 << wbits` per pixel, in green.
fn bundle(ix: &[u8], w: usize, h: usize, wbits: u32) -> Vec<u32> {
    let xs = w.div_ceil(1 << wbits);
    let bpp = 8 >> wbits;
    let mut out = vec![0xFF00_0000u32; xs * h];
    for (row, dst) in ix.chunks(w).zip(out.chunks_mut(xs)) {
        for (x, &i) in row.iter().enumerate() {
            dst[x >> wbits] |= (i as u32) << (8 + (x & ((1 << wbits) - 1)) as u32 * bpp);
        }
    }
    out
}

/// Bits of the channels of `px` with each pixel taken on its own, or as the residual of a simple prediction.
fn analyze(px: &[u32], w: usize, palette: Pal) -> Vec<(Kind, f32)> {
    let t = flog_table();
    let mut hs = [[[0u32; 256]; 4]; 4];
    let tally = |h: &mut [[u32; 256]; 4], p: u32| {
        h[0][(p >> 24) as usize] += 1;
        h[1][((p >> 16) & 0xFF) as usize] += 1;
        h[2][((p >> 8) & 0xFF) as usize] += 1;
        h[3][(p & 0xFF) as usize] += 1;
    };
    for (i, &p) in px.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        // pixels repeating the one to the left or above are left to back-references
        if (x > 0 && px[i - 1] == p) || (y > 0 && px[i - w] == p) {
            continue;
        }
        let sg = sub_green(p);
        tally(&mut hs[0], p);
        tally(&mut hs[1], sg);
        let (pr, prg) = if x > 0 && y > 0 {
            let (l, tp, tl) = (px[i - 1], px[i - w], px[i - w - 1]);
            (predict_any(11, l, tp, tl, 0), predict_any(11, sub_green(l), sub_green(tp), sub_green(tl), 0))
        } else if x > 0 {
            (px[i - 1], sub_green(px[i - 1]))
        } else if y > 0 {
            (px[i - w], sub_green(px[i - w]))
        } else {
            (0xFF00_0000, 0xFF00_0000)
        };
        tally(&mut hs[2], sub(p, pr));
        tally(&mut hs[3], sub(sg, prg));
    }
    let bits = |h: &[[u32; 256]; 4]| h.iter().map(|c| shannon(t, c)).sum::<f32>();
    let n = px.len() as f32;
    // the transforms' own data, roughly
    let pred_cost = n / 64.0;
    let mut out = vec![
        (Kind::Direct, bits(&hs[0])),
        (Kind::SubGreen, bits(&hs[1])),
        (Kind::Spatial, bits(&hs[2]) + pred_cost),
        (Kind::SpatialSubGreen, bits(&hs[3]) + pred_cost),
    ];
    if let Some((pal, ix)) = palette {
        let mut hi = [0u32; 256];
        for (i, &v) in ix.iter().enumerate() {
            if (i % w > 0 && ix[i - 1] == v) || (i >= w && ix[i - w] == v) {
                continue;
            }
            hi[v as usize] += 1;
        }
        let wb = wbits_for(pal.len());
        let per = (1u32 << wb) as f32;
        let table = pal.len() as f32 * 16.0;
        // bundled indices share a pixel: per pixel, the index entropy over the bundle
        out.push((Kind::Palette, shannon(t, &hi) / per.sqrt() + table));
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

/// The transform sets to encode for real, best first.
fn candidates(px: &[u32], w: usize, s: &Settings, palette: Pal, indexed: bool) -> Vec<Kind> {
    let f = &s.force;
    let with_spatial = |p: &[u32]| -> Vec<Kind> {
        match f.predictor {
            Some(true) => vec![Kind::PaletteSpatial],
            None if s.effort >= 9 && p.len() > 16 => vec![Kind::Palette, Kind::PaletteSpatial],
            _ => vec![Kind::Palette],
        }
    };
    if let Some(p) = palette {
        if f.palette == Some(true) || indexed {
            return with_spatial(p.0);
        }
    }
    let palette = if f.palette == Some(false) { None } else { palette };
    let any_forced = f.predictor.is_some() || f.cross_colour.is_some() || f.subtract_green.is_some();
    if any_forced || s.effort == 0 {
        if let (0, Some(_), false) = (s.effort, palette, any_forced) {
            return vec![Kind::Palette];
        }
        let pred = f.predictor.unwrap_or(true);
        let sg = f.subtract_green.unwrap_or(true);
        return vec![match (pred, sg) {
            (true, true) => Kind::SpatialSubGreen,
            (true, false) => Kind::Spatial,
            (false, true) => Kind::SubGreen,
            (false, false) => Kind::Direct,
        }];
    }
    let ranked = analyze(px, w, palette);
    let mut kinds: Vec<Kind> = ranked.iter().take(if s.effort >= 9 { 2 } else { 1 }).map(|k| k.0).collect();
    if let (Some(p), true) = (palette, s.effort >= 7) {
        // palettes are cheap to try for real
        let extra = if s.effort >= 9 { with_spatial(p.0) } else { vec![Kind::Palette] };
        for k in extra {
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
    } else if kinds[0] == Kind::Palette {
        if let Some(p) = palette {
            kinds = with_spatial(p.0);
        }
    }
    kinds
}

/// One encoded transform set.
struct Encoded {
    bits: BitW,
    stats: EncodeStats,
}

/// Writes a sub-image (transform data).
fn sub_image(bw: &mut BitW, px: &[u32], xs: usize, effort: u8, coder: &mut Coder) -> Result<(), ImagingError> {
    let cfg = ImgCfg { lz: LzCfg::sub(effort), meta: None, effort, force_cache: None, force_meta: false };
    entropy_image(bw, px, xs, false, &cfg, coder)?;
    Ok(())
}

fn encode_kind(
    kind: Kind,
    w: usize,
    h: usize,
    argb: &[u32],
    palette: Pal,
    s: &Settings,
    runner: &Runner,
) -> Result<Encoded, ImagingError> {
    let e = s.effort;
    let method = METHOD[e as usize];
    let f = &s.force;
    let mut coder = Coder::new(runner);
    let mut bw = BitW::new();
    let mut st = EncodeStats::default();
    let (mut img, xs, pal_meta) = match (kind, palette) {
        (Kind::Palette | Kind::PaletteSpatial, Some((pal, ix))) => {
            bw.put(1, 1);
            bw.put(3, 2);
            bw.put(pal.len() as u32 - 1, 8);
            let deltas: Vec<u32> =
                pal.iter().enumerate().map(|(i, &c)| if i == 0 { c } else { sub(c, pal[i - 1]) }).collect();
            sub_image(&mut bw, &deltas, deltas.len(), e, &mut coder)?;
            let wb = wbits_for(pal.len());
            st.transforms.push(TransformKind::ColorIndexing);
            st.palette_len = pal.len() as u32;
            st.bundle_bits = wb;
            let b = bundle(ix, w, h, wb);
            (b, w.div_ceil(1 << wb), true)
        }
        _ => (
            alloc(argb.len(), 0u32).map(|mut v| {
                v.copy_from_slice(argb);
                v
            })?,
            w,
            false,
        ),
    };
    let sg = matches!(kind, Kind::SubGreen | Kind::SpatialSubGreen);
    let pred = matches!(kind, Kind::Spatial | Kind::SpatialSubGreen | Kind::PaletteSpatial);
    if sg {
        bw.put(1, 1);
        bw.put(2, 2);
        for p in img.iter_mut() {
            *p = sub_green(*p);
        }
        st.transforms.push(TransformKind::SubtractGreen);
    }
    let max_tb = if method < 4 {
        6
    } else if method > 4 {
        4
    } else {
        5
    };
    let tbits = |forced: Option<u8>| -> u32 {
        match forced {
            Some(b) => b.clamp(2, 9) as u32,
            None if e == 0 => 9,
            None => histo_bits(method, palette.is_some(), xs, h).min(max_tb),
        }
    };
    if pred {
        let bits = tbits(f.predictor_bits);
        let modes: Vec<u8> = match e {
            0 => vec![11],
            1 | 2 => vec![1, 2, 11, 12, 13, 7],
            _ => (0..14).collect(),
        };
        let exact = s.exact || pal_meta;
        let m = choose_modes(&img, xs, h, bits, &modes, exact, runner)?;
        predict_image(&mut img, xs, h, bits, &m, exact, &mut st.modes_used);
        bw.put(1, 1);
        bw.put(0, 2);
        bw.put(bits - 2, 3);
        let mp: Vec<u32> = m.iter().map(|&v| 0xFF00_0000 | (v as u32) << 8).collect();
        sub_image(&mut bw, &mp, xs.div_ceil(1 << bits), e, &mut coder)?;
        st.transforms.push(TransformKind::Predictor);
        st.predictor_bits = bits;
        let cross = match f.cross_colour {
            Some(c) => c,
            None => e >= 2 && !pal_meta,
        };
        if cross {
            let bits = tbits(f.cross_colour_bits);
            let mult = choose_colour(&img, xs, h, bits, e, runner)?;
            if f.cross_colour == Some(true) || mult.iter().any(|&m| m & 0x00FF_FFFF != 0) {
                apply_colour(&mut img, xs, bits, &mult);
                bw.put(1, 1);
                bw.put(1, 2);
                bw.put(bits - 2, 3);
                sub_image(&mut bw, &mult, xs.div_ceil(1 << bits), e, &mut coder)?;
                st.transforms.push(TransformKind::CrossColor);
                st.cross_colour_bits = bits;
            }
        }
    }
    bw.put(0, 1);
    let mut lz = LzCfg::for_effort(e, xs);
    if f.lz77 == Some(false) {
        lz.depth = 0;
        lz.off = true;
    }
    let meta = match f.entropy_bits {
        Some(b) => Some(b.clamp(2, 9) as u32),
        None if e < 1 => None,
        None => Some(histo_bits(method, palette.is_some(), xs, h)),
    };
    let cfg = ImgCfg { lz, meta, effort: e, force_cache: f.cache_bits, force_meta: f.entropy_bits.is_some() };
    let is = entropy_image(&mut bw, &img, xs, true, &cfg, &mut coder)?;
    st.cache_bits = is.cache_bits;
    st.entropy_bits = is.entropy_bits;
    st.groups = is.groups;
    st.literals = is.literals;
    st.backrefs = is.backrefs;
    st.short_distances = is.short_distances;
    st.cache_hits = is.cache_hits;
    st.simple_codes = is.simple_codes;
    Ok(Encoded { bits: bw, stats: st })
}

/// The VP8L stream (with its 5-byte header) for a `w` x `h` image.
pub(crate) fn stream(
    w: u32,
    h: u32,
    pixels: Pixels,
    s: &Settings,
    runner: &Runner,
) -> Result<(Vec<u8>, EncodeStats), ImagingError> {
    let (wu, hu) = (w as usize, h as usize);
    let mut own: Vec<u32>;
    let mut found: Option<(Vec<u32>, Vec<u8>)> = None;
    let (argb, palette, indexed): (&[u32], Pal, bool) = match pixels {
        Pixels::Indexed(ix, pal) => {
            own = alloc(ix.len(), 0u32)?;
            for (o, &i) in own.iter_mut().zip(ix) {
                *o = 0xFF00_0000 | (i as u32) << 8;
            }
            (&own[..], Some((pal, ix)), true)
        }
        Pixels::Argb(px) => {
            let px = if s.exact || px.iter().all(|&p| p >> 24 != 0) {
                px
            } else {
                own = px.iter().map(|&p| if p >> 24 == 0 { 0 } else { p }).collect();
                &own[..]
            };
            if (s.reduce && s.force.palette != Some(false)) || s.force.palette == Some(true) {
                found = find_palette(px);
            }
            (px, found.as_ref().map(|(p, i)| (&p[..], &i[..])), false)
        }
    };
    let kinds = candidates(argb, wu, s, palette, indexed);
    let mut best: Option<Encoded> = None;
    let tries: Vec<Encoded> = if kinds.len() > 1 {
        let each = runner.with_threads(runner.threads() / kinds.len());
        runner.items(kinds.len(), |k| encode_kind(kinds[k], wu, hu, argb, palette, s, &each))?
    } else {
        vec![encode_kind(kinds[0], wu, hu, argb, palette, s, runner)?]
    };
    for t in tries {
        if best.as_ref().is_none_or(|b| t.bits.bits() < b.bits.bits()) {
            best = Some(t);
        }
    }
    let best = best.expect("at least one transform set is tried");
    let mut out = Vec::with_capacity(best.bits.bits() as usize / 8 + 6);
    out.push(0x2F);
    let v = (w - 1) | ((h - 1) << 14) | (u32::from(s.alpha) << 28);
    out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(&best.bits.finish());
    let mut stats = best.stats;
    stats.bytes = out.len() as u64;
    Ok((out, stats))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::webp::webp_fix::photo;

    /// The parts that run on threads (cache sizes one by one, the symbols in pieces, the candidate costs) give the
    /// one-thread stream, and were taken.
    #[test]
    fn threads_give_the_one_thread_stream() {
        let img = photo(640, 480, false, 5);
        let noisy: Vec<u32> =
            img.px.iter().enumerate().map(|(i, &p)| p ^ ((i as u32).wrapping_mul(2_654_435_761) >> 29)).collect();
        for px in [&img.px, &noisy] {
            for effort in [1u8, 3, 5] {
                let s = Settings { effort, exact: false, reduce: true, alpha: false, force: Force::default() };
                let (one, _) = stream(640, 480, Pixels::Argb(px), &s, &Runner::new(1)).unwrap();
                let (c0, s0) = (CACHE_BY_SIZE.with(|n| n.get()), SYMBOLS_IN_PIECES.with(|n| n.get()));
                for threads in [2, 4] {
                    let (many, _) = stream(640, 480, Pixels::Argb(px), &s, &Runner::new(threads)).unwrap();
                    assert!(one == many, "effort {effort}, {threads} threads");
                }
                assert!(CACHE_BY_SIZE.with(|n| n.get()) > c0, "cache sizes on threads");
                if effort == 1 && std::ptr::eq(px, &noisy) {
                    assert!(SYMBOLS_IN_PIECES.with(|n| n.get()) > s0, "symbols in pieces");
                }
            }
        }
    }
}

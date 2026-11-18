//! The VP8L transforms, undone in reverse stream order: predictor (row by row), colour transform, subtract green
//! and colour indexing; then the ARGB pixels go into the raster's tiles. Everything after the last predictor
//! (in undo order) runs by bands through the [`Runner`], straight into the tiles.

use super::vp8l::Image;
use crate::imaging::{ImagingError, Mode, PixelFormat, Raster, Runner, TILE};
use std::sync::Arc;

/// One transform's data.
pub(crate) enum Transform {
    /// The prediction mode (0 to 15; 14 and 15 act as 0) of each `1 << bits` block, `bw` blocks per row.
    Predictor {
        bits: u32,
        bw: u32,
        modes: Vec<u8>,
    },
    /// The multipliers of each block: green-to-red in blue, green-to-blue in green, red-to-blue in red.
    Color {
        bits: u32,
        bw: u32,
        mult: Vec<u32>,
    },
    SubtractGreen,
    /// The colour table (`size` colours, padded with transparent black to `1 << (8 >> wbits)`), with
    /// `1 << wbits` pixels packed in each.
    Indexing {
        wbits: u32,
        size: u32,
        table: Vec<u32>,
    },
}

/// A transform and the width of the image it gives back when undone.
pub(crate) struct Step {
    pub(crate) t: Transform,
    pub(crate) xsize: u32,
}

/// What [`render`] makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Out {
    Rgb,
    Rgba,
    /// 8-bit indices into the colour table (the first transform in the stream must be colour indexing).
    Indexed,
}

/// Adds the bytes of `a` and `b` each on its own (wrapping).
#[inline(always)]
pub(crate) fn add(a: u32, b: u32) -> u32 {
    (((a & 0x00FF_00FF).wrapping_add(b & 0x00FF_00FF)) & 0x00FF_00FF)
        | (((a & 0xFF00_FF00).wrapping_add(b & 0xFF00_FF00)) & 0xFF00_FF00)
}

/// The byte-wise average of `a` and `b`, rounded down.
#[inline(always)]
fn avg(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xFEFE_FEFE) >> 1) + (a & b)
}

/// The bytes of `v` in the four 16-bit lanes of a `u64` (byte `i` in lane `i`).
#[inline(always)]
fn spread(v: u32) -> u64 {
    let v = v as u64;
    let v = (v | (v << 16)) & 0x0000_FFFF_0000_FFFF;
    (v | (v << 8)) & 0x00FF_00FF_00FF_00FF
}

/// The inverse of [`spread`]: lanes of at most 255 back into bytes.
#[inline(always)]
fn gather(v: u64) -> u32 {
    let v = (v | (v >> 8)) & 0x0000_FFFF_0000_FFFF;
    (v | (v >> 16)) as u32
}

/// Each lane at bit 0 of every lane.
const LANE1: u64 = 0x0001_0001_0001_0001;
/// 256 in every lane.
const BIAS: u64 = 0x0100_0100_0100_0100;
/// 255 in every lane.
const LANE_FF: u64 = 0x00FF_00FF_00FF_00FF;

/// Lanes holding `v + 256` (`v` from -256 to 511) clamped to 0 to 255.
#[inline(always)]
fn clamp_lanes(s: u64) -> u64 {
    // below 256: bits 8 and 9 clear (0); 256 to 511: bit 8 (the low byte); 512 and up: bit 9 (255)
    let in_range = ((s >> 8) & LANE1) * 0xFF;
    let over = ((s >> 9) & LANE1) * 0xFF;
    (s & in_range & LANE_FF) | over
}

/// The sum over the four bytes of `|a - b|`.
#[inline(always)]
fn sad(a: u64, b: u64) -> u32 {
    // a - b + 256 and b - a + 256 in each lane (1 to 511, no borrows); bit 8 of the first says a >= b
    let p = (a | BIAS) - b;
    let q = (b | BIAS) - a;
    let ge = ((p >> 8) & LANE1) * 0xFFFF;
    let d = ((p & ge) | (q & !ge)) & LANE_FF;
    (d.wrapping_mul(LANE1) >> 48) as u32
}

/// The left or top pixel, whichever is closer to the gradient estimate `left + top - top_left`.
#[inline(always)]
fn select(l: u32, t: u32, tl: u32) -> u32 {
    let (sl, st, stl) = (spread(l), spread(t), spread(tl));
    let to_l = sad(st, stl);
    let to_t = sad(sl, stl);
    // all ones when to_l < to_t
    let m = ((to_l as i32 - to_t as i32) >> 31) as u32;
    (l & m) | (t & !m)
}

#[inline(always)]
fn clamp_full(l: u32, t: u32, tl: u32) -> u32 {
    // l + t + 256 - tl: from 1 to 766 in each lane
    gather(clamp_lanes((spread(l) + spread(t) + BIAS) - spread(tl)))
}

/// [`clamp_half`] on lanes (each at most 255).
#[inline(always)]
fn clamp_half_lanes(x: u64, y: u64) -> u64 {
    // d + 256 for d = x - y (1 to 511); (d + 256 + [d < 0]) >> 1 is d / 2 (towards zero) + 128
    let d = (x | BIAS) - y;
    let neg = !(d >> 8) & LANE1;
    let h = ((d + neg) >> 1) & LANE_FF;
    // x + d / 2 + 256: from 129 to 638
    clamp_lanes(x + h + 0x0080_0080_0080_0080)
}

#[inline(always)]
fn clamp_half(a: u32, b: u32) -> u32 {
    gather(clamp_half_lanes(spread(a), spread(b)))
}

/// Pixels per pass of [`run_lanes`].
const CHUNK: usize = 64;

/// [`run_lanes`]'s scratch space, made once per row.
struct Lanes {
    /// Mode 12: `t + 256 - tl`; 11 and 13: `t`.
    a: [u64; CHUNK],
    /// 11 and 13: `tl`.
    b: [u64; CHUNK],
    /// 11: the distance of the top pixel's estimate from the left.
    d: [u32; CHUNK],
    /// The residuals, then the pixels.
    r: [u64; CHUNK],
}

impl Lanes {
    fn new() -> Lanes {
        Lanes { a: [0; CHUNK], b: [0; CHUNK], d: [0; CHUNK], r: [0; CHUNK] }
    }
}

/// Undoes mode `M` (11, 12 or 13) on `cur[x0..x1]` (`1 <= x0`, `x1 < cur.len()`, so every top-right is in `top`)
/// with the pixels in 16-bit lanes: the parts that don't depend on the left pixel are computed a chunk at a time
/// (no dependency from one pixel to the next), and the left pixel stays in lanes from one pixel to the next.
#[inline(always)]
fn run_lanes<const M: u8>(top: &[u32], cur: &mut [u32], x0: usize, x1: usize, s: &mut Lanes) {
    let Lanes { a, b, d, r } = s;
    let mut l = spread(cur[x0 - 1]);
    let mut i = x0;
    while i < x1 {
        let n = (x1 - i).min(CHUNK);
        let (ts, tls) = (&top[i..i + n], &top[i - 1..i - 1 + n]);
        let cs = &mut cur[i..i + n];
        for (((a, b), &t), &tl) in a.iter_mut().zip(b.iter_mut()).zip(ts).zip(tls) {
            let (t, tl) = (spread(t), spread(tl));
            if M == 12 {
                *a = (t + BIAS) - tl;
            } else {
                *a = t;
                *b = tl;
            }
        }
        if M == 11 {
            for ((d, &a), &b) in d.iter_mut().zip(a.iter()).zip(b.iter()).take(n) {
                *d = sad(a, b);
            }
        }
        for (r, &c) in r.iter_mut().zip(cs.iter()) {
            *r = spread(c);
        }
        for (((r, &a), &b), &d) in r.iter_mut().zip(a.iter()).zip(b.iter()).zip(d.iter()).take(n) {
            let p = match M {
                12 => clamp_lanes(l + a),
                13 => clamp_half_lanes(((l + a) >> 1) & LANE_FF, b),
                _ => {
                    // the left pixel when its estimate distance is the smaller
                    let m = ((d as i64 - sad(l, b) as i64) >> 63) as u64;
                    (l & m) | (a & !m)
                }
            };
            l = (p + *r) & LANE_FF;
            *r = l;
        }
        for (c, &r) in cs.iter_mut().zip(r.iter()) {
            *c = gather(r);
        }
        i += n;
    }
}

#[inline(always)]
fn predict<const M: u8>(l: u32, t: u32, tl: u32, tr: u32) -> u32 {
    match M {
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => avg(avg(l, tr), t),
        6 => avg(l, tl),
        7 => avg(l, t),
        8 => avg(tl, t),
        9 => avg(t, tr),
        10 => avg(avg(l, tl), avg(t, tr)),
        11 => select(l, t, tl),
        12 => clamp_full(l, t, tl),
        13 => clamp_half(avg(l, t), tl),
        _ => 0xFF00_0000,
    }
}

/// The prediction of mode `m` (14 and 15 act as 0), from the pixels to the left, above, above left and above
/// right.
#[inline(always)]
pub(crate) fn predict_any(m: u8, l: u32, t: u32, tl: u32, tr: u32) -> u32 {
    match m {
        1 => predict::<1>(l, t, tl, tr),
        2 => predict::<2>(l, t, tl, tr),
        3 => predict::<3>(l, t, tl, tr),
        4 => predict::<4>(l, t, tl, tr),
        5 => predict::<5>(l, t, tl, tr),
        6 => predict::<6>(l, t, tl, tr),
        7 => predict::<7>(l, t, tl, tr),
        8 => predict::<8>(l, t, tl, tr),
        9 => predict::<9>(l, t, tl, tr),
        10 => predict::<10>(l, t, tl, tr),
        11 => predict::<11>(l, t, tl, tr),
        12 => predict::<12>(l, t, tl, tr),
        13 => predict::<13>(l, t, tl, tr),
        _ => predict::<0>(l, t, tl, tr),
    }
}

/// Undoes mode `M` on `cur[x0..x1]` (`x0 >= 1`), with `top` the row above (done). The modes that don't use the
/// left pixel have no dependency from one pixel to the next.
#[inline(always)]
fn run<const M: u8>(top: &[u32], cur: &mut [u32], x0: usize, x1: usize, s: &mut Lanes) {
    let w = cur.len();
    // the last pixel's top-right is the first pixel of its own row
    let x1a = x1.min(w - 1);
    let mut l = cur[x0 - 1];
    if (11..=13).contains(&M) && x0 < x1a {
        run_lanes::<M>(top, cur, x0, x1a, s);
    } else if x0 < x1a {
        let ts = top[x0..x1a].iter().zip(&top[x0 - 1..]).zip(&top[x0 + 1..]);
        for (c, ((&t, &tl), &tr)) in cur[x0..x1a].iter_mut().zip(ts) {
            l = add(*c, predict::<M>(l, t, tl, tr));
            *c = l;
        }
    }
    if x1 == w && x0 < w {
        let i = w - 1;
        let l = cur[i - 1];
        cur[i] = add(cur[i], predict::<M>(l, top[i], top[i - 1], cur[0]));
    }
}

/// Undoes the predictor on row `y` of `px` (`w` pixels per row; the rows above are done).
fn unpredict_row(px: &mut [u32], w: usize, y: usize, bits: u32, bw: usize, modes: &[u8]) {
    let row = y * w;
    if y == 0 {
        px[0] = add(px[0], 0xFF00_0000);
        for i in 1..w {
            px[i] = add(px[i], px[i - 1]);
        }
        return;
    }
    #[cfg(test)]
    if super::vp8l::fast::slow() {
        return reference::unpredict_row(px, w, y, bits, bw, modes);
    }
    let (above, cur) = px.split_at_mut(row);
    let top = &above[row - w..];
    let cur = &mut cur[..w];
    cur[0] = add(cur[0], top[0]);
    let mrow = &modes[(y >> bits) * bw..];
    let mut lanes = Lanes::new();
    let mut x = 1;
    while x < w {
        let b = x >> bits;
        let end = ((b + 1) << bits).min(w);
        match mrow[b] {
            1 => run::<1>(top, cur, x, end, &mut lanes),
            2 => run::<2>(top, cur, x, end, &mut lanes),
            3 => run::<3>(top, cur, x, end, &mut lanes),
            4 => run::<4>(top, cur, x, end, &mut lanes),
            5 => run::<5>(top, cur, x, end, &mut lanes),
            6 => run::<6>(top, cur, x, end, &mut lanes),
            7 => run::<7>(top, cur, x, end, &mut lanes),
            8 => run::<8>(top, cur, x, end, &mut lanes),
            9 => run::<9>(top, cur, x, end, &mut lanes),
            10 => run::<10>(top, cur, x, end, &mut lanes),
            11 => run::<11>(top, cur, x, end, &mut lanes),
            12 => run::<12>(top, cur, x, end, &mut lanes),
            13 => run::<13>(top, cur, x, end, &mut lanes),
            _ => run::<0>(top, cur, x, end, &mut lanes),
        }
        x = end;
    }
}

/// The scalar predictors as first written, which the byte-lane ones are tested against.
#[cfg(test)]
pub(crate) mod reference {
    use super::{add, avg};

    fn ch(v: u32, i: u32) -> i32 {
        ((v >> (8 * i)) & 0xFF) as i32
    }

    pub(crate) fn select(l: u32, t: u32, tl: u32) -> u32 {
        let mut to_l = 0;
        let mut to_t = 0;
        for i in 0..4 {
            to_l += (ch(t, i) - ch(tl, i)).abs();
            to_t += (ch(l, i) - ch(tl, i)).abs();
        }
        if to_l < to_t {
            l
        } else {
            t
        }
    }

    pub(crate) fn clamp_full(l: u32, t: u32, tl: u32) -> u32 {
        let mut v = 0;
        for i in 0..4 {
            v |= ((ch(l, i) + ch(t, i) - ch(tl, i)).clamp(0, 255) as u32) << (8 * i);
        }
        v
    }

    pub(crate) fn clamp_half(a: u32, b: u32) -> u32 {
        let mut v = 0;
        for i in 0..4 {
            let (x, y) = (ch(a, i), ch(b, i));
            v |= ((x + (x - y) / 2).clamp(0, 255) as u32) << (8 * i);
        }
        v
    }

    pub(crate) fn predict(m: u8, l: u32, t: u32, tl: u32, tr: u32) -> u32 {
        match m {
            1 => l,
            2 => t,
            3 => tr,
            4 => tl,
            5 => avg(avg(l, tr), t),
            6 => avg(l, tl),
            7 => avg(l, t),
            8 => avg(tl, t),
            9 => avg(t, tr),
            10 => avg(avg(l, tl), avg(t, tr)),
            11 => select(l, t, tl),
            12 => clamp_full(l, t, tl),
            13 => clamp_half(avg(l, t), tl),
            _ => 0xFF00_0000,
        }
    }

    pub(crate) fn unpredict_row(px: &mut [u32], w: usize, y: usize, bits: u32, bw: usize, modes: &[u8]) {
        let row = y * w;
        px[row] = add(px[row], px[row - w]);
        for x in 1..w {
            let i = row + x;
            let m = modes[(y >> bits) * bw + (x >> bits)];
            let p = predict(m, px[i - 1], px[i - w], px[i - w - 1], px[i - w + 1]);
            px[i] = add(px[i], p);
        }
    }
}

/// The colour transform's delta, in 16 bits (a product of two signed bytes fits, and 16-bit multiplies
/// vectorize on every target).
#[inline(always)]
fn delta(m: u32, c: u32) -> i16 {
    ((m as u8 as i8 as i16) * (c as u8 as i8 as i16)) >> 5
}

/// Undoes the colour transform on row `y` (`row`, the image's width).
fn uncolor(row: &mut [u32], y: usize, bits: u32, bw: usize, mult: &[u32]) {
    let ms = &mult[(y >> bits) * bw..];
    for (i, chunk) in row.chunks_mut(1 << bits).enumerate() {
        let m = ms[i];
        let (g2r, g2b, r2b) = (m, m >> 8, m >> 16);
        for p in chunk {
            let v = *p;
            let g = v >> 8;
            let r = (((v >> 16) & 0xFF) as i16).wrapping_add(delta(g2r, g)) as u16 as u32 & 0xFF;
            let b = ((v & 0xFF) as i16).wrapping_add(delta(g2b, g)).wrapping_add(delta(r2b, r)) as u16 as u32 & 0xFF;
            *p = (v & 0xFF00_FF00) | (r << 16) | b;
        }
    }
}

/// Undoes subtract green on one pixel.
#[inline(always)]
fn green(v: u32) -> u32 {
    let g = (v >> 8) & 0xFF;
    (v & 0xFF00_FF00) | ((v & 0x00FF_00FF).wrapping_add((g << 16) | g) & 0x00FF_00FF)
}

/// Undoes subtract green.
fn ungreen(row: &mut [u32]) {
    for p in row {
        *p = green(*p);
    }
}

/// Undoes subtract green from `src` into `dst`.
fn ungreen_to(src: &[u32], dst: &mut [u32]) {
    for (d, &s) in dst.iter_mut().zip(src) {
        *d = green(s);
    }
}

/// The colour table index of each pixel of a row (`dst`, the full width) from its packed row `src`.
#[inline(always)]
fn indices(src: &[u32], dst_len: usize, wbits: u32, mut f: impl FnMut(usize, u32)) {
    if wbits == 0 {
        for (x, &s) in src.iter().take(dst_len).enumerate() {
            f(x, (s >> 8) & 0xFF);
        }
        return;
    }
    let per = 1usize << wbits;
    let bpp = 8 >> wbits;
    let mask = (1u32 << bpp) - 1;
    for (i, &s) in src.iter().enumerate() {
        let g = s >> 8;
        let x0 = i * per;
        for k in 0..per.min(dst_len.saturating_sub(x0)) {
            f(x0 + k, (g >> (k as u32 * bpp)) & mask);
        }
    }
}

/// The colour table indices of the packed row `src` into `ix` (the full width); returns the highest.
fn index_row(src: &[u32], ix: &mut [u8], wbits: u32) -> u32 {
    if wbits == 0 {
        for (d, &s) in ix.iter_mut().zip(src) {
            *d = (s >> 8) as u8;
        }
    } else {
        let n = ix.len();
        indices(src, n, wbits, |x, i| ix[x] = i as u8);
    }
    ix.iter().copied().max().unwrap_or(0) as u32
}

/// Undoes colour indexing: `dst` gets the colours of the packed row `src`.
fn unindex(src: &[u32], dst: &mut [u32], wbits: u32, table: &[u32]) {
    match wbits {
        0 => {
            let t: &[u32; 256] = table[..256].try_into().expect("the table has 256 entries");
            for (d, &s) in dst.iter_mut().zip(src) {
                *d = t[((s >> 8) & 0xFF) as usize];
            }
        }
        1 => unindex_w::<2, 16>(src, dst, table),
        2 => unindex_w::<4, 4>(src, dst, table),
        _ => unindex_w::<8, 2>(src, dst, table),
    }
}

/// [`unindex`] with `P` pixels packed in each, from a table of `N` (`1 << (8 / P)`) colours.
#[inline(always)]
fn unindex_w<const P: usize, const N: usize>(src: &[u32], dst: &mut [u32], table: &[u32]) {
    let t: &[u32; N] = table[..N].try_into().expect("the table is padded");
    let bpp = (8 / P) as u32;
    let (full, rest) = dst.as_chunks_mut::<P>();
    for (d, &s) in full.iter_mut().zip(src) {
        let g = s >> 8;
        for (k, d) in d.iter_mut().enumerate() {
            *d = t[(g >> (k as u32 * bpp)) as usize & (N - 1)];
        }
    }
    if let Some(&s) = src.get(full.len()) {
        let g = s >> 8;
        for (k, d) in rest.iter_mut().enumerate() {
            *d = t[(g >> (k as u32 * bpp)) as usize & (N - 1)];
        }
    }
}

/// ARGB pixels to RGB bytes, four pixels (three words) at a time.
fn rgb_row(src: &[u32], dst: &mut [u8]) {
    // each pixel's RGB in the low three bytes, in byte order
    let q = |p: u32| p.swap_bytes() >> 8;
    let (d12, d_rest) = dst.as_chunks_mut::<12>();
    let (s4, s_rest) = src.as_chunks::<4>();
    for (d, s) in d12.iter_mut().zip(s4) {
        let (a, b, c, e) = (q(s[0]), q(s[1]), q(s[2]), q(s[3]));
        d[..4].copy_from_slice(&(a | (b << 24)).to_le_bytes());
        d[4..8].copy_from_slice(&((b >> 8) | (c << 16)).to_le_bytes());
        d[8..].copy_from_slice(&((c >> 16) | (e << 8)).to_le_bytes());
    }
    for (d, &p) in d_rest.as_chunks_mut::<3>().0.iter_mut().zip(s_rest) {
        *d = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
    }
}

/// The pixel format of each [`Out`].
fn format(out: Out) -> PixelFormat {
    match out {
        Out::Rgb => PixelFormat::RGB8,
        Out::Rgba => PixelFormat::RGBA8,
        Out::Indexed => PixelFormat { mode: Mode::Indexed, ..PixelFormat::RGB8 },
    }
}

/// Undoes one transform (not colour indexing) on row `y` of `px`.
fn row_step(px: &mut [u32], w: usize, y: usize, t: &Transform) {
    match t {
        Transform::Predictor { bits, bw, modes } => unpredict_row(px, w, y, *bits, *bw as usize, modes),
        Transform::Color { bits, bw, mult } => uncolor(&mut px[y * w..(y + 1) * w], y, *bits, *bw as usize, mult),
        Transform::SubtractGreen => ungreen(&mut px[y * w..(y + 1) * w]),
        Transform::Indexing { .. } => unreachable!("colour indexing changes the width"),
    }
}

/// An image with every transform up to the last predictor (in undo order) undone on the whole buffer, and the
/// rest left to undo row by row.
struct Undone {
    width: u32,
    height: u32,
    px: Vec<u32>,
    /// The width of `px`'s rows.
    pw: usize,
    rows: usize,
    rest: Vec<Step>,
}

/// Undoes everything up to the last predictor (in undo order) on the whole buffer.
fn undo_whole(img: Image) -> Result<Undone, ImagingError> {
    let Image { width, height, mut px, xsize, mut steps, rows, .. } = img;
    let rows = rows as usize;
    steps.reverse();
    let split = steps.iter().rposition(|s| matches!(s.t, Transform::Predictor { .. })).map_or(0, |i| i + 1);
    let mut pw = xsize as usize;
    let rest = steps.split_off(split);
    let seq = &steps[..];
    if seq.iter().any(|s| matches!(s.t, Transform::Indexing { .. })) {
        // the width changes on the way: each step over the whole buffer
        for s in seq {
            if let Transform::Indexing { wbits, table, .. } = &s.t {
                let nw = s.xsize as usize;
                let mut wide = Vec::new();
                wide.try_reserve_exact(nw * height as usize)
                    .map_err(|_| ImagingError::limit("not enough memory for the image"))?;
                wide.resize(nw * height as usize, 0);
                for (src, dst) in px.chunks(pw).zip(wide.chunks_mut(nw)).take(rows) {
                    unindex(src, dst, *wbits, table);
                }
                px = wide;
                pw = nw;
            } else {
                for y in 0..rows {
                    row_step(&mut px, pw, y, &s.t);
                }
            }
        }
    } else {
        // row by row through every step, while the row is in cache (a predictor needs only the rows above)
        for y in 0..rows {
            for s in seq {
                row_step(&mut px, pw, y, &s.t);
            }
        }
    }
    Ok(Undone { width, height, px, pw, rows, rest })
}

/// Undoes the remaining steps on row `y`, with `a` and `b` (each at least as wide as any step) as work rows;
/// returns the ARGB row. With `ix`, the last step (colour indexing) writes indices there instead (and the
/// highest one into the `u32`), and the row returned is not meaningful.
fn undo_row<'a>(
    u: &'a Undone,
    y: usize,
    a: &'a mut [u32],
    b: &'a mut [u32],
    mut ix: Option<(&mut [u8], &mut u32)>,
) -> &'a [u32] {
    let pw = u.pw;
    let src = &u.px[y * pw..(y + 1) * pw];
    if u.rest.is_empty() {
        return src;
    }
    let (mut a, mut b) = (a, b);
    let mut cw = pw;
    // the first step reads the stored row itself when it can (no copy)
    let first = &u.rest[0];
    let done = match &first.t {
        Transform::SubtractGreen => {
            ungreen_to(src, &mut a[..pw]);
            1
        }
        Transform::Indexing { wbits, table: t, .. } if !(ix.is_some() && u.rest.len() == 1) => {
            cw = first.xsize as usize;
            unindex(src, &mut a[..cw], *wbits, t);
            1
        }
        Transform::Indexing { wbits, .. } => {
            // the only step, into indices
            if let Some((ix, top)) = ix.as_mut() {
                **top = (**top).max(index_row(src, &mut ix[..first.xsize as usize], *wbits));
            }
            return a;
        }
        _ => {
            a[..pw].copy_from_slice(src);
            0
        }
    };
    for (k, s) in u.rest.iter().enumerate().skip(done) {
        match &s.t {
            Transform::Color { bits, bw, mult } => uncolor(&mut a[..cw], y, *bits, *bw as usize, mult),
            Transform::SubtractGreen => ungreen(&mut a[..cw]),
            Transform::Indexing { wbits, table: t, .. } => {
                let nw = s.xsize as usize;
                match ix.as_mut() {
                    Some((ix, top)) if k + 1 == u.rest.len() => {
                        **top = (**top).max(index_row(&a[..cw], &mut ix[..nw], *wbits));
                    }
                    _ => {
                        unindex(&a[..cw], &mut b[..nw], *wbits, t);
                        std::mem::swap(&mut a, &mut b);
                    }
                }
                cw = nw;
            }
            Transform::Predictor { .. } => unreachable!("predictors are undone before the rows"),
        }
    }
    a
}

/// Undoes the transforms of an alpha stream and keeps the green channel: `width * height` bytes and the number
/// of rows decoded (the rest zero).
pub(crate) fn plane(img: Image) -> Result<(Vec<u8>, u32), ImagingError> {
    let u = undo_whole(img)?;
    let w = u.width as usize;
    let mut out = crate::imaging::raster::alloc_zeroed(w * u.height as usize)?;
    let mut a = vec![0u32; w.max(u.pw)];
    let mut b = vec![0u32; w.max(u.pw)];
    for (y, dst) in out.chunks_mut(w.max(1)).take(u.rows).enumerate() {
        let row = undo_row(&u, y, &mut a, &mut b, None);
        for (d, &p) in dst.iter_mut().zip(row) {
            *d = (p >> 8) as u8;
        }
    }
    Ok((out, u.rows as u32))
}

/// Undoes the transforms of `img` and builds the raster: rows not decoded (after damage) are zero. For
/// [`Out::Indexed`], also returns the colour table padded with transparent black up to the highest index used.
pub(crate) fn render(img: Image, out: Out, runner: &Runner) -> Result<(Raster, Vec<u32>), ImagingError> {
    let u = undo_whole(img)?;
    let (width, height, pw, rows) = (u.width, u.height, u.pw, u.rows);
    let table = match (out, u.rest.last()) {
        (Out::Indexed, Some(Step { t: Transform::Indexing { table, size, .. }, .. })) => Some((table, *size)),
        (Out::Indexed, _) => return Err(ImagingError::invalid("VP8L image is not indexed")),
        _ => None,
    };
    let fmt = format(out);
    let bpp = fmt.bytes_per_pixel();
    let shell = Raster::shell(width, height, fmt)?;
    let (w, tile) = (width as usize, TILE as usize);
    let tiles_x = w.div_ceil(tile);
    let u = &u;
    let bands = runner.bands(height, TILE, |y0, bh| {
        let bh = bh as usize;
        let mut tiles: Vec<Vec<u8>> = Vec::with_capacity(tiles_x);
        for tx in 0..tiles_x {
            tiles.push(crate::imaging::raster::alloc_zeroed(tile.min(w - tx * tile) * bh * bpp)?);
        }
        let mut a = vec![0u32; w.max(pw)];
        let mut b = vec![0u32; w.max(pw)];
        let mut ix = vec![0u8; if table.is_some() { w } else { 0 }];
        let mut top = 0u32;
        for r in 0..bh {
            let y = y0 as usize + r;
            if y >= rows {
                break;
            }
            let sink = table.is_some().then_some((&mut ix[..], &mut top));
            let a = undo_row(u, y, &mut a, &mut b, sink);
            for (tx, t) in tiles.iter_mut().enumerate() {
                let x0 = tx * tile;
                let tw = tile.min(w - x0);
                let dst = &mut t[r * tw * bpp..(r + 1) * tw * bpp];
                match out {
                    Out::Indexed => dst.copy_from_slice(&ix[x0..x0 + tw]),
                    Out::Rgb => rgb_row(&a[x0..x0 + tw], dst),
                    Out::Rgba => {
                        for (d, &p) in dst.as_chunks_mut::<4>().0.iter_mut().zip(&a[x0..x0 + tw]) {
                            *d = [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8];
                        }
                    }
                }
            }
        }
        Ok((tiles, top))
    })?;
    let mut all = Vec::with_capacity(shell.tile_count());
    let mut top = 0;
    for (tiles, t) in bands {
        top = top.max(t);
        all.extend(tiles.into_iter().map(Arc::new));
    }
    let raster = shell.with_tiles(all);
    let palette = match table {
        Some((t, size)) => t[..(top as usize + 1).max(size as usize)].to_vec(),
        None => Vec::new(),
    };
    Ok((raster, palette))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pixels whose bytes are mostly at the edges (0, 1, 127, 128, 254, 255) and sometimes anything.
    fn edgy(rng: &mut u64) -> u32 {
        let mut v = 0;
        for i in 0..4 {
            *rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let r = (*rng >> 33) as u32;
            let b = if r & 7 == 0 { (r >> 3) & 0xFF } else { [0, 1, 127, 128, 254, 255][(r >> 3) as usize % 6] };
            v |= b << (8 * i);
        }
        v
    }

    #[test]
    fn byte_lane_predictors_match_the_scalar_ones() {
        let mut rng = 1u64;
        for _ in 0..200_000 {
            let (l, t, tl, tr) = (edgy(&mut rng), edgy(&mut rng), edgy(&mut rng), edgy(&mut rng));
            for m in 0..16 {
                assert_eq!(predict_any(m, l, t, tl, tr), reference::predict(m, l, t, tl, tr), "mode {m}");
            }
        }
        // every byte pair of the clamps and select, in one lane and all four
        for a in 0..256u32 {
            for b in 0..256u32 {
                for c in [0u32, 1, 127, 128, 254, 255, a ^ b] {
                    let x = |v: u32| v * 0x0101_0101;
                    assert_eq!(clamp_full(x(a), x(b), x(c)), reference::clamp_full(x(a), x(b), x(c)));
                    assert_eq!(clamp_full(a, b << 8, c << 16), reference::clamp_full(a, b << 8, c << 16));
                    assert_eq!(select(x(a), x(b), x(c)), reference::select(x(a), x(b), x(c)));
                }
                assert_eq!(
                    clamp_half(a * 0x0101_0101, b * 0x0101_0101),
                    reference::clamp_half(a * 0x0101_0101, b * 0x0101_0101)
                );
                assert_eq!(
                    clamp_half((a << 24) | b, (b << 24) | a),
                    reference::clamp_half((a << 24) | b, (b << 24) | a)
                );
            }
        }
    }

    #[test]
    fn rows_match_the_scalar_ones() {
        let mut rng = 7u64;
        for (w, h, bits) in [(1usize, 4usize, 2), (2, 3, 2), (3, 5, 2), (17, 9, 2), (33, 6, 3), (64, 4, 4), (100, 3, 9)]
        {
            let bw = w.div_ceil(1 << bits);
            let bh = h.div_ceil(1 << bits);
            let modes: Vec<u8> = (0..bw * bh).map(|_| (edgy(&mut rng) % 16) as u8).collect();
            let px: Vec<u32> = (0..w * h).map(|_| edgy(&mut rng)).collect();
            let (mut a, mut b) = (px.clone(), px);
            for y in 0..h {
                unpredict_row(&mut a, w, y, bits, bw, &modes);
                if y == 0 {
                    unpredict_row(&mut b, w, y, bits, bw, &modes);
                } else {
                    reference::unpredict_row(&mut b, w, y, bits, bw, &modes);
                }
            }
            assert_eq!(a, b, "{w} x {h}");
        }
    }
}

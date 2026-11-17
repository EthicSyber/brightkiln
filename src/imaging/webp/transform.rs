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

#[inline(always)]
fn ch(v: u32, i: u32) -> i32 {
    ((v >> (8 * i)) & 0xFF) as i32
}

/// The left or top pixel, whichever is closer to the gradient estimate `left + top - top_left`.
#[inline(always)]
fn select(l: u32, t: u32, tl: u32) -> u32 {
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

#[inline(always)]
fn clamp_full(l: u32, t: u32, tl: u32) -> u32 {
    let mut v = 0;
    for i in 0..4 {
        v |= ((ch(l, i) + ch(t, i) - ch(tl, i)).clamp(0, 255) as u32) << (8 * i);
    }
    v
}

#[inline(always)]
fn clamp_half(a: u32, b: u32) -> u32 {
    let mut v = 0;
    for i in 0..4 {
        let (x, y) = (ch(a, i), ch(b, i));
        v |= ((x + (x - y) / 2).clamp(0, 255) as u32) << (8 * i);
    }
    v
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

/// Undoes mode `M` on `px[i0..i1]` (one block run inside a row after the first, not starting at its first pixel).
fn run<const M: u8>(px: &mut [u32], w: usize, i0: usize, i1: usize) {
    for i in i0..i1 {
        let p = predict::<M>(px[i - 1], px[i - w], px[i - w - 1], px[i - w + 1]);
        px[i] = add(px[i], p);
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
    px[row] = add(px[row], px[row - w]);
    let mrow = &modes[(y >> bits) * bw..];
    let mut x = 1;
    while x < w {
        let b = x >> bits;
        let end = ((b + 1) << bits).min(w);
        let (i0, i1) = (row + x, row + end);
        match mrow[b] {
            1 => run::<1>(px, w, i0, i1),
            2 => run::<2>(px, w, i0, i1),
            3 => run::<3>(px, w, i0, i1),
            4 => run::<4>(px, w, i0, i1),
            5 => run::<5>(px, w, i0, i1),
            6 => run::<6>(px, w, i0, i1),
            7 => run::<7>(px, w, i0, i1),
            8 => run::<8>(px, w, i0, i1),
            9 => run::<9>(px, w, i0, i1),
            10 => run::<10>(px, w, i0, i1),
            11 => run::<11>(px, w, i0, i1),
            12 => run::<12>(px, w, i0, i1),
            13 => run::<13>(px, w, i0, i1),
            _ => run::<0>(px, w, i0, i1),
        }
        x = end;
    }
}

#[inline(always)]
fn delta(m: u32, c: u32) -> i32 {
    ((m as u8 as i8 as i32) * (c as u8 as i8 as i32)) >> 5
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
            let r = (((v >> 16) & 0xFF) as i32 + delta(g2r, g)) as u32 & 0xFF;
            let b = ((v & 0xFF) as i32 + delta(g2b, g) + delta(r2b, r)) as u32 & 0xFF;
            *p = (v & 0xFF00_FF00) | (r << 16) | b;
        }
    }
}

/// Undoes subtract green.
fn ungreen(row: &mut [u32]) {
    for p in row {
        let v = *p;
        let g = (v >> 8) & 0xFF;
        *p = (v & 0xFF00_FF00) | ((v & 0x00FF_00FF).wrapping_add((g << 16) | g) & 0x00FF_00FF);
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

/// Undoes colour indexing: `dst` gets the colours of the packed row `src`.
fn unindex(src: &[u32], dst: &mut [u32], wbits: u32, table: &[u32]) {
    let n = dst.len();
    indices(src, n, wbits, |x, i| dst[x] = table[i as usize]);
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
    a[..pw].copy_from_slice(src);
    let mut cw = pw;
    for (k, s) in u.rest.iter().enumerate() {
        match &s.t {
            Transform::Color { bits, bw, mult } => uncolor(&mut a[..cw], y, *bits, *bw as usize, mult),
            Transform::SubtractGreen => ungreen(&mut a[..cw]),
            Transform::Indexing { wbits, table: t, .. } => {
                let nw = s.xsize as usize;
                match ix.as_mut() {
                    Some((ix, top)) if k + 1 == u.rest.len() => indices(&a[..cw], nw, *wbits, |x, i| {
                        ix[x] = i as u8;
                        **top = (**top).max(i);
                    }),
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
                    Out::Rgb => {
                        for (d, &p) in dst.as_chunks_mut::<3>().0.iter_mut().zip(&a[x0..x0 + tw]) {
                            *d = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
                        }
                    }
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

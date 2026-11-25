//! Resizing: nearest picks, exact copies and the separable float passes.

use super::crop::{copy_region, for_edge};
use super::kernel::{nearest_index, taps, Taps};
use super::{result_format, Resize, Sampler};
use crate::imaging::convert::encode_color;
use crate::imaging::filter::work::ALPHA_EPS;
use crate::imaging::filter::work::{FloatTiles, Work};
use crate::imaging::filter::Light;
use crate::imaging::{ConvertOptions, Depth, Dither, Edge, ImagingError, Mode, Raster, Runner};
use crate::surface::Rect;

/// The most working floats one block read holds before it is split.
const BLOCK: usize = 1 << 20;
/// The largest source window coordinate.
const MAX_WINDOW: f64 = (1u64 << 30) as f64;

/// `img` resized to `w` x `h` pixels (see the [module documentation](super) for how). A zero width or height gives
/// an empty image; an empty `img` can only be resized to an empty size.
///
/// ```
/// use brightkiln::imaging::resample::{resize, Resize, Sampler};
/// use brightkiln::imaging::{PixelFormat, Raster};
///
/// // box averaging by 2: each output pixel is the mean of a 2 x 2 block (here on the stored values)
/// let img = Raster::from_bytes(4, 2, PixelFormat::GREY8, &[0, 100, 40, 40, 100, 200, 40, 40]).unwrap();
/// let mut o = Resize { sampler: Sampler::Box, ..Default::default() };
/// o.base.light = brightkiln::imaging::filter::Light::Stored;
/// assert_eq!(resize(&img, 2, 1, &o).unwrap().to_bytes(), [100, 40]);
/// ```
pub fn resize(img: &Raster, w: u32, h: u32, o: &Resize) -> Result<Raster, ImagingError> {
    let (iw, ih) = (img.width(), img.height());
    let [x0, y0, sw, sh] = o.src.unwrap_or([0.0, 0.0, iw as f64, ih as f64]);
    let ok = |v: f64| v.is_finite() && v.abs() <= MAX_WINDOW;
    if !(ok(x0) && ok(y0) && ok(x0 + sw) && ok(y0 + sh)) {
        return Err(ImagingError::invalid("the source window must be finite and near the image"));
    }
    if o.src.is_some() && !(sw > 0.0 && sh > 0.0) {
        return Err(ImagingError::invalid("the source window must have a positive size"));
    }
    let picks = o.sampler == Sampler::Nearest;
    let edge = o.base.edge;
    if w == 0 || h == 0 {
        let fmt = if picks { for_edge(img, edge)?.format() } else { result_format(img) };
        let pal = if fmt == img.format() { img.palette().to_vec() } else { Vec::new() };
        let mut out = Raster::new(w, h, fmt)?;
        if !pal.is_empty() {
            out.set_palette(pal)?;
        }
        return Ok(out);
    }
    if iw == 0 || ih == 0 {
        return Err(ImagingError::invalid("an empty image can only be resized to an empty size"));
    }
    let mut runner = Runner::new(o.base.threads);
    if let Some(c) = &o.base.cancel {
        runner = runner.with_cancel(c.clone());
    }
    let whole = |v: f64| v == v.floor();
    if sw == w as f64 && sh == h as f64 && whole(x0) && whole(y0) {
        // scale 1, whole-pixel offset: an exact copy
        let src = if picks { for_edge(img, edge)? } else { as_result(img)? };
        return copy_region(&src, (x0 as i64, y0 as i64), (w, h), edge, &runner);
    }
    if picks {
        return nearest(img, (w, h), [x0, y0, sw, sh], edge, &runner);
    }
    if let Some(k) = integer_box(img, (w, h), [x0, y0, sw, sh], o) {
        return box_mean(img, (w, h), (x0 as u32, y0 as u32), k, &runner);
    }
    let linear = o.base.light != Light::Stored;
    let work = Work::sized(img, &o.base, linear, (w, h))?;
    let tx = taps(o.sampler, w, x0, sw)?;
    let ty = taps(o.sampler, h, y0, sh)?;
    if w as f64 / sw <= h as f64 / sh {
        rows_first(&work, img, &tx, &ty)
    } else {
        cols_first(&work, img, &tx, &ty)
    }
}

/// `img` scaled by `sx` and `sy`: [`resize`] to the scaled size, rounded to whole pixels (at least 1 for a
/// non-empty image), so the image's edges stay where they are.
pub fn resize_by(img: &Raster, sx: f64, sy: f64, o: &Resize) -> Result<Raster, ImagingError> {
    let size = |n: u32, s: f64| -> Result<u32, ImagingError> {
        if !(s.is_finite() && s > 0.0) {
            return Err(ImagingError::invalid("scale factors must be finite and positive"));
        }
        let v = (n as f64 * s).round();
        if v > u32::MAX as f64 {
            return Err(ImagingError::limit("the scaled image is too large"));
        }
        Ok(if n == 0 { 0 } else { (v as u32).max(1) })
    };
    resize(img, size(img.width(), sx)?, size(img.height(), sy)?, o)
}

/// The `w` x `h` region of `img` at sub-pixel position (`x`, `y`), resampled with `o`'s kernel (at scale 1;
/// whole-pixel positions give an exact copy). `o.src` is ignored.
///
/// ```
/// use brightkiln::imaging::resample::{crop_subpixel, Resize, Sampler};
/// use brightkiln::imaging::{filter::Light, PixelFormat, Raster};
///
/// let img = Raster::from_bytes(3, 1, PixelFormat::GREY8, &[0, 100, 200]).unwrap();
/// let mut o = Resize { sampler: Sampler::Bilinear, ..Default::default() };
/// o.base.light = Light::Stored;
/// assert_eq!(crop_subpixel(&img, 0.5, 0.0, 2, 1, &o).unwrap().to_bytes(), [50, 150]);
/// ```
pub fn crop_subpixel(img: &Raster, x: f64, y: f64, w: u32, h: u32, o: &Resize) -> Result<Raster, ImagingError> {
    if w == 0 || h == 0 {
        return resize(img, w, h, &Resize { src: None, ..o.clone() });
    }
    resize(img, w, h, &Resize { src: Some([x, y, w as f64, h as f64]), ..o.clone() })
}

/// The whole factors of a box downscale that [`box_mean`] computes exactly: stored values of an 8- or 16-bit
/// grey, grey + alpha, RGB or RGBA image, no dither, a whole-pixel window inside the image, and whole factors
/// along both axes.
fn integer_box(img: &Raster, (w, h): (u32, u32), win: [f64; 4], o: &Resize) -> Option<(u32, u32)> {
    let f = img.format();
    let direct = !matches!(f.mode, Mode::Indexed | Mode::Cmyk) && f.depth != Depth::F32;
    if o.sampler != Sampler::Box || o.base.light != Light::Stored || o.base.dither != Dither::None || !direct {
        return None;
    }
    let [x0, y0, sw, sh] = win;
    let (kx, ky) = (sw / w as f64, sh / h as f64);
    let whole = |v: f64| v == v.floor() && v >= 0.0;
    let ok = whole(x0) && whole(y0) && whole(kx) && whole(ky) && kx >= 1.0 && ky >= 1.0;
    (ok && x0 + sw <= img.width() as f64 && y0 + sh <= img.height() as f64).then_some((kx as u32, ky as u32))
}

/// A box downscale by whole factors `kx`, `ky` from (`x0`, `y0`), in integers: each result is its block's exact
/// mean rounded to the nearest code (halves up), colour weighted by alpha where there is alpha, as the float
/// path would give without its rounding.
fn box_mean(
    img: &Raster,
    (w, h): (u32, u32),
    (x0, y0): (u32, u32),
    (kx, ky): (u32, u32),
    runner: &Runner,
) -> Result<Raster, ImagingError> {
    let fmt = img.format();
    let nc = fmt.mode.channels();
    let alpha = fmt.mode.has_alpha();
    let wide = fmt.depth == Depth::U16;
    let bpp = fmt.bytes_per_pixel();
    let max: u128 = if wide { 65535 } else { 255 };
    let n = kx as u128 * ky as u128;
    // alpha sums at or below this give colour 0, as unpremultiplying floats does
    let eps = ALPHA_EPS as f64 * max as f64 * n as f64;
    runner.map_tiles(w, h, fmt, |r, px| {
        let rw = r.w as usize;
        let mut row = vec![0u8; rw * kx as usize * bpp];
        let mut sums = vec![0u128; rw * nc];
        let mut codes = vec![0u16; rw * nc];
        let code = |b: &[u8], c: usize| -> u128 {
            if wide {
                u16::from_ne_bytes([b[2 * c], b[2 * c + 1]]) as u128
            } else {
                b[c] as u128
            }
        };
        for (j, dst) in px.chunks_exact_mut(rw * bpp).enumerate() {
            sums.iter_mut().for_each(|s| *s = 0);
            for q in 0..ky {
                let sy = y0 + (r.y as u32 + j as u32) * ky + q;
                img.raw_row(x0 + r.x as u32 * kx, sy, &mut row);
                for (i, s) in sums.chunks_exact_mut(nc).enumerate() {
                    let block = i * kx as usize * bpp..(i + 1) * kx as usize * bpp;
                    for p in row[block].chunks_exact(bpp) {
                        if alpha {
                            let a = code(p, nc - 1);
                            s[nc - 1] += a;
                            for (c, v) in s[..nc - 1].iter_mut().enumerate() {
                                *v += code(p, c) * a;
                            }
                        } else {
                            for (c, v) in s.iter_mut().enumerate() {
                                *v += code(p, c);
                            }
                        }
                    }
                }
            }
            for (s, out) in sums.chunks_exact(nc).zip(codes.chunks_exact_mut(nc)) {
                if alpha {
                    let a = s[nc - 1];
                    out[nc - 1] = ((2 * a + n) / (2 * n)) as u16;
                    for c in 0..nc - 1 {
                        out[c] = if a as f64 > eps { ((2 * s[c] + a) / (2 * a)).min(max) as u16 } else { 0 };
                    }
                } else {
                    for c in 0..nc {
                        out[c] = ((2 * s[c] + n) / (2 * n)) as u16;
                    }
                }
            }
            if wide {
                dst.as_chunks_mut::<2>().0.iter_mut().zip(&codes).for_each(|(d, c)| *d = c.to_ne_bytes());
            } else {
                dst.iter_mut().zip(&codes).for_each(|(d, &c)| *d = c as u8);
            }
        }
        Ok(())
    })
}

/// `img` in its resampled format (indexed and CMYK converted).
fn as_result(img: &Raster) -> Result<Raster, ImagingError> {
    let fmt = result_format(img);
    if fmt == img.format() {
        Ok(img.clone())
    } else {
        img.convert(fmt, &ConvertOptions::default())
    }
}

/// Nearest pick: every output pixel is the stored pixel under its centre, in the image's own format.
fn nearest(
    img: &Raster,
    (w, h): (u32, u32),
    win: [f64; 4],
    edge: Edge,
    runner: &Runner,
) -> Result<Raster, ImagingError> {
    let src = for_edge(img, edge)?;
    let fmt = src.format();
    let bpp = fmt.bytes_per_pixel();
    let edge_px = match edge {
        Edge::Transparent => Some(vec![0u8; bpp]),
        Edge::Constant(c) => Some(encode_color(c, fmt, &ConvertOptions::default())?),
        _ => None,
    };
    let map = |n: u32, x0: f64, span: f64, size: u32| -> Vec<Option<u32>> {
        (0..n as usize).map(|i| edge.map(nearest_index(i, n, x0, span), size as i64).map(|v| v as u32)).collect()
    };
    let xs = map(w, win[0], win[2], src.width());
    let ys = map(h, win[1], win[3], src.height());
    let out = runner.map_tiles(w, h, fmt, |r, px| {
        let cols = &xs[r.x as usize..(r.x + r.w) as usize];
        let lo = cols.iter().flatten().min().copied();
        let hi = cols.iter().flatten().max().copied();
        let mut row = vec![0u8; lo.zip(hi).map_or(0, |(l, h)| (h - l + 1) as usize * bpp)];
        let rw = r.w as usize * bpp;
        for (j, dst) in px.chunks_exact_mut(rw).enumerate() {
            match ys[r.y as usize + j] {
                Some(sy) => {
                    if let Some(lo) = lo {
                        src.raw_row(lo, sy, &mut row);
                    }
                    for (d, sx) in dst.chunks_exact_mut(bpp).zip(cols) {
                        match sx {
                            Some(sx) => {
                                let s = (sx - lo.unwrap_or(0)) as usize * bpp;
                                d.copy_from_slice(&row[s..s + bpp]);
                            }
                            None => d.copy_from_slice(edge_px.as_deref().expect("edge colour")),
                        }
                    }
                }
                None => {
                    dst.chunks_exact_mut(bpp).for_each(|d| d.copy_from_slice(edge_px.as_deref().expect("edge colour")))
                }
            }
        }
        Ok(())
    })?;
    Ok(out.with_palette(src.palette().to_vec()))
}

/// Narrows a `i64` source span to the `i32` a region read takes.
fn rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect { x: x as i32, y: y as i32, w: w as i32, h: h as i32 }
}

/// Rows first: the horizontal pass makes `out_w` x (the rows `ty` reads) floats, the vertical pass the result.
fn rows_first(work: &Work, img: &Raster, tx: &Taps, ty: &Taps) -> Result<Raster, ImagingError> {
    let nc = work.nc;
    let (ylo, yhi) = ty.full_span();
    let out_w = tx.start.len() as u32;
    let ih = u32::try_from(yhi - ylo).map_err(|_| ImagingError::limit("the resize reads too many rows"))?;
    let inter = work.build_floats_sized(out_w, ih, |r| {
        let (a, b) = (r.x as usize, (r.x + r.w) as usize);
        let (k0, k1) = tx.span(a, b);
        let span = (k1 - k0) as usize;
        let rows = (BLOCK / (span * nc).max(1)).clamp(1, r.h as usize);
        let mut out = Vec::with_capacity(r.w as usize * r.h as usize * nc);
        let mut j = 0;
        while j < r.h as usize {
            let n = rows.min(r.h as usize - j);
            let v = work.read(img, rect(k0, ylo + r.y as i64 + j as i64, span as i64, n as i64))?;
            horizontal(Block { v: &v, span, rows: n, k0 }, tx, a..b, nc, &mut out);
            j += n;
        }
        Ok(out)
    })?;
    work.output(|r| {
        let mut v =
            vertical_from(work, &inter, (r.x as usize, r.w as usize), ty, r.y as usize..(r.y + r.h) as usize, ylo, nc);
        work.unpremultiply(&mut v);
        Ok(v)
    })
}

/// Columns first: the vertical pass makes (the columns `tx` reads) x `out_h` floats, the horizontal pass the
/// result.
fn cols_first(work: &Work, img: &Raster, tx: &Taps, ty: &Taps) -> Result<Raster, ImagingError> {
    let nc = work.nc;
    let (xlo, xhi) = tx.full_span();
    let out_h = ty.start.len() as u32;
    let iw = u32::try_from(xhi - xlo).map_err(|_| ImagingError::limit("the resize reads too many columns"))?;
    let inter = work.build_floats_sized(iw, out_h, |r| {
        let mut out = vec![0.0f32; r.w as usize * r.h as usize * nc];
        let src = |k: i64, n: usize, x: usize, cw: usize| {
            work.read(img, rect(xlo + r.x as i64 + x as i64, k, cw as i64, n as i64))
        };
        vertical(src, ty, r.y as usize..(r.y + r.h) as usize, r.w as usize, nc, &mut out)?;
        Ok(out)
    })?;
    work.output(|r| {
        let (a, b) = (r.x as usize, (r.x + r.w) as usize);
        let (k0, k1) = tx.span(a, b);
        let span = (k1 - k0) as usize;
        let rows = (BLOCK / (span * nc).max(1)).clamp(1, r.h as usize);
        let mut out = Vec::with_capacity(r.w as usize * r.h as usize * nc);
        let mut j = 0;
        while j < r.h as usize {
            let n = rows.min(r.h as usize - j);
            let v = work.read_inside(&inter, rect(k0 - xlo, r.y as i64 + j as i64, span as i64, n as i64));
            horizontal(Block { v: &v, span, rows: n, k0 }, tx, a..b, nc, &mut out);
            j += n;
        }
        work.unpremultiply(&mut out);
        Ok(out)
    })
}

/// The vertical pass of an output tile over the float intermediate (rows `ylo..` of the source).
fn vertical_from(
    work: &Work,
    inter: &FloatTiles,
    (x, w): (usize, usize),
    ty: &Taps,
    outs: std::ops::Range<usize>,
    ylo: i64,
    nc: usize,
) -> Vec<f32> {
    let mut out = vec![0.0f32; w * outs.len() * nc];
    let src = |k: i64, n: usize, cx: usize, cw: usize| -> Result<Vec<f32>, ImagingError> {
        Ok(work.read_inside(inter, rect((x + cx) as i64, k - ylo, cw as i64, n as i64)))
    };
    vertical(src, ty, outs, w, nc, &mut out).expect("reads inside the intermediate do not fail");
    out
}

/// Rows of source pixels read for the horizontal pass: `rows` rows of `span` pixels from source column `k0`.
struct Block<'a> {
    v: &'a [f32],
    span: usize,
    rows: usize,
    k0: i64,
}

/// Horizontal pass over a block: outputs `outs` of each row, appended to `out`.
fn horizontal(b: Block, t: &Taps, outs: std::ops::Range<usize>, nc: usize, out: &mut Vec<f32>) {
    match nc {
        1 => horizontal_n::<1>(b, t, outs, out),
        2 => horizontal_n::<2>(b, t, outs, out),
        3 => horizontal_n::<3>(b, t, outs, out),
        _ => horizontal_n::<4>(b, t, outs, out),
    }
}

fn horizontal_n<const N: usize>(b: Block, t: &Taps, outs: std::ops::Range<usize>, out: &mut Vec<f32>) {
    let k0 = b.k0;
    for row in b.v.chunks_exact(b.span * N).take(b.rows) {
        let px = row.as_chunks::<N>().0;
        for i in outs.clone() {
            let (s, ws) = t.get(i);
            let base = (s - k0) as usize;
            let mut acc = [0.0f32; N];
            for (w, p) in ws.iter().zip(&px[base..base + ws.len()]) {
                for c in 0..N {
                    acc[c] += w * p[c];
                }
            }
            out.extend_from_slice(&acc);
        }
    }
}

/// Vertical pass: output rows `outs` (counted from the first, written to `out`, `w` pixels each) as the weighted
/// sum of source rows; `src(k, n, x, cw)` reads `n` rows from source row `k`, columns `x..x + cw` of the pass.
/// Reads are split into blocks of at most [`BLOCK`] floats where a block of whole rows would be larger.
fn vertical(
    src: impl Fn(i64, usize, usize, usize) -> Result<Vec<f32>, ImagingError>,
    t: &Taps,
    outs: std::ops::Range<usize>,
    w: usize,
    nc: usize,
    out: &mut [f32],
) -> Result<(), ImagingError> {
    let first = outs.start;
    let mut i = outs.start;
    while i < outs.end {
        // the most output rows whose source rows fit one block of full width, at least one; a later row's window
        // can start before an earlier one's (windows clamped at the edges of a large upscale), so the block starts
        // at the lowest
        let (mut k0, mut k1) = t.span(i, i + 1);
        let mut j = i + 1;
        while j < outs.end {
            let (b, e) = t.span(j, j + 1);
            let (n0, n1) = (b.min(k0), e.max(k1));
            if (n1 - n0) as usize * w * nc > BLOCK {
                break;
            }
            (k0, k1) = (n0, n1);
            j += 1;
        }
        let rows = (k1 - k0) as usize;
        // columns per strip, so one strip's read stays within a block
        let cw = (BLOCK / (rows * nc).max(1)).clamp(1, w);
        let mut x = 0;
        while x < w {
            let n = cw.min(w - x);
            let v = src(k0, rows, x, n)?;
            let rw = n * nc;
            for o in i..j {
                let (s, ws) = t.get(o);
                let dst = &mut out[((o - first) * w + x) * nc..((o - first) * w + x) * nc + rw];
                for (q, wt) in ws.iter().enumerate() {
                    let r = (s - k0) as usize + q;
                    let row = &v[r * rw..r * rw + rw];
                    for (d, p) in dst.iter_mut().zip(row) {
                        *d += wt * p;
                    }
                }
            }
            x += n;
        }
        i = j;
    }
    Ok(())
}

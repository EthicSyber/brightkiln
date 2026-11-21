//! The output stage: inverse DCT of every block into component planes, upsampling with exact integer weights,
//! colour conversion and writing the raster's tiles, on a [`Runner`]'s threads.

use super::idct::idct_scaled;
use super::{CmykOutput, JpegColor, Upsampling};
use crate::imaging::{Depth, ImagingError, Mode, PixelFormat, Raster, Runner};
use std::borrow::Cow;
use std::sync::Mutex;

/// One component's coefficients and geometry.
pub(crate) struct CompData<'a> {
    /// Quantized coefficients, 64 per block in natural order, blocks row by row (`bw` per row).
    pub(crate) coef: &'a [i16],
    /// Lossless files: the samples (`bw` by `bh`), used instead of `coef`.
    pub(crate) samples: Option<&'a [u16]>,
    /// The quantization table in natural order.
    pub(crate) q: [u16; 64],
    /// Blocks per row and rows of blocks held (samples for lossless files).
    pub(crate) bw: usize,
    pub(crate) bh: usize,
    /// The component's own size in output samples (reduced with the output).
    pub(crate) cw: usize,
    pub(crate) ch: usize,
    /// Sampling factors.
    pub(crate) h: usize,
    pub(crate) v: usize,
}

/// What to render.
pub(crate) struct Job<'a> {
    /// The output size (reduced when `n` is below 8).
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) precision: u8,
    pub(crate) hmax: usize,
    pub(crate) vmax: usize,
    pub(crate) comps: Vec<CompData<'a>>,
    pub(crate) color: JpegColor,
    /// Four-component data is stored inverted (0 = full ink), as files with an APP14 segment store it.
    pub(crate) inverted: bool,
    pub(crate) cmyk: CmykOutput,
    pub(crate) upsampling: Upsampling,
    /// Samples per block side in the output: 8 at full size, 4, 2 or 1 for reduced output (8 for lossless files).
    pub(crate) n: usize,
}

fn alloc<T: Clone + Default>(n: usize) -> Result<Vec<T>, ImagingError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory for the image"))?;
    v.resize(n, T::default());
    Ok(v)
}

/// Block rows per item when planes are inverse-transformed on threads (a fixed cut, so results do not depend on the
/// thread count).
const BAND_BLOCKS: usize = 16;

/// Images with fewer stored samples than this (all components, at full size) render on one thread: starting threads
/// would cost more than they save.
const SMALL: usize = 1 << 16;

/// Inverse-transforms block rows `by0..` of a component into `out`, which holds those rows' samples (`bw * n` per
/// row, `n` rows per block row).
fn idct_rows(c: &CompData, precision: u8, n: usize, by0: usize, out: &mut [u16]) {
    let pw = c.bw * n;
    let center = 1i32 << (precision - 1);
    let maxv = (1i32 << precision) - 1;
    let mut deq = [0i32; 64];
    let mut px = [0i32; 64];
    for (k, rows) in out.chunks_mut(pw * n).enumerate() {
        let by = by0 + k;
        for bx in 0..c.bw {
            let blk = &c.coef[(by * c.bw + bx) * 64..][..64];
            for i in 0..64 {
                deq[i] = blk[i] as i32 * c.q[i] as i32;
            }
            idct_scaled(&deq, n, &mut px);
            for y in 0..n {
                let row = &mut rows[y * pw + bx * n..][..n];
                for x in 0..n {
                    row[x] = (px[y * n + x] + center).clamp(0, maxv) as u16;
                }
            }
        }
    }
}

/// A component's samples at output resolution and the plane's row width.
type Plane<'a> = (Cow<'a, [u16]>, usize);

/// Inverse-transforms every block of every component into a plane of `bw * n` by `bh * n` samples (a lossless
/// component's samples are its plane), in bands of [`BAND_BLOCKS`] block rows on the runner's threads; returns each
/// plane and its row width.
fn planes<'a>(job: &Job<'a>, runner: &Runner) -> Result<Vec<Plane<'a>>, ImagingError> {
    let n = job.n;
    let mut out: Vec<(Option<Vec<u16>>, usize)> = Vec::with_capacity(job.comps.len());
    for c in &job.comps {
        match c.samples {
            Some(_) => out.push((None, c.bw)),
            None => out.push((Some(alloc::<u16>(c.bw * n * c.bh * n)?), c.bw * n)),
        }
    }
    {
        // one slot per (component, band), each holding its band's part of the plane
        let mut slots = Vec::new();
        for (ci, (p, pw)) in out.iter_mut().enumerate() {
            if let Some(p) = p {
                for (b, part) in p.chunks_mut(BAND_BLOCKS * n * *pw).enumerate() {
                    slots.push((ci, b * BAND_BLOCKS, Mutex::new(part)));
                }
            }
        }
        runner.items(slots.len(), |i| {
            let (ci, by0, part) = &slots[i];
            let mut part = part.lock().unwrap_or_else(|e| e.into_inner());
            idct_rows(&job.comps[*ci], job.precision, n, *by0, &mut part);
            Ok(())
        })?;
    }
    Ok(out
        .into_iter()
        .zip(&job.comps)
        .map(|((p, pw), c)| match (p, c.samples) {
            (Some(p), _) => (Cow::Owned(p), pw),
            (None, Some(s)) => (Cow::Borrowed(s), pw),
            (None, None) => unreachable!("a component has coefficients or samples"),
        })
        .collect())
}

/// Widens a `p`-bit sample to `to` bits by repeating its bits (exact when `p` is `to`).
fn widen(v: u32, p: u8, to: u32) -> u32 {
    let p = p as u32;
    if p == to {
        return v;
    }
    let (mut o, mut have) = (0u32, 0u32);
    while have < to {
        o = o << p | v;
        have += p;
    }
    o >> (have - to)
}

/// For each output position: the two nearest sample positions and the weight of the second, out of `2 * max`.
fn axis(out: usize, len: usize, f: usize, max: usize) -> Vec<(usize, usize, u32)> {
    let den = 2 * max as i64;
    (0..out)
        .map(|x| {
            let num = (2 * x as i64 + 1) * f as i64 - max as i64;
            let i0 = num.div_euclid(den);
            let fr = num.rem_euclid(den) as u32;
            let last = len as i64 - 1;
            (i0.clamp(0, last) as usize, (i0 + 1).clamp(0, last) as usize, fr)
        })
        .collect()
}

/// Renders the job into a raster on `runner`'s threads.
///
/// The planes are inverse-transformed in fixed bands, then the raster is built tile by tile; every output sample
/// depends only on its position, so the result is the same for any thread count.
pub(crate) fn render(job: &Job, runner: &Runner) -> Result<Raster, ImagingError> {
    let (w, h) = (job.w as usize, job.h as usize);
    let samples: usize = job.comps.iter().map(|c| c.bw * c.bh * if c.samples.is_some() { 1 } else { 64 }).sum();
    let small;
    let runner = if samples < SMALL {
        small = runner.single();
        &small
    } else {
        runner
    };
    let mode = match job.color {
        JpegColor::Grey => Mode::Grey,
        JpegColor::YCbCr | JpegColor::Rgb => Mode::Rgb,
        JpegColor::Cmyk | JpegColor::Ycck => match job.cmyk {
            CmykOutput::Rgb => Mode::Rgb,
            CmykOutput::Keep => Mode::Cmyk,
        },
    };
    let depth = if job.precision <= 8 { Depth::U8 } else { Depth::U16 };
    let fmt = PixelFormat::new(mode, depth);
    let planes = planes(job, runner)?;
    let haxes: Vec<_> = job.comps.iter().map(|c| axis(w, c.cw, c.h, job.hmax)).collect();
    let vaxes: Vec<_> = job.comps.iter().map(|c| axis(h, c.ch, c.v, job.vmax)).collect();
    let out = Out { job, planes: &planes, haxes: &haxes, vaxes: &vaxes, depth, bpp: fmt.bytes_per_pixel() };
    runner.map_tiles(job.w, job.h, fmt, |r, px| {
        let (x0, x1) = (r.x as usize, (r.x + r.w) as usize);
        let stride = r.w as usize * out.bpp;
        let mut rows: Vec<Vec<u32>> = job.comps.iter().map(|_| vec![0u32; x1 - x0]).collect();
        for (k, line) in px.chunks_mut(stride).enumerate() {
            out.row(r.y as usize + k, x0, x1, &mut rows, line);
        }
        Ok(())
    })
}

/// What the output stage reads.
struct Out<'j, 'a> {
    job: &'j Job<'a>,
    planes: &'j [Plane<'a>],
    haxes: &'j [Vec<(usize, usize, u32)>],
    vaxes: &'j [Vec<(usize, usize, u32)>],
    depth: Depth,
    bpp: usize,
}

impl Out<'_, '_> {
    /// Writes pixels `x0..x1` of output row `y` into `line`, using `rows` (one per component, `x1 - x0` long) as
    /// scratch.
    fn row(&self, y: usize, x0: usize, x1: usize, rows: &mut [Vec<u32>], line: &mut [u8]) {
        let job = self.job;
        let maxv = (1u32 << job.precision) - 1;
        let nearest = job.upsampling == Upsampling::Nearest;
        let depth = self.depth;
        let bits = if depth == Depth::U8 { 8 } else { 16 };
        let center = 1i64 << (job.precision - 1);
        for (ci, c) in job.comps.iter().enumerate() {
            let (p, pw) = (&self.planes[ci].0, self.planes[ci].1);
            let row = &mut rows[ci];
            if c.h == job.hmax && c.v == job.vmax {
                let src = &p[y * pw + x0..][..x1 - x0];
                for (o, &s) in row.iter_mut().zip(src) {
                    *o = s as u32;
                }
            } else if nearest {
                let sy = (y * c.v / job.vmax).min(c.ch - 1);
                for (x, o) in (x0..x1).zip(row.iter_mut()) {
                    *o = p[sy * pw + (x * c.h / job.hmax).min(c.cw - 1)] as u32;
                }
            } else {
                let (r0, r1, fy) = self.vaxes[ci][y];
                let dy = 2 * job.vmax as u32;
                let dx = 2 * job.hmax as u32;
                let half = dx * dy / 2;
                let (a, b) = (&p[r0 * pw..], &p[r1 * pw..]);
                for (o, &(c0, c1, fx)) in row.iter_mut().zip(&self.haxes[ci][x0..x1]) {
                    let top = a[c0] as u32 * (dx - fx) + a[c1] as u32 * fx;
                    let bot = b[c0] as u32 * (dx - fx) + b[c1] as u32 * fx;
                    *o = (top * (dy - fy) + bot * fy + half) / (dx * dy);
                }
            }
        }
        let mut k = 0;
        let mut put = |v: u32| {
            let v = widen(v, job.precision, bits);
            if depth == Depth::U8 {
                line[k] = v as u8;
                k += 1;
            } else {
                line[k..k + 2].copy_from_slice(&(v as u16).to_ne_bytes());
                k += 2;
            }
        };
        // i64: at 16 bits the products pass i32's range
        let ycc = |yv: u32, cb: u32, cr: u32| -> [u32; 3] {
            let (yv, cb, cr) = (yv as i64, cb as i64 - center, cr as i64 - center);
            let r = yv + ((91881 * cr + 32768) >> 16);
            let g = yv + ((-22554 * cb - 46802 * cr + 32768) >> 16);
            let b = yv + ((116130 * cb + 32768) >> 16);
            [r, g, b].map(|v| v.clamp(0, maxv as i64) as u32)
        };
        for x in 0..x1 - x0 {
            match job.color {
                JpegColor::Grey => put(rows[0][x]),
                JpegColor::Rgb => {
                    for r in rows.iter().take(3) {
                        put(r[x]);
                    }
                }
                JpegColor::YCbCr => {
                    for v in ycc(rows[0][x], rows[1][x], rows[2][x]) {
                        put(v);
                    }
                }
                JpegColor::Cmyk | JpegColor::Ycck => {
                    let s = if job.color == JpegColor::Ycck {
                        // YCCK holds the colour of the complemented samples (as libjpeg converts them)
                        let c = ycc(rows[0][x], rows[1][x], rows[2][x]);
                        [maxv - c[0], maxv - c[1], maxv - c[2], rows[3][x]]
                    } else {
                        [rows[0][x], rows[1][x], rows[2][x], rows[3][x]]
                    };
                    let ink = s.map(|v| if job.inverted { maxv - v } else { v });
                    match job.cmyk {
                        CmykOutput::Keep => {
                            for v in ink {
                                put(v);
                            }
                        }
                        CmykOutput::Rgb => {
                            for v in &ink[..3] {
                                let m = maxv as u64;
                                put((((m - *v as u64) * (m - ink[3] as u64) + m / 2) / m) as u32);
                            }
                        }
                    }
                }
            }
        }
    }
}

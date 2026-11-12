//! The output stage: inverse DCT of every block into component planes, upsampling with exact integer weights,
//! colour conversion and writing the raster's rows.

use super::idct::idct_scaled;
use super::{CmykOutput, JpegColor, Upsampling};
use crate::imaging::{Depth, ImagingError, Mode, PixelFormat, Raster};
use std::borrow::Cow;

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

/// Inverse-transforms every block of a component into a plane of `bw * n` by `bh * n` samples (a lossless
/// component's samples are its plane); returns the plane and its row width.
fn plane<'a>(c: &CompData<'a>, precision: u8, n: usize) -> Result<(Cow<'a, [u16]>, usize), ImagingError> {
    if let Some(s) = c.samples {
        return Ok((Cow::Borrowed(s), c.bw));
    }
    let pw = c.bw * n;
    let mut out = alloc::<u16>(pw * c.bh * n)?;
    let center = 1i32 << (precision - 1);
    let maxv = (1i32 << precision) - 1;
    let mut deq = [0i32; 64];
    let mut px = [0i32; 64];
    for by in 0..c.bh {
        for bx in 0..c.bw {
            let blk = &c.coef[(by * c.bw + bx) * 64..][..64];
            for i in 0..64 {
                deq[i] = blk[i] as i32 * c.q[i] as i32;
            }
            idct_scaled(&deq, n, &mut px);
            for y in 0..n {
                let row = &mut out[(by * n + y) * pw + bx * n..][..n];
                for x in 0..n {
                    row[x] = (px[y * n + x] + center).clamp(0, maxv) as u16;
                }
            }
        }
    }
    Ok((Cow::Owned(out), pw))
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

/// Renders the job into a raster.
pub(crate) fn render(job: &Job) -> Result<Raster, ImagingError> {
    let (w, h) = (job.w as usize, job.h as usize);
    let maxv = (1u32 << job.precision) - 1;
    let planes = job.comps.iter().map(|c| plane(c, job.precision, job.n)).collect::<Result<Vec<_>, _>>()?;
    let mode = match job.color {
        JpegColor::Grey => Mode::Grey,
        JpegColor::YCbCr | JpegColor::Rgb => Mode::Rgb,
        JpegColor::Cmyk | JpegColor::Ycck => match job.cmyk {
            CmykOutput::Rgb => Mode::Rgb,
            CmykOutput::Keep => Mode::Cmyk,
        },
    };
    let depth = if job.precision <= 8 { Depth::U8 } else { Depth::U16 };
    let bits = if depth == Depth::U8 { 8 } else { 16 };
    let fmt = PixelFormat::new(mode, depth);
    let mut raster = Raster::new(job.w, job.h, fmt)?;
    let nearest = job.upsampling == Upsampling::Nearest;
    let haxes: Vec<_> = job.comps.iter().map(|c| axis(w, c.cw, c.h, job.hmax)).collect();
    let vaxes: Vec<_> = job.comps.iter().map(|c| axis(h, c.ch, c.v, job.vmax)).collect();
    let mut rows: Vec<Vec<u32>> = job.comps.iter().map(|_| vec![0u32; w]).collect();
    let mut out = vec![0u8; w * fmt.bytes_per_pixel()];
    let center = 1i64 << (job.precision - 1);
    for y in 0..h {
        for (ci, c) in job.comps.iter().enumerate() {
            let (p, pw) = (&planes[ci].0, planes[ci].1);
            let row = &mut rows[ci];
            if c.h == job.hmax && c.v == job.vmax {
                let src = &p[y * pw..][..w];
                for (o, &s) in row.iter_mut().zip(src) {
                    *o = s as u32;
                }
            } else if nearest {
                let sy = (y * c.v / job.vmax).min(c.ch - 1);
                for (x, o) in row.iter_mut().enumerate() {
                    *o = p[sy * pw + (x * c.h / job.hmax).min(c.cw - 1)] as u32;
                }
            } else {
                let (r0, r1, fy) = vaxes[ci][y];
                let dy = 2 * job.vmax as u32;
                let dx = 2 * job.hmax as u32;
                let half = dx * dy / 2;
                let (a, b) = (&p[r0 * pw..], &p[r1 * pw..]);
                for (o, &(c0, c1, fx)) in row.iter_mut().zip(&haxes[ci]) {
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
                out[k] = v as u8;
                k += 1;
            } else {
                out[k..k + 2].copy_from_slice(&(v as u16).to_ne_bytes());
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
        for x in 0..w {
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
                        let c = ycc(rows[0][x], rows[1][x], rows[2][x]);
                        [c[0], c[1], c[2], rows[3][x]]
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
        raster.put_row(0, y as u32, &out);
    }
    Ok(raster)
}

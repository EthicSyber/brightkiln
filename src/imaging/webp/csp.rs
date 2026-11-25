//! RGB(A) to the encoder's YUV 4:2:0, as libwebp converts without its "sharp" option: luma per pixel in 16-bit
//! fixed point, chroma from each 2 x 2 block averaged in a linear light (gamma 0.8 tables) and, where the block is
//! partly transparent, weighted by alpha. With `exact` off, the colour under clear pixels is then smoothed (clear
//! 8 x 8 blocks flattened, partly clear ones given their visible pixels' average luma) for a smaller file.

use super::vp8_enc::Source;
use super::vp8_tables::{GAMMA_TO_LINEAR, LINEAR_TO_GAMMA};
use crate::imaging::{ImagingError, Raster, Runner};
use std::sync::atomic::{AtomicBool, Ordering};

const YUV_FIX: u32 = 16;

#[inline]
fn to_y(r: u8, g: u8, b: u8) -> u8 {
    let l = 16839 * r as i32 + 33059 * g as i32 + 6420 * b as i32;
    ((l + (1 << 15) + (16 << YUV_FIX)) >> YUV_FIX) as u8
}

#[inline]
fn clip_uv(v: i32) -> u8 {
    let v = (v + (1 << 17) + (128 << (YUV_FIX + 2))) >> (YUV_FIX + 2);
    v.clamp(0, 255) as u8
}

/// U and V from sums of four (in the gamma-corrected scale libwebp uses).
#[inline]
fn to_uv(r: i32, g: i32, b: i32) -> (u8, u8) {
    (clip_uv(-9719 * r - 19081 * g + 28800 * b), clip_uv(28800 * r - 24116 * g - 4684 * b))
}

#[inline]
fn lin(v: u8) -> u32 {
    GAMMA_TO_LINEAR[v as usize] as u32
}

/// A linear sum of four (`shift` 1 for a sum of two) back to the gamma scale, times four.
#[inline]
fn gamma(base: u32, shift: u32) -> i32 {
    let v = base << shift;
    let pos = (v >> 9) as usize;
    let x = v & 511;
    let y = LINEAR_TO_GAMMA[pos + 1] * x + LINEAR_TO_GAMMA[pos] * (512 - x);
    ((y + 64) >> 7) as i32
}

/// The alpha-weighted gamma average of up to four samples (`a` their weights, `total` their sum).
#[inline]
fn weighted(v: [u8; 4], a: [u8; 4], total: u32) -> i32 {
    let sum: u32 = v.iter().zip(a).map(|(&s, w)| w as u32 * lin(s)).sum();
    gamma(((sum as u64 * ((1u64 << 19) / total as u64)) >> 17) as u32, 0)
}

/// The source planes of an 8-bit sRGB RGB or RGBA raster (other formats are converted to RGBA first by the
/// caller): padded YUV, and the alpha plane when a pixel is not opaque. Rows are read from the raster's tiles
/// inside the bands (no copy of the whole image).
pub(crate) fn convert(r: &Raster, exact: bool, runner: &Runner) -> Result<(Source, Option<Vec<u8>>), ImagingError> {
    let (w, h) = (r.width(), r.height());
    let (wu, hu) = (w as usize, h as usize);
    let bpp = r.format().bytes_per_pixel();
    debug_assert!(bpp == 3 || bpp == 4);
    let mbw = wu.div_ceil(16);
    let mbh = hu.div_ceil(16);
    let (ys, uvs) = (mbw * 16, mbw * 8);
    let alloc = |n: usize| -> Result<Vec<u8>, ImagingError> {
        let mut v = Vec::new();
        v.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
        v.resize(n, 0);
        Ok(v)
    };
    let mut y = alloc(ys * mbh * 16)?;
    let mut u = alloc(uvs * mbh * 8)?;
    let mut v = alloc(uvs * mbh * 8)?;
    // the alpha plane, while it may be needed
    let mut a = if bpp == 4 { alloc(wu * hu)? } else { Vec::new() };
    let (cw, ch) = (wu.div_ceil(2), hu.div_ceil(2));
    // one row as RGBA (opaque for RGB)
    let read = |row: usize, out: &mut [u8], raw: &mut [u8]| {
        if bpp == 4 {
            r.raw_row(0, row as u32, out);
        } else {
            r.raw_row(0, row as u32, raw);
            for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(raw.as_chunks::<3>().0) {
                *o = [p[0], p[1], p[2], 255];
            }
        }
    };
    // in bands of rows on the runner's threads (each value depends only on its own pixels)
    const BAND: usize = 32;
    let not_opaque = AtomicBool::new(false);
    let abands: Vec<&mut [u8]> = if bpp == 4 { a.chunks_mut(wu * BAND).collect() } else { Vec::new() };
    let mut abands = abands.into_iter();
    let bands: Vec<(&mut [u8], Option<&mut [u8]>)> = y.chunks_mut(ys * BAND).map(|b| (b, abands.next())).collect();
    runner.each(bands, |i, (band, mut ab)| {
        let (mut px, mut raw) = (vec![0u8; wu * 4], vec![0u8; wu * 3]);
        let mut seen = false;
        for (k, ln) in band.chunks_exact_mut(ys).enumerate() {
            let row = i * BAND + k;
            if row >= hu {
                break;
            }
            read(row, &mut px, &mut raw);
            for (o, p) in ln.iter_mut().zip(px.as_chunks::<4>().0) {
                *o = to_y(p[0], p[1], p[2]);
            }
            if let Some(ab) = ab.as_deref_mut() {
                for (o, p) in ab[k * wu..(k + 1) * wu].iter_mut().zip(px.as_chunks::<4>().0) {
                    *o = p[3];
                    seen |= p[3] != 255;
                }
            }
        }
        if seen {
            not_opaque.store(true, Ordering::Relaxed);
        }
        Ok(())
    })?;
    let bands: Vec<(&mut [u8], &mut [u8])> = u.chunks_mut(uvs * BAND).zip(v.chunks_mut(uvs * BAND)).collect();
    runner.each(bands, |i, (ub, vb)| {
        let (mut r0, mut r1, mut raw) = (vec![0u8; wu * 4], vec![0u8; wu * 4], vec![0u8; wu * 3]);
        for (k, (ul, vl)) in ub.chunks_exact_mut(uvs).zip(vb.chunks_exact_mut(uvs)).enumerate() {
            let cy = i * BAND + k;
            if cy >= ch {
                break;
            }
            let y0 = 2 * cy;
            let y1 = (2 * cy + 1).min(hu - 1);
            read(y0, &mut r0, &mut raw);
            read(y1, &mut r1, &mut raw);
            for cx in 0..cw {
                let x0 = 2 * cx;
                let x1 = (2 * cx + 1).min(wu - 1);
                let at = |row: &[u8], xx: usize| -> [u8; 4] { row[xx * 4..xx * 4 + 4].try_into().unwrap() };
                // the block's pixels (a lone column or row counts twice, as libwebp sums it)
                let q = [at(&r0, x0), at(&r0, x1), at(&r1, x0), at(&r1, x1)];
                let a: u32 = q.iter().map(|p| p[3] as u32).sum();
                let mut c = [0i32; 3];
                for (k, ck) in c.iter_mut().enumerate() {
                    let vals = [q[0][k], q[1][k], q[2][k], q[3][k]];
                    *ck = if a == 4 * 255 || a == 0 {
                        gamma(vals.iter().map(|&s| lin(s)).sum(), 0)
                    } else {
                        weighted(vals, [q[0][3], q[1][3], q[2][3], q[3][3]], a)
                    };
                }
                let (uu, vv) = to_uv(c[0], c[1], c[2]);
                ul[cx] = uu;
                vl[cx] = vv;
            }
        }
        Ok(())
    })?;
    let plane = if not_opaque.load(Ordering::Relaxed) {
        if !exact {
            cleanup((&mut y, &mut u, &mut v), (ys, uvs), &a, (wu, hu));
        }
        Some(a)
    } else {
        None
    };
    // pad by repeating the last column and row
    pad(&mut y, ys, wu, hu, mbh * 16);
    pad(&mut u, uvs, cw, ch, mbh * 8);
    pad(&mut v, uvs, cw, ch, mbh * 8);
    Ok((Source { width: w, height: h, mbw, mbh, y, u, v }, plane))
}

fn pad(p: &mut [u8], s: usize, w: usize, h: usize, rows: usize) {
    for r in 0..h {
        let last = p[r * s + w - 1];
        p[r * s + w..r * s + s].fill(last);
    }
    for r in h..rows {
        p.copy_within((h - 1) * s..h * s, r * s);
    }
}

/// Gives the clear pixels of a block the average luma of its visible ones; true when the block is all clear.
fn smoothen(a: &[u8], aw: usize, y: &mut [u8], ys: usize, (x0, y0): (usize, usize), (bw, bh): (usize, usize)) -> bool {
    let (mut sum, mut n) = (0u32, 0u32);
    for j in 0..bh {
        for i in 0..bw {
            if a[(y0 + j) * aw + x0 + i] != 0 {
                n += 1;
                sum += y[(y0 + j) * ys + x0 + i] as u32;
            }
        }
    }
    if n > 0 && n < (bw * bh) as u32 {
        let avg = (sum / n) as u8;
        for j in 0..bh {
            for i in 0..bw {
                if a[(y0 + j) * aw + x0 + i] == 0 {
                    y[(y0 + j) * ys + x0 + i] = avg;
                }
            }
        }
    }
    n == 0
}

/// libwebp's clean-up of transparent areas, in YUV: 8 x 8 blocks all clear take the values of the first clear
/// block of their run (so they cost almost nothing), partly clear ones are smoothed.
fn cleanup((y, u, v): (&mut [u8], &mut [u8], &mut [u8]), (ys, uvs): (usize, usize), a: &[u8], (w, h): (usize, usize)) {
    const S: usize = 8;
    let mut by = 0;
    while by + S <= h {
        let mut reset = true;
        let mut vals = [0u8; 3];
        let mut bx = 0;
        while bx + S <= w {
            if smoothen(a, w, y, ys, (bx, by), (S, S)) {
                if reset {
                    vals = [y[by * ys + bx], u[by / 2 * uvs + bx / 2], v[by / 2 * uvs + bx / 2]];
                    reset = false;
                }
                for j in 0..S {
                    y[(by + j) * ys + bx..(by + j) * ys + bx + S].fill(vals[0]);
                }
                for j in 0..S / 2 {
                    let o = (by / 2 + j) * uvs + bx / 2;
                    u[o..o + S / 2].fill(vals[1]);
                    v[o..o + S / 2].fill(vals[2]);
                }
            } else {
                reset = true;
            }
            bx += S;
        }
        if bx < w {
            smoothen(a, w, y, ys, (bx, by), (w - bx, S));
        }
        by += S;
    }
    if by < h {
        let mut bx = 0;
        while bx + S <= w {
            smoothen(a, w, y, ys, (bx, by), (S, h - by));
            bx += S;
        }
        if bx < w {
            smoothen(a, w, y, ys, (bx, by), (w - bx, h - by));
        }
    }
}

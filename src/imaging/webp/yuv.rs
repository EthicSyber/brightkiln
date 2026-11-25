//! YUV 4:2:0 to RGB as libwebp converts it: its "fancy" upsampling (each output row from the two nearest chroma
//! rows, weighted 3:1, and the same across, as one 9-3-3-1 filter) or point sampling, then its integer
//! conversion. Rows go straight into the raster's tiles, by bands of [`TILE`] rows.

use super::vp8::MbRow;
use crate::imaging::{ImagingError, PixelFormat, Raster, TILE};
use std::sync::{Arc, OnceLock};

/// libwebp's terms of the conversion, per sample value (`(v * c) >> 8` plus the constants), with 6 fraction bits.
struct Terms {
    y: [i32; 256],
    vr: [i32; 256],
    ug: [i32; 256],
    vg: [i32; 256],
    ub: [i32; 256],
}

const fn terms() -> Terms {
    let mut t = Terms { y: [0; 256], vr: [0; 256], ug: [0; 256], vg: [0; 256], ub: [0; 256] };
    let mut i = 0;
    while i < 256 {
        let v = i as i32;
        t.y[i] = (v * 19077) >> 8;
        t.vr[i] = ((v * 26149) >> 8) - 14234;
        t.ug[i] = -((v * 6419) >> 8);
        t.vg[i] = -((v * 13320) >> 8) + 8708;
        t.ub[i] = ((v * 33050) >> 8) - 17685;
        i += 1;
    }
    t
}

static TERMS: Terms = terms();

/// libwebp's clip: 6 fraction bits dropped, clamped to a byte.
#[inline(always)]
fn clip8(v: i32) -> u8 {
    (v >> 6).clamp(0, 255) as u8
}

/// One pixel from Y and U and V packed as `u | v << 16`.
#[inline(always)]
fn put(out: &mut [u8], y: u8, uv: u32) {
    let t = &TERMS;
    let (u, v) = ((uv & 0xFF) as usize, ((uv >> 16) & 0xFF) as usize);
    let yy = t.y[y as usize];
    out[0] = clip8(yy + t.vr[v]);
    out[1] = clip8(yy + t.ug[u] + t.vg[v]);
    out[2] = clip8(yy + t.ub[u]);
}

/// The chroma of one output row by fancy upsampling: `near` is the closer chroma row (weight 3), `far` the other;
/// U in the low half of each `u32`, V in the high half (libwebp's packing, exact since no lane overflows into the
/// next).
fn fancy(near: &[u32], far: &[u32], out: &mut [u32]) {
    let len = out.len();
    let last = (len - 1) >> 1;
    out[0] = (3 * near[0] + far[0] + 0x0002_0002) >> 2;
    let pairs = out[1..].as_chunks_mut::<2>().0.iter_mut().zip(near.windows(2).zip(far.windows(2))).take(last);
    for (o, (n, f)) in pairs {
        let (tl, t, l, uv) = (n[0], n[1], f[0], f[1]);
        let avg = tl + t + l + uv + 0x0008_0008;
        let diag_12 = (avg + 2 * (t + l)) >> 3;
        let diag_03 = (avg + 2 * (tl + uv)) >> 3;
        o[0] = (diag_12 + tl) >> 1;
        o[1] = (diag_03 + t) >> 1;
    }
    if len & 1 == 0 {
        out[len - 1] = (3 * near[last] + far[last] + 0x0002_0002) >> 2;
    }
}

/// The chroma of one output row by point sampling.
fn point(c: &[u32], out: &mut [u32]) {
    for (x, o) in out.iter_mut().enumerate() {
        *o = c[x >> 1];
    }
}

/// `(v * c) >> 8` for a byte `v`, as the high half of a 16-bit product (so it vectorizes).
#[inline(always)]
fn mul_hi(v: u16, c: u32) -> u16 {
    (((v << 8) as u32 * c) >> 16) as u16
}

/// Converts 16 pixels: the same values as [`put`], in 16-bit lanes (every sum fits: B's goes unsigned).
#[inline(always)]
fn convert16(y: &[u8; 16], uv: &[u32; 16]) -> [[u8; 16]; 3] {
    let yy: [u16; 16] = std::array::from_fn(|j| mul_hi(y[j] as u16, 19077));
    let u: [u16; 16] = std::array::from_fn(|j| (uv[j] & 0xFF) as u16);
    let v: [u16; 16] = std::array::from_fn(|j| ((uv[j] >> 16) & 0xFF) as u16);
    let mut o = [[0u8; 16]; 3];
    for j in 0..16 {
        let r = yy[j] as i16 + (mul_hi(v[j], 26149) as i16 - 14234);
        let g = yy[j] as i16 + 8708 - mul_hi(u[j], 6419) as i16 - mul_hi(v[j], 13320) as i16;
        let b = (yy[j] + mul_hi(u[j], 33050)).saturating_sub(17685);
        o[0][j] = (r >> 6).clamp(0, 255) as u8;
        o[1][j] = (g >> 6).clamp(0, 255) as u8;
        o[2][j] = (b >> 6).min(255) as u8;
    }
    o
}

/// Converts one row (or part of one) from Y and packed chroma into pixels of `B` bytes (3 or 4; the fourth is left
/// alone).
#[inline(always)]
fn convert<const B: usize>(y: &[u8], uv: &[u32], out: &mut [u8]) {
    let (yc, yt) = y.as_chunks::<16>();
    let (uc, ut) = uv.as_chunks::<16>();
    let (oc, ot) = out.as_chunks_mut::<B>();
    let (oc16, oc_rest) = oc.split_at_mut(yc.len() * 16);
    for ((yb, ub), ob) in yc.iter().zip(uc).zip(oc16.chunks_exact_mut(16)) {
        let [r, g, b] = convert16(yb, ub);
        for (j, px) in ob.iter_mut().enumerate() {
            px[0] = r[j];
            px[1] = g[j];
            px[2] = b[j];
        }
    }
    debug_assert!(ot.is_empty());
    for ((px, &yv), &c) in oc_rest.iter_mut().zip(yt).zip(ut) {
        put(px, yv, c);
    }
}

/// Where the planes' rows come from: the frame's macroblock rows (see [`MbRow`]).
pub(crate) trait Rows: Sync {
    /// Macroblock row `i` (only rows already decoded and filtered are asked for).
    fn mb(&self, i: usize) -> &MbRow;
}

impl Rows for [MbRow] {
    fn mb(&self, i: usize) -> &MbRow {
        &self[i]
    }
}

impl Rows for [OnceLock<MbRow>] {
    fn mb(&self, i: usize) -> &MbRow {
        self[i].get().expect("a band reads only finished rows")
    }
}

/// What the conversion makes: the image's size, the planes' strides, RGBA or RGB, the upsampling.
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) ys: usize,
    pub(crate) uvs: usize,
    pub(crate) rgba: bool,
    pub(crate) fancy: bool,
}

impl Layout {
    fn format(&self) -> PixelFormat {
        if self.rgba {
            PixelFormat::RGBA8
        } else {
            PixelFormat::RGB8
        }
    }
}

/// The tiles of the band of `bh` rows from row `y0` (a multiple of [`TILE`]), converted from `src`: RGB, or RGBA
/// with `alpha` (opaque without a plane). Only the first `rows` pixel rows were decoded: rows past them are zero,
/// and the rows before them are upsampled as if the image ended there.
pub(crate) fn band<R: Rows + ?Sized>(
    src: &R,
    l: &Layout,
    rows: usize,
    alpha: Option<&[u8]>,
    (y0, bh): (u32, u32),
) -> Result<Vec<Vec<u8>>, ImagingError> {
    let bpp = l.format().bytes_per_pixel();
    let (w, tile) = (l.width as usize, TILE as usize);
    let tiles_x = w.div_ceil(tile);
    let uw = w.div_ceil(2);
    let bh = bh as usize;
    let mut tiles: Vec<Vec<u8>> = Vec::with_capacity(tiles_x);
    for tx in 0..tiles_x {
        tiles.push(crate::imaging::raster::alloc_zeroed(tile.min(w - tx * tile) * bh * bpp)?);
    }
    let mut c0 = vec![0u32; uw];
    let mut c1 = vec![0u32; uw];
    let mut uvl = vec![0u32; w];
    let chroma = |k: usize, c: &mut [u32]| {
        let (m, o) = (src.mb(k / 8), (k % 8) * l.uvs);
        for ((d, &a), &b) in c.iter_mut().zip(&m.u[o..o + uw]).zip(&m.v[o..o + uw]) {
            *d = a as u32 | (b as u32) << 16;
        }
    };
    for r in 0..bh {
        let yr = y0 as usize + r;
        if yr >= rows {
            break;
        }
        let ysrc = &src.mb(yr / 16).y[(yr % 16) * l.ys..(yr % 16) * l.ys + w];
        if l.fancy {
            let (near, far) = if yr == 0 || (yr & 1 == 1 && yr + 1 == rows) {
                let k = yr.saturating_sub(1) >> 1;
                (k, k)
            } else if yr & 1 == 1 {
                (yr >> 1, (yr + 1) >> 1)
            } else {
                (yr >> 1, (yr >> 1) - 1)
            };
            chroma(near, &mut c0);
            chroma(far, &mut c1);
            fancy(&c0, &c1, &mut uvl);
        } else {
            chroma(yr >> 1, &mut c0);
            point(&c0, &mut uvl);
        }
        // straight into each tile's row
        for (tx, t) in tiles.iter_mut().enumerate() {
            let x0 = tx * tile;
            let tw = tile.min(w - x0);
            let out = &mut t[r * tw * bpp..(r + 1) * tw * bpp];
            let (ys, uvs) = (&ysrc[x0..x0 + tw], &uvl[x0..x0 + tw]);
            if l.rgba {
                convert::<4>(ys, uvs, out);
                let a = alpha.map(|a| &a[yr * w + x0..yr * w + x0 + tw]);
                for (x, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    px[3] = a.map_or(255, |a| a[x]);
                }
            } else {
                convert::<3>(ys, uvs, out);
            }
        }
    }
    Ok(tiles)
}

/// The raster from its bands' tiles, in order.
pub(crate) fn assemble(l: &Layout, bands: Vec<Vec<Vec<u8>>>) -> Result<Raster, ImagingError> {
    let shell = Raster::shell(l.width, l.height, l.format())?;
    let mut all = Vec::with_capacity(shell.tile_count());
    for tiles in bands {
        all.extend(tiles.into_iter().map(Arc::new));
    }
    Ok(shell.with_tiles(all))
}

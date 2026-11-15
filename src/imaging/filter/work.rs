//! The shared tile pipeline: reading into premultiplied working floats and writing results back.

use super::line::Line;
use super::FilterOptions;
use crate::imaging::convert::encode_color;
use crate::imaging::dither::bayer;
use crate::imaging::math::{linear_to_srgb_f64, srgb16_table, srgb8_table, srgb_to_linear_f64};
use crate::imaging::raster::TILE;
use crate::imaging::{
    srgb_to_linear, ColorSpace, ConvertOptions, Depth, Dither, Edge, ImagingError, Mode, PixelFormat, Raster, Runner,
};
use crate::surface::Rect;
use std::sync::OnceLock;

/// Below this, a working alpha counts as zero when colour is unpremultiplied.
pub(crate) const ALPHA_EPS: f32 = 1e-7;

/// The largest reach a filter may have on one side of a pixel.
pub(crate) const MAX_REACH: usize = 1 << 16;

/// How tiles of the image are read into working floats.
#[derive(Clone, Copy)]
enum Reader {
    /// Stored values decoded straight into floats (grey, grey + alpha, RGB and RGBA at any depth); `lin` decodes
    /// sRGB colour to linear light.
    Direct { depth: Depth, lin: bool },
    /// Through the general converter (indexed and CMYK images).
    Convert,
}

/// Ordered dithering for the output: matrix side, threshold offsets and amount.
type Ordered = (usize, Vec<f32>, f32);

/// One filter run: the formats involved, the edge, the runner and how results are written.
pub(crate) struct Work {
    /// The result's size.
    w: u32,
    h: u32,
    /// The source image's size.
    sw: u32,
    sh: u32,
    /// The format results are returned in.
    pub(crate) out_fmt: PixelFormat,
    /// F32 in the working colour space, with the output's channels.
    pub(crate) work_fmt: PixelFormat,
    /// Channels per pixel.
    pub(crate) nc: usize,
    /// Whether the last channel is alpha.
    pub(crate) alpha: bool,
    edge: Edge,
    /// The edge colour as straight working floats (for transparent and constant edges).
    edge_px: Option<Vec<f32>>,
    reader: Reader,
    ordered: Option<Ordered>,
    runner: Runner,
    dither: Dither,
    threads: usize,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

/// Working floats laid out in the tiles of a raster (rows of a tile packed, tiles in raster order).
pub(crate) struct FloatTiles {
    w: u32,
    h: u32,
    nc: usize,
    tiles_x: u32,
    tiles: Vec<Vec<f32>>,
}

impl FloatTiles {
    /// Copies `out.len() / nc` pixels of row `y` from `x` on.
    fn row(&self, x: u32, y: u32, out: &mut [f32]) {
        let nc = self.nc;
        let (ty, ly) = (y / TILE, (y % TILE) as usize);
        let end = x + (out.len() / nc) as u32;
        let mut cx = x;
        while cx < end {
            let tx = cx / TILE;
            let tw = (self.w - tx * TILE).min(TILE) as usize;
            let n = (end.min((tx + 1) * TILE) - cx) as usize;
            let tile = &self.tiles[(ty * self.tiles_x + tx) as usize];
            let off = (ly * tw + (cx % TILE) as usize) * nc;
            let d = (cx - x) as usize * nc;
            out[d..d + n * nc].copy_from_slice(&tile[off..off + n * nc]);
            cx += n as u32;
        }
    }
}

/// Where a tile read takes its pixels from.
#[derive(Clone, Copy)]
pub(crate) enum Src<'a> {
    /// The image being filtered.
    Image(&'a Raster),
    /// An intermediate result of the image's size, as straight working floats.
    Floats(&'a FloatTiles),
}

impl Work {
    /// Prepares a run over `img`, in linear light when `linear` is set (otherwise on the stored values).
    pub(crate) fn new(img: &Raster, base: &FilterOptions, linear: bool) -> Result<Work, ImagingError> {
        Work::sized(img, base, linear, (img.width(), img.height()))
    }

    /// [`Work::new`] for a result of another size (`w`, `h`), as resampling makes.
    pub(crate) fn sized(
        img: &Raster,
        base: &FilterOptions,
        linear: bool,
        (w, h): (u32, u32),
    ) -> Result<Work, ImagingError> {
        let f = img.format();
        let mode = match f.mode {
            Mode::Indexed if img.palette().iter().any(|c| c[3] != 255) => Mode::Rgba,
            Mode::Indexed | Mode::Cmyk => Mode::Rgb,
            m => m,
        };
        let depth = if f.mode == Mode::Indexed { Depth::U8 } else { f.depth };
        let out_fmt = PixelFormat { mode, depth, space: f.space };
        let space = if linear { ColorSpace::Linear } else { f.space };
        let work_fmt = PixelFormat { mode, depth: Depth::F32, space };
        let edge = match base.edge {
            Edge::Constant(mut c) => {
                if !mode.has_color() {
                    // grey from the colour as given (in the image's own space), as a conversion would
                    let g = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                    c = [g, g, g, c[3]];
                }
                if f.space == ColorSpace::Srgb && space == ColorSpace::Linear {
                    c = [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), c[3]];
                }
                Edge::Constant(c)
            }
            e => e,
        };
        let edge_px = match edge {
            Edge::Transparent => Some(vec![0.0; mode.channels()]),
            Edge::Constant(c) => Some(to_f32(&encode_color(c, work_fmt, &ConvertOptions::default())?)),
            _ => None,
        };
        let mut ordered = None;
        if let Dither::Ordered { size, amount } = base.dither {
            let offs = bayer(size).filter(|_| amount.is_none_or(|a| a.is_finite() && a >= 0.0));
            let offs = offs
                .ok_or_else(|| ImagingError::invalid("an ordered dither has size 2, 4, 8 or 16 and a finite amount"))?;
            let auto = match depth {
                Depth::U8 => 1.0 / 255.0,
                Depth::U16 => 1.0 / 65535.0,
                Depth::F32 => 0.0,
            };
            if depth != Depth::F32 {
                ordered = Some((size as usize, offs, amount.unwrap_or(auto)));
            }
        }
        let mut runner = Runner::new(base.threads);
        if let Some(c) = &base.cancel {
            runner = runner.with_cancel(c.clone());
        }
        let reader = match f.mode {
            Mode::Indexed | Mode::Cmyk => Reader::Convert,
            _ => Reader::Direct { depth, lin: f.space == ColorSpace::Srgb && space == ColorSpace::Linear },
        };
        Ok(Work {
            w,
            h,
            sw: img.width(),
            sh: img.height(),
            out_fmt,
            work_fmt,
            nc: mode.channels(),
            alpha: mode.has_alpha(),
            edge,
            edge_px,
            reader,
            ordered,
            runner,
            dither: base.dither,
            threads: base.threads,
            cancel: base.cancel.clone(),
        })
    }

    /// Whether the image has no pixels (then the result is an empty raster in the output format).
    pub(crate) fn empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// An empty result.
    pub(crate) fn empty_result(&self) -> Result<Raster, ImagingError> {
        Raster::new(self.w, self.h, self.out_fmt)
    }

    /// The edge as it is applied (a constant colour in the working space).
    pub(crate) fn edge(&self) -> Edge {
        self.edge
    }

    /// The edge colour as straight working floats, for transparent and constant edges.
    pub(crate) fn edge_px(&self) -> Option<&[f32]> {
        self.edge_px.as_deref()
    }

    /// Whether the image's stored values are read directly (not indexed or CMYK).
    pub(crate) fn direct(&self) -> bool {
        matches!(self.reader, Reader::Direct { .. })
    }

    /// Reads `rect` of `img` (which may reach outside it) as working floats, premultiplied.
    pub(crate) fn read(&self, img: &Raster, rect: Rect) -> Result<Vec<f32>, ImagingError> {
        self.region(Src::Image(img), rect, true)
    }

    /// Reads `rect` of `src` (which may reach outside it) as straight working floats.
    pub(crate) fn read_straight(&self, src: Src, rect: Rect) -> Result<Vec<f32>, ImagingError> {
        self.region(src, rect, false)
    }

    fn region(&self, src: Src, rect: Rect, premul: bool) -> Result<Vec<f32>, ImagingError> {
        let nc = self.nc;
        if let (Src::Image(img), Reader::Convert) = (src, self.reader) {
            let row = rect.w as usize * nc * 4;
            let mut bytes = vec![0u8; row * rect.h as usize];
            img.read_region(rect, self.edge, self.work_fmt, &mut bytes, row)?;
            let mut v = to_f32(&bytes);
            if premul {
                self.premultiply(&mut v);
            }
            return Ok(v);
        }
        let mut edge = self.edge_px.clone();
        if let (true, Some(e)) = (premul, &mut edge) {
            self.premultiply(e);
        }
        let mut out = vec![0.0f32; rect.w as usize * rect.h as usize * nc];
        match src {
            Src::Image(img) => gather(rect, self.edge, (self.sw, self.sh), edge.as_deref(), nc, &mut out, |x, y, o| {
                self.decode_row(img, x, y, o, premul)
            }),
            Src::Floats(t) => {
                gather(rect, self.edge, (t.w, t.h), edge.as_deref(), nc, &mut out, |x, y, o| t.row(x, y, o))
            }
        }
        Ok(out)
    }

    /// Decodes `out.len() / nc` pixels of row `y` of `img` from `x` on into working floats.
    fn decode_row(&self, img: &Raster, x: u32, y: u32, out: &mut [f32], premul: bool) {
        let Reader::Direct { depth, lin } = self.reader else { unreachable!("direct reads only") };
        let nc = self.nc;
        img.row_runs(x, y, out.len() / nc, |dx, b| {
            let o = &mut out[dx * nc..];
            match nc {
                1 => decode::<1, false>(b, o, depth, lin, premul),
                2 => decode::<2, true>(b, o, depth, lin, premul),
                3 => decode::<3, false>(b, o, depth, lin, premul),
                _ => decode::<4, true>(b, o, depth, lin, premul),
            }
        });
    }

    /// Fails with a cancellation error once the cancel flag is set (for checks inside long tiles).
    pub(crate) fn check_cancel(&self) -> Result<(), ImagingError> {
        match &self.cancel {
            Some(c) if c.load(std::sync::atomic::Ordering::Relaxed) => Err(ImagingError::cancelled()),
            _ => Ok(()),
        }
    }

    /// The runner (threads and cancel flag).
    pub(crate) fn runner(&self) -> &Runner {
        &self.runner
    }

    /// Reads `rect`, inside `t`, as it is.
    pub(crate) fn read_inside(&self, t: &FloatTiles, rect: Rect) -> Vec<f32> {
        let rw = rect.w as usize * self.nc;
        let mut out = vec![0.0f32; rw * rect.h as usize];
        for (j, o) in out.chunks_exact_mut(rw.max(1)).enumerate() {
            t.row(rect.x as u32, rect.y as u32 + j as u32, o);
        }
        out
    }

    fn premultiply(&self, v: &mut [f32]) {
        if !self.alpha {
            return;
        }
        for px in v.chunks_exact_mut(self.nc) {
            let (c, a) = px.split_at_mut(self.nc - 1);
            let a = a[0];
            for x in c {
                *x = if a == 0.0 { 0.0 } else { *x * a };
            }
        }
    }

    /// Divides colour by its own (filtered) alpha; colour is 0 where alpha is not above [`ALPHA_EPS`].
    pub(crate) fn unpremultiply(&self, v: &mut [f32]) {
        if !self.alpha {
            return;
        }
        for px in v.chunks_exact_mut(self.nc) {
            let (c, a) = px.split_at_mut(self.nc - 1);
            let a = a[0];
            for x in c {
                *x = if a > ALPHA_EPS { *x / a } else { 0.0 };
            }
        }
    }

    /// Working floats of `h` rows of the image's width, tile by tile (`f` gives a tile's floats), in the tiles
    /// of a raster of that size.
    pub(crate) fn build_floats(
        &self,
        h: u32,
        f: impl Fn(Rect) -> Result<Vec<f32>, ImagingError> + Sync,
    ) -> Result<FloatTiles, ImagingError> {
        self.build_floats_sized(self.w, h, f)
    }

    /// [`build_floats`](Self::build_floats) for `w` x `h` pixels.
    pub(crate) fn build_floats_sized(
        &self,
        w: u32,
        h: u32,
        f: impl Fn(Rect) -> Result<Vec<f32>, ImagingError> + Sync,
    ) -> Result<FloatTiles, ImagingError> {
        let shell = Raster::shell(w, h, self.work_fmt)?;
        let tiles = self.runner.items(shell.tile_count(), |t| f(shell.tile_rect(t)))?;
        Ok(FloatTiles { w, h, nc: self.nc, tiles_x: w.div_ceil(TILE), tiles })
    }

    /// Builds a raster of the image's size in the working format, tile by tile (`f` gives a tile's floats).
    fn build_work(&self, f: impl Fn(Rect) -> Result<Vec<f32>, ImagingError> + Sync) -> Result<Raster, ImagingError> {
        self.runner.map_tiles(self.w, self.h, self.work_fmt, |r, px| {
            let v = f(r)?;
            for (b, x) in px.as_chunks_mut::<4>().0.iter_mut().zip(v) {
                b.copy_from_slice(&x.to_ne_bytes());
            }
            Ok(())
        })
    }

    /// The result, tile by tile: `f` gives a tile's straight (unpremultiplied) working floats, which are written
    /// in the output format, rounded and dithered as asked.
    pub(crate) fn output(
        &self,
        f: impl Fn(Rect) -> Result<Vec<f32>, ImagingError> + Sync,
    ) -> Result<Raster, ImagingError> {
        if let Dither::Diffusion { .. } = self.dither {
            let work = self.build_work(f)?;
            let o = ConvertOptions { dither: self.dither, threads: self.threads, ..ConvertOptions::default() };
            return work.convert(self.out_fmt, &o);
        }
        self.runner.map_tiles(self.w, self.h, self.out_fmt, |r, px| {
            let v = f(r)?;
            self.encode(&v, px, r);
            Ok(())
        })
    }

    /// The result of an 8- or 16-bit filter whose results are stored codes, tile by tile (`f` gives a tile's
    /// codes, channel by channel).
    pub(crate) fn output_codes(
        &self,
        f: impl Fn(Rect) -> Result<Vec<u16>, ImagingError> + Sync,
    ) -> Result<Raster, ImagingError> {
        self.runner.map_tiles(self.w, self.h, self.out_fmt, |r, px| {
            let v = f(r)?;
            match self.out_fmt.depth {
                Depth::U8 => px.iter_mut().zip(v).for_each(|(o, c)| *o = c as u8),
                _ => px.as_chunks_mut::<2>().0.iter_mut().zip(v).for_each(|(o, c)| *o = c.to_ne_bytes()),
            }
            Ok(())
        })
    }

    /// Writes a tile's straight working floats in the output format (`r`: the tile, for ordered dithering).
    pub(crate) fn encode(&self, v: &[f32], px: &mut [u8], r: Rect) {
        let nc = self.nc;
        let colour = nc - self.alpha as usize;
        let srgb = self.work_fmt.space == ColorSpace::Linear && self.out_fmt.space == ColorSpace::Srgb;
        let w = r.w as usize;
        match self.out_fmt.depth {
            Depth::F32 => {
                for (i, (o, &x)) in px.as_chunks_mut::<4>().0.iter_mut().zip(v).enumerate() {
                    let y = if srgb && i % nc < colour { linear_to_srgb_f64(x as f64) as f32 } else { x };
                    *o = y.to_ne_bytes();
                }
            }
            d => {
                let (max, codes) = match d {
                    Depth::U8 => (255.0, srgb_codes(Depth::U8)),
                    _ => (65535.0, srgb_codes(Depth::U16)),
                };
                let mut put: Vec<u16> = vec![0; v.len()];
                match &self.ordered {
                    None => {
                        for (p, q) in v.chunks_exact(nc).zip(put.chunks_exact_mut(nc)) {
                            for c in 0..colour {
                                q[c] = if srgb { codes.code(p[c]) as u16 } else { quant(p[c], max) as u16 };
                            }
                            if self.alpha {
                                q[nc - 1] = quant(p[nc - 1], max) as u16;
                            }
                        }
                    }
                    Some((n, offs, amount)) => {
                        let n = *n;
                        for (i, (p, q)) in v.chunks_exact(nc).zip(put.chunks_exact_mut(nc)).enumerate() {
                            let (x, y) = (r.x as usize + i % w, r.y as usize + i / w);
                            let off = offs[(y % n) * n + x % n] * amount;
                            for c in 0..colour {
                                let val = if srgb { linear_to_srgb_f64(p[c] as f64) as f32 } else { p[c] };
                                q[c] = quant(val + off, max) as u16;
                            }
                            if self.alpha {
                                let a = p[nc - 1];
                                q[nc - 1] = quant(if a != 0.0 && a != 1.0 { a + off } else { a }, max) as u16;
                            }
                        }
                    }
                }
                match d {
                    Depth::U8 => px.iter_mut().zip(put).for_each(|(o, c)| *o = c as u8),
                    _ => px.as_chunks_mut::<2>().0.iter_mut().zip(put).for_each(|(o, c)| *o = c.to_ne_bytes()),
                }
            }
        }
    }
}

impl Work {
    /// A separable filter: rows through `lx`, then columns through `ly`; `f` gets each output tile's
    /// premultiplied floats and returns its straight floats.
    pub(crate) fn separable(
        &self,
        img: &Raster,
        lx: &Line,
        ly: &Line,
        f: impl Fn(Rect, Vec<f32>) -> Result<Vec<f32>, ImagingError> + Sync,
    ) -> Result<Raster, ImagingError> {
        let (x0, x1) = lx.reach();
        let (y0, y1) = ly.reach();
        check_reach(x0.max(x1).max(y0).max(y1))?;
        let nc = self.nc;
        if ly.is_identity() {
            return self.output(|r| {
                let rect = around(r, x0, x1, 0, 0);
                let v = self.read(img, rect)?;
                f(r, lx.rows(v, r.h as usize, rect.w as usize, nc))
            });
        }
        let ih = u32::try_from(self.h as usize + y0 + y1)
            .map_err(|_| ImagingError::limit("the filter reaches too far for this image"))?;
        let inter = self.build_floats(ih, |r| {
            let rect = around(Rect { y: r.y - y0 as i32, ..r }, x0, x1, 0, 0);
            let v = self.read(img, rect)?;
            Ok(lx.rows(v, r.h as usize, rect.w as usize, nc))
        })?;
        self.output(|r| {
            let rect = Rect { h: r.h + (y0 + y1) as i32, ..r };
            let v = self.read_inside(&inter, rect);
            f(r, ly.cols(v, rect.h as usize, r.w as usize, nc))
        })
    }
}

/// Fills `out` with `rect` (which may reach outside a source of `w` x `h` pixels) pixel by pixel through `edge`: `row(x, y,
/// o)` gives `o.len() / nc` pixels of source row `y` from `x` on; `edge_px` is the colour beyond the source for
/// transparent and constant edges.
pub(crate) fn gather<T: Copy>(
    rect: Rect,
    edge: Edge,
    (w, h): (u32, u32),
    edge_px: Option<&[T]>,
    nc: usize,
    out: &mut [T],
    mut row: impl FnMut(u32, u32, &mut [T]),
) {
    let rw = rect.w as usize;
    if rw == 0 || rect.h == 0 {
        return;
    }
    let inside_x = rect.x >= 0 && rect.x as i64 + rect.w as i64 <= w as i64;
    let xs: Vec<Option<i64>> =
        if inside_x { Vec::new() } else { (0..rect.w as i64).map(|i| edge.map(rect.x as i64 + i, w as i64)).collect() };
    let lo = xs.iter().flatten().min().copied();
    let hi = xs.iter().flatten().max().copied();
    let mut span: Vec<T> = Vec::new();
    for (j, dst) in out.chunks_exact_mut(rw * nc).enumerate() {
        let sy = edge.map(rect.y as i64 + j as i64, h as i64);
        match sy {
            Some(sy) if inside_x => row(rect.x as u32, sy as u32, dst),
            Some(sy) => {
                if let (Some(lo), Some(hi)) = (lo, hi) {
                    if span.is_empty() {
                        span = dst[..nc].repeat((hi - lo + 1) as usize);
                    }
                    row(lo as u32, sy as u32, &mut span);
                }
                for (px, sx) in dst.chunks_exact_mut(nc).zip(&xs) {
                    match sx {
                        Some(sx) => {
                            let s = (*sx - lo.unwrap_or(0)) as usize * nc;
                            px.copy_from_slice(&span[s..s + nc]);
                        }
                        None => px.copy_from_slice(edge_px.expect("edge colour")),
                    }
                }
            }
            None => {
                let e = edge_px.expect("edge colour");
                dst.chunks_exact_mut(nc).for_each(|px| px.copy_from_slice(e));
            }
        }
    }
}

/// Decodes pixels of `N` channels (the last alpha when `A`) from stored bytes into working floats, as the
/// converter does: codes divided by their maximum, sRGB colour through the exact tables when `lin`, alpha as
/// stored; colour premultiplied by alpha when `premul`.
fn decode<const N: usize, const A: bool>(b: &[u8], out: &mut [f32], depth: Depth, lin: bool, premul: bool) {
    let colour = N - A as usize;
    let out = out.as_chunks_mut::<N>().0;
    let finish = |o: &mut [f32; N]| {
        if A && premul {
            let a = o[N - 1];
            for x in &mut o[..colour] {
                *x = if a == 0.0 { 0.0 } else { *x * a };
            }
        }
    };
    match depth {
        Depth::U8 => {
            let unit = unit8_table();
            let ct = if lin { srgb8_table() } else { unit };
            for (s, o) in b.as_chunks::<N>().0.iter().zip(out) {
                for c in 0..colour {
                    o[c] = ct[s[c] as usize];
                }
                if A {
                    o[N - 1] = unit[s[N - 1] as usize];
                }
                finish(o);
            }
        }
        Depth::U16 => {
            let b = b.as_chunks::<2>().0;
            let t = srgb16_table();
            for (k, o) in out.iter_mut().enumerate().take(b.len() / N) {
                let s = &b[k * N..k * N + N];
                for c in 0..colour {
                    let v = u16::from_ne_bytes(s[c]);
                    o[c] = if lin { t[v as usize] } else { v as f32 / 65535.0 };
                }
                if A {
                    o[N - 1] = u16::from_ne_bytes(s[N - 1]) as f32 / 65535.0;
                }
                finish(o);
            }
        }
        Depth::F32 => {
            let b = b.as_chunks::<4>().0;
            for (k, o) in out.iter_mut().enumerate().take(b.len() / N) {
                let s = &b[k * N..k * N + N];
                for c in 0..colour {
                    let v = f32::from_ne_bytes(s[c]);
                    o[c] = if lin { srgb_to_linear_f64(v as f64) as f32 } else { v };
                }
                if A {
                    o[N - 1] = f32::from_ne_bytes(s[N - 1]);
                }
                finish(o);
            }
        }
    }
}

/// 8-bit codes divided by 255, as the converter computes them.
fn unit8_table() -> &'static [f32; 256] {
    static T: OnceLock<[f32; 256]> = OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| i as f32 / 255.0))
}

/// A normalized value rounded to a code of `max` (NaN gives 0), as the converter rounds.
fn quant(x: f32, max: f32) -> f32 {
    if x.is_nan() {
        0.0
    } else {
        (x.clamp(0.0, 1.0) * max).round()
    }
}

/// Fails if a filter reaches further than [`MAX_REACH`] pixels.
pub(crate) fn check_reach(n: usize) -> Result<(), ImagingError> {
    if n > MAX_REACH {
        return Err(ImagingError::invalid(format!("a filter reaches at most {MAX_REACH} pixels")));
    }
    Ok(())
}

/// The sRGB code of a linear value at one depth: how many of the depth's thresholds it reaches, found from a
/// bucket table and a few steps rather than a search.
pub(crate) struct SrgbCodes {
    /// Linear values where the code steps up: entry `k` is the linear value of code `k + 0.5`.
    t: Vec<f32>,
    /// For each of `BUCKETS` equal slices of 0..1, the number of thresholds at or below its start (never more
    /// than the code of any value in it), to step up from.
    start: Vec<u32>,
    /// Whether every slice holds at most one threshold (8 bits), so one step is enough.
    single: bool,
}

const BUCKETS: usize = 1 << 14;

impl SrgbCodes {
    fn new(max: u32) -> SrgbCodes {
        let t: Vec<f32> = (0..max).map(|k| srgb_to_linear_f64((k as f64 + 0.5) / max as f64) as f32).collect();
        let start: Vec<u32> =
            (0..BUCKETS).map(|b| t.partition_point(|&v| v <= b as f32 / BUCKETS as f32) as u32).collect();
        // the thresholds below each slice's end, less those at or below its start
        let single = (0..BUCKETS).all(|b| {
            let end =
                if b + 1 == BUCKETS { t.len() } else { t.partition_point(|&v| v < (b + 1) as f32 / BUCKETS as f32) };
            end - start[b] as usize <= 1
        });
        SrgbCodes { t, start, single }
    }

    /// The code `x` encodes to: the number of thresholds at or below it (NaN gives 0). `x · BUCKETS` is exact
    /// (a power of two), so `x` lies in its slice and the code is at least the slice's start.
    pub(crate) fn code(&self, x: f32) -> u32 {
        if x.is_nan() || x <= 0.0 {
            return 0; // NaN, and values at or below 0, which no threshold reaches
        }
        let b = ((x * BUCKETS as f32) as usize).min(BUCKETS - 1);
        let t = &self.t;
        let mut k = self.start[b] as usize;
        if self.single {
            return (k + (k < t.len() && t[k] <= x) as usize) as u32;
        }
        while k < t.len() && t[k] <= x {
            k += 1;
        }
        k as u32
    }

    /// The thresholds.
    #[cfg(test)]
    pub(crate) fn thresholds(&self) -> &[f32] {
        &self.t
    }
}

/// The sRGB codes of 8 (`Depth::U8`) or 16 bits.
pub(crate) fn srgb_codes(depth: Depth) -> &'static SrgbCodes {
    static T8: OnceLock<SrgbCodes> = OnceLock::new();
    static T16: OnceLock<SrgbCodes> = OnceLock::new();
    match depth {
        Depth::U8 => T8.get_or_init(|| SrgbCodes::new(255)),
        _ => T16.get_or_init(|| SrgbCodes::new(65535)),
    }
}

pub(crate) fn to_f32(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_ne_bytes(*c)).collect()
}

/// A tile's rectangle grown by `x0`/`x1` columns left/right and `y0`/`y1` rows above/below.
pub(crate) fn around(r: Rect, x0: usize, x1: usize, y0: usize, y1: usize) -> Rect {
    Rect { x: r.x - x0 as i32, y: r.y - y0 as i32, w: r.w + (x0 + x1) as i32, h: r.h + (y0 + y1) as i32 }
}

/// Luminance of straight colour channels (grey: the value itself).
pub(crate) fn luma(c: &[f32]) -> f32 {
    match c.len() {
        3 => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2],
        _ => c[0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_codes_count_thresholds() {
        for depth in [Depth::U8, Depth::U16] {
            let c = srgb_codes(depth);
            // 8-bit slices hold at most one threshold each (one step); 16-bit ones step further
            assert_eq!(c.single, depth == Depth::U8);
            let t = c.thresholds();
            assert!(t.windows(2).all(|p| p[0] <= p[1]));
            let check = |x: f32| assert_eq!(c.code(x), t.partition_point(|&b| b <= x) as u32, "{x}");
            for &b in t {
                for x in [b, f32::from_bits(b.to_bits() - 1), f32::from_bits(b.to_bits() + 1)] {
                    check(x);
                }
            }
            for i in 0..=200_000u32 {
                check(i as f32 / 200_000.0);
            }
            for x in [-1.0, -0.0, 0.0, 1.0, 1.5, f32::INFINITY, f32::NEG_INFINITY, f32::MIN_POSITIVE, 1e-30] {
                check(x);
            }
            assert_eq!(c.code(f32::NAN), 0);
        }
    }

    #[test]
    fn codes_survive_the_float_round_trip() {
        // what the median writes directly is what writing its value as a float would give
        for k in 0..=255u32 {
            assert_eq!(quant(k as f32 / 255.0, 255.0) as u32, k);
            assert_eq!((unit8_table()[k as usize] * 255.0).round() as u32, k);
        }
        for k in 0..=65535u32 {
            assert_eq!(quant(k as f32 / 65535.0, 65535.0) as u32, k);
            assert_eq!(((k as f32 / 65535.0) * 65535.0).round() as u32, k);
        }
    }
}

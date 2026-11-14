//! The shared tile pipeline: reading into premultiplied working floats and writing results back.

use super::line::Line;
use super::FilterOptions;
use crate::imaging::convert::Converter;
use crate::imaging::math::srgb_to_linear_f64;
use crate::imaging::{
    srgb_to_linear, ColorSpace, ConvertOptions, Depth, Dither, Edge, ImagingError, Mode, PixelFormat, Raster, Runner,
};
use crate::surface::Rect;
use std::sync::OnceLock;

/// Below this, a working alpha counts as zero when colour is unpremultiplied.
pub(crate) const ALPHA_EPS: f32 = 1e-7;

/// The largest reach a filter may have on one side of a pixel.
pub(crate) const MAX_REACH: usize = 1 << 16;

/// One filter run: the formats involved, the edge, the runner and how results are written.
pub(crate) struct Work {
    w: u32,
    h: u32,
    /// The format results are returned in.
    pub(crate) out_fmt: PixelFormat,
    /// F32 in the working colour space, with the output's channels.
    pub(crate) work_fmt: PixelFormat,
    /// Channels per pixel.
    pub(crate) nc: usize,
    /// Whether the last channel is alpha.
    pub(crate) alpha: bool,
    edge: Edge,
    runner: Runner,
    dither: Dither,
    threads: usize,
    conv: Option<Converter>,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Work {
    /// Prepares a run over `img`, in linear light when `linear` is set (otherwise on the stored values).
    pub(crate) fn new(img: &Raster, base: &FilterOptions, linear: bool) -> Result<Work, ImagingError> {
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
        if let Dither::Ordered { size, amount } = base.dither {
            if !matches!(size, 2 | 4 | 8 | 16) || amount.is_some_and(|a| !(a.is_finite() && a >= 0.0)) {
                return Err(ImagingError::invalid("an ordered dither has size 2, 4, 8 or 16 and a finite amount"));
            }
        }
        let mut runner = Runner::new(base.threads);
        if let Some(c) = &base.cancel {
            runner = runner.with_cancel(c.clone());
        }
        let diffusion = matches!(base.dither, Dither::Diffusion { .. });
        let fast = base.dither == Dither::None && depth != Depth::F32;
        let conv = if diffusion || fast {
            None
        } else {
            let o = ConvertOptions { dither: base.dither, threads: 1, ..ConvertOptions::default() };
            Some(Converter::new(work_fmt, &[], out_fmt, &o)?)
        };
        Ok(Work {
            w: img.width(),
            h: img.height(),
            out_fmt,
            work_fmt,
            nc: mode.channels(),
            alpha: mode.has_alpha(),
            edge,
            runner,
            dither: base.dither,
            threads: base.threads,
            conv,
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

    /// Reads `rect` of `img` (which may reach outside it) as working floats, premultiplied.
    pub(crate) fn read(&self, img: &Raster, rect: Rect) -> Result<Vec<f32>, ImagingError> {
        let row = rect.w as usize * self.nc * 4;
        let mut bytes = vec![0u8; row * rect.h as usize];
        img.read_region(rect, self.edge, self.work_fmt, &mut bytes, row)?;
        let mut v = to_f32(&bytes);
        self.premultiply(&mut v);
        Ok(v)
    }

    /// Reads `rect` of `src` (which may reach outside it) as straight working floats; `src` is the image or a
    /// raster already in the working format.
    pub(crate) fn read_straight(&self, src: &Raster, rect: Rect) -> Result<Vec<f32>, ImagingError> {
        let row = rect.w as usize * self.nc * 4;
        let mut bytes = vec![0u8; row * rect.h as usize];
        src.read_region(rect, self.edge, self.work_fmt, &mut bytes, row)?;
        Ok(to_f32(&bytes))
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

    /// Reads `rect`, inside `r` (a raster in the working format), as it is.
    pub(crate) fn read_inside(&self, r: &Raster, rect: Rect) -> Result<Vec<f32>, ImagingError> {
        let row = rect.w as usize * self.nc * 4;
        let mut bytes = vec![0u8; row * rect.h as usize];
        r.read_rect(rect, self.work_fmt, &mut bytes, row)?;
        Ok(to_f32(&bytes))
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

    /// Builds a raster of the image's size in the working format, tile by tile (`f` gives a tile's floats).
    pub(crate) fn build_work(
        &self,
        h: u32,
        f: impl Fn(Rect) -> Result<Vec<f32>, ImagingError> + Sync,
    ) -> Result<Raster, ImagingError> {
        self.runner.map_tiles(self.w, h, self.work_fmt, |r, px| {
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
            let work = self.build_work(self.h, f)?;
            let o = ConvertOptions { dither: self.dither, threads: self.threads, ..ConvertOptions::default() };
            return work.convert(self.out_fmt, &o);
        }
        self.runner.map_tiles(self.w, self.h, self.out_fmt, |r, px| {
            let v = f(r)?;
            match &self.conv {
                Some(conv) => {
                    let (sw, dw) = (r.w as usize * self.nc * 4, r.w as usize * self.out_fmt.bytes_per_pixel());
                    let mut src = vec![0u8; sw];
                    for j in 0..r.h as usize {
                        let row = &v[j * r.w as usize * self.nc..(j + 1) * r.w as usize * self.nc];
                        for (b, x) in src.as_chunks_mut::<4>().0.iter_mut().zip(row) {
                            b.copy_from_slice(&x.to_ne_bytes());
                        }
                        conv.run(&src, &mut px[j * dw..(j + 1) * dw], r.x as u32, r.y as u32 + j as u32);
                    }
                }
                None => self.encode(&v, px),
            }
            Ok(())
        })
    }

    /// Writes working floats in the output format without dithering (U8, U16 or F32).
    fn encode(&self, v: &[f32], px: &mut [u8]) {
        let colour = self.nc - self.alpha as usize;
        let srgb = self.work_fmt.space == ColorSpace::Linear && self.out_fmt.space == ColorSpace::Srgb;
        let quant = |x: f32, max: f32| if x.is_nan() { 0.0 } else { (x.clamp(0.0, 1.0) * max).round() };
        match self.out_fmt.depth {
            Depth::U8 => {
                let t = thresholds(Depth::U8);
                for (i, (o, x)) in px.iter_mut().zip(v).enumerate() {
                    *o = if srgb && i % self.nc < colour { encode(t, *x) as u8 } else { quant(*x, 255.0) as u8 };
                }
            }
            Depth::U16 => {
                let t = thresholds(Depth::U16);
                for (i, (o, x)) in px.as_chunks_mut::<2>().0.iter_mut().zip(v).enumerate() {
                    let q = if srgb && i % self.nc < colour { encode(t, *x) } else { quant(*x, 65535.0) as u32 };
                    o.copy_from_slice(&(q as u16).to_ne_bytes());
                }
            }
            Depth::F32 => {
                for (i, (o, x)) in px.as_chunks_mut::<4>().0.iter_mut().zip(v).enumerate() {
                    let y = if srgb && i % self.nc < colour { linear_to_srgb_value(*x) } else { *x };
                    o.copy_from_slice(&y.to_ne_bytes());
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
        let inter = self.build_work(ih, |r| {
            let rect = around(Rect { y: r.y - y0 as i32, ..r }, x0, x1, 0, 0);
            let v = self.read(img, rect)?;
            Ok(lx.rows(v, r.h as usize, rect.w as usize, nc))
        })?;
        self.output(|r| {
            let rect = Rect { h: r.h + (y0 + y1) as i32, ..r };
            let v = self.read_inside(&inter, rect)?;
            f(r, ly.cols(v, rect.h as usize, r.w as usize, nc))
        })
    }
}

/// Fails if a filter reaches further than [`MAX_REACH`] pixels.
pub(crate) fn check_reach(n: usize) -> Result<(), ImagingError> {
    if n > MAX_REACH {
        return Err(ImagingError::invalid(format!("a filter reaches at most {MAX_REACH} pixels")));
    }
    Ok(())
}

fn linear_to_srgb_value(x: f32) -> f32 {
    crate::imaging::linear_to_srgb(x)
}

/// The code a linear value encodes to: how many thresholds it reaches (NaN gives 0).
fn encode(t: &[f32], x: f32) -> u32 {
    if x.is_nan() {
        return 0;
    }
    t.partition_point(|&b| b <= x) as u32
}

/// Linear values where the sRGB code steps up: entry `k` is the linear value of code `k + 0.5`.
fn thresholds(depth: Depth) -> &'static [f32] {
    static T8: OnceLock<Vec<f32>> = OnceLock::new();
    static T16: OnceLock<Vec<f32>> = OnceLock::new();
    let make =
        |max: u32| -> Vec<f32> { (0..max).map(|k| srgb_to_linear_f64((k as f64 + 0.5) / max as f64) as f32).collect() };
    match depth {
        Depth::U8 => T8.get_or_init(|| make(255)),
        _ => T16.get_or_init(|| make(65535)),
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

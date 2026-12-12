//! The C API for imaging operations on two images and those that give data out (5c2): blending and compositing,
//! histograms, auto levels and auto contrast settings, edges with their direction, palettes (`bk_img_blend`,
//! `bk_img_composite`, `bk_img_histogram*`, `bk_img_auto_*_settings`, `bk_img_edges`, `bk_img_quantize`,
//! `bk_img_uniform_palette`, `bk_img_grey_palette`). Options are text, read by the same visitors as the steps.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, list, lock, out, put};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{
    bad, ctl, free_keep, ierr, irun, new_raster, opt_text, output, raster, terr, BkImgControl, BkImgRaster,
    BK_IMG_DEPTH_F32, BK_IMG_DEPTH_U16, BK_IMG_DEPTH_U8,
};
use crate::ffi_imaging_ops::{sources, BkImgSources};
use crate::imaging::adjust::{self, AdjustOptions, AutoLevels, Histogram, HistogramOptions};
use crate::imaging::batch::text_options as topt;
use crate::imaging::batch::{Sources, Step};
use crate::imaging::composite::{self, Composite};
use crate::imaging::filter::{self, EdgeDetect};
use crate::imaging::{
    grey_palette, quantize_on, uniform_palette, ConvertOptions, Depth, ImagingError, PixelFormat, QuantizeOptions,
    Raster, Runner,
};
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------ constants and types

/// The luma counts of a histogram (`bk_img_histogram_bins`, `bk_img_histogram_channel`), when it has them.
pub const BK_IMG_HIST_LUMA: u32 = 0xFFFF_FFFF;

/// A histogram: counts per bin for each stored channel and, when asked, the luma. Free with
/// `bk_img_histogram_free`.
#[allow(dead_code)]
pub struct BkImgHistogram {
    _private: [u8; 0],
}

/// What a histogram holds (`bk_img_histogram_info`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkImgHistogramInfo {
    /// The depth counted at (`BK_IMG_DEPTH_*`; indexed images: 8 bits).
    pub depth: u32,
    /// Bins per channel: 256 for 8 bits, 65 536 for 16 bits, the `bins` asked for floats.
    pub bins: usize,
    /// Stored channels (grey; grey, alpha; red, green, blue (, alpha); cyan, magenta, yellow, black; indexed
    /// images count their palette colours as red, green, blue and alpha).
    pub channels: u32,
    /// 1 if the luma was counted (`BK_IMG_HIST_LUMA`).
    pub has_luma: u8,
    /// The range float images were binned over.
    pub range: [f32; 2],
    /// Pixels counted.
    pub pixels: u64,
}

/// The counts of a channel outside its bins (`bk_img_histogram_channel`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkImgChannelCounts {
    /// Float values below the range.
    pub below: u64,
    /// Float values above the range.
    pub above: u64,
    /// Float NaN values.
    pub nan: u64,
    /// Every value counted, NaN included.
    pub total: u64,
}

static HISTS: Mutex<Option<Table<Histogram>>> = Mutex::new(None);

// ------------------------------------------------------------------ helpers

fn text<'a>(p: *const c_char, len: usize) -> Result<&'a str, i32> {
    Ok(opt_text(p, len, "option text")?.unwrap_or("{}"))
}

fn runner(threads: usize, cancel: &Option<Arc<AtomicBool>>) -> Runner {
    let r = Runner::new(threads);
    match cancel {
        Some(c) => r.with_cancel(c.clone()),
        None => r,
    }
}

fn with_hist<T>(h: *const BkImgHistogram, f: impl FnOnce(&Histogram) -> Result<T, i32>) -> Result<T, i32> {
    let s = find(&HISTS, h as usize, "histogram")?;
    let g = lock(&s);
    f(&g)
}

fn channel(h: &Histogram, ch: u32) -> Result<&adjust::ChannelCounts, i32> {
    if ch == BK_IMG_HIST_LUMA {
        return h.luma.as_ref().ok_or_else(|| bad("the histogram has no luma counts (ask for \"luma\": true)"));
    }
    h.channels
        .get(ch as usize)
        .ok_or_else(|| bad(format!("the histogram has {} channels, not {}", h.channels.len(), ch + 1)))
}

fn text_out(t: String, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    let od = out(data, "the data")?;
    let ol = out(len, "the length")?;
    let b = t.into_bytes().into_boxed_slice();
    *ol = b.len();
    *od = Box::into_raw(b) as *mut u8;
    Ok(BK_OK)
}

fn palette_out(p: &[[u8; 4]], colors: *mut u8, count: *mut usize) -> Result<i32, i32> {
    let n = out(count, "the count")?;
    let o = output(colors, 1024, "palette")?;
    for (d, c) in o.as_chunks_mut::<4>().0.iter_mut().zip(p) {
        *d = *c;
    }
    *n = p.len();
    Ok(BK_OK)
}

// ------------------------------------------------------------------ two images

/// Blends `src` over `dst` (the same size) with a blend mode: options as text, `{"mode": "multiply"}` (`mode`:
/// `"normal"` by default, or any blend mode of the overlay step; `light`, `dither`), on the control's threads,
/// its cancel flag checked while it runs. The result is a new raster in `*out_result`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_blend(
    dst: *const BkImgRaster,
    src: *const BkImgRaster,
    options: *const c_char,
    options_len: usize,
    control: *const BkImgControl,
    out_result: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_result, "the result")?;
        let (d, s) = (raster(dst)?, raster(src)?);
        let b = topt::blend_from_text(text(options, options_len)?).map_err(terr)?;
        let (threads, cancel) = ctl(control)?;
        let base = AdjustOptions { threads, cancel, ..b.base };
        *o = new_raster(composite::blend(&d, &s, b.mode, &base).map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// Composites `src` onto `dst` (any sizes): options as text with the overlay step's compositing keys (`x`, `y`,
/// `op`, `blend`, `opacity`, `mask`, `luma_weights`, `light`, `dither`; `{"op": "over", "x": 4, "mask": {"image":
/// "m"}}`), the mask's image taken by name from `sources` (null: none), on the control's threads, its cancel flag
/// checked while it runs. The result, the destination's size, is a new raster in `*out_result`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_composite(
    dst: *const BkImgRaster,
    src: *const BkImgRaster,
    options: *const c_char,
    options_len: usize,
    sources: *const BkImgSources,
    control: *const BkImgControl,
    out_result: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_result, "the result")?;
        let (d, s) = (raster(dst)?, raster(src)?);
        let mut srcs = self::sources(sources)?;
        let c = topt::composite_from_text(text(options, options_len)?, &mut srcs).map_err(terr)?;
        let (threads, cancel) = ctl(control)?;
        let c = Composite { base: AdjustOptions { threads, cancel, ..c.base }, ..c };
        *o = new_raster(composite::composite(&d, &s, &c).map_err(ierr)?);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ histograms and settings

/// Counts the raster's stored values: options as text (`bins` 4096 and `range` `[0, 1]` for float images,
/// `skip_transparent`, `luma`), on the control's threads. The counts are a new histogram handle in `*out_result`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_histogram(
    raster: *const BkImgRaster,
    options: *const c_char,
    options_len: usize,
    control: *const BkImgControl,
    out_result: *mut *mut BkImgHistogram,
) -> i32 {
    irun(|| {
        let o = out(out_result, "the result")?;
        let r = self::raster(raster)?;
        let h = topt::histogram_from_text(text(options, options_len)?).map_err(terr)?;
        let (threads, cancel) = ctl(control)?;
        let h = adjust::histogram(&r, &HistogramOptions { threads, cancel, ..h }).map_err(ierr)?;
        *o = add(&HISTS, h) as *mut BkImgHistogram;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_histogram_free(histogram: *mut BkImgHistogram) -> i32 {
    if histogram.is_null() {
        return BK_OK;
    }
    free_keep(&HISTS, histogram as usize, "histogram")
}

/// How many histogram handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_histogram_live_handles() -> usize {
    table(&HISTS, |t| t.len())
}

/// What the histogram holds.
#[no_mangle]
pub unsafe extern "C" fn bk_img_histogram_info(histogram: *const BkImgHistogram, info: *mut BkImgHistogramInfo) -> i32 {
    irun(|| {
        let o = out(info, "the info")?;
        *o = with_hist(histogram, |h| {
            let depth = match h.depth {
                Depth::U8 => BK_IMG_DEPTH_U8,
                Depth::U16 => BK_IMG_DEPTH_U16,
                Depth::F32 => BK_IMG_DEPTH_F32,
            };
            Ok(BkImgHistogramInfo {
                depth,
                bins: h.channels.first().map_or(0, |c| c.bins.len()),
                channels: h.channels.len() as u32,
                has_luma: h.luma.is_some() as u8,
                range: h.range,
                pixels: h.pixels,
            })
        })?;
        Ok(BK_OK)
    })
}

/// The bin counts of channel `channel` (0 to channels - 1, or `BK_IMG_HIST_LUMA`): up to `cap` of them into
/// `bins`, and their number into `*count` (call with `cap` 0 to learn it).
#[no_mangle]
pub unsafe extern "C" fn bk_img_histogram_bins(
    histogram: *const BkImgHistogram,
    channel: u32,
    bins: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    irun(|| with_hist(histogram, |h| list(&self::channel(h, channel)?.bins, bins, cap, count)))
}

/// The counts of channel `channel` outside its bins, and its total.
#[no_mangle]
pub unsafe extern "C" fn bk_img_histogram_channel(
    histogram: *const BkImgHistogram,
    channel: u32,
    counts: *mut BkImgChannelCounts,
) -> i32 {
    irun(|| {
        let o = out(counts, "the counts")?;
        *o = with_hist(histogram, |h| {
            let c = self::channel(h, channel)?;
            Ok(BkImgChannelCounts { below: c.below, above: c.above, nan: c.nan, total: c.total() })
        })?;
        Ok(BK_OK)
    })
}

fn settings(
    raster: *const BkImgRaster,
    options: *const c_char,
    options_len: usize,
    control: *const BkImgControl,
    joint: bool,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        out(data, "the data")?;
        out(len, "the length")?;
        let r = self::raster(raster)?;
        let a = topt::auto_levels_from_text(text(options, options_len)?).map_err(terr)?;
        let (threads, cancel) = ctl(control)?;
        let a = AutoLevels { base: AdjustOptions { threads, cancel, ..a.base }, ..a };
        let l = if joint { adjust::auto_contrast_settings(&r, &a) } else { adjust::auto_levels_settings(&r, &a) };
        let t = Step::Levels(l.map_err(ierr)?).to_text("".as_ref(), &Sources::default()).map_err(terr)?;
        text_out(t, data, len)
    })
}

/// The levels auto levels would apply (options as text: the auto_levels step's `clip`, `light`, `dither`), as
/// levels step text (`{"levels": {...}}`) for `bk_img_apply`, in `*data` and `*len` (free with
/// `bk_buffer_free`). Applying it with `bk_img_apply` gives the auto_levels step's result, except for CMYK
/// images (auto levels measures and applies them as RGB).
#[no_mangle]
pub unsafe extern "C" fn bk_img_auto_levels_settings(
    raster: *const BkImgRaster,
    options: *const c_char,
    options_len: usize,
    control: *const BkImgControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    settings(raster, options, options_len, control, false, data, len)
}

/// As `bk_img_auto_levels_settings`, for auto contrast (one master range for all colour channels).
#[no_mangle]
pub unsafe extern "C" fn bk_img_auto_contrast_settings(
    raster: *const BkImgRaster,
    options: *const c_char,
    options_len: usize,
    control: *const BkImgControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    settings(raster, options, options_len, control, true, data, len)
}

// ------------------------------------------------------------------ edges

/// Edge detection with the detect_edges step's options as text (`operator`, `scale`, `out_direction`, `edge`,
/// `light`, `dither`), on the control's threads: the edge strength is a new raster in `*out_magnitude` and, when the
/// options ask for `"direction": true`, the gradient direction (radians, grey floats) in `*out_direction` (null
/// otherwise; `out_direction` itself may be null when not wanted).
#[no_mangle]
pub unsafe extern "C" fn bk_img_edges(
    raster: *const BkImgRaster,
    options: *const c_char,
    options_len: usize,
    control: *const BkImgControl,
    out_magnitude: *mut *mut BkImgRaster,
    out_direction: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let om = out(out_magnitude, "the magnitude")?;
        let r = self::raster(raster)?;
        let e = topt::edges_from_text(text(options, options_len)?).map_err(terr)?;
        let (threads, cancel) = ctl(control)?;
        let e = EdgeDetect { base: filter::FilterOptions { threads, cancel, ..e.base }, ..e };
        let got = filter::detect_edges(&r, &e).map_err(ierr)?;
        *om = new_raster(got.magnitude);
        if !out_direction.is_null() {
            put(out_direction, got.direction.map_or(std::ptr::null_mut(), new_raster));
        }
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ palettes

/// Chooses one palette for `count` rasters together (the frames of an animation; one raster: the quantize step's
/// palette) with the quantize step's options as text (`colors`, `refine`, `reserve`; `dither` is for mapping and
/// not used here), on the control's threads, its cancel flag checked between images and passes. The palette goes
/// into `colors` (room for 256 entries: 1 024 bytes, RGBA) and its length into `*palette_count`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_quantize(
    rasters: *const *const BkImgRaster,
    count: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkImgControl,
    colors: *mut u8,
    palette_count: *mut usize,
) -> i32 {
    irun(|| {
        out(palette_count, "the count")?;
        let hs = if count == 0 {
            &[][..]
        } else {
            if rasters.is_null() {
                return Err(fail(BK_ERR_NULL, "the raster array is null"));
            }
            // SAFETY: the caller promises `count` readable pointers at a non-null `rasters`.
            unsafe { std::slice::from_raw_parts(rasters, count) }
        };
        let rs: Vec<Raster> = hs.iter().map(|&h| raster(h)).collect::<Result<_, _>>()?;
        let q = topt::quantize_from_text(text(options, options_len)?).map_err(terr)?;
        let (threads, cancel) = ctl(control)?;
        let run = runner(threads, &cancel);
        let co = ConvertOptions { threads, ..ConvertOptions::default() };
        let pixels = |k: usize| Ok::<_, ImagingError>(rs[k].convert_on(PixelFormat::RGBA8, &co, &run)?.to_bytes());
        let q = QuantizeOptions { threads, ..q };
        let pal = quantize_on(rs.len(), pixels, &q, &run).map_err(ierr)?;
        palette_out(&pal, colors, palette_count)
    })
}

/// `r` x `g` x `b` evenly spaced opaque colours (at most 256), red changing slowest, into `colors` (1 024 bytes).
#[no_mangle]
pub unsafe extern "C" fn bk_img_uniform_palette(r: u8, g: u8, b: u8, colors: *mut u8, count: *mut usize) -> i32 {
    irun(|| palette_out(&uniform_palette(r, g, b).map_err(ierr)?, colors, count))
}

/// `n` (1 to 256) evenly spaced opaque greys from black to white (one grey is black), into `colors` (1 024
/// bytes).
#[no_mangle]
pub unsafe extern "C" fn bk_img_grey_palette(n: u32, colors: *mut u8, count: *mut usize) -> i32 {
    irun(|| {
        let n = u16::try_from(n).map_err(|_| bad("a grey palette has 1 to 256 entries"))?;
        palette_out(&grey_palette(n).map_err(ierr)?, colors, count)
    })
}

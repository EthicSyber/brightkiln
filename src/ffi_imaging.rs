//! The C API for imaging (`bk_img_*`): rasters, metadata, decoding, encoding and probing files, formats, the
//! option text and the control handle (threads and cancelling).
//!
//! Options are JSON text in the text form's own schema (the keys a batch document uses), read by the same code, so
//! every range check and message is the same in Rust, C and Python. Handles are table entries: a freed or wrong
//! handle is `BK_ERR_HANDLE`, never a crash. Each call locks the handles it uses only while it copies or changes
//! them (a raster is copied in a moment: its tiles are shared), so different threads may use the same handles.
#![allow(clippy::missing_safety_doc)]

use crate::data::DataError;
use crate::ffi_collide::{fail, lock, out, put, yes};
use crate::ffi_data::{clear_err, derr};
use crate::ffi_ecs::{add, find, free, table, Table};
use crate::imaging::batch::text_options as topt;
use crate::imaging::{
    self, Background, Chromaticities, ColorSpace, ConvertOptions, Density, DensityUnit, Depth, EncodeOptions,
    ErrorKind, Format, IccProfile, ImageMeta, ImagingError, Mode, OpenOptions, Orientation, PixelFormat, Raster,
    RenderingIntent, Timestamp,
};
use crate::surface::{Rect, Surface};
use crate::{set_last_error, BK_ERR_CANCELLED, BK_ERR_DECODE, BK_ERR_INVALID, BK_ERR_IO, BK_ERR_LIMIT, BK_ERR_NULL};
use crate::{BK_ERR_PANIC, BK_OK};
use std::cell::RefCell;
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------ constants

/// Pixel mode (`BkImgPixelFormat.mode`): one grey channel.
pub const BK_IMG_MODE_GREY: u32 = 0;
/// Grey and alpha.
pub const BK_IMG_MODE_GREY_ALPHA: u32 = 1;
/// Red, green and blue.
pub const BK_IMG_MODE_RGB: u32 = 2;
/// Red, green, blue and alpha.
pub const BK_IMG_MODE_RGBA: u32 = 3;
/// One 8-bit index into the raster's palette.
pub const BK_IMG_MODE_INDEXED: u32 = 4;
/// Cyan, magenta, yellow and black ink.
pub const BK_IMG_MODE_CMYK: u32 = 5;

/// Sample depth (`BkImgPixelFormat.depth`): 8 bits.
pub const BK_IMG_DEPTH_U8: u32 = 0;
/// 16 bits, in the machine's byte order.
pub const BK_IMG_DEPTH_U16: u32 = 1;
/// 32-bit float, in the machine's byte order.
pub const BK_IMG_DEPTH_F32: u32 = 2;

/// Colour space (`BkImgPixelFormat.space`): the sRGB curve.
pub const BK_IMG_SPACE_SRGB: u32 = 0;
/// Linear light.
pub const BK_IMG_SPACE_LINEAR: u32 = 1;

/// File format numbers; 0 is no format. PGM, PPM, PAM and PFM.
pub const BK_IMG_FORMAT_PNM: u32 = 1;
/// PNG (and APNG).
pub const BK_IMG_FORMAT_PNG: u32 = 2;
/// JPEG.
pub const BK_IMG_FORMAT_JPEG: u32 = 3;
/// BMP.
pub const BK_IMG_FORMAT_BMP: u32 = 4;
/// TIFF.
pub const BK_IMG_FORMAT_TIFF: u32 = 5;
/// QOI.
pub const BK_IMG_FORMAT_QOI: u32 = 6;
/// WebP.
pub const BK_IMG_FORMAT_WEBP: u32 = 7;
/// GIF.
pub const BK_IMG_FORMAT_GIF: u32 = 8;
/// PSD and PSB (read only: `bk_img_decode` gives the flattened image; documents read the layers).
pub const BK_IMG_FORMAT_PSD: u32 = 9;

/// Error kind (`bk_img_error`, `bk_img_warning`): none (the call succeeded, or failed on its arguments: the
/// return code says how).
pub const BK_IMG_E_NONE: u32 = 0;
/// A size or memory limit was exceeded (`BK_ERR_LIMIT`).
pub const BK_IMG_E_LIMIT: u32 = 1;
/// A file is malformed or uses something not supported (`BK_ERR_DECODE`).
pub const BK_IMG_E_FORMAT: u32 = 2;
/// Reading or writing a file failed (`BK_ERR_IO`).
pub const BK_IMG_E_IO: u32 = 3;
/// The arguments do not fit (`BK_ERR_INVALID`).
pub const BK_IMG_E_INVALID: u32 = 4;
/// The work was cancelled (`BK_ERR_CANCELLED`).
pub const BK_IMG_E_CANCELLED: u32 = 5;
/// The option text could not be read (`BK_ERR_INVALID`; `bk_data_error_position`, `_path` and `_text` say where).
pub const BK_IMG_E_TEXT: u32 = 6;

/// Option kinds (`bk_img_options_default`, `_normalize`): decoding options (`bk_img_decode`, `bk_img_open`).
pub const BK_IMG_OPTIONS_OPEN: u32 = 0;
/// Encoding options (`bk_img_encode`, `bk_img_save`).
pub const BK_IMG_OPTIONS_ENCODE: u32 = 1;
/// Conversion options (`bk_img_raster_convert`, `bk_img_raster_to_surface`).
pub const BK_IMG_OPTIONS_CONVERT: u32 = 2;
/// Canvas options (`bk_img_anim_compose`, `bk_img_anim_canvases`).
pub const BK_IMG_OPTIONS_COMPOSE: u32 = 3;
/// Blending options (`bk_img_blend`).
pub const BK_IMG_OPTIONS_BLEND: u32 = 4;
/// Compositing options (`bk_img_composite`; a mask names a picture, which this kind's normal form cannot look up).
pub const BK_IMG_OPTIONS_COMPOSITE: u32 = 5;
/// Histogram options (`bk_img_histogram`).
pub const BK_IMG_OPTIONS_HISTOGRAM: u32 = 6;
/// Edge detection options (`bk_img_edges`).
pub const BK_IMG_OPTIONS_EDGES: u32 = 7;
/// Auto levels and auto contrast options (`bk_img_auto_levels_settings`, `bk_img_auto_contrast_settings`).
pub const BK_IMG_OPTIONS_AUTO_LEVELS: u32 = 8;
/// Palette options (`bk_img_quantize`).
pub const BK_IMG_OPTIONS_QUANTIZE: u32 = 9;

/// sRGB rendering intent (`BkImgMetaFields.srgb_intent`): perceptual.
pub const BK_IMG_INTENT_PERCEPTUAL: u32 = 0;
/// Relative colorimetric.
pub const BK_IMG_INTENT_RELATIVE: u32 = 1;
/// Saturation.
pub const BK_IMG_INTENT_SATURATION: u32 = 2;
/// Absolute colorimetric.
pub const BK_IMG_INTENT_ABSOLUTE: u32 = 3;

/// Density unit (`BkImgMetaFields.density_unit`): unknown (only the aspect ratio is meant).
pub const BK_IMG_DENSITY_UNKNOWN: u32 = 0;
/// Pixels per metre.
pub const BK_IMG_DENSITY_METER: u32 = 1;
/// Pixels per inch.
pub const BK_IMG_DENSITY_INCH: u32 = 2;

/// Background kind (`BkImgMetaFields.background_kind`): none.
pub const BK_IMG_BACKGROUND_NONE: u32 = 0;
/// A palette index (`background[0]`, 0 to 255).
pub const BK_IMG_BACKGROUND_INDEX: u32 = 1;
/// A grey level (`background[0]`).
pub const BK_IMG_BACKGROUND_GREY: u32 = 2;
/// An RGB colour (`background[0..3]`).
pub const BK_IMG_BACKGROUND_RGB: u32 = 3;

/// Group of `bk_img_meta_update_fields` (a bit of its `which`): `orientation`.
pub const BK_IMG_META_SET_ORIENTATION: u32 = 1;
/// `has_gamma` and `gamma`.
pub const BK_IMG_META_SET_GAMMA: u32 = 2;
/// `has_chromaticities` and `chromaticities`.
pub const BK_IMG_META_SET_CHROMATICITIES: u32 = 4;
/// `has_srgb_intent` and `srgb_intent`.
pub const BK_IMG_META_SET_SRGB_INTENT: u32 = 8;
/// `has_density`, `density_x`, `density_y` and `density_unit`.
pub const BK_IMG_META_SET_DENSITY: u32 = 16;
/// `has_modified` and `modified`.
pub const BK_IMG_META_SET_MODIFIED: u32 = 32;
/// `has_significant_bits` and `significant_bits`.
pub const BK_IMG_META_SET_SIGNIFICANT_BITS: u32 = 64;
/// `background_kind` and `background`.
pub const BK_IMG_META_SET_BACKGROUND: u32 = 128;
/// Every group (`bk_img_meta_set_fields`).
pub const BK_IMG_META_SET_ALL: u32 = 255;

// ------------------------------------------------------------------ types

/// A raster: an image in any pixel format, stored as shared tiles (copying one is cheap). Free with
/// `bk_img_raster_free`.
#[allow(dead_code)]
pub struct BkImgRaster {
    _private: [u8; 0],
}

/// An image's metadata (orientation, density, colour information, ICC profile, EXIF, ...). Free with
/// `bk_img_meta_free`.
#[allow(dead_code)]
pub struct BkImgMeta {
    _private: [u8; 0],
}

/// The settings of long calls, shared between threads: the number of threads to use and a cancel flag any thread
/// may set. The imaging calls take one (threads and cancel), and so do the `_ctl` forms of the long data, zip,
/// compress and ECS calls (cancel only: they run on one thread). Free with `bk_control_free`. Before 0.36 it was
/// `BkImgControl` with `bk_img_control_*` calls: those names stay as `#define`s until 0.37.
#[allow(dead_code)]
pub struct BkControl {
    _private: [u8; 0],
}

/// A pixel layout: a `BK_IMG_MODE_*`, a `BK_IMG_DEPTH_*` and a `BK_IMG_SPACE_*`. Indexed pixels are 8-bit.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BkImgPixelFormat {
    /// The channels (`BK_IMG_MODE_*`).
    pub mode: u32,
    /// The sample depth (`BK_IMG_DEPTH_*`).
    pub depth: u32,
    /// The colour space (`BK_IMG_SPACE_*`).
    pub space: u32,
}

/// A rectangle of pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BkImgRect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

/// What `bk_img_decode` and `bk_img_open` give: two new handles (the caller frees both) and the file's format.
#[repr(C)]
#[derive(Debug)]
pub struct BkImgDecoded {
    /// The image.
    pub raster: *mut BkImgRaster,
    /// Its metadata.
    pub meta: *mut BkImgMeta,
    /// The file's format (`BK_IMG_FORMAT_*`).
    pub format: u32,
}

/// What `bk_img_probe` finds in a file's header.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgProbe {
    /// The format (`BK_IMG_FORMAT_*`).
    pub format: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bytes per pixel of the decoded image with the default options (an upper bound).
    pub bytes_per_pixel: u32,
    /// 1 if the file holds an animation.
    pub animated: u8,
    /// 1 if the header gives the frame count (`frames`).
    pub has_frames: u8,
    /// The frame count, when `has_frames` is 1.
    pub frames: u32,
}

/// A moment in UTC.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgTimestamp {
    /// The year.
    pub year: u16,
    /// The month, 1 to 12.
    pub month: u8,
    /// The day of the month, 1 to 31.
    pub day: u8,
    /// The hour, 0 to 23.
    pub hour: u8,
    /// The minute.
    pub minute: u8,
    /// The second.
    pub second: u8,
}

/// The single-valued metadata fields (`bk_img_meta_fields`, `bk_img_meta_set_fields`). Each `has_*` is 0 or 1;
/// the value beside it is used only when it is 1.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgMetaFields {
    /// The EXIF orientation, 1 (normal) to 8.
    pub orientation: u32,
    /// 1 if `gamma` is set.
    pub has_gamma: u8,
    /// Gamma times 100 000 (PNG's gAMA).
    pub gamma: u32,
    /// 1 if `chromaticities` is set.
    pub has_chromaticities: u8,
    /// White, red, green and blue points as x, y pairs, each times 100 000 (PNG's cHRM).
    pub chromaticities: [u32; 8],
    /// 1 if `srgb_intent` is set.
    pub has_srgb_intent: u8,
    /// The sRGB rendering intent (`BK_IMG_INTENT_*`).
    pub srgb_intent: u32,
    /// 1 if the density is set.
    pub has_density: u8,
    /// Horizontal pixels per unit.
    pub density_x: u32,
    /// Vertical pixels per unit.
    pub density_y: u32,
    /// The unit (`BK_IMG_DENSITY_*`).
    pub density_unit: u32,
    /// 1 if `modified` is set.
    pub has_modified: u8,
    /// When the image was last changed.
    pub modified: BkImgTimestamp,
    /// 1 if `significant_bits` is set.
    pub has_significant_bits: u8,
    /// Significant bits per channel (PNG's sBIT).
    pub significant_bits: [u8; 4],
    /// The background colour's kind (`BK_IMG_BACKGROUND_*`).
    pub background_kind: u32,
    /// The background colour (see `BK_IMG_BACKGROUND_*`).
    pub background: [u16; 3],
}

/// A control handle's settings.
struct Control {
    threads: usize,
    cancel: Arc<AtomicBool>,
    /// The counters of batch runs given this control.
    progress: Arc<crate::imaging::batch::Progress>,
}

pub(crate) static RASTERS: Mutex<Option<Table<Raster>>> = Mutex::new(None);
pub(crate) static METAS: Mutex<Option<Table<ImageMeta>>> = Mutex::new(None);
static CONTROLS: Mutex<Option<Table<Control>>> = Mutex::new(None);

thread_local! {
    /// The kind and byte offset of the last imaging call's error on this thread.
    static IMG_ERR: RefCell<Option<(u32, Option<u64>)>> = const { RefCell::new(None) };
    /// The warnings of the last decode on this thread.
    pub(crate) static WARNINGS: RefCell<Vec<ImagingError>> = const { RefCell::new(Vec::new()) };
}

// ------------------------------------------------------------------ helpers

fn kind_num(k: ErrorKind) -> u32 {
    match k {
        ErrorKind::Limit => BK_IMG_E_LIMIT,
        ErrorKind::Format => BK_IMG_E_FORMAT,
        ErrorKind::Io => BK_IMG_E_IO,
        ErrorKind::Invalid => BK_IMG_E_INVALID,
        ErrorKind::Cancelled => BK_IMG_E_CANCELLED,
    }
}

/// The return code of an imaging error, with its message and kind recorded.
pub(crate) fn ierr(e: ImagingError) -> i32 {
    let code = match e.kind {
        ErrorKind::Limit => BK_ERR_LIMIT,
        ErrorKind::Format => BK_ERR_DECODE,
        ErrorKind::Io => BK_ERR_IO,
        ErrorKind::Invalid => BK_ERR_INVALID,
        ErrorKind::Cancelled => BK_ERR_CANCELLED,
    };
    set_last_error(e.to_string());
    IMG_ERR.with(|x| *x.borrow_mut() = Some((kind_num(e.kind), e.offset)));
    code
}

/// The return code of an option text error (`BK_ERR_INVALID`), with its place recorded for `bk_data_error_*`.
pub(crate) fn terr(e: DataError) -> i32 {
    IMG_ERR.with(|x| *x.borrow_mut() = Some((BK_IMG_E_TEXT, None)));
    derr(BK_ERR_INVALID, e)
}

/// An invalid-argument error of kind `BK_IMG_E_INVALID`.
pub(crate) fn bad(msg: impl Into<String>) -> i32 {
    ierr(ImagingError::invalid(msg))
}

/// Runs the body of a C function: errors are codes (message set), a panic is `BK_ERR_PANIC`.
pub(crate) fn irun(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    clear_err();
    IMG_ERR.with(|x| *x.borrow_mut() = None);
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's imaging code panicked (this is a bug; please report it)")
        }
    }
}

/// Frees a handle without clearing the thread's error record, unlike every other call: a free run by a garbage
/// collector (Python's `__del__`) between a failing call and the reading of its error must not wipe that error.
/// Only a failure to free (a dead handle) sets it. The data API's frees use it too (they share the record).
pub(crate) fn free_keep<T>(t: &Mutex<Option<Table<T>>>, h: usize, what: &str) -> i32 {
    match catch_unwind(AssertUnwindSafe(|| free(t, h, what))) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln panicked freeing a handle (this is a bug; please report it)")
        }
    }
}

pub(crate) fn input<'a>(p: *const u8, len: usize, what: &str) -> Result<&'a [u8], i32> {
    if len == 0 {
        return Ok(&[]);
    }
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, format!("the {what} is null")));
    }
    if len > isize::MAX as usize {
        return Err(bad(format!("the {what} is longer than memory allows")));
    }
    // SAFETY: the caller promises `len` readable bytes at a non-null `p`.
    Ok(unsafe { std::slice::from_raw_parts(p, len) })
}

pub(crate) fn output<'a>(p: *mut u8, len: usize, what: &str) -> Result<&'a mut [u8], i32> {
    if len == 0 {
        return Ok(&mut []);
    }
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, format!("the {what} is null")));
    }
    if len > isize::MAX as usize {
        return Err(bad(format!("the {what} is longer than memory allows")));
    }
    // SAFETY: the caller promises `len` writable bytes at a non-null `p`.
    Ok(unsafe { std::slice::from_raw_parts_mut(p, len) })
}

/// UTF-8 text; null with length 0 is `None`, and so is the empty text.
pub(crate) fn opt_text<'a>(p: *const c_char, len: usize, what: &str) -> Result<Option<&'a str>, i32> {
    if len == 0 {
        return Ok(None);
    }
    let b = input(p as *const u8, len, what)?;
    std::str::from_utf8(b).map(Some).map_err(|_| bad(format!("the {what} is not UTF-8")))
}

/// A path argument: the system's bytes (see `ffi_path`).
pub(crate) fn path_arg(p: *const c_char, len: usize) -> Result<PathBuf, i32> {
    named_path(p, len, "path")
}

/// `n` paths from C, each `lens[i]` bytes.
pub(crate) fn path_list(paths: *const *const c_char, lens: *const usize, n: usize) -> Result<Vec<PathBuf>, i32> {
    if n == 0 {
        return Ok(Vec::new());
    }
    let bytes = n.checked_mul(std::mem::size_of::<usize>()).ok_or_else(|| bad("too many paths"))?;
    let ps = input(paths as *const u8, bytes, "paths")?.as_ptr() as *const *const c_char;
    let ls = input(lens as *const u8, bytes, "lengths")?.as_ptr() as *const usize;
    // SAFETY: both arrays hold `n` items (checked as bytes above).
    (0..n).map(|i| unsafe { named_path(*ps.add(i), *ls.add(i), "path") }).collect()
}

/// A path argument named `what` in its error.
pub(crate) fn named_path(p: *const c_char, len: usize, what: &str) -> Result<PathBuf, i32> {
    // SAFETY: the caller promises `len` readable bytes at a non-null `p`.
    unsafe { crate::ffi_path::path_in(p, len) }.map_err(|e| {
        let m = e.message(what);
        if e.is_null() {
            fail(BK_ERR_NULL, m)
        } else {
            bad(m)
        }
    })
}

/// An optional path argument (null or empty is `None`).
pub(crate) fn opt_path(p: *const c_char, len: usize, what: &str) -> Result<Option<PathBuf>, i32> {
    if len == 0 {
        return Ok(None);
    }
    named_path(p, len, what).map(Some)
}

/// Copies `b` into `buf` (at most `cap` bytes) and writes its full length to `*len`.
pub(crate) fn copy_out(b: &[u8], buf: *mut u8, cap: usize, len: *mut usize) {
    if !buf.is_null() && cap > 0 {
        // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len().min(cap)) };
    }
    put(len, b.len());
}

pub(crate) fn new_raster(r: Raster) -> *mut BkImgRaster {
    add(&RASTERS, r) as *mut BkImgRaster
}

pub(crate) fn new_meta(m: ImageMeta) -> *mut BkImgMeta {
    add(&METAS, m) as *mut BkImgMeta
}

/// A copy of the raster (its tiles shared).
pub(crate) fn raster(h: *const BkImgRaster) -> Result<Raster, i32> {
    let s = find(&RASTERS, h as usize, "raster")?;
    let r = lock(&s).clone();
    Ok(r)
}

fn with_raster(h: *const BkImgRaster, f: impl FnOnce(&mut Raster) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&RASTERS, h as usize, "raster")?;
        let mut r = lock(&s);
        f(&mut r)
    })
}

/// A copy of the metadata; null is empty metadata.
pub(crate) fn meta_or_default(h: *const BkImgMeta) -> Result<ImageMeta, i32> {
    if h.is_null() {
        return Ok(ImageMeta::default());
    }
    let s = find(&METAS, h as usize, "metadata")?;
    let m = lock(&s).clone();
    Ok(m)
}

pub(crate) fn with_meta(h: *const BkImgMeta, f: impl FnOnce(&mut ImageMeta) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&METAS, h as usize, "metadata")?;
        let mut m = lock(&s);
        f(&mut m)
    })
}

/// A runner on one thread with a control handle's cancel flag, for the `_ctl` forms outside imaging (null: no
/// flag). The flag is not checked here: the Rust `_on` call checks it first and fails with its own module's
/// cancelled error. A stale handle is `BK_ERR_HANDLE`.
pub(crate) fn control_runner(h: *const BkControl) -> Result<crate::Runner, i32> {
    if h.is_null() {
        return Ok(crate::Runner::new(1));
    }
    let s = find(&CONTROLS, h as usize, "control")?;
    let flag = lock(&s).cancel.clone();
    Ok(crate::Runner::new(1).with_cancel(flag))
}

/// The threads and cancel flag of a control handle; null is all cores and no flag. A set flag stops the call
/// before it starts.
pub(crate) fn ctl(h: *const BkControl) -> Result<(usize, Option<Arc<AtomicBool>>), i32> {
    if h.is_null() {
        return Ok((0, None));
    }
    let s = find(&CONTROLS, h as usize, "control")?;
    let c = lock(&s);
    if c.cancel.load(Ordering::Relaxed) {
        return Err(ierr(ImagingError::cancelled()));
    }
    Ok((c.threads, Some(c.cancel.clone())))
}

/// Progress counters shared with a batch run.
pub(crate) type Counters = Arc<crate::imaging::batch::Progress>;

/// A control's threads, cancel flag and progress counters.
pub(crate) type ControlParts = (usize, Option<Arc<AtomicBool>>, Option<Counters>);

/// [`ctl`] with the control's progress counters (null control: none).
pub(crate) fn ctl_progress(h: *const BkControl) -> Result<ControlParts, i32> {
    if h.is_null() {
        return Ok((0, None, None));
    }
    let (threads, cancel) = ctl(h)?;
    let s = find(&CONTROLS, h as usize, "control")?;
    let p = lock(&s).progress.clone();
    Ok((threads, cancel, Some(p)))
}

/// A control's progress counters (the handle must be live; a set cancel flag is fine).
pub(crate) fn control_progress(h: *const BkControl) -> Result<Counters, i32> {
    let s = find(&CONTROLS, h as usize, "control")?;
    let p = lock(&s).progress.clone();
    Ok(p)
}

fn with_control(h: *const BkControl, f: impl FnOnce(&mut Control) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&CONTROLS, h as usize, "control")?;
        let mut c = lock(&s);
        f(&mut c)
    })
}

fn mode_in(v: u32) -> Option<Mode> {
    Some(match v {
        BK_IMG_MODE_GREY => Mode::Grey,
        BK_IMG_MODE_GREY_ALPHA => Mode::GreyAlpha,
        BK_IMG_MODE_RGB => Mode::Rgb,
        BK_IMG_MODE_RGBA => Mode::Rgba,
        BK_IMG_MODE_INDEXED => Mode::Indexed,
        BK_IMG_MODE_CMYK => Mode::Cmyk,
        _ => return None,
    })
}

fn mode_num(m: Mode) -> u32 {
    match m {
        Mode::Grey => BK_IMG_MODE_GREY,
        Mode::GreyAlpha => BK_IMG_MODE_GREY_ALPHA,
        Mode::Rgb => BK_IMG_MODE_RGB,
        Mode::Rgba => BK_IMG_MODE_RGBA,
        Mode::Indexed => BK_IMG_MODE_INDEXED,
        Mode::Cmyk => BK_IMG_MODE_CMYK,
    }
}

/// The pixel format a C struct names, checked.
pub(crate) fn pixel_format(p: *const BkImgPixelFormat) -> Result<PixelFormat, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let f = unsafe { p.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the pixel format is null"))?;
    let mode = mode_in(f.mode).ok_or_else(|| bad(format!("unknown pixel mode {} (BK_IMG_MODE_*)", f.mode)))?;
    let depth = match f.depth {
        BK_IMG_DEPTH_U8 => Depth::U8,
        BK_IMG_DEPTH_U16 => Depth::U16,
        BK_IMG_DEPTH_F32 => Depth::F32,
        d => return Err(bad(format!("unknown sample depth {d} (BK_IMG_DEPTH_*)"))),
    };
    let space = match f.space {
        BK_IMG_SPACE_SRGB => ColorSpace::Srgb,
        BK_IMG_SPACE_LINEAR => ColorSpace::Linear,
        s => return Err(bad(format!("unknown colour space {s} (BK_IMG_SPACE_*)"))),
    };
    let f = PixelFormat { mode, depth, space };
    f.validate().map_err(ierr)?;
    Ok(f)
}

/// The C struct of a pixel format.
pub(crate) fn pixel_format_c(f: PixelFormat) -> BkImgPixelFormat {
    BkImgPixelFormat {
        mode: mode_num(f.mode),
        depth: match f.depth {
            Depth::U8 => BK_IMG_DEPTH_U8,
            Depth::U16 => BK_IMG_DEPTH_U16,
            Depth::F32 => BK_IMG_DEPTH_F32,
        },
        space: match f.space {
            ColorSpace::Srgb => BK_IMG_SPACE_SRGB,
            ColorSpace::Linear => BK_IMG_SPACE_LINEAR,
        },
    }
}

/// The format's number (`BK_IMG_FORMAT_*`).
pub(crate) fn format_num(f: Format) -> u32 {
    Format::all().iter().position(|&g| g == f).map_or(0, |i| i as u32 + 1)
}

/// The format a number names.
pub(crate) fn format_in(v: u32) -> Result<Format, i32> {
    (v as usize)
        .checked_sub(1)
        .and_then(|i| Format::all().get(i).copied())
        .ok_or_else(|| bad(format!("unknown image format {v} (BK_IMG_FORMAT_*)")))
}

/// A rectangle (null: the whole raster) as the raster's own type; one past the image is caught by the raster.
fn rect_in(p: *const BkImgRect, r: &Raster) -> Result<Rect, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let Some(c) = (unsafe { p.as_ref() }) else {
        return Ok(Rect { x: 0, y: 0, w: r.width() as i32, h: r.height() as i32 });
    };
    let fits = |v: u32| v <= i32::MAX as u32;
    if !(fits(c.x) && fits(c.y) && fits(c.w) && fits(c.h)) {
        return Err(bad("rectangle is outside the image"));
    }
    Ok(Rect { x: c.x as i32, y: c.y as i32, w: c.w as i32, h: c.h as i32 })
}

/// The row stride: 0 is tightly packed rows.
fn stride_of(stride: usize, rect: Rect, f: PixelFormat) -> usize {
    if stride == 0 {
        rect.w as usize * f.bytes_per_pixel()
    } else {
        stride
    }
}

fn rgba_in(p: *const f32) -> Result<[f32; 4], i32> {
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, "the colour is null"));
    }
    // SAFETY: the caller promises four readable floats at a non-null `p`.
    let s = unsafe { std::slice::from_raw_parts(p, 4) };
    Ok([s[0], s[1], s[2], s[3]])
}

pub(crate) fn convert_text(p: *const c_char, len: usize) -> Result<ConvertOptions, i32> {
    match opt_text(p, len, "option text")? {
        Some(t) => ConvertOptions::from_text(t).map_err(terr),
        None => Ok(ConvertOptions::default()),
    }
}

pub(crate) fn open_text(p: *const c_char, len: usize) -> Result<OpenOptions, i32> {
    match opt_text(p, len, "option text")? {
        Some(t) => OpenOptions::from_text(t).map_err(terr),
        None => Ok(OpenOptions::default()),
    }
}

pub(crate) fn encode_text(p: *const c_char, len: usize) -> Result<Option<EncodeOptions>, i32> {
    match opt_text(p, len, "option text")? {
        Some(t) => EncodeOptions::from_text(t).map(Some).map_err(terr),
        None => Ok(None),
    }
}

fn decoded(o: imaging::Opened, out: &mut BkImgDecoded) {
    WARNINGS.with(|w| *w.borrow_mut() = o.warnings);
    out.format = format_num(o.format);
    out.raster = new_raster(o.raster);
    out.meta = new_meta(o.meta);
}

fn flag(v: u8, what: &str) -> Result<bool, i32> {
    match v {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(bad(format!("{what} must be 0 or 1, not {v}"))),
    }
}

fn fields_c(m: &ImageMeta) -> BkImgMetaFields {
    let mut f = BkImgMetaFields { orientation: m.orientation.exif() as u32, ..Default::default() };
    if let Some(g) = m.gamma {
        f.has_gamma = 1;
        f.gamma = g;
    }
    if let Some(c) = m.chromaticities {
        f.has_chromaticities = 1;
        f.chromaticities = [c.white[0], c.white[1], c.red[0], c.red[1], c.green[0], c.green[1], c.blue[0], c.blue[1]];
    }
    if let Some(i) = m.srgb_intent {
        f.has_srgb_intent = 1;
        f.srgb_intent = match i {
            RenderingIntent::Perceptual => BK_IMG_INTENT_PERCEPTUAL,
            RenderingIntent::RelativeColorimetric => BK_IMG_INTENT_RELATIVE,
            RenderingIntent::Saturation => BK_IMG_INTENT_SATURATION,
            RenderingIntent::AbsoluteColorimetric => BK_IMG_INTENT_ABSOLUTE,
        };
    }
    if let Some(d) = m.density {
        f.has_density = 1;
        f.density_x = d.x;
        f.density_y = d.y;
        f.density_unit = match d.unit {
            DensityUnit::Unknown => BK_IMG_DENSITY_UNKNOWN,
            DensityUnit::Meter => BK_IMG_DENSITY_METER,
            DensityUnit::Inch => BK_IMG_DENSITY_INCH,
        };
    }
    if let Some(t) = m.modified {
        f.has_modified = 1;
        f.modified = BkImgTimestamp {
            year: t.year,
            month: t.month,
            day: t.day,
            hour: t.hour,
            minute: t.minute,
            second: t.second,
        };
    }
    if let Some(b) = m.significant_bits {
        f.has_significant_bits = 1;
        f.significant_bits = b;
    }
    match m.background {
        None => {}
        Some(Background::Index(i)) => {
            f.background_kind = BK_IMG_BACKGROUND_INDEX;
            f.background[0] = i as u16;
        }
        Some(Background::Grey(g)) => {
            f.background_kind = BK_IMG_BACKGROUND_GREY;
            f.background[0] = g;
        }
        Some(Background::Rgb(c)) => {
            f.background_kind = BK_IMG_BACKGROUND_RGB;
            f.background = c;
        }
    }
    f
}

/// Applies the fields to `m`, all checked before any is set.
/// Sets the groups of `m` that `which` names (`BK_IMG_META_SET_*`) from `f`, checking every named group before any
/// is set (the others are not read).
fn fields_in(f: &BkImgMetaFields, m: &mut ImageMeta, which: u32) -> Result<(), i32> {
    if which & !BK_IMG_META_SET_ALL != 0 {
        return Err(bad(format!("unknown metadata fields {which:#x} (BK_IMG_META_SET_*)")));
    }
    let has = |bit: u32| which & bit != 0;
    let mut n = m.clone();
    if has(BK_IMG_META_SET_ORIENTATION) {
        n.orientation = u16::try_from(f.orientation)
            .ok()
            .and_then(Orientation::from_exif)
            .ok_or_else(|| bad(format!("orientation must be 1 to 8, not {}", f.orientation)))?;
    }
    if has(BK_IMG_META_SET_GAMMA) {
        n.gamma = flag(f.has_gamma, "has_gamma")?.then_some(f.gamma);
    }
    let c = f.chromaticities;
    if has(BK_IMG_META_SET_CHROMATICITIES) {
        n.chromaticities = flag(f.has_chromaticities, "has_chromaticities")?.then_some(Chromaticities {
            white: [c[0], c[1]],
            red: [c[2], c[3]],
            green: [c[4], c[5]],
            blue: [c[6], c[7]],
        });
    }
    if has(BK_IMG_META_SET_SRGB_INTENT) {
        n.srgb_intent = if flag(f.has_srgb_intent, "has_srgb_intent")? {
            Some(match f.srgb_intent {
                BK_IMG_INTENT_PERCEPTUAL => RenderingIntent::Perceptual,
                BK_IMG_INTENT_RELATIVE => RenderingIntent::RelativeColorimetric,
                BK_IMG_INTENT_SATURATION => RenderingIntent::Saturation,
                BK_IMG_INTENT_ABSOLUTE => RenderingIntent::AbsoluteColorimetric,
                v => return Err(bad(format!("unknown rendering intent {v} (BK_IMG_INTENT_*)"))),
            })
        } else {
            None
        };
    }
    if has(BK_IMG_META_SET_DENSITY) {
        n.density = if flag(f.has_density, "has_density")? {
            let unit = match f.density_unit {
                BK_IMG_DENSITY_UNKNOWN => DensityUnit::Unknown,
                BK_IMG_DENSITY_METER => DensityUnit::Meter,
                BK_IMG_DENSITY_INCH => DensityUnit::Inch,
                v => return Err(bad(format!("unknown density unit {v} (BK_IMG_DENSITY_*)"))),
            };
            Some(Density { x: f.density_x, y: f.density_y, unit })
        } else {
            None
        };
    }
    let t = f.modified;
    if has(BK_IMG_META_SET_MODIFIED) {
        n.modified = flag(f.has_modified, "has_modified")?.then_some(Timestamp {
            year: t.year,
            month: t.month,
            day: t.day,
            hour: t.hour,
            minute: t.minute,
            second: t.second,
        });
    }
    if has(BK_IMG_META_SET_SIGNIFICANT_BITS) {
        n.significant_bits = flag(f.has_significant_bits, "has_significant_bits")?.then_some(f.significant_bits);
    }
    let b = f.background;
    if has(BK_IMG_META_SET_BACKGROUND) {
        n.background = match f.background_kind {
            BK_IMG_BACKGROUND_NONE => None,
            BK_IMG_BACKGROUND_INDEX => {
                let i = u8::try_from(b[0]).map_err(|_| bad(format!("a background index is 0 to 255, not {}", b[0])))?;
                Some(Background::Index(i))
            }
            BK_IMG_BACKGROUND_GREY => Some(Background::Grey(b[0])),
            BK_IMG_BACKGROUND_RGB => Some(Background::Rgb(b)),
            v => return Err(bad(format!("unknown background kind {v} (BK_IMG_BACKGROUND_*)"))),
        };
    }
    *m = n;
    Ok(())
}

// ------------------------------------------------------------------ errors and warnings

/// The kind of the last imaging call's error on this thread: 1 with `*kind` a `BK_IMG_E_*` and, when the error
/// names a byte of the file, `*has_offset` 1 and `*offset`; 0 (kind `BK_IMG_E_NONE`) when that call succeeded or
/// failed on its arguments (a null pointer, a dead handle: the return code says). The message is
/// `bk_last_error_message`. Null pointers are skipped.
#[no_mangle]
pub unsafe extern "C" fn bk_img_error(kind: *mut u32, has_offset: *mut u8, offset: *mut u64) -> i32 {
    let e = IMG_ERR.with(|x| *x.borrow());
    let (k, o) = e.unwrap_or((BK_IMG_E_NONE, None));
    put(kind, k);
    put(has_offset, o.is_some() as u8);
    put(offset, o.unwrap_or(0));
    yes(e.is_some())
}

/// How many warnings the last `bk_img_decode`, `bk_img_open`, `bk_img_doc_load` or `bk_img_doc_open` on this
/// thread gave (recoverable damage, data cut short with `allow_partial`, ...). Other calls leave them as they are.
#[no_mangle]
pub extern "C" fn bk_img_warning_count() -> usize {
    WARNINGS.with(|w| w.borrow().len())
}

/// Warning `index` of the last decode: its kind (`BK_IMG_E_*`), byte offset (with `*has_offset` 1 when there is
/// one) and message (up to `cap` bytes, not zero-terminated; the full length in `*len`). `BK_ERR_INVALID` past
/// the last warning.
#[no_mangle]
pub unsafe extern "C" fn bk_img_warning(
    index: usize,
    kind: *mut u32,
    has_offset: *mut u8,
    offset: *mut u64,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    let w = WARNINGS.with(|w| w.borrow().get(index).cloned());
    let Some(w) = w else {
        return fail(BK_ERR_INVALID, format!("no warning {index} (there are {})", bk_img_warning_count()));
    };
    put(kind, kind_num(w.kind));
    put(has_offset, w.offset.is_some() as u8);
    put(offset, w.offset.unwrap_or(0));
    copy_out(w.message.as_bytes(), buf, cap, len);
    BK_OK
}

// ------------------------------------------------------------------ option text

/// The default options of a kind (`BK_IMG_OPTIONS_*`) as text: `{}` for every kind but encoding; for
/// encoding, the defaults of `format` (`BK_IMG_FORMAT_*`, ignored for the other kinds) written in full, such as
/// `{"png": {}}` or `"qoi"`. Written as `bk_img_warning`'s message.
#[no_mangle]
pub unsafe extern "C" fn bk_img_options_default(
    kind: u32,
    format: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let t = match kind {
            BK_IMG_OPTIONS_OPEN => OpenOptions::default().to_text(),
            BK_IMG_OPTIONS_ENCODE => EncodeOptions::for_format(format_in(format)?).map_err(ierr)?.to_text(),
            BK_IMG_OPTIONS_CONVERT => ConvertOptions::default().to_text(),
            BK_IMG_OPTIONS_COMPOSE => imaging::ComposeOptions::default().to_text(),
            BK_IMG_OPTIONS_BLEND => topt::blend_to_text(&Default::default()),
            BK_IMG_OPTIONS_COMPOSITE => topt::composite_to_text(&Default::default(), &Default::default()),
            BK_IMG_OPTIONS_HISTOGRAM => topt::histogram_to_text(&Default::default()),
            BK_IMG_OPTIONS_EDGES => topt::edges_to_text(&Default::default()),
            BK_IMG_OPTIONS_AUTO_LEVELS => topt::auto_levels_to_text(&Default::default()),
            BK_IMG_OPTIONS_QUANTIZE => topt::quantize_to_text(&Default::default()),
            k => return Err(bad(format!("unknown option kind {k} (BK_IMG_OPTIONS_*)"))),
        }
        .map_err(terr)?;
        copy_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Reads option text of a kind (`BK_IMG_OPTIONS_*`) as the calls taking it do, and writes it back in its
/// normal form: one line, keys in order, values equal to their defaults left out. An error in the text is
/// `BK_ERR_INVALID` of kind `BK_IMG_E_TEXT` (see `bk_data_error_position`). Empty text is the defaults (for
/// encoding, an error: encoding options name the format).
#[no_mangle]
pub unsafe extern "C" fn bk_img_options_normalize(
    kind: u32,
    text: *const c_char,
    text_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let t = match kind {
            BK_IMG_OPTIONS_OPEN => open_text(text, text_len)?.to_text(),
            BK_IMG_OPTIONS_ENCODE => match encode_text(text, text_len)? {
                Some(o) => o.to_text(),
                None => return Err(bad("encoding options are needed: they name the format")),
            },
            BK_IMG_OPTIONS_CONVERT => convert_text(text, text_len)?.to_text(),
            BK_IMG_OPTIONS_COMPOSE => crate::ffi_imaging_anim::compose_text(text, text_len)?.to_text(),
            k @ BK_IMG_OPTIONS_BLEND..=BK_IMG_OPTIONS_QUANTIZE => {
                let t = opt_text(text, text_len, "option text")?.unwrap_or("{}");
                match k {
                    BK_IMG_OPTIONS_BLEND => topt::blend_from_text(t).and_then(|v| topt::blend_to_text(&v)),
                    BK_IMG_OPTIONS_COMPOSITE => {
                        let mut src = Default::default();
                        topt::composite_from_text(t, &mut src).and_then(|v| topt::composite_to_text(&v, &src))
                    }
                    BK_IMG_OPTIONS_HISTOGRAM => topt::histogram_from_text(t).and_then(|v| topt::histogram_to_text(&v)),
                    BK_IMG_OPTIONS_EDGES => topt::edges_from_text(t).and_then(|v| topt::edges_to_text(&v)),
                    BK_IMG_OPTIONS_AUTO_LEVELS => {
                        topt::auto_levels_from_text(t).and_then(|v| topt::auto_levels_to_text(&v))
                    }
                    _ => topt::quantize_from_text(t).and_then(|v| topt::quantize_to_text(&v)),
                }
            }
            k => return Err(bad(format!("unknown option kind {k} (BK_IMG_OPTIONS_*)"))),
        }
        .map_err(terr)?;
        copy_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ formats

/// The format of a file from its first bytes (16 are enough): 1 with `*format` set, 0 when no format matches.
#[no_mangle]
pub unsafe extern "C" fn bk_img_format_detect(bytes: *const u8, len: usize, format: *mut u32) -> i32 {
    irun(|| {
        let b = input(bytes, len, "data")?;
        let f = Format::detect(b);
        put(format, f.map_or(0, format_num));
        Ok(yes(f.is_some()))
    })
}

/// The format a file name extension stands for (`"png"`, `"JPG"`, without the dot; any case): 1 with `*format`
/// set, 0 when none does.
#[no_mangle]
pub unsafe extern "C" fn bk_img_format_from_extension(ext: *const c_char, len: usize, format: *mut u32) -> i32 {
    irun(|| {
        let f = opt_text(ext, len, "extension")?.and_then(Format::from_extension);
        put(format, f.map_or(0, format_num));
        Ok(yes(f.is_some()))
    })
}

/// The format's name (`"PNG"`, `"WebP"`), written as `bk_img_warning`'s message.
#[no_mangle]
pub unsafe extern "C" fn bk_img_format_name(format: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    irun(|| {
        copy_out(format_in(format)?.name().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The format's key in option text (`"png"`, `"jpeg"`, `"webp"`: `{"png": {}}`), written as `bk_img_warning`'s
/// message.
#[no_mangle]
pub unsafe extern "C" fn bk_img_format_key(format: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    irun(|| {
        copy_out(format_in(format)?.name().to_ascii_lowercase().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The format's usual file name extension, without the dot (`"png"`, `"jpg"`), written as `bk_img_warning`'s
/// message.
#[no_mangle]
pub unsafe extern "C" fn bk_img_format_extension(format: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    irun(|| {
        copy_out(format_in(format)?.extension().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// 1 if brightkiln reads the format, 0 if not; `BK_ERR_INVALID` for an unknown number.
#[no_mangle]
pub extern "C" fn bk_img_format_can_decode(format: u32) -> i32 {
    irun(|| Ok(yes(format_in(format)?.can_decode())))
}

/// 1 if brightkiln writes the format, 0 if not; `BK_ERR_INVALID` for an unknown number.
#[no_mangle]
pub extern "C" fn bk_img_format_can_encode(format: u32) -> i32 {
    irun(|| Ok(yes(format_in(format)?.can_encode())))
}

/// 1 if the format holds animations, 0 if not; `BK_ERR_INVALID` for an unknown number.
#[no_mangle]
pub extern "C" fn bk_img_format_can_animate(format: u32) -> i32 {
    irun(|| Ok(yes(format_in(format)?.can_animate())))
}

// ------------------------------------------------------------------ control

/// Makes a control handle: all cores (threads 0), not cancelled. Free with `bk_control_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_control_new(out_control: *mut *mut BkControl) -> i32 {
    irun(|| {
        let o = out(out_control, "the new control")?;
        let c = Control {
            threads: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(crate::imaging::batch::Progress::new()),
        };
        *o = add(&CONTROLS, c) as *mut BkControl;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine). A call already running with it keeps its own reference to the cancel flag.
#[no_mangle]
pub unsafe extern "C" fn bk_control_free(control: *mut BkControl) -> i32 {
    if control.is_null() {
        return BK_OK;
    }
    free_keep(&CONTROLS, control as usize, "control")
}

/// How many control handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_control_live_handles() -> usize {
    table(&CONTROLS, |t| t.len())
}

/// Sets the threads calls with this control use (0: one per core). Results never depend on it.
#[no_mangle]
pub unsafe extern "C" fn bk_control_set_threads(control: *mut BkControl, threads: usize) -> i32 {
    with_control(control, |c| {
        c.threads = threads;
        Ok(BK_OK)
    })
}

/// The threads calls with this control use (0: one per core).
#[no_mangle]
pub unsafe extern "C" fn bk_control_threads(control: *const BkControl, threads: *mut usize) -> i32 {
    with_control(control as *mut BkControl, |c| {
        *out(threads, "the threads")? = c.threads;
        Ok(BK_OK)
    })
}

/// Sets the cancel flag (from any thread): calls given this control stop as soon as they can with
/// `BK_ERR_CANCELLED`, and new calls given it fail at once until `bk_control_reset`.
#[no_mangle]
pub unsafe extern "C" fn bk_control_cancel(control: *mut BkControl) -> i32 {
    with_control(control, |c| {
        c.cancel.store(true, Ordering::Relaxed);
        Ok(BK_OK)
    })
}

/// Clears the cancel flag.
#[no_mangle]
pub unsafe extern "C" fn bk_control_reset(control: *mut BkControl) -> i32 {
    with_control(control, |c| {
        c.cancel.store(false, Ordering::Relaxed);
        Ok(BK_OK)
    })
}

/// 1 if the cancel flag is set, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_control_cancelled(control: *const BkControl) -> i32 {
    with_control(control as *mut BkControl, |c| Ok(yes(c.cancel.load(Ordering::Relaxed))))
}

// ------------------------------------------------------------------ rasters

/// Makes a `w` x `h` raster in `format`, every pixel zero (transparent black, or index 0). Free with
/// `bk_img_raster_free`. Too large is `BK_ERR_LIMIT`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_new(
    w: u32,
    h: u32,
    format: *const BkImgPixelFormat,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_raster, "the new raster")?;
        let f = pixel_format(format)?;
        *o = new_raster(Raster::new(w, h, f).map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// Makes a `w` x `h` raster in `format` from pixels in that format: row `i` starts at byte `i * stride` of `data`
/// (stride 0: rows packed one after another). 16-bit and float samples are in the machine's byte order. An
/// indexed raster starts with an empty palette (`bk_img_raster_set_palette`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_from_bytes(
    w: u32,
    h: u32,
    format: *const BkImgPixelFormat,
    data: *const u8,
    len: usize,
    stride: usize,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_raster, "the new raster")?;
        let f = pixel_format(format)?;
        let d = input(data, len, "pixel data")?;
        let row = w as usize * f.bytes_per_pixel();
        let r = if stride == 0 || stride == row {
            if d.len() as u64 != row as u64 * h as u64 {
                return Err(bad(format!(
                    "{} bytes of pixels for a {w} x {h} image of {} bytes per pixel, which needs {}",
                    d.len(),
                    f.bytes_per_pixel(),
                    row as u64 * h as u64
                )));
            }
            Raster::from_bytes(w, h, f, d).map_err(ierr)?
        } else {
            let mut r = Raster::new(w, h, f).map_err(ierr)?;
            let rect = Rect { x: 0, y: 0, w: w as i32, h: h as i32 };
            r.write_rect(rect, f, d, stride).map_err(ierr)?;
            r
        };
        *o = new_raster(r);
        Ok(BK_OK)
    })
}

/// A new handle to a copy of the raster (cheap: the copies share their tiles until one is changed).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_clone(src: *const BkImgRaster, out_raster: *mut *mut BkImgRaster) -> i32 {
    irun(|| {
        let o = out(out_raster, "the new raster")?;
        let r = self::raster(src)?;
        *o = new_raster(r);
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_free(raster: *mut BkImgRaster) -> i32 {
    if raster.is_null() {
        return BK_OK;
    }
    free_keep(&RASTERS, raster as usize, "raster")
}

/// How many raster handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_img_raster_live_handles() -> usize {
    table(&RASTERS, |t| t.len())
}

/// The raster's width, height and pixel format (null pointers are skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_info(
    raster: *const BkImgRaster,
    w: *mut u32,
    h: *mut u32,
    format: *mut BkImgPixelFormat,
) -> i32 {
    irun(|| {
        let r = self::raster(raster)?;
        put(w, r.width());
        put(h, r.height());
        put(format, pixel_format_c(r.format()));
        Ok(BK_OK)
    })
}

/// The bytes the raster's pixels take, tightly packed in its own format.
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_byte_size(raster: *const BkImgRaster, size: *mut u64) -> i32 {
    irun(|| {
        let r = self::raster(raster)?;
        *out(size, "the size")? = r.byte_size();
        Ok(BK_OK)
    })
}

/// Copies a rectangle (null: the whole raster) out in `format`, converted with the default conversion options;
/// row `i` starts at byte `i * stride` of `buf` (stride 0: rows packed), which holds `len` bytes. Reading indices
/// needs an indexed raster.
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_read(
    raster: *const BkImgRaster,
    rect: *const BkImgRect,
    format: *const BkImgPixelFormat,
    buf: *mut u8,
    len: usize,
    stride: usize,
) -> i32 {
    irun(|| {
        let r = self::raster(raster)?;
        let f = pixel_format(format)?;
        let rc = rect_in(rect, &r)?;
        let b = output(buf, len, "buffer")?;
        r.read_rect(rc, f, b, stride_of(stride, rc, f)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Copies pixels in `format` into a rectangle of the raster (null: all of it), converted with the default
/// conversion options (into an indexed raster, colours take the nearest palette entry; indices are copied as they
/// are). Row `i` starts at byte `i * stride` of `data` (stride 0: rows packed).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_write(
    raster: *mut BkImgRaster,
    rect: *const BkImgRect,
    format: *const BkImgPixelFormat,
    data: *const u8,
    len: usize,
    stride: usize,
) -> i32 {
    with_raster(raster, |r| {
        let f = pixel_format(format)?;
        let rc = rect_in(rect, r)?;
        let d = input(data, len, "pixel data")?;
        r.write_rect(rc, f, d, stride_of(stride, rc, f)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// One pixel as normalized RGBA into `rgba[4]` (0 to 1 for 8 and 16 bits, floats as stored, grey copied to red,
/// green and blue, alpha 1 where there is none, an indexed pixel's palette colour). `BK_ERR_INVALID` outside the
/// raster.
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_get_pixel(raster: *const BkImgRaster, x: u32, y: u32, rgba: *mut f32) -> i32 {
    irun(|| {
        if rgba.is_null() {
            return Err(fail(BK_ERR_NULL, "the colour is null"));
        }
        let r = self::raster(raster)?;
        let px = r.get_pixel(x, y).ok_or_else(|| bad(format!("pixel ({x}, {y}) is outside the image")))?;
        // SAFETY: the caller promises four writable floats at a non-null `rgba`.
        unsafe { std::slice::from_raw_parts_mut(rgba, 4) }.copy_from_slice(&px);
        Ok(BK_OK)
    })
}

/// Sets one pixel from normalized RGBA `rgba[4]` in the raster's colour space (grey rasters take Rec. 709 luma,
/// indexed ones the nearest palette entry). `BK_ERR_INVALID` outside the raster.
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_set_pixel(raster: *mut BkImgRaster, x: u32, y: u32, rgba: *const f32) -> i32 {
    with_raster(raster, |r| {
        let c = rgba_in(rgba)?;
        if !r.set_pixel(x, y, c) {
            return Err(bad(format!("pixel ({x}, {y}) is outside the image")));
        }
        Ok(BK_OK)
    })
}

/// Sets every pixel to one colour, normalized RGBA `rgba[4]` (as `bk_img_raster_set_pixel`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_fill(raster: *mut BkImgRaster, rgba: *const f32) -> i32 {
    with_raster(raster, |r| {
        let c = rgba_in(rgba)?;
        r.fill(c);
        Ok(BK_OK)
    })
}

/// The palette as RGBA bytes: up to `cap` colours (4 bytes each) into `buf`, the palette's length in `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_palette(
    raster: *const BkImgRaster,
    buf: *mut u8,
    cap: usize,
    count: *mut usize,
) -> i32 {
    irun(|| {
        let r = self::raster(raster)?;
        let flat: Vec<u8> = r.palette().iter().flatten().copied().collect();
        copy_out(&flat, buf, cap.saturating_mul(4), std::ptr::null_mut());
        put(count, r.palette().len());
        Ok(BK_OK)
    })
}

/// Sets the palette from `count` RGBA colours (`4 * count` bytes; up to 256).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_set_palette(raster: *mut BkImgRaster, colors: *const u8, count: usize) -> i32 {
    with_raster(raster, |r| {
        if count > 256 {
            return Err(bad(format!("a palette holds up to 256 colours, not {count}")));
        }
        let d = input(colors, count * 4, "palette")?;
        let (cs, _) = d.as_chunks::<4>();
        r.set_palette(cs.to_vec()).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// A new raster: a copy in `format`, converted with conversion options as text (`BK_IMG_OPTIONS_CONVERT`;
/// empty text: the defaults) on the control's threads (null control: all cores). Converting to indexed pixels
/// needs `"palette"` in the options unless the raster is already indexed. The control's cancel flag stops the
/// conversion while it runs (`BK_ERR_CANCELLED`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_convert(
    raster: *const BkImgRaster,
    format: *const BkImgPixelFormat,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    out_result: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_result, "the new raster")?;
        let r = self::raster(raster)?;
        let f = pixel_format(format)?;
        let mut opts = convert_text(options, options_len)?;
        let (threads, cancel) = ctl(control)?;
        opts.threads = threads;
        let run = imaging::Runner::new(threads);
        let run = match cancel {
            Some(c) => run.with_cancel(c),
            None => run,
        };
        *o = new_raster(r.convert_on(f, &opts, &run).map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// 1 if two rasters are equal (size, format, palette and every byte of every pixel), 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_equal(a: *const BkImgRaster, b: *const BkImgRaster) -> i32 {
    irun(|| {
        let (x, y) = (self::raster(a)?, self::raster(b)?);
        Ok(yes(x == y))
    })
}

/// A new raster holding a copy of a software surface (8-bit sRGB RGBA).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_from_surface(surface: *const Surface, out_raster: *mut *mut BkImgRaster) -> i32 {
    irun(|| {
        let o = out(out_raster, "the new raster")?;
        *o = new_raster(crate::with_surface(surface, |s| Raster::from_surface(s))?.map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// A new software surface (free with `bk_surface_free`) of the raster converted to 8-bit sRGB RGBA, with
/// conversion options as text (empty: the defaults).
#[no_mangle]
pub unsafe extern "C" fn bk_img_raster_to_surface(
    raster: *const BkImgRaster,
    options: *const c_char,
    options_len: usize,
    out_surface: *mut *mut Surface,
) -> i32 {
    irun(|| {
        let o = out(out_surface, "the new surface")?;
        let r = self::raster(raster)?;
        let opts = convert_text(options, options_len)?;
        *o = crate::ffi_handle::as_ptr(crate::SURFACES.insert(r.to_surface(&opts).map_err(ierr)?));
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ metadata

/// Makes empty metadata (orientation normal, nothing else). Free with `bk_img_meta_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_new(out_meta: *mut *mut BkImgMeta) -> i32 {
    irun(|| {
        *out(out_meta, "the new metadata")? = new_meta(ImageMeta::default());
        Ok(BK_OK)
    })
}

/// A new handle to a copy of the metadata.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_clone(src: *const BkImgMeta, out_meta: *mut *mut BkImgMeta) -> i32 {
    irun(|| {
        let o = out(out_meta, "the new metadata")?;
        if src.is_null() {
            return Err(fail(BK_ERR_NULL, "the metadata handle is null"));
        }
        *o = new_meta(meta_or_default(src)?);
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_free(meta: *mut BkImgMeta) -> i32 {
    if meta.is_null() {
        return BK_OK;
    }
    free_keep(&METAS, meta as usize, "metadata")
}

/// How many metadata handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_img_meta_live_handles() -> usize {
    table(&METAS, |t| t.len())
}

/// 1 if two metadata handles hold equal metadata, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_equal(a: *const BkImgMeta, b: *const BkImgMeta) -> i32 {
    irun(|| {
        if a.is_null() || b.is_null() {
            return Err(fail(BK_ERR_NULL, "the metadata handle is null"));
        }
        Ok(yes(meta_or_default(a)? == meta_or_default(b)?))
    })
}

/// The single-valued fields into `*fields`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_fields(meta: *const BkImgMeta, fields: *mut BkImgMetaFields) -> i32 {
    with_meta(meta, |m| {
        *out(fields, "the fields")? = fields_c(m);
        Ok(BK_OK)
    })
}

/// Sets the single-valued fields from `*fields`; every field is checked before any is set.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_set_fields(meta: *mut BkImgMeta, fields: *const BkImgMetaFields) -> i32 {
    with_meta(meta, |m| {
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let f = unsafe { fields.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the fields are null"))?;
        fields_in(f, m, BK_IMG_META_SET_ALL)?;
        Ok(BK_OK)
    })
}

/// Sets only the groups of fields that `which` names (`BK_IMG_META_SET_*` bits) from `*fields`, under the
/// handle's lock, so calls from several threads changing different fields never lose one
/// (`bk_img_meta_set_fields` sets them all). Every named group is checked before any is set; the others are not
/// read.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_update_fields(
    meta: *mut BkImgMeta,
    fields: *const BkImgMetaFields,
    which: u32,
) -> i32 {
    with_meta(meta, |m| {
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let f = unsafe { fields.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the fields are null"))?;
        fields_in(f, m, which)?;
        Ok(BK_OK)
    })
}

/// The ICC profile: 1 with its name (`name_cap` bytes into `name`, the full length in `*name_len`) and data
/// (`data_cap` bytes into `data`, the full length in `*data_len`), 0 when there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_icc(
    meta: *const BkImgMeta,
    name: *mut u8,
    name_cap: usize,
    name_len: *mut usize,
    data: *mut u8,
    data_cap: usize,
    data_len: *mut usize,
) -> i32 {
    with_meta(meta as *mut BkImgMeta, |m| match &m.icc {
        Some(p) => {
            copy_out(p.name.as_bytes(), name, name_cap, name_len);
            copy_out(&p.data, data, data_cap, data_len);
            Ok(1)
        }
        None => {
            put(name_len, 0);
            put(data_len, 0);
            Ok(0)
        }
    })
}

/// Sets the ICC profile (a UTF-8 name, may be empty, and the profile's bytes); null data removes it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_set_icc(
    meta: *mut BkImgMeta,
    name: *const c_char,
    name_len: usize,
    data: *const u8,
    data_len: usize,
) -> i32 {
    with_meta(meta, |m| {
        if data.is_null() {
            if data_len != 0 {
                return Err(fail(BK_ERR_NULL, "the profile data is null"));
            }
            m.icc = None;
            return Ok(BK_OK);
        }
        let n = opt_text(name, name_len, "profile name")?.unwrap_or("").to_string();
        let d = input(data, data_len, "profile data")?.to_vec();
        m.icc = Some(IccProfile { name: n, data: d });
        Ok(BK_OK)
    })
}

/// The raw EXIF block (TIFF header first): 1 with up to `cap` bytes into `buf` and the full length in `*len`, 0
/// when there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_exif(meta: *const BkImgMeta, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with_meta(meta as *mut BkImgMeta, |m| match &m.exif {
        Some(e) => {
            copy_out(e, buf, cap, len);
            Ok(1)
        }
        None => {
            put(len, 0);
            Ok(0)
        }
    })
}

/// Sets the raw EXIF block; null data removes it (non-null with length 0 is an empty block).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_set_exif(meta: *mut BkImgMeta, data: *const u8, len: usize) -> i32 {
    with_meta(meta, |m| {
        if data.is_null() {
            if len != 0 {
                return Err(fail(BK_ERR_NULL, "the EXIF data is null"));
            }
            m.exif = None;
            return Ok(BK_OK);
        }
        m.exif = Some(input(data, len, "EXIF data")?.to_vec());
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ decoding, encoding, probing

/// Decodes a file's bytes into `*result` (two new handles and the format), with decoding options as text
/// (`BK_IMG_OPTIONS_OPEN`; empty: the defaults) on the control's threads. Errors: `BK_ERR_DECODE` (a malformed
/// or unsupported file, `bk_img_error` gives the byte), `BK_ERR_LIMIT`, `BK_ERR_INVALID`; warnings in
/// `bk_img_warning`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_decode(
    data: *const u8,
    len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    result: *mut BkImgDecoded,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let d = input(data, len, "data")?;
        let mut opts = open_text(options, options_len)?;
        opts.threads = ctl(control)?.0;
        decoded(imaging::decode(d, &opts).map_err(ierr)?, o);
        Ok(BK_OK)
    })
}

/// Reads and decodes the file at `path` (the system's bytes) as `bk_img_decode`; a file that cannot be read is `BK_ERR_IO`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_open(
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    result: *mut BkImgDecoded,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let p = path_arg(path, path_len)?;
        let mut opts = open_text(options, options_len)?;
        opts.threads = ctl(control)?.0;
        decoded(imaging::open(&p, &opts).map_err(ierr)?, o);
        Ok(BK_OK)
    })
}

/// Encodes a raster and its metadata (null: none) with encoding options as text (`BK_IMG_OPTIONS_ENCODE`, which
/// names the format: `{"png": {}}`, `"qoi"`) on the control's threads. The bytes come back in `*data` and
/// `*len`; free them with `bk_buffer_free(*data, *len)`. A raster the format cannot hold is `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_encode(
    raster: *const BkImgRaster,
    meta: *const BkImgMeta,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let od = out(data, "the data")?;
        let ol = out(len, "the length")?;
        let r = self::raster(raster)?;
        let m = meta_or_default(meta)?;
        let opts = encode_text(options, options_len)?
            .ok_or_else(|| bad("encoding options are needed: they name the format"))?;
        let threads = ctl(control)?.0;
        let bytes = imaging::encode(&r, &m, &opts.with_threads(threads)).map_err(ierr)?;
        crate::ffi_handle::give_bytes(bytes, od, ol);
        Ok(BK_OK)
    })
}

/// Encodes as `bk_img_encode` and writes the file at `path` (the system's bytes); empty options take the format and its
/// defaults from the path's extension.
#[no_mangle]
pub unsafe extern "C" fn bk_img_save(
    path: *const c_char,
    path_len: usize,
    raster: *const BkImgRaster,
    meta: *const BkImgMeta,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
) -> i32 {
    irun(|| {
        let p = path_arg(path, path_len)?;
        let r = self::raster(raster)?;
        let m = meta_or_default(meta)?;
        let opts = match encode_text(options, options_len)? {
            Some(o) => o,
            None => EncodeOptions::for_path(&p).map_err(ierr)?,
        };
        let threads = ctl(control)?.0;
        imaging::save(&p, &r, &m, &opts.with_threads(threads)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Reads a file's header without decoding it: format, size, bytes per pixel, whether it is animated and, when
/// the header says, its frame count.
#[no_mangle]
pub unsafe extern "C" fn bk_img_probe(data: *const u8, len: usize, probe: *mut BkImgProbe) -> i32 {
    irun(|| {
        let o = out(probe, "the probe")?;
        let d = input(data, len, "data")?;
        let p = imaging::probe(d).map_err(ierr)?;
        *o = BkImgProbe {
            format: format_num(p.format),
            width: p.width,
            height: p.height,
            bytes_per_pixel: p.bytes_per_pixel as u32,
            animated: p.animated as u8,
            has_frames: p.frames.is_some() as u8,
            frames: p.frames.unwrap_or(0),
        };
        Ok(BK_OK)
    })
}

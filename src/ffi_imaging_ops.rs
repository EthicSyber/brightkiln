//! The C API for imaging operations (`bk_img_apply`, `bk_img_orient`, `bk_img_auto_orient`, `bk_img_step_*`) and
//! the sources handle (`bk_img_sources_*`): named pictures and data that step text refers to.
//!
//! A step is given as its text, as a pipeline document's `steps` holds it (`{"gaussian_blur": {"sigma_x": 2}}`),
//! read by the same code, so every range check and message is the Rust one; the result is the bytes the Rust
//! step (and the operation it names) gives.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{lock, out};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{
    bad, copy_out, ctl, free_keep, ierr, input, irun, meta_or_default, new_meta, new_raster, opt_text, raster, terr,
    BkImgControl, BkImgMeta, BkImgRaster,
};
use crate::imaging::batch::{run_step, ApplyOptions, LoadOptions, Sources, Step, STEP_NAMES};
use crate::imaging::{auto_orient, ImageMeta, Orientation, Raster};
use crate::BK_OK;
use std::os::raw::c_char;
use std::path::Path;
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------ types

/// Named pictures and data for step text: a step naming `"logo"` (an overlay's image, a mask, a grey image, an ICC
/// profile's file) takes the raster or bytes added under that name. Free with `bk_img_sources_free`.
#[allow(dead_code)]
pub struct BkImgSources {
    _private: [u8; 0],
}

/// An image a call made (`bk_img_apply`, `bk_img_auto_orient`): two new handles; the caller frees both.
#[repr(C)]
#[derive(Debug)]
pub struct BkImgImage {
    /// The pixels.
    pub raster: *mut BkImgRaster,
    /// The metadata.
    pub meta: *mut BkImgMeta,
}

pub(crate) static SOURCES: Mutex<Option<Table<Sources>>> = Mutex::new(None);

// ------------------------------------------------------------------ helpers

/// A copy of the sources; null is none.
pub(crate) fn sources(h: *const BkImgSources) -> Result<Sources, i32> {
    if h.is_null() {
        return Ok(Sources::default());
    }
    let s = find(&SOURCES, h as usize, "sources")?;
    let v = lock(&s).clone();
    Ok(v)
}

fn with_sources(h: *mut BkImgSources, f: impl FnOnce(&mut Sources) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&SOURCES, h as usize, "sources")?;
        let mut v = lock(&s);
        f(&mut v)
    })
}

/// Reading options for text given to one call: pictures come from the sources only (a name not there is an
/// error naming it), never from files.
pub(crate) fn sources_only() -> LoadOptions {
    let none = |p: &Path| -> std::io::Result<Vec<u8>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("no picture or data named \"{}\" was given (bk_img_sources_add_image)", p.display()),
        ))
    };
    LoadOptions { files: Some(Arc::new(none)), ..LoadOptions::default() }
}

/// A step read from its text, pictures from `src`.
pub(crate) fn step_text(text: *const c_char, len: usize, src: &mut Sources) -> Result<Step, i32> {
    let t = opt_text(text, len, "step text")?.ok_or_else(|| bad("the step text is empty"))?;
    Step::from_text(t, &sources_only(), src).map_err(terr)
}

fn name_arg(name: *const c_char, len: usize) -> Result<String, i32> {
    opt_text(name, len, "name")?.map(str::to_string).ok_or_else(|| bad("the name is empty"))
}

// ------------------------------------------------------------------ sources

/// Makes an empty set of sources. Free with `bk_img_sources_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_sources_new(out_sources: *mut *mut BkImgSources) -> i32 {
    irun(|| {
        *out(out_sources, "the new sources")? = add(&SOURCES, Sources::default()) as *mut BkImgSources;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine). Steps and pipelines read with it keep their own copies of its pictures.
#[no_mangle]
pub unsafe extern "C" fn bk_img_sources_free(sources: *mut BkImgSources) -> i32 {
    if sources.is_null() {
        return BK_OK;
    }
    free_keep(&SOURCES, sources as usize, "sources")
}

/// How many sources handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_sources_live_handles() -> usize {
    table(&SOURCES, |t| t.len())
}

/// Adds a copy of the raster (tiles shared) under `name` (UTF-8, not empty), replacing what the name held.
#[no_mangle]
pub unsafe extern "C" fn bk_img_sources_add_image(
    sources: *mut BkImgSources,
    name: *const c_char,
    name_len: usize,
    raster: *const BkImgRaster,
) -> i32 {
    with_sources(sources, |s| {
        let n = name_arg(name, name_len)?;
        let r = self::raster(raster)?;
        s.image(n, &r);
        Ok(BK_OK)
    })
}

/// Adds a copy of `len` bytes (an ICC profile's file) under `name`, replacing what the name held.
#[no_mangle]
pub unsafe extern "C" fn bk_img_sources_add_bytes(
    sources: *mut BkImgSources,
    name: *const c_char,
    name_len: usize,
    data: *const u8,
    len: usize,
) -> i32 {
    with_sources(sources, |s| {
        let n = name_arg(name, name_len)?;
        let d = input(data, len, "data")?;
        s.bytes(n, d);
        Ok(BK_OK)
    })
}

/// How many names the sources hold.
#[no_mangle]
pub unsafe extern "C" fn bk_img_sources_count(sources: *const BkImgSources, count: *mut usize) -> i32 {
    irun(|| {
        let o = out(count, "the count")?;
        let s = find(&SOURCES, sources as usize, "sources")?;
        *o = lock(&s).len();
        Ok(BK_OK)
    })
}

/// Removes every name.
#[no_mangle]
pub unsafe extern "C" fn bk_img_sources_clear(sources: *mut BkImgSources) -> i32 {
    with_sources(sources, |s| {
        s.clear();
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ steps

/// How many step names there are (`bk_img_step_name`).
#[no_mangle]
pub extern "C" fn bk_img_step_count() -> usize {
    STEP_NAMES.len()
}

/// The name of step `index` (`"auto_orient"`, `"gaussian_blur"`, ...), in the order of the Rust `Step`
/// variants, copied into `buf` (at most `cap` bytes; `*len` gets the full length).
#[no_mangle]
pub unsafe extern "C" fn bk_img_step_name(index: usize, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    irun(|| {
        let n = STEP_NAMES.get(index).ok_or_else(|| bad(format!("no step {index} (bk_img_step_count)")))?;
        copy_out(n.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Reads step text as `bk_img_apply` does (pictures from the sources, null: none) and writes it back in its
/// normal form, on one line, values equal to their defaults left out, pictures by their names. An error in the
/// text is `BK_ERR_INVALID` of kind `BK_IMG_E_TEXT` (see `bk_data_error_position`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_step_normalize(
    text: *const c_char,
    text_len: usize,
    sources: *const BkImgSources,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let mut src = self::sources(sources)?;
        let st = step_text(text, text_len, &mut src)?;
        let t = st.to_text("".as_ref(), &src).map_err(terr)?;
        copy_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Applies one step, given as its text (`{"resize": {"long_edge": 1200}}`; see the pipeline document's steps), to
/// a raster and its metadata (null: none), on the control's threads; the control's cancel flag stops it while it
/// runs (`BK_ERR_CANCELLED`). Pictures the step names come from `sources` (null: none). The result is two new
/// handles in `*result` (only `auto_orient` and `meta` change the metadata). The inputs are unchanged; on any
/// error no handle is made. An error in the text is `BK_ERR_INVALID` of kind `BK_IMG_E_TEXT`; the step's own
/// errors are those of its operation.
#[no_mangle]
pub unsafe extern "C" fn bk_img_apply(
    raster: *const BkImgRaster,
    meta: *const BkImgMeta,
    step: *const c_char,
    step_len: usize,
    sources: *const BkImgSources,
    control: *const BkImgControl,
    result: *mut BkImgImage,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let r = self::raster(raster)?;
        let m = meta_or_default(meta)?;
        let mut src = self::sources(sources)?;
        let st = step_text(step, step_len, &mut src)?;
        let (threads, cancel) = ctl(control)?;
        let ao = ApplyOptions { threads, cancel, ..ApplyOptions::default() };
        let (r2, m2) = run_step(&st, r, m, &ao).map_err(ierr)?;
        image_out(o, r2, m2);
        Ok(BK_OK)
    })
}

/// Fills a result with new handles.
pub(crate) fn image_out(o: &mut BkImgImage, r: Raster, m: ImageMeta) {
    *o = BkImgImage { raster: new_raster(r), meta: new_meta(m) };
}

/// A lossless quarter turn, half turn or mirror: `orientation` is the EXIF value (1 normal, 2 mirrored
/// horizontally, 3 turned 180°, 4 mirrored vertically, 5 transposed, 6 turned 90° clockwise, 7 transversed,
/// 8 turned 270°). The result is a new raster in `*out_result`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_orient(
    raster: *const BkImgRaster,
    orientation: u32,
    out_result: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_result, "the result")?;
        let or = u16::try_from(orientation)
            .ok()
            .and_then(Orientation::from_exif)
            .ok_or_else(|| bad(format!("orientation must be 1 to 8, not {orientation}")))?;
        let r = self::raster(raster)?;
        *o = new_raster(r.orient(or).map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// Turns the raster as its metadata's orientation says (null metadata: normal) and gives the turned raster and
/// metadata with orientation normal and the EXIF tag set to 1, as the decoders do on load: two new handles in
/// `*result`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_auto_orient(
    raster: *const BkImgRaster,
    meta: *const BkImgMeta,
    result: *mut BkImgImage,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let r = self::raster(raster)?;
        let m = meta_or_default(meta)?;
        let (r2, m2) = auto_orient(&r, &m).map_err(ierr)?;
        image_out(o, r2, m2);
        Ok(BK_OK)
    })
}

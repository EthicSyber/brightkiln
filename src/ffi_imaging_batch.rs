//! The C API for pipelines and batch runs (5d1): `bk_img_pipeline_*` (steps as text, custom steps of the caller's
//! own code, applied to a raster or an animation), `bk_img_batch_*` (documents, inputs in memory, the run with a
//! callback per item in item order), `bk_img_report_*` (totals, items, outputs, the `brightkiln_report` text), and
//! `bk_control_progress`. The results are those of the Rust calls with the same text.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, lock, out};
use crate::ffi_ecs::{add, find, free, table, Table};
use crate::ffi_imaging::format_num;
use crate::ffi_imaging::{
    bad, copy_out, ctl_progress, free_keep, ierr, input, irun, meta_or_default, new_meta, new_raster, opt_text,
    path_arg, raster, terr, BkControl, BkImgMeta, BkImgRaster, BK_IMG_E_CANCELLED, BK_IMG_E_FORMAT, BK_IMG_E_INVALID,
    BK_IMG_E_IO, BK_IMG_E_LIMIT, BK_IMG_E_NONE, METAS, RASTERS,
};
use crate::ffi_imaging_anim::{anim, new_anim, BkImgAnim};
use crate::ffi_imaging_ops::{image_out, sources, step_text, BkImgImage, BkImgSources};
use crate::imaging::batch::text_options as topt;
use crate::imaging::batch::{
    ApplyOptions, Batch, CustomStep, Input, ItemResult, ItemStatus, LoadOptions, Output, Pipeline, Report, RunOptions,
    SkipReason,
};
use crate::imaging::{ErrorKind, ImageMeta, ImagingError, Raster};
use crate::{BK_ERR_NULL, BK_OK};
use std::cell::RefCell;
use std::os::raw::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------ constants

/// An item's status (`BkImgItem.status`): read, processed and written.
pub const BK_IMG_ITEM_DONE: u32 = 0;
/// Planned only (a dry run that plans).
pub const BK_IMG_ITEM_PLANNED: u32 = 1;
/// Processed but not written (a dry run that processes).
pub const BK_IMG_ITEM_PROCESSED: u32 = 2;
/// Skipped (`BkImgItem.skip` says why).
pub const BK_IMG_ITEM_SKIPPED: u32 = 3;
/// Failed (`BkImgItem.error_kind`, `bk_img_report_item_error`).
pub const BK_IMG_ITEM_FAILED: u32 = 4;
/// Not run: the run stopped before it (stop on error, or cancelled).
pub const BK_IMG_ITEM_NOT_RUN: u32 = 5;

/// Why an item was skipped (`BkImgItem.skip`): not skipped.
pub const BK_IMG_SKIP_NONE: u32 = 0;
/// Its output exists.
pub const BK_IMG_SKIP_EXISTS: u32 = 1;
/// Its output is newer than its input.
pub const BK_IMG_SKIP_UP_TO_DATE: u32 = 2;

// ------------------------------------------------------------------ types

/// A pipeline: steps applied in order. Free with `bk_img_pipeline_free`.
#[allow(dead_code)]
pub struct BkImgPipeline {
    _private: [u8; 0],
}

/// A batch job: inputs, a pipeline and where the results go. Free with `bk_img_batch_free`.
#[allow(dead_code)]
pub struct BkImgBatch {
    _private: [u8; 0],
}

/// What a batch run did. Free with `bk_img_report_free`.
#[allow(dead_code)]
pub struct BkImgReport {
    _private: [u8; 0],
}

/// A step of the caller's own code (`bk_img_pipeline_insert_custom`).
///
/// `run` is called with the image (a raster and metadata handle that live only during the call; do not free
/// them) and fills `result` with new handles, which the library takes over (a null raster or metadata keeps the
/// input's). It returns `BK_OK` or a negative code; `bk_img_set_error` (on the same thread, during the call) gives
/// the error its kind and message. A batch run may call `run` on several threads at once, for different images,
/// so it and `user` must be safe to use that way. `release` (may be null) is called once with `user` when the last
/// pipeline or batch holding the step is freed.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgCustomStep {
    /// The code.
    pub run: Option<
        unsafe extern "C" fn(
            user: *mut c_void,
            raster: *const BkImgRaster,
            meta: *const BkImgMeta,
            result: *mut BkImgImage,
        ) -> i32,
    >,
    /// Called once when the step is no longer held (may be null).
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
    /// Given to both.
    pub user: *mut c_void,
}

/// One item of a batch run (`bk_img_report_item`, and the `on_item` callback of `bk_img_batch_run`). The text
/// pointers are UTF-8, not NUL-terminated: in a report, valid until the report is freed; in the callback, during
/// the call.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgItem {
    /// Its place among the run's items, from 0.
    pub index: usize,
    /// `BK_IMG_ITEM_*`.
    pub status: u32,
    /// `BK_IMG_SKIP_*`.
    pub skip: u32,
    /// The error's kind (`BK_IMG_E_*`; `BK_IMG_E_NONE` unless failed).
    pub error_kind: u32,
    /// The input's format (`BK_IMG_FORMAT_*`; 0 when not known).
    pub format: u32,
    /// The step that failed, or -1.
    pub step: i64,
    /// The frame that failed, or -1.
    pub frame: i64,
    /// Outputs written (or made, in memory).
    pub outputs: usize,
    /// Warnings (`bk_img_report_item_warning`).
    pub warnings: usize,
    /// The item's name.
    pub name: *const u8,
    /// Its length.
    pub name_len: usize,
    /// The error (null unless failed).
    pub error: *const u8,
    /// Its length.
    pub error_len: usize,
}

/// One output of an item (`bk_img_report_item_output`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgOutput {
    /// `BK_IMG_FORMAT_*`.
    pub format: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
    /// The frame of an animation written frame by frame, or -1.
    pub frame: i64,
    /// Bytes written.
    pub size: u64,
    /// 1 if the report holds the bytes (a memory output not yet taken).
    pub has_bytes: u8,
    /// The file name (null for none).
    pub name: *const u8,
    /// Its length.
    pub name_len: usize,
    /// The file's path (null for none).
    pub path: *const u8,
    /// Its length.
    pub path_len: usize,
}

/// A report's totals (`bk_img_report_totals`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkImgTotals {
    /// Items.
    pub items: usize,
    /// Done.
    pub done: usize,
    /// Planned.
    pub planned: usize,
    /// Processed.
    pub processed: usize,
    /// Skipped.
    pub skipped: usize,
    /// Failed.
    pub failed: usize,
    /// Not run.
    pub not_run: usize,
    /// Outputs.
    pub outputs: usize,
    /// Bytes of output.
    pub bytes: u64,
    /// Warnings, the items' and the run's.
    pub warnings: usize,
    /// The run's own warnings (`bk_img_report_warning`).
    pub run_warnings: usize,
    /// Files in folder inputs not selected.
    pub ignored: usize,
    /// 1 if the run was cancelled.
    pub cancelled: u8,
    /// 1 if the run could not start (`bk_img_report_error`).
    pub has_error: u8,
    /// That error's kind (`BK_IMG_E_*`).
    pub error_kind: u32,
}

/// A batch run's counts so far (`bk_control_progress`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkImgProgress {
    /// Items in the run.
    pub total: usize,
    /// Items finished.
    pub finished: usize,
    /// Done (or planned, or processed).
    pub done: usize,
    /// Skipped.
    pub skipped: usize,
    /// Failed.
    pub failed: usize,
    /// Being worked on.
    pub in_flight: usize,
    /// Their memory estimate.
    pub bytes_in_flight: u64,
}

/// Called with each item of a batch run, in item order, on the calling thread; a non-zero return cancels the run
/// (sets the control's cancel flag).
pub type BkImgOnItem = Option<unsafe extern "C" fn(user: *mut c_void, item: *const BkImgItem) -> i32>;

/// A report with its texts made once, so the pointers handed out stay put.
struct Held {
    report: Report,
    errors: Vec<Option<String>>,
    paths: Vec<Vec<Option<Vec<u8>>>>,
}

static PIPES: Mutex<Option<Table<Pipeline>>> = Mutex::new(None);
static BATCHES: Mutex<Option<Table<Batch>>> = Mutex::new(None);
static REPORTS: Mutex<Option<Table<Held>>> = Mutex::new(None);

thread_local! {
    /// The error a custom step set with `bk_img_set_error` during its call.
    static STEP_ERR: RefCell<Option<ImagingError>> = const { RefCell::new(None) };
}

// ------------------------------------------------------------------ helpers

pub(crate) fn pipe(h: *const BkImgPipeline) -> Result<Pipeline, i32> {
    let s = find(&PIPES, h as usize, "pipeline")?;
    let p = lock(&s).clone();
    Ok(p)
}

fn with_pipe(h: *mut BkImgPipeline, f: impl FnOnce(&mut Pipeline) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&PIPES, h as usize, "pipeline")?;
        let mut p = lock(&s);
        f(&mut p)
    })
}

fn batch(h: *const BkImgBatch) -> Result<Batch, i32> {
    let s = find(&BATCHES, h as usize, "batch")?;
    let b = lock(&s).clone();
    Ok(b)
}

fn with_batch(h: *mut BkImgBatch, f: impl FnOnce(&mut Batch) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&BATCHES, h as usize, "batch")?;
        let mut b = lock(&s);
        f(&mut b)
    })
}

fn with_report<T>(h: *const BkImgReport, f: impl FnOnce(&mut Held) -> Result<T, i32>) -> Result<T, i32> {
    let s = find(&REPORTS, h as usize, "report")?;
    let mut g = lock(&s);
    f(&mut g)
}

fn base_arg(p: *const c_char, len: usize) -> Result<PathBuf, i32> {
    Ok(crate::ffi_imaging::opt_path(p, len, "base folder")?.unwrap_or_default())
}

fn text_arg<'a>(p: *const c_char, len: usize, what: &str) -> Result<&'a str, i32> {
    opt_text(p, len, what)?.ok_or_else(|| bad(format!("the {what} is empty")))
}

fn name_arg(p: *const c_char, len: usize) -> Result<String, i32> {
    Ok(text_arg(p, len, "name")?.to_string())
}

/// Bytes handed out (free with `bk_buffer_free`).
fn bytes_out(b: Vec<u8>, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    crate::ffi_handle::bytes_out(b, data, len)
}

fn kind_num(k: ErrorKind) -> u32 {
    match k {
        ErrorKind::Limit => BK_IMG_E_LIMIT,
        ErrorKind::Format => BK_IMG_E_FORMAT,
        ErrorKind::Io => BK_IMG_E_IO,
        ErrorKind::Invalid => BK_IMG_E_INVALID,
        ErrorKind::Cancelled => BK_IMG_E_CANCELLED,
    }
}

fn status(s: &ItemStatus) -> (u32, u32) {
    match s {
        ItemStatus::Done => (BK_IMG_ITEM_DONE, BK_IMG_SKIP_NONE),
        ItemStatus::Planned => (BK_IMG_ITEM_PLANNED, BK_IMG_SKIP_NONE),
        ItemStatus::Processed => (BK_IMG_ITEM_PROCESSED, BK_IMG_SKIP_NONE),
        ItemStatus::Skipped(SkipReason::Exists) => (BK_IMG_ITEM_SKIPPED, BK_IMG_SKIP_EXISTS),
        ItemStatus::Skipped(SkipReason::UpToDate) => (BK_IMG_ITEM_SKIPPED, BK_IMG_SKIP_UP_TO_DATE),
        ItemStatus::Failed(_) => (BK_IMG_ITEM_FAILED, BK_IMG_SKIP_NONE),
        ItemStatus::NotRun => (BK_IMG_ITEM_NOT_RUN, BK_IMG_SKIP_NONE),
    }
}

/// An item as C sees it, its error text given (or none).
fn item_c(i: &ItemResult, error: Option<&str>) -> BkImgItem {
    let (st, skip) = status(&i.status);
    let error_kind = match &i.status {
        ItemStatus::Failed(e) => kind_num(e.kind),
        _ => BK_IMG_E_NONE,
    };
    let num = |v: Option<usize>| v.map_or(-1, |v| v as i64);
    BkImgItem {
        index: i.index,
        status: st,
        skip,
        error_kind,
        format: i.format.map_or(0, format_num),
        step: num(i.step),
        frame: num(i.frame),
        outputs: i.outputs.len(),
        warnings: i.warnings.len(),
        name: i.name.as_ptr(),
        name_len: i.name.len(),
        error: error.map_or(std::ptr::null(), str::as_ptr),
        error_len: error.map_or(0, str::len),
    }
}

fn error_text(i: &ItemResult) -> Option<String> {
    match &i.status {
        ItemStatus::Failed(e) => Some(e.to_string()),
        _ => None,
    }
}

fn hold(report: Report) -> Held {
    let errors = report.items.iter().map(error_text).collect();
    let paths = report
        .items
        .iter()
        .map(|i| i.outputs.iter().map(|o| o.path.as_deref().map(crate::ffi_path::path_out)).collect())
        .collect();
    Held { report, errors, paths }
}

/// The C code of a custom step, shareable between threads as the contract of `BkImgCustomStep` says.
struct CStep {
    run: unsafe extern "C" fn(*mut c_void, *const BkImgRaster, *const BkImgMeta, *mut BkImgImage) -> i32,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
    user: *mut c_void,
}

// SAFETY: the caller of `bk_img_pipeline_insert_custom` promises that `run` and `user` may be used from several
// threads at once (`BkImgCustomStep`'s documentation).
unsafe impl Send for CStep {}
// SAFETY: as above.
unsafe impl Sync for CStep {}

impl Drop for CStep {
    fn drop(&mut self) {
        if let Some(r) = self.release {
            // SAFETY: called once, with the user pointer given, when the last holder is gone.
            unsafe { r(self.user) }
        }
    }
}

/// Takes a handle's raster out of the table (freeing the handle).
fn take_raster(h: *mut BkImgRaster) -> Result<Raster, ImagingError> {
    let r = raster(h).map_err(|_| ImagingError::invalid("the custom step gave a raster handle that is not live"))?;
    let _ = free(&RASTERS, h as usize, "raster");
    Ok(r)
}

fn take_meta(h: *mut BkImgMeta) -> Result<ImageMeta, ImagingError> {
    let m = meta_or_default(h)
        .map_err(|_| ImagingError::invalid("the custom step gave a metadata handle that is not live"))?;
    let _ = free(&METAS, h as usize, "metadata");
    Ok(m)
}

impl CStep {
    fn call(&self, r: Raster, m: ImageMeta) -> Result<(Raster, ImageMeta), ImagingError> {
        let (rh, mh) = (new_raster(r), new_meta(m));
        let mut res = BkImgImage { raster: std::ptr::null_mut(), meta: std::ptr::null_mut() };
        STEP_ERR.with(|e| *e.borrow_mut() = None);
        // SAFETY: the handles are live for the call, `res` is a valid place to write; the caller's contract covers
        // the rest.
        let code = unsafe { (self.run)(self.user, rh, mh, &mut res) };
        let set = STEP_ERR.with(|e| e.borrow_mut().take());
        let raster = if res.raster.is_null() || res.raster == rh { take_raster(rh) } else { take_raster(res.raster) };
        let meta = if res.meta.is_null() || res.meta == mh { take_meta(mh) } else { take_meta(res.meta) };
        // the inputs, when the result was new handles
        let _ = free(&RASTERS, rh as usize, "raster");
        let _ = free(&METAS, mh as usize, "metadata");
        if code != BK_OK {
            return Err(set.unwrap_or_else(|| ImagingError::invalid(format!("the custom step returned {code}"))));
        }
        Ok((raster?, meta?))
    }
}

// ------------------------------------------------------------------ custom step errors

/// Sets the error a custom step's `run` reports (call it during `run`, on the thread running it, then return a
/// negative code): `kind` is `BK_IMG_E_LIMIT`, `_FORMAT`, `_IO`, `_INVALID` or `_CANCELLED` (anything else:
/// invalid), `message` UTF-8.
#[no_mangle]
pub unsafe extern "C" fn bk_img_set_error(kind: u32, message: *const c_char, len: usize) -> i32 {
    irun(|| {
        let m = opt_text(message, len, "message")?.unwrap_or("").to_string();
        let k = match kind {
            BK_IMG_E_LIMIT => ErrorKind::Limit,
            BK_IMG_E_FORMAT => ErrorKind::Format,
            BK_IMG_E_IO => ErrorKind::Io,
            BK_IMG_E_CANCELLED => ErrorKind::Cancelled,
            _ => ErrorKind::Invalid,
        };
        STEP_ERR.with(|e| *e.borrow_mut() = Some(ImagingError::new(k, m)));
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ pipelines

/// Makes an empty pipeline. Free with `bk_img_pipeline_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_new(out_pipeline: *mut *mut BkImgPipeline) -> i32 {
    irun(|| {
        *out(out_pipeline, "the new pipeline")? = add(&PIPES, Pipeline::new()) as *mut BkImgPipeline;
        Ok(BK_OK)
    })
}

/// Reads a `brightkiln_pipeline` document from JSON text; relative paths are joined to `base` (empty: the current
/// folder). Pictures and files the steps name are taken from `sources` (null: none) by their path first, then read
/// from disk. An error in the text is `BK_ERR_INVALID` of kind `BK_IMG_E_TEXT`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_from_text(
    text: *const c_char,
    text_len: usize,
    base: *const c_char,
    base_len: usize,
    sources: *const BkImgSources,
    out_pipeline: *mut *mut BkImgPipeline,
) -> i32 {
    irun(|| {
        let o = out(out_pipeline, "the new pipeline")?;
        let t = text_arg(text, text_len, "pipeline text")?;
        let lo = LoadOptions { base: base_arg(base, base_len)?, ..LoadOptions::default() };
        let p = Pipeline::from_text_in(t, &lo, self::sources(sources)?).map_err(terr)?;
        *o = add(&PIPES, p) as *mut BkImgPipeline;
        Ok(BK_OK)
    })
}

/// Reads a `brightkiln_pipeline` document from a file (JSON, or the binary form), relative paths taken from its
/// folder, pictures from `sources` first as `bk_img_pipeline_from_text`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_load(
    path: *const c_char,
    path_len: usize,
    sources: *const BkImgSources,
    out_pipeline: *mut *mut BkImgPipeline,
) -> i32 {
    irun(|| {
        let o = out(out_pipeline, "the new pipeline")?;
        let p = path_arg(path, path_len)?;
        let p = Pipeline::load_in(&p, &LoadOptions::default(), self::sources(sources)?).map_err(terr)?;
        *o = add(&PIPES, p) as *mut BkImgPipeline;
        Ok(BK_OK)
    })
}

/// The pipeline as a `brightkiln_pipeline` document in JSON text, paths inside `base` written relative to it, in
/// `*data` and `*len` (free with `bk_buffer_free`). Custom steps and pictures with no recorded name are errors.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_to_text(
    pipeline: *const BkImgPipeline,
    base: *const c_char,
    base_len: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let p = pipe(pipeline)?;
        let t = p.to_text(&base_arg(base, base_len)?).map_err(terr)?;
        bytes_out(t.into_bytes(), data, len)
    })
}

/// Writes the pipeline's document to a file, paths relative to its folder.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_save(pipeline: *const BkImgPipeline, path: *const c_char, len: usize) -> i32 {
    irun(|| {
        let p = pipe(pipeline)?;
        p.save(path_arg(path, len)?).map_err(terr)?;
        Ok(BK_OK)
    })
}

/// A copy (custom steps shared, pictures' tiles shared).
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_clone(
    src: *const BkImgPipeline,
    out_pipeline: *mut *mut BkImgPipeline,
) -> i32 {
    irun(|| {
        let o = out(out_pipeline, "the new pipeline")?;
        *o = add(&PIPES, pipe(src)?) as *mut BkImgPipeline;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine). Batches given the pipeline keep their own copies.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_free(pipeline: *mut BkImgPipeline) -> i32 {
    if pipeline.is_null() {
        return BK_OK;
    }
    free_keep(&PIPES, pipeline as usize, "pipeline")
}

/// How many pipeline handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_pipeline_live_handles() -> usize {
    table(&PIPES, |t| t.len())
}

/// How many steps the pipeline has.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_step_count(pipeline: *const BkImgPipeline, count: *mut usize) -> i32 {
    irun(|| {
        let o = out(count, "the count")?;
        *o = pipe(pipeline)?.steps.len();
        Ok(BK_OK)
    })
}

fn step_at(p: &Pipeline, i: usize) -> Result<&crate::imaging::batch::Step, i32> {
    p.steps.get(i).ok_or_else(|| bad(format!("the pipeline has {} steps, not {}", p.steps.len(), i + 1)))
}

/// Step `index`'s name (a custom step's own name), copied into `buf` (at most `cap` bytes; `*len` the length).
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_step_name(
    pipeline: *const BkImgPipeline,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let p = pipe(pipeline)?;
        copy_out(step_at(&p, index)?.name().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Step `index` as text on one line (pictures by their recorded names), in `*data` and `*len` (free with
/// `bk_buffer_free`); a custom step is an error.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_step_text(
    pipeline: *const BkImgPipeline,
    index: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let p = pipe(pipeline)?;
        let t = step_at(&p, index)?.to_text("".as_ref(), &p.sources).map_err(terr)?;
        bytes_out(t.into_bytes(), data, len)
    })
}

/// Inserts a step given as text before step `index` (the step count: at the end), its pictures from `sources`
/// (null: none; never from files), recorded so the pipeline's text names them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_insert_step(
    pipeline: *mut BkImgPipeline,
    index: usize,
    text: *const c_char,
    text_len: usize,
    sources: *const BkImgSources,
) -> i32 {
    with_pipe(pipeline, |p| {
        if index > p.steps.len() {
            return Err(bad(format!("the pipeline has {} steps: no place {index}", p.steps.len())));
        }
        let mut src = self::sources(sources)?;
        let st = step_text(text, text_len, &mut src)?;
        for path in src.paths().map(Path::to_path_buf).collect::<Vec<_>>() {
            p.sources.take_from(&src, &path);
        }
        p.steps.insert(index, st);
        Ok(BK_OK)
    })
}

/// Inserts a step of the caller's own code (see `BkImgCustomStep`) named `name` before step `index`. The step has
/// no text form. If this call fails, `release` is called at once.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_insert_custom(
    pipeline: *mut BkImgPipeline,
    index: usize,
    name: *const c_char,
    name_len: usize,
    step: *const BkImgCustomStep,
) -> i32 {
    irun(|| {
        // SAFETY: the caller promises a valid struct or null.
        let st = unsafe { step.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the custom step is null"))?;
        let Some(run) = st.run else {
            if let Some(r) = st.release {
                // SAFETY: as documented: release is called when the step is not taken.
                unsafe { r(st.user) };
            }
            return Err(fail(BK_ERR_NULL, "the custom step's run function is null"));
        };
        let c = Arc::new(CStep { run, release: st.release, user: st.user });
        let n = name_arg(name, name_len)?;
        let s = find(&PIPES, pipeline as usize, "pipeline")?;
        let mut p = lock(&s);
        if index > p.steps.len() {
            return Err(bad(format!("the pipeline has {} steps: no place {index}", p.steps.len())));
        }
        let f = move |r: Raster, m: ImageMeta| c.call(r, m);
        p.steps.insert(index, crate::imaging::batch::Step::Custom(CustomStep::new(n, f)));
        Ok(BK_OK)
    })
}

/// Removes step `index`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_remove_step(pipeline: *mut BkImgPipeline, index: usize) -> i32 {
    with_pipe(pipeline, |p| {
        step_at(p, index)?;
        p.steps.remove(index);
        Ok(BK_OK)
    })
}

fn apply_opts(text: *const c_char, len: usize, control: *const BkControl) -> Result<ApplyOptions, i32> {
    let mut o = match opt_text(text, len, "apply options")? {
        Some(t) => ApplyOptions::from_text(t).map_err(terr)?,
        None => ApplyOptions::default(),
    };
    let (threads, cancel, _) = ctl_progress(control)?;
    o.threads = threads;
    o.cancel = cancel;
    Ok(o)
}

/// Runs every step on a raster and its metadata (null: none), with apply options as text (`limits`, `compose`;
/// empty: the defaults), on the control's threads (its cancel flag stops it between and inside steps). An error
/// names the step: `step 2 (resize): ...`. The result is two new handles in `*result`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_apply(
    pipeline: *const BkImgPipeline,
    raster: *const BkImgRaster,
    meta: *const BkImgMeta,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    result: *mut BkImgImage,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let p = pipe(pipeline)?;
        let (r, m) = (self::raster(raster)?, meta_or_default(meta)?);
        let ao = apply_opts(options, options_len, control)?;
        let a = p.apply(&r, &m, &ao).map_err(ierr)?;
        image_out(o, a.raster, a.meta);
        Ok(BK_OK)
    })
}

/// Runs every step on an animation's composed canvases and rebuilds its frames (apply options as for
/// `bk_img_pipeline_apply`; `compose` sets how the canvases are made). The result is a new animation in
/// `*out_result`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_pipeline_apply_animated(
    pipeline: *const BkImgPipeline,
    anim: *const BkImgAnim,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    out_result: *mut *mut BkImgAnim,
) -> i32 {
    irun(|| {
        let o = out(out_result, "the result")?;
        let p = pipe(pipeline)?;
        let a = self::anim(anim)?;
        let ao = apply_opts(options, options_len, control)?;
        *o = new_anim(p.apply_animated(&a, &ao).map_err(ierr)?);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ batches

/// Makes a batch with no inputs, a copy of `pipeline`'s steps (null: none), a memory output and the defaults.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_new(pipeline: *const BkImgPipeline, out_batch: *mut *mut BkImgBatch) -> i32 {
    irun(|| {
        let o = out(out_batch, "the new batch")?;
        let p = if pipeline.is_null() { Pipeline::new() } else { pipe(pipeline)? };
        *o = add(&BATCHES, Batch::new(p, Output::Memory)) as *mut BkImgBatch;
        Ok(BK_OK)
    })
}

/// Reads a `brightkiln_batch` document from JSON text, relative paths joined to `base`, step pictures from
/// `sources` first (as `bk_img_pipeline_from_text`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_from_text(
    text: *const c_char,
    text_len: usize,
    base: *const c_char,
    base_len: usize,
    sources: *const BkImgSources,
    out_batch: *mut *mut BkImgBatch,
) -> i32 {
    irun(|| {
        let o = out(out_batch, "the new batch")?;
        let t = text_arg(text, text_len, "batch text")?;
        let lo = LoadOptions { base: base_arg(base, base_len)?, ..LoadOptions::default() };
        let b = Batch::from_text_in(t, &lo, self::sources(sources)?).map_err(terr)?;
        *o = add(&BATCHES, b) as *mut BkImgBatch;
        Ok(BK_OK)
    })
}

/// Reads a `brightkiln_batch` document from a file, relative paths from its folder.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_load(
    path: *const c_char,
    path_len: usize,
    sources: *const BkImgSources,
    out_batch: *mut *mut BkImgBatch,
) -> i32 {
    irun(|| {
        let o = out(out_batch, "the new batch")?;
        let p = path_arg(path, path_len)?;
        let b = Batch::load_in(&p, &LoadOptions::default(), self::sources(sources)?).map_err(terr)?;
        *o = add(&BATCHES, b) as *mut BkImgBatch;
        Ok(BK_OK)
    })
}

/// The batch as a `brightkiln_batch` document (as `bk_img_pipeline_to_text`); inputs in memory are errors.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_to_text(
    batch: *const BkImgBatch,
    base: *const c_char,
    base_len: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let b = self::batch(batch)?;
        let t = b.to_text(&base_arg(base, base_len)?).map_err(terr)?;
        bytes_out(t.into_bytes(), data, len)
    })
}

/// Writes the batch's document to a file, paths relative to its folder.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_save(batch: *const BkImgBatch, path: *const c_char, len: usize) -> i32 {
    irun(|| {
        self::batch(batch)?.save(path_arg(path, len)?).map_err(terr)?;
        Ok(BK_OK)
    })
}

/// A copy (inputs in memory share their pixels).
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_clone(src: *const BkImgBatch, out_batch: *mut *mut BkImgBatch) -> i32 {
    irun(|| {
        let o = out(out_batch, "the new batch")?;
        *o = add(&BATCHES, self::batch(src)?) as *mut BkImgBatch;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_free(batch: *mut BkImgBatch) -> i32 {
    if batch.is_null() {
        return BK_OK;
    }
    free_keep(&BATCHES, batch as usize, "batch")
}

/// How many batch handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_batch_live_handles() -> usize {
    table(&BATCHES, |t| t.len())
}

/// A copy of the batch's pipeline, as a new pipeline handle.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_pipeline(batch: *const BkImgBatch, out_pipeline: *mut *mut BkImgPipeline) -> i32 {
    irun(|| {
        let o = out(out_pipeline, "the pipeline")?;
        *o = add(&PIPES, self::batch(batch)?.pipeline) as *mut BkImgPipeline;
        Ok(BK_OK)
    })
}

/// Gives the batch a copy of `pipeline` (custom steps shared).
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_set_pipeline(batch: *mut BkImgBatch, pipeline: *const BkImgPipeline) -> i32 {
    irun(|| {
        let p = pipe(pipeline)?;
        let s = find(&BATCHES, batch as usize, "batch")?;
        lock(&s).pipeline = p;
        Ok(BK_OK)
    })
}

/// How many inputs the batch has (an input may stand for many items: a folder).
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_input_count(batch: *const BkImgBatch, count: *mut usize) -> i32 {
    irun(|| {
        let o = out(count, "the count")?;
        *o = self::batch(batch)?.inputs.len();
        Ok(BK_OK)
    })
}

/// Adds an input given as the batch document writes one (`{"file": "a.png"}`, `{"files": [...]}`, `{"folder":
/// {"path": "in", "recursive": false}}`), relative paths joined to `base`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_add_input(
    batch: *mut BkImgBatch,
    text: *const c_char,
    text_len: usize,
    base: *const c_char,
    base_len: usize,
) -> i32 {
    with_batch(batch, |b| {
        let i =
            topt::input_from_text(text_arg(text, text_len, "input text")?, &base_arg(base, base_len)?).map_err(terr)?;
        b.inputs.push(i);
        Ok(BK_OK)
    })
}

/// Adds a file's bytes (copied) as an input named `name` (what the output template sees).
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_add_input_bytes(
    batch: *mut BkImgBatch,
    name: *const c_char,
    name_len: usize,
    data: *const u8,
    len: usize,
) -> i32 {
    with_batch(batch, |b| {
        let name = name_arg(name, name_len)?;
        let bytes = input(data, len, "data")?.to_vec();
        b.inputs.push(Input::Bytes { name, bytes });
        Ok(BK_OK)
    })
}

/// Adds a copy of a raster and its metadata (null: none) as an input named `name`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_add_input_raster(
    batch: *mut BkImgBatch,
    name: *const c_char,
    name_len: usize,
    raster: *const BkImgRaster,
    meta: *const BkImgMeta,
) -> i32 {
    irun(|| {
        let name = name_arg(name, name_len)?;
        let (r, m) = (self::raster(raster)?, meta_or_default(meta)?);
        let s = find(&BATCHES, batch as usize, "batch")?;
        lock(&s).inputs.push(Input::Image { name, raster: r, meta: m });
        Ok(BK_OK)
    })
}

/// Adds a copy of an animation as an input named `name`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_add_input_anim(
    batch: *mut BkImgBatch,
    name: *const c_char,
    name_len: usize,
    anim: *const BkImgAnim,
) -> i32 {
    irun(|| {
        let name = name_arg(name, name_len)?;
        let a = self::anim(anim)?;
        let s = find(&BATCHES, batch as usize, "batch")?;
        lock(&s).inputs.push(Input::Animation { name, animation: a });
        Ok(BK_OK)
    })
}

/// Removes every input.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_clear_inputs(batch: *mut BkImgBatch) -> i32 {
    with_batch(batch, |b| {
        b.inputs.clear();
        Ok(BK_OK)
    })
}

/// Sets where the results go, as the batch document writes it: `"memory"` (kept in the report) or `{"folder":
/// {"path": "out", "template": "{stem}.webp"}}`, relative paths joined to `base`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_set_output(
    batch: *mut BkImgBatch,
    text: *const c_char,
    text_len: usize,
    base: *const c_char,
    base_len: usize,
) -> i32 {
    with_batch(batch, |b| {
        b.output = topt::output_from_text(text_arg(text, text_len, "output text")?, &base_arg(base, base_len)?)
            .map_err(terr)?;
        Ok(BK_OK)
    })
}

/// Sets the batch's settings from an object holding any of `output_format`, `existing`, `animation_in`,
/// `animation_out` and `open`, as the batch document writes them (`{"output_format": {"fixed": {"webp": {}}},
/// "existing": "skip"}`). Keys left out keep their values; nothing changes when the text is refused. One call
/// under the handle's lock, so calls from several threads setting different keys never lose one.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_set_settings(
    batch: *mut BkImgBatch,
    text: *const c_char,
    text_len: usize,
) -> i32 {
    with_batch(batch, |b| {
        topt::settings_from_text(b, text_arg(text, text_len, "settings text")?).map_err(terr)?;
        Ok(BK_OK)
    })
}

/// The batch's settings as text, every key written (`output_format`, `existing`, `animation_in`, `animation_out`
/// and `open`, defaults too), into `(buf, cap)`; `*out_len` is the full length.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_settings(
    batch: *const BkImgBatch,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&BATCHES, batch as usize, "batch")?;
        let t = topt::settings_to_text(&lock(&s)).map_err(terr)?;
        copy_out(t.as_bytes(), buf, cap, out_len);
        Ok(BK_OK)
    })
}

/// A user pointer handed to C callbacks, which the caller promises may be used from the calling thread.
struct User(*mut c_void);
// SAFETY: `on_item` runs only on the thread that called `bk_img_batch_run`, during that call.
unsafe impl Send for User {}
// SAFETY: as above.
unsafe impl Sync for User {}

impl User {
    /// The pointer (a method, so closures capture the whole `User`, not the bare pointer).
    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

/// Runs the batch with run options as text (`in_flight`, `max_in_flight_bytes`, `stop_on_error`, `dry_run`; empty:
/// the defaults) on the control's threads. The control's cancel flag stops the run (items not yet written are
/// not written) and its progress counts (`bk_control_progress`) can be read from any thread while it goes.
/// `on_item` (may be null) is called with each item's result, in item order, on this thread; a non-zero return
/// cancels the run (it sets the control's flag, or the run's own flag with no control). The report is a new handle
/// in `*out_report`; the run's own problems are in it, so this returns `BK_OK` whenever a report is made.
#[no_mangle]
pub unsafe extern "C" fn bk_img_batch_run(
    batch: *const BkImgBatch,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    on_item: BkImgOnItem,
    user: *mut c_void,
    out_report: *mut *mut BkImgReport,
) -> i32 {
    irun(|| {
        let o = out(out_report, "the report")?;
        let b = self::batch(batch)?;
        let mut ro = match opt_text(options, options_len, "run options")? {
            Some(t) => RunOptions::from_text(t).map_err(terr)?,
            None => RunOptions::default(),
        };
        let (threads, cancel, progress) = ctl_progress(control)?;
        let flag = cancel.unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
        ro.threads = threads;
        ro.cancel = Some(flag.clone());
        if let Some(p) = progress {
            ro.progress = p;
        }
        if let Some(f) = on_item {
            let u = User(user);
            ro.on_item = Some(Arc::new(move |i: &ItemResult| {
                let err = error_text(i);
                let item = item_c(i, err.as_deref());
                // SAFETY: the caller's callback, with its user pointer and an item valid for the call.
                if unsafe { f(u.ptr(), &item) } != 0 {
                    flag.store(true, Ordering::Relaxed);
                }
            }));
        }
        *o = add(&REPORTS, hold(b.run(&ro))) as *mut BkImgReport;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ reports

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_free(report: *mut BkImgReport) -> i32 {
    if report.is_null() {
        return BK_OK;
    }
    free_keep(&REPORTS, report as usize, "report")
}

/// How many report handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_report_live_handles() -> usize {
    table(&REPORTS, |t| t.len())
}

/// The report's totals.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_totals(report: *const BkImgReport, totals: *mut BkImgTotals) -> i32 {
    irun(|| {
        let o = out(totals, "the totals")?;
        *o = with_report(report, |h| {
            let (r, t) = (&h.report, &h.report.totals);
            Ok(BkImgTotals {
                items: t.items,
                done: t.done,
                planned: t.planned,
                processed: t.processed,
                skipped: t.skipped,
                failed: t.failed,
                not_run: t.not_run,
                outputs: t.outputs,
                bytes: t.bytes,
                warnings: t.warnings,
                run_warnings: r.warnings.len(),
                ignored: r.ignored,
                cancelled: r.cancelled as u8,
                has_error: r.error.is_some() as u8,
                error_kind: r.error.as_ref().map_or(BK_IMG_E_NONE, |e| kind_num(e.kind)),
            })
        })?;
        Ok(BK_OK)
    })
}

/// The run's error (why it could not start; empty when none), copied into `buf`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_error(
    report: *const BkImgReport,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let t = with_report(report, |h| Ok(h.report.error.as_ref().map(|e| e.to_string()).unwrap_or_default()))?;
        copy_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The run's warning `index` (problems listing the inputs), copied into `buf`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_warning(
    report: *const BkImgReport,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let t = with_report(report, |h| {
            h.report.warnings.get(index).map(|e| e.to_string()).ok_or_else(|| bad(format!("no warning {index}")))
        })?;
        copy_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// One line: the counts that are not zero, then whether it was cancelled or could not start.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_summary(
    report: *const BkImgReport,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let t = with_report(report, |h| Ok(h.report.summary()))?;
        copy_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// How many items the report holds.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_item_count(report: *const BkImgReport, count: *mut usize) -> i32 {
    irun(|| {
        let o = out(count, "the count")?;
        *o = with_report(report, |h| Ok(h.report.items.len()))?;
        Ok(BK_OK)
    })
}

fn item_ref(h: &Held, i: usize) -> Result<&ItemResult, i32> {
    h.report.items.get(i).ok_or_else(|| bad(format!("the report has {} items, not {}", h.report.items.len(), i + 1)))
}

/// Item `index` (its text pointers valid until the report is freed).
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_item(report: *const BkImgReport, index: usize, item: *mut BkImgItem) -> i32 {
    irun(|| {
        let o = out(item, "the item")?;
        *o = with_report(report, |h| Ok(item_c(item_ref(h, index)?, h.errors[index].as_deref())))?;
        Ok(BK_OK)
    })
}

/// The path item `index` was read from (empty for inputs in memory), copied into `buf`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_item_path(
    report: *const BkImgReport,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let t = with_report(report, |h| {
            Ok(item_ref(h, index)?.path.as_deref().map(crate::ffi_path::path_out).unwrap_or_default())
        })?;
        copy_out(&t, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Item `index`'s warning `warning`, copied into `buf`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_item_warning(
    report: *const BkImgReport,
    index: usize,
    warning: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let t = with_report(report, |h| {
            let it = item_ref(h, index)?;
            it.warnings
                .get(warning)
                .map(|e| e.to_string())
                .ok_or_else(|| bad(format!("item {index} has no warning {warning}")))
        })?;
        copy_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Item `index`'s output `output` (its text pointers valid until the report is freed).
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_item_output(
    report: *const BkImgReport,
    index: usize,
    output: usize,
    result: *mut BkImgOutput,
) -> i32 {
    irun(|| {
        let o = out(result, "the output")?;
        *o = with_report(report, |h| {
            let it = item_ref(h, index)?;
            let x = it.outputs.get(output).ok_or_else(|| bad(format!("item {index} has no output {output}")))?;
            let path = h.paths[index][output].as_deref();
            Ok(BkImgOutput {
                format: format_num(x.format),
                width: x.width,
                height: x.height,
                frame: x.frame.map_or(-1, |f| f as i64),
                size: x.size,
                has_bytes: x.bytes.is_some() as u8,
                name: x.name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                name_len: x.name.as_ref().map_or(0, String::len),
                path: path.map_or(std::ptr::null(), <[u8]>::as_ptr),
                path_len: path.map_or(0, <[u8]>::len),
            })
        })?;
        Ok(BK_OK)
    })
}

fn output_bytes(report: *const BkImgReport, index: usize, output: usize, take: bool) -> Result<Vec<u8>, i32> {
    with_report(report, |h| {
        let n = h.report.items.len();
        let it =
            h.report.items.get_mut(index).ok_or_else(|| bad(format!("the report has {n} items, not {}", index + 1)))?;
        let x = it.outputs.get_mut(output).ok_or_else(|| bad(format!("item {index} has no output {output}")))?;
        let b = if take { x.bytes.take() } else { x.bytes.clone() };
        b.ok_or_else(|| bad(format!("item {index}'s output {output} holds no bytes (not a memory output, or taken)")))
    })
}

/// A copy of a memory output's bytes, in `*data` and `*len` (free with `bk_buffer_free`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_item_output_bytes(
    report: *const BkImgReport,
    index: usize,
    output: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| bytes_out(output_bytes(report, index, output, false)?, data, len))
}

/// A memory output's bytes moved out of the report (no copy), in `*data` and `*len` (free with `bk_buffer_free`);
/// the report no longer holds them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_take_output_bytes(
    report: *mut BkImgReport,
    index: usize,
    output: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| bytes_out(output_bytes(report, index, output, true)?, data, len))
}

/// The report as a `brightkiln_report` document in JSON text (paths inside `base` relative to it), in `*data` and
/// `*len` (free with `bk_buffer_free`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_to_text(
    report: *const BkImgReport,
    base: *const c_char,
    base_len: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let base = base_arg(base, base_len)?;
        let t = with_report(report, |h| Ok(h.report.to_text(&base)))?;
        bytes_out(t.into_bytes(), data, len)
    })
}

/// Writes the report's document to a file, paths relative to its folder.
#[no_mangle]
pub unsafe extern "C" fn bk_img_report_save(report: *const BkImgReport, path: *const c_char, len: usize) -> i32 {
    irun(|| {
        let p = path_arg(path, len)?;
        with_report(report, |h| h.report.save(&p).map_err(terr))?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ progress

/// A batch run's counts so far, for runs given this control (all zero before the first).
#[no_mangle]
pub unsafe extern "C" fn bk_control_progress(control: *const BkControl, progress: *mut BkImgProgress) -> i32 {
    irun(|| {
        let o = out(progress, "the progress")?;
        let p = crate::ffi_imaging::control_progress(control)?;
        let s = p.snapshot();
        *o = BkImgProgress {
            total: s.total,
            finished: s.finished,
            done: s.done,
            skipped: s.skipped,
            failed: s.failed,
            in_flight: s.in_flight,
            bytes_in_flight: s.bytes_in_flight,
        };
        Ok(BK_OK)
    })
}

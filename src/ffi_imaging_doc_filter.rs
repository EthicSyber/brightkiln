//! The C API for filters and their previews (`bk_img_doc_filter`, `bk_img_doc_preview`, `bk_img_preview_*`,
//! 0.34): 0.33's steps (a `BkImgPipeline`) applied to a layer's pixels or mask inside the selection, as a step
//! of the document's history when it is on, and previews computed on a thread of their own, polled for progress,
//! cancelled, shown and applied.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{lock, out, put, yes};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{bad, ctl, free_keep, ierr, irun, new_raster, BkImgControl, BkImgRaster, BkImgRect};
use crate::ffi_imaging_batch::{pipe, BkImgPipeline};
use crate::ffi_imaging_doc::{doc, with_hist, BkImgDoc};
use crate::imaging::doc::{Filter, FilterPreview, LayerId, PreviewState, RenderOptions};
use crate::surface::Rect;
use crate::BK_OK;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A preview still computing (`bk_img_preview_state`).
pub const BK_IMG_PREVIEW_RUNNING: u32 = 1;
/// A finished preview: it can be shown and applied.
pub const BK_IMG_PREVIEW_DONE: u32 = 2;
/// A preview stopped by an error (`bk_img_doc_apply_preview` gives it).
pub const BK_IMG_PREVIEW_FAILED: u32 = 3;
/// A preview cancelled before it finished.
pub const BK_IMG_PREVIEW_CANCELLED: u32 = 4;

/// A filter's preview, computing on a thread of its own. Free with `bk_img_preview_free` (which cancels it and
/// waits for its thread).
#[allow(dead_code)]
pub struct BkImgPreview {
    _private: [u8; 0],
}

static PREVIEWS: Mutex<Option<Table<Arc<FilterPreview>>>> = Mutex::new(None);

/// The preview behind a handle (shared, so a wait does not hold the handle's lock).
fn preview(h: *const BkImgPreview) -> Result<Arc<FilterPreview>, i32> {
    let s = find(&PREVIEWS, h as usize, "preview")?;
    let p = lock(&s).clone();
    Ok(p)
}

fn state_num(s: PreviewState) -> u32 {
    match s {
        PreviewState::Running => BK_IMG_PREVIEW_RUNNING,
        PreviewState::Done => BK_IMG_PREVIEW_DONE,
        PreviewState::Failed => BK_IMG_PREVIEW_FAILED,
        _ => BK_IMG_PREVIEW_CANCELLED,
    }
}

fn filter_of(id: u64, mask: u8, pipeline: *const BkImgPipeline) -> Result<Filter, i32> {
    let mut f = Filter::new(LayerId::from_u64(id), pipe(pipeline)?);
    f.mask = mask != 0;
    Ok(f)
}

fn region_in(p: *const BkImgRect) -> Result<Option<Rect>, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let Some(c) = (unsafe { p.as_ref() }) else { return Ok(None) };
    let fits = |v: u32| v <= i32::MAX as u32;
    if !(fits(c.x) && fits(c.y) && fits(c.w) && fits(c.h)) {
        return Err(bad("the region is outside the canvas"));
    }
    Ok(Some(Rect { x: c.x as i32, y: c.y as i32, w: c.w as i32, h: c.h as i32 }))
}

/// Applies the pipeline's steps to layer `id`'s pixels (its mask with `mask` not 0) inside the selection, as one
/// step named after them (`"gaussian blur"`; `"filter"` for several). The steps run on the layer's whole image,
/// so neighbours outside the selection are read, and the result is mixed with the old pixels by the selection.
/// Steps that change the image's size or format or read pictures, groups' and adjustment layers' pixels, text
/// layers and locked layers are refused. A filter that changes nothing makes no step.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_filter(
    doc: *mut BkImgDoc,
    id: u64,
    mask: u8,
    pipeline: *const BkImgPipeline,
) -> i32 {
    with_hist(doc, |h| {
        let f = filter_of(id, mask, pipeline)?;
        h.filter(f).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Starts a preview of `bk_img_doc_filter` on the document as it is now, on a thread of its own (the steps on the
/// document's threads, `bk_img_doc_set_threads`): only the canvas tiles meeting `region` (null: every tile the
/// filter changes). A newer preview of the same document cancels this one. Fails at once for what the filter
/// refuses. Free with `bk_img_preview_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_preview(
    doc: *mut BkImgDoc,
    id: u64,
    mask: u8,
    pipeline: *const BkImgPipeline,
    region: *const BkImgRect,
    out_preview: *mut *mut BkImgPreview,
) -> i32 {
    with_hist(doc, |h| {
        let o = out(out_preview, "the new preview")?;
        let f = filter_of(id, mask, pipeline)?;
        let r = region_in(region)?;
        let p = h.preview(f, r).map_err(ierr)?;
        *o = add(&PREVIEWS, Arc::new(p)) as *mut BkImgPreview;
        Ok(BK_OK)
    })
}

/// Canvas tiles done (`done`) of the tiles to do (`total`, 0 until the thread has counted them). Either pointer
/// may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_img_preview_progress(preview: *const BkImgPreview, done: *mut u64, total: *mut u64) -> i32 {
    irun(|| {
        let (d, t) = self::preview(preview)?.progress();
        put(done, d);
        put(total, t);
        Ok(BK_OK)
    })
}

/// Where the preview stands: `BK_IMG_PREVIEW_RUNNING`, `_DONE`, `_FAILED` or `_CANCELLED`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_preview_state(preview: *const BkImgPreview, state: *mut u32) -> i32 {
    irun(|| {
        let o = out(state, "the state")?;
        *o = state_num(self::preview(preview)?.state());
        Ok(BK_OK)
    })
}

/// Asks the preview's thread to stop; it ends `BK_IMG_PREVIEW_CANCELLED` unless it had finished.
#[no_mangle]
pub unsafe extern "C" fn bk_img_preview_cancel(preview: *const BkImgPreview) -> i32 {
    irun(|| {
        self::preview(preview)?.cancel();
        Ok(BK_OK)
    })
}

/// Waits until the preview ends, or at most `timeout_ms` milliseconds (negative: as long as it takes), and gives
/// where it stands then in `state` (may be null). Other calls on the preview (a cancel from another thread) work
/// while it waits.
#[no_mangle]
pub unsafe extern "C" fn bk_img_preview_wait(preview: *const BkImgPreview, timeout_ms: i64, state: *mut u32) -> i32 {
    irun(|| {
        let p = self::preview(preview)?;
        let s = if timeout_ms < 0 { p.wait() } else { p.wait_for(Duration::from_millis(timeout_ms as u64)) };
        put(state, state_num(s));
        Ok(BK_OK)
    })
}

/// 1 in `current` when the preview's pixels still fit document `doc` (its target, selection and canvas are those it
/// was started from), 0 when not.
#[no_mangle]
pub unsafe extern "C" fn bk_img_preview_is_current(
    preview: *const BkImgPreview,
    doc: *const BkImgDoc,
    current: *mut i32,
) -> i32 {
    irun(|| {
        let o = out(current, "the answer")?;
        let p = self::preview(preview)?;
        let d = self::doc(doc)?;
        *o = yes(p.is_current(&d));
        Ok(BK_OK)
    })
}

/// Draws a rectangle (null: the whole canvas) of document `doc` showing the preview, into a new raster in the
/// document's format; the control's threads and cancel flag apply to the drawing. Waits for the preview; fails for
/// one cancelled or failed (with its error), and when the document no longer fits it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_preview_render(
    preview: *const BkImgPreview,
    doc: *const BkImgDoc,
    rect: *const BkImgRect,
    control: *const BkImgControl,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_raster, "the new raster")?;
        let p = self::preview(preview)?;
        let d = self::doc(doc)?;
        let shown = p.document(&d).map_err(ierr)?;
        let rc = region_in(rect)?.unwrap_or(Rect { x: 0, y: 0, w: d.width() as i32, h: d.height() as i32 });
        let (threads, cancel) = ctl(control)?;
        let r = shown.render(rc, &RenderOptions { threads, cancel }).map_err(ierr)?;
        *o = new_raster(r);
        Ok(BK_OK)
    })
}

/// Makes a finished preview its filter's step on document `doc` (as `bk_img_doc_filter`, computing only the tiles
/// it lacks). Waits for the preview (holding the document meanwhile); fails for one cancelled or failed (with its error), and when the document's
/// target, selection or canvas changed since it started.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_apply_preview(doc: *mut BkImgDoc, preview: *const BkImgPreview) -> i32 {
    with_hist(doc, |h| {
        let p = self::preview(preview)?;
        h.apply_preview(&p).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Frees a preview (null is fine): it is cancelled, and the call waits for its thread.
#[no_mangle]
pub unsafe extern "C" fn bk_img_preview_free(preview: *mut BkImgPreview) -> i32 {
    if preview.is_null() {
        return BK_OK;
    }
    free_keep(&PREVIEWS, preview as usize, "preview")
}

/// How many preview handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_preview_live_handles() -> usize {
    table(&PREVIEWS, |t| t.len())
}

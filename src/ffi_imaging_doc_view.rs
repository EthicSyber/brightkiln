//! The C API for canvas views (`bk_img_view_*`) and render caches (`bk_img_cache_*`), 0.34 3a3: a document shown
//! zoomed and panned on a screen of physical pixels, drawn in chunks on a thread of its own and polled, headless
//! or shown in a UI image or on a GPU canvas; and the caches of drawn tiles that documents, renderers and views
//! share, with the levels of the tile pyramid.
//!
//! A view holds no document: the calls that take one copy it (cheap: its tiles are shared) and let go of it, so
//! the document handle may change or be freed while a view draws. A wait lets go of the view while it waits, so
//! other calls on the view (a cancel from another thread) work meanwhile.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, list, lock, out, put, yes};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{
    bad, ctl, free_keep, ierr, irun, new_raster, opt_text, terr, BkImgControl, BkImgRaster, BkImgRect,
};
use crate::ffi_imaging_doc::{doc, with_doc, with_hist, BkImgDoc, BkImgRenderer, RENDERERS};
use crate::imaging::batch::text_view::{overlay_from_text, overlay_to_text, view_from_text, view_to_text, ViewText};
use crate::imaging::doc::{view_threads, RenderCache, RenderOptions, Renderer, View, ViewState, ViewWaiter};
use crate::imaging::{ImagingError, PixelFormat, Raster};
use crate::surface::{Rect, Surface};
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;
use std::sync::Mutex;
use std::time::Duration;

/// Every chunk the view shows is drawn for the document it was last given (`bk_img_view_state`).
pub const BK_IMG_VIEW_CURRENT: u32 = 1;
/// Chunks are being drawn; older or coarser ones (or the background) show where they are missing.
pub const BK_IMG_VIEW_WORKING: u32 = 2;
/// Drawing failed (`bk_img_view_error` gives why); `bk_img_view_update` tries again.
pub const BK_IMG_VIEW_FAILED: u32 = 3;

/// A render cache's default budget: 512 MiB of pixels.
pub const BK_IMG_CACHE_DEFAULT_BUDGET: u64 = 536_870_912;

/// A canvas view. Free with `bk_img_view_free` (which stops its drawing and waits for its thread).
#[allow(dead_code)]
pub struct BkImgView {
    _private: [u8; 0],
}

/// A cache of drawn tiles (canvas tiles, the tile pyramid's levels and composed groups), shared by the documents,
/// renderers and views given it. Free with `bk_img_cache_free` (the cache lives on while anything still uses it).
#[allow(dead_code)]
pub struct BkImgCache {
    _private: [u8; 0],
}

/// What a render cache holds and has done (`bk_img_cache_stats`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgCacheStats {
    /// The most bytes it keeps.
    pub budget: u64,
    /// The bytes it keeps now (pixels only).
    pub bytes: u64,
    /// Canvas tiles kept.
    pub tiles: usize,
    /// Tiles of the pyramid's levels (1 and up) kept.
    pub level_tiles: usize,
    /// Composed group tiles kept.
    pub groups: usize,
    /// Canvas tiles drawn (not found in the cache).
    pub tiles_drawn: u64,
    /// Canvas tiles found in the cache.
    pub tiles_reused: u64,
    /// Level tiles made by halving.
    pub levels_drawn: u64,
    /// Level tiles found in the cache.
    pub levels_reused: u64,
    /// Group tiles composed.
    pub groups_drawn: u64,
    /// Group tiles found in the cache.
    pub groups_reused: u64,
}

pub(crate) static VIEWS: Mutex<Option<Table<View>>> = Mutex::new(None);
static CACHES: Mutex<Option<Table<RenderCache>>> = Mutex::new(None);

// ------------------------------------------------------------------ helpers

fn with_view(h: *const BkImgView, f: impl FnOnce(&mut View) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&VIEWS, h as usize, "view")?;
        let mut v = lock(&s);
        f(&mut v)
    })
}

fn cache(h: *const BkImgCache) -> Result<RenderCache, i32> {
    let s = find(&CACHES, h as usize, "cache")?;
    let c = lock(&s).clone();
    Ok(c)
}

fn new_cache(c: RenderCache, o: *mut *mut BkImgCache) -> Result<i32, i32> {
    *out(o, "the new cache")? = add(&CACHES, c) as *mut BkImgCache;
    Ok(BK_OK)
}

fn state_num(s: ViewState) -> u32 {
    match s {
        ViewState::Current => BK_IMG_VIEW_CURRENT,
        ViewState::Failed => BK_IMG_VIEW_FAILED,
        _ => BK_IMG_VIEW_WORKING,
    }
}

/// An anchor: two doubles, logical pixels of the view (null: its centre).
fn anchor(p: *const f64) -> Option<(f64, f64)> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller promises two readable doubles at a non-null pointer.
    let a = unsafe { std::slice::from_raw_parts(p, 2) };
    Some((a[0], a[1]))
}

/// A cut-off error for a render whose drawing another call cancelled or replaced while it waited.
fn cut_off() -> i32 {
    ierr(ImagingError::cancelled())
}

/// Waits on the view's drawing without holding the view, then gives the state (`Err` for a view freed meanwhile).
fn wait_then(h: *const BkImgView, timeout: Option<Duration>) -> Result<(ViewState, Option<ViewWaiter>), i32> {
    let w = {
        let s = find(&VIEWS, h as usize, "view")?;
        let w = lock(&s).waiter();
        w
    };
    if let Some(w) = &w {
        w.wait(timeout);
    }
    let s = find(&VIEWS, h as usize, "view")?;
    let st = lock(&s).state();
    Ok((st, w))
}

fn pixels_raster(v: &mut View) -> Result<Raster, i32> {
    let (w, h) = v.size();
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &v.pixels()).map_err(ierr)
}

fn raster_out(v: &mut View, raster: *mut *mut BkImgRaster) -> Result<i32, i32> {
    let o = out(raster, "the new raster")?;
    *o = new_raster(pixels_raster(v)?);
    Ok(BK_OK)
}

fn bytes_out(b: Vec<u8>, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    let od = out(data, "the data")?;
    let ol = out(len, "the length")?;
    let b = b.into_boxed_slice();
    *ol = b.len();
    *od = Box::into_raw(b) as *mut u8;
    Ok(BK_OK)
}

fn rect_of(p: *const BkImgRect) -> Result<Option<Rect>, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let Some(c) = (unsafe { p.as_ref() }) else { return Ok(None) };
    let fits = |v: u32| v <= i32::MAX as u32;
    if !(fits(c.x) && fits(c.y) && fits(c.w) && fits(c.h)) {
        return Err(bad("the rectangle is outside the canvas"));
    }
    Ok(Some(Rect { x: c.x as i32, y: c.y as i32, w: c.w as i32, h: c.h as i32 }))
}

// ------------------------------------------------------------------ views

/// Makes a view of `width` x `height` physical pixels (0 for none; at most 32768 a side and 2^28 pixels) at device
/// `scale` (0.25 to 16): at 100%, the canvas's corner at the view's, with a render cache of its own and the default
/// settings. Free with `bk_img_view_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_new(width: u32, height: u32, scale: f64, view: *mut *mut BkImgView) -> i32 {
    irun(|| {
        let o = out(view, "the new view")?;
        let v = View::new(width, height, scale).map_err(ierr)?;
        *o = add(&VIEWS, v) as *mut BkImgView;
        Ok(BK_OK)
    })
}

/// Frees a view (null is fine): its drawing is stopped, and the call waits for its thread.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_free(view: *mut BkImgView) -> i32 {
    if view.is_null() {
        return BK_OK;
    }
    free_keep(&VIEWS, view as usize, "view")
}

/// How many view handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_view_live_handles() -> usize {
    table(&VIEWS, |t| t.len())
}

/// How many views' drawing threads are running (for leak checks: 0 once every view is freed, or current).
#[no_mangle]
pub extern "C" fn bk_img_view_live_threads() -> usize {
    view_threads()
}

/// The view's size in physical pixels and its device scale (null pointers are skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_size(
    view: *const BkImgView,
    width: *mut u32,
    height: *mut u32,
    scale: *mut f64,
) -> i32 {
    with_view(view, |v| {
        let (w, h) = v.size();
        put(width, w);
        put(height, h);
        put(scale, v.scale());
        Ok(BK_OK)
    })
}

/// Resizes the view (its origin kept, then clamped); a new scale keeps the zoom.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_size(view: *mut BkImgView, width: u32, height: u32, scale: f64) -> i32 {
    with_view(view, |v| {
        v.set_size(width, height, scale).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Threads for drawing (0: one per core). The pixels never depend on it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_threads(view: *mut BkImgView, threads: u32) -> i32 {
    with_view(view, |v| {
        v.set_threads(threads as usize);
        Ok(BK_OK)
    })
}

/// The zoom: logical pixels per canvas pixel (1 is 100%).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_zoom(view: *const BkImgView, zoom: *mut f64) -> i32 {
    with_view(view, |v| {
        *out(zoom, "the zoom")? = v.zoom();
        Ok(BK_OK)
    })
}

/// Sets the zoom (clamped to 1/128 to 128), keeping the canvas point under logical point `anchor` (two doubles,
/// `x` then `y`; null: the view's centre) where it is. Fails for a zoom that is not finite and above 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_zoom(view: *mut BkImgView, zoom: f64, anchor: *const f64) -> i32 {
    with_view(view, |v| {
        v.set_zoom(zoom, self::anchor(anchor)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Zooms `n` steps in (negative: out) along `bk_img_view_zoom_steps`, keeping the point under `anchor` (as
/// `bk_img_view_set_zoom`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_zoom_step(view: *mut BkImgView, n: i32, anchor: *const f64) -> i32 {
    with_view(view, |v| {
        v.zoom_step(n, self::anchor(anchor)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// 100%: one canvas pixel per logical pixel, keeping the point under `anchor`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_actual_size(view: *mut BkImgView, anchor: *const f64) -> i32 {
    with_view(view, |v| {
        v.actual_size(self::anchor(anchor)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// One canvas pixel per physical pixel (zoom `1 / scale`, clamped), keeping the point under `anchor`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_actual_pixels(view: *mut BkImgView, anchor: *const f64) -> i32 {
    with_view(view, |v| {
        v.actual_pixels(self::anchor(anchor)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The zoom steps `bk_img_view_zoom_step` goes through (1/128 up to 128), at most `cap` of them into `steps`, and
/// how many there are in `count` (`cap` 0 to count them).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_zoom_steps(steps: *mut f64, cap: usize, count: *mut usize) -> i32 {
    irun(|| list(View::zoom_steps(), steps, cap, count))
}

/// The zoom fitting the whole canvas of `doc` in the view (clamped), the canvas centred.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_fit(view: *mut BkImgView, doc: *const BkImgDoc) -> i32 {
    irun(|| {
        let d = self::doc(doc)?;
        let s = find(&VIEWS, view as usize, "view")?;
        lock(&s).fit(&d);
        Ok(BK_OK)
    })
}

/// The zoom fitting canvas rectangle `rect` (not empty) in the view (clamped), the rectangle centred.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_fit_rect(
    view: *mut BkImgView,
    doc: *const BkImgDoc,
    rect: *const BkImgRect,
) -> i32 {
    irun(|| {
        let d = self::doc(doc)?;
        let r = rect_of(rect)?.ok_or_else(|| fail(BK_ERR_NULL, "the rectangle is null"))?;
        let s = find(&VIEWS, view as usize, "view")?;
        lock(&s).fit_rect(&d, r).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The zoom fitting the selection's bounds: 1 in `fitted`, or 0 (and nothing changed) when nothing is selected.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_fit_selection(
    view: *mut BkImgView,
    doc: *const BkImgDoc,
    fitted: *mut i32,
) -> i32 {
    irun(|| {
        let o = out(fitted, "the answer")?;
        let d = self::doc(doc)?;
        let s = find(&VIEWS, view as usize, "view")?;
        *o = yes(lock(&s).fit_selection(&d));
        Ok(BK_OK)
    })
}

/// Where canvas point (0, 0) falls, in physical pixels from the view's corner (null pointers are skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_origin(view: *const BkImgView, x: *mut i64, y: *mut i64) -> i32 {
    with_view(view, |v| {
        let (ox, oy) = v.origin();
        put(x, ox);
        put(y, oy);
        Ok(BK_OK)
    })
}

/// Puts canvas point (0, 0) at physical point `(x, y)` of the view, clamped so the view's centre stays over the
/// canvas (once a document has been given).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_origin(view: *mut BkImgView, x: i64, y: i64) -> i32 {
    with_view(view, |v| {
        v.set_origin(x, y);
        Ok(BK_OK)
    })
}

/// Moves the canvas by `(dx, dy)` logical pixels (rounded to physical), clamped; they must be finite.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_pan_by(view: *mut BkImgView, dx: f64, dy: f64) -> i32 {
    with_view(view, |v| {
        v.pan_by(dx, dy).map_err(ierr)?;
        Ok(BK_OK)
    })
}

fn map(
    view: *const BkImgView,
    x: f64,
    y: f64,
    ox: *mut f64,
    oy: *mut f64,
    f: fn(&View, f64, f64) -> (f64, f64),
) -> i32 {
    with_view(view, |v| {
        let a = out(ox, "x")?;
        let b = out(oy, "y")?;
        (*a, *b) = f(v, x, y);
        Ok(BK_OK)
    })
}

/// The canvas point under logical point `(x, y)` of the view.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_to_canvas(
    view: *const BkImgView,
    x: f64,
    y: f64,
    cx: *mut f64,
    cy: *mut f64,
) -> i32 {
    map(view, x, y, cx, cy, View::to_canvas)
}

/// The logical point of the view where canvas point `(x, y)` falls.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_to_screen(
    view: *const BkImgView,
    x: f64,
    y: f64,
    sx: *mut f64,
    sy: *mut f64,
) -> i32 {
    map(view, x, y, sx, sy, View::to_screen)
}

/// The canvas point under physical point `(x, y)` of the view.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_to_canvas_px(
    view: *const BkImgView,
    x: f64,
    y: f64,
    cx: *mut f64,
    cy: *mut f64,
) -> i32 {
    map(view, x, y, cx, cy, View::to_canvas_px)
}

/// The physical point of the view where canvas point `(x, y)` falls.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_to_screen_px(
    view: *const BkImgView,
    x: f64,
    y: f64,
    sx: *mut f64,
    sy: *mut f64,
) -> i32 {
    map(view, x, y, sx, sy, View::to_screen_px)
}

/// The canvas pixel physical pixel `(x, y)` of the view shows (the one under its centre; it may lie off the
/// canvas).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_pixel_at(
    view: *const BkImgView,
    x: i64,
    y: i64,
    px: *mut i64,
    py: *mut i64,
) -> i32 {
    with_view(view, |v| {
        let a = out(px, "x")?;
        let b = out(py, "y")?;
        (*a, *b) = v.pixel_at(x, y);
        Ok(BK_OK)
    })
}

/// The view's settings and guides as JSON text (keys at their defaults left out; `{}` for the defaults), in a
/// buffer to free with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_settings(view: *const BkImgView, data: *mut *mut u8, len: *mut usize) -> i32 {
    with_view(view, |v| {
        let t = ViewText { settings: v.settings().clone(), guides: v.guides().to_vec() };
        let s = view_to_text(&t).map_err(terr)?;
        bytes_out(s.into_bytes(), data, len)
    })
}

/// Sets the view's settings and guides from JSON text (`len` bytes; null or empty: the defaults): `checker_size`
/// (logical pixels, 1 to 256), `checker_light`, `checker_dark`, `background` (`[r, g, b]`), `edge` (`[r, g, b]` or
/// `null`), `pixel_grid` (the zoom it shows from, or `null`), `pixel_grid_color` (`[r, g, b, a]`), `grid` (`null` or
/// `{"spacing", "subdivisions", "color"}`), `outline` (`"ants"`, `"none"` or `{"static": [r, g, b]}`), `bounds` (a
/// layer id or `null`), `bounds_color`, `guide_color` and `guides` (`[{"vertical": x}, {"horizontal": y}]`, canvas
/// pixels). Keys left out take their defaults. Nothing changes on an error.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_settings(view: *mut BkImgView, text: *const c_char, len: usize) -> i32 {
    irun(|| {
        let t = match opt_text(text, len, "settings text")? {
            Some(t) if !t.trim().is_empty() => view_from_text(t).map_err(terr)?,
            _ => ViewText::default(),
        };
        let s = find(&VIEWS, view as usize, "view")?;
        let mut v = lock(&s);
        let old = v.settings().clone();
        v.set_settings(t.settings).map_err(ierr)?;
        if let Err(e) = v.set_guides(t.guides) {
            let _ = v.set_settings(old);
            return Err(ierr(e));
        }
        Ok(BK_OK)
    })
}

/// The view's rotation in degrees, clockwise, from 0 up to 360 (3c1: the view turns about its centre).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_rotation(view: *const BkImgView, degrees: *mut f64) -> i32 {
    with_view(view, |v| {
        *out(degrees, "the rotation")? = v.rotation();
        Ok(BK_OK)
    })
}

/// Turns the view to `degrees` clockwise (taken modulo 360) about its centre, keeping the canvas point there; quarter
/// turns are exact, others sample the view's plane bilinearly. Fails for a value that is not finite.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_rotation(view: *mut BkImgView, degrees: f64) -> i32 {
    with_view(view, |v| {
        v.set_rotation(degrees).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// 1 if the view shows the canvas mirrored left to right, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_flipped(view: *const BkImgView) -> i32 {
    with_view(view, |v| Ok(yes(v.flipped())))
}

/// Mirrors the view left to right (`on` not 0) or not, about its centre.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_flip(view: *mut BkImgView, on: i32) -> i32 {
    with_view(view, |v| {
        v.set_flip(on != 0);
        Ok(BK_OK)
    })
}

/// The shapes drawn over the canvas (a tool controller sets them) as JSON text, in a buffer to free with
/// `bk_buffer_free`: an array of `{"path": {"points": [[x, y], ...], "closed": true, "line": ...}}`,
/// `{"ellipse": {"rect": [x, y, w, h], "line": ...}}`, `{"handle": {"at": [x, y], "kind": "square" | "round", "hot":
/// true}}` and `{"shade": {"points": [...]}}` in canvas coordinates, a line being `"ants"`, `"contrast"` or
/// `{"solid": [r, g, b, a]}` (`closed`, `kind` and `hot` left out when false or square).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_overlay(view: *const BkImgView, data: *mut *mut u8, len: *mut usize) -> i32 {
    with_view(view, |v| {
        let s = overlay_to_text(v.overlay()).map_err(terr)?;
        bytes_out(s.into_bytes(), data, len)
    })
}

/// Sets the shapes drawn over the canvas from JSON text as `bk_img_view_overlay` gives it (`len` bytes; null or
/// empty: none). Fails, changing nothing, for bad text or more than 2^20 points in all.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_overlay(view: *mut BkImgView, text: *const c_char, len: usize) -> i32 {
    irun(|| {
        let shapes = match opt_text(text, len, "overlay text")? {
            Some(t) if !t.trim().is_empty() => overlay_from_text(t).map_err(terr)?,
            _ => Vec::new(),
        };
        let s = find(&VIEWS, view as usize, "view")?;
        lock(&s).set_overlay(shapes).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The ants' phase, 0 to 7.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_ants_phase(view: *const BkImgView, phase: *mut u8) -> i32 {
    with_view(view, |v| {
        *out(phase, "the phase")? = v.ants_phase();
        Ok(BK_OK)
    })
}

/// Sets the ants' phase (taken modulo 8): advance it by one about every 100 ms to march them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_ants_phase(view: *mut BkImgView, phase: u8) -> i32 {
    with_view(view, |v| {
        v.set_ants_phase(phase);
        Ok(BK_OK)
    })
}

/// A new handle on the cache the view draws through. Free it with `bk_img_cache_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_cache(view: *const BkImgView, cache: *mut *mut BkImgCache) -> i32 {
    with_view(view, |v| new_cache(v.cache().clone(), cache))
}

/// Draws through `cache` from now on (`bk_img_doc_cache`'s, say, so the document's tools and the view share tiles).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_cache(view: *mut BkImgView, cache: *const BkImgCache) -> i32 {
    irun(|| {
        let c = self::cache(cache)?;
        let s = find(&VIEWS, view as usize, "view")?;
        lock(&s).set_cache(c);
        Ok(BK_OK)
    })
}

/// Starts drawing what the view shows of `doc` (as it is now) on a thread of its own, cancelling an earlier
/// update's drawing; returns at once. Chunks already drawn for this document, zoom and settings are kept.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_update(view: *mut BkImgView, doc: *const BkImgDoc) -> i32 {
    irun(|| {
        let d = self::doc(doc)?;
        let s = find(&VIEWS, view as usize, "view")?;
        lock(&s).update(&d);
        Ok(BK_OK)
    })
}

/// Where the view's drawing stands: `BK_IMG_VIEW_CURRENT`, `_WORKING` or `_FAILED`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_state(view: *mut BkImgView, state: *mut u32) -> i32 {
    with_view(view, |v| {
        *out(state, "the state")? = state_num(v.state());
        Ok(BK_OK)
    })
}

/// Chunks drawn (`done`) and to draw (`total`) for the last update (0 and 0 when nothing was to draw). Either
/// pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_progress(view: *const BkImgView, done: *mut u64, total: *mut u64) -> i32 {
    with_view(view, |v| {
        let (d, t) = v.progress();
        put(done, d as u64);
        put(total, t as u64);
        Ok(BK_OK)
    })
}

/// Waits until the drawing under way ends (finished, failed, cancelled or replaced by a newer update's), or at most
/// `timeout_ms` milliseconds (negative: as long as it takes), then gives the view's state in `state` (may be null).
/// The view is not held while it waits, so other calls on it work meanwhile; a view freed meanwhile ends the wait
/// with an error.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_wait(view: *mut BkImgView, timeout_ms: i64, state: *mut u32) -> i32 {
    irun(|| {
        let t = (timeout_ms >= 0).then(|| Duration::from_millis(timeout_ms as u64));
        let (st, _) = wait_then(view, t)?;
        put(state, state_num(st));
        Ok(BK_OK)
    })
}

/// Stops the drawing (what has finished is kept); `bk_img_view_update` starts again.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_cancel(view: *mut BkImgView) -> i32 {
    with_view(view, |v| {
        v.cancel();
        Ok(BK_OK)
    })
}

/// The error that stopped the last update's drawing as this call's own (its code, message and kind), or `BK_OK`
/// when it did not fail.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_error(view: *mut BkImgView) -> i32 {
    with_view(view, |v| {
        v.state();
        match v.error() {
            Some(e) => Err(ierr(e.clone())),
            None => Ok(BK_OK),
        }
    })
}

/// What the view shows of `doc`, exactly, into a new RGBA8 raster of the view's physical size: an update, a wait
/// (the view not held meanwhile) and its pixels. Fails with the drawing's error, and as cancelled when another call
/// cancelled or replaced the drawing while it waited.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_render(
    view: *mut BkImgView,
    doc: *const BkImgDoc,
    raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(raster, "the new raster")?;
        let d = self::doc(doc)?;
        {
            let s = find(&VIEWS, view as usize, "view")?;
            lock(&s).update(&d);
        }
        wait_then(view, None)?;
        let s = find(&VIEWS, view as usize, "view")?;
        let mut v = lock(&s);
        match v.state() {
            ViewState::Current => {}
            ViewState::Failed => {
                let e = v.error().cloned().unwrap_or_else(|| ImagingError::invalid("drawing the view failed"));
                return Err(ierr(e));
            }
            _ => return Err(cut_off()),
        }
        *o = new_raster(pixels_raster(&mut v)?);
        Ok(BK_OK)
    })
}

/// The view's pixels as they are now, into a new RGBA8 raster of its physical size: exact when the state is
/// `BK_IMG_VIEW_CURRENT`, else with older chunks or the background where chunks are missing.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_pixels(view: *mut BkImgView, raster: *mut *mut BkImgRaster) -> i32 {
    with_view(view, |v| raster_out(v, raster))
}

/// Draws the view into surface `out` (resized to the view's size), as `bk_img_view_pixels`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_draw(view: *mut BkImgView, surface: *mut Surface) -> i32 {
    with_view(view, |v| {
        let o = out(surface, "the surface")?;
        v.draw(o);
        Ok(BK_OK)
    })
}

/// Shows the view in UI image `image` (a viewport's, say), replacing its pixels with `bk_img_view_pixels`'.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_show(view: *mut BkImgView, ui: *mut crate::ffi_ui::BkUi, image: u32) -> i32 {
    irun(|| {
        let mut s = Surface::new(0, 0);
        {
            let v = find(&VIEWS, view as usize, "view")?;
            lock(&v).draw(&mut s);
        }
        let code = crate::ffi_ui::with(ui, |u| crate::ffi_ui::ok(u.update_image(crate::ui::ImageId(image), &s)));
        if code == BK_OK {
            Ok(BK_OK)
        } else {
            Err(code)
        }
    })
}

/// Draws the view onto a GPU canvas with its top-left corner at `(x, y)`: each chunk a texture uploaded once (again
/// only when drawn again), the same pixels as `bk_img_view_pixels`. The canvas's clip is kept.
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_draw_gpu(
    view: *mut BkImgView,
    canvas: *mut crate::gpu::Canvas,
    x: i32,
    y: i32,
) -> i32 {
    with_view(view, |v| {
        // SAFETY: the caller promises a non-null canvas pointer is a live canvas.
        let c = unsafe { canvas.as_mut() }.ok_or_else(|| fail(BK_ERR_NULL, "the canvas is null"))?;
        v.draw_gpu(c, x, y).map_err(|e| crate::ffi_gpu::failed(&e))?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ caches

/// Makes an empty render cache keeping at most `budget` bytes of pixels (`BK_IMG_CACHE_DEFAULT_BUDGET` is the
/// default the others start with). Free with `bk_img_cache_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_cache_new(budget: u64, cache: *mut *mut BkImgCache) -> i32 {
    irun(|| new_cache(RenderCache::new(budget), cache))
}

/// Frees the handle (null is fine); the cache lives on while a document, renderer or view still draws through it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_cache_free(cache: *mut BkImgCache) -> i32 {
    if cache.is_null() {
        return BK_OK;
    }
    free_keep(&CACHES, cache as usize, "cache")
}

/// How many cache handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_cache_live_handles() -> usize {
    table(&CACHES, |t| t.len())
}

/// What the cache holds and has done.
#[no_mangle]
pub unsafe extern "C" fn bk_img_cache_stats(cache: *const BkImgCache, stats: *mut BkImgCacheStats) -> i32 {
    irun(|| {
        let o = out(stats, "the stats")?;
        let s = self::cache(cache)?.stats();
        *o = BkImgCacheStats {
            budget: s.budget,
            bytes: s.bytes,
            tiles: s.tiles,
            level_tiles: s.level_tiles,
            groups: s.groups,
            tiles_drawn: s.tiles_drawn,
            tiles_reused: s.tiles_reused,
            levels_drawn: s.levels_drawn,
            levels_reused: s.levels_reused,
            groups_drawn: s.groups_drawn,
            groups_reused: s.groups_reused,
        };
        Ok(BK_OK)
    })
}

/// The most bytes the cache keeps.
#[no_mangle]
pub unsafe extern "C" fn bk_img_cache_budget(cache: *const BkImgCache, budget: *mut u64) -> i32 {
    irun(|| {
        *out(budget, "the budget")? = self::cache(cache)?.budget();
        Ok(BK_OK)
    })
}

/// Sets the most bytes the cache keeps, dropping the least recently used past it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_cache_set_budget(cache: *mut BkImgCache, budget: u64) -> i32 {
    irun(|| {
        self::cache(cache)?.set_budget(budget);
        Ok(BK_OK)
    })
}

/// Forgets every tile the cache keeps (its counts stay).
#[no_mangle]
pub unsafe extern "C" fn bk_img_cache_clear(cache: *mut BkImgCache) -> i32 {
    irun(|| {
        self::cache(cache)?.clear();
        Ok(BK_OK)
    })
}

/// 1 in `same` when two handles name the same cache, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_cache_same(a: *const BkImgCache, b: *const BkImgCache, same: *mut i32) -> i32 {
    irun(|| {
        let o = out(same, "the answer")?;
        *o = yes(self::cache(a)?.same(&self::cache(b)?));
        Ok(BK_OK)
    })
}

/// A new handle on the cache the document's tools read the merged image through (the magic wand, colour range,
/// fills sampling the merged image, the clone stamp, picking): give it to a view or a renderer to share its tiles.
/// A clone of the document (`bk_img_doc_clone`) gets a cache of its own. Free with `bk_img_cache_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_cache(doc: *const BkImgDoc, cache: *mut *mut BkImgCache) -> i32 {
    with_hist(doc, |h| new_cache(h.render_cache().clone(), cache))
}

/// Makes the document's tools read the merged image through `cache` from now on (their results never depend on it).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_cache(doc: *mut BkImgDoc, cache: *const BkImgCache) -> i32 {
    irun(|| {
        let c = self::cache(cache)?;
        let code = with_hist(doc, |h| {
            h.set_render_cache(c);
            Ok(BK_OK)
        });
        if code == BK_OK {
            Ok(BK_OK)
        } else {
            Err(code)
        }
    })
}

/// How many levels the document's tile pyramid has: level 0 (the canvas) up to the first that is 1 x 1.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_level_count(doc: *const BkImgDoc, count: *mut u32) -> i32 {
    with_doc(doc, |d| {
        *out(count, "the count")? = Renderer::level_count(d);
        Ok(BK_OK)
    })
}

/// The size of a level of the document's tile pyramid (`ceil(w / 2^level)` x `ceil(h / 2^level)`); fails past its
/// last level.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_level_size(
    doc: *const BkImgDoc,
    level: u32,
    width: *mut u32,
    height: *mut u32,
) -> i32 {
    with_doc(doc, |d| {
        let (w, h) = Renderer::level_size(d, level).ok_or_else(|| bad(format!("the pyramid has no level {level}")))?;
        put(width, w);
        put(height, h);
        Ok(BK_OK)
    })
}

/// Makes a renderer drawing through `cache` (its canvas tiles and levels kept there, shared with whatever else uses
/// it). Free with `bk_img_renderer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_renderer_new_cached(
    cache: *const BkImgCache,
    renderer: *mut *mut BkImgRenderer,
) -> i32 {
    irun(|| {
        let o = out(renderer, "the new renderer")?;
        let c = self::cache(cache)?;
        *o = add(&RENDERERS, Renderer::with_cache(c)) as *mut BkImgRenderer;
        Ok(BK_OK)
    })
}

/// Draws a rectangle (null: all of it) of level `level` of the document's tile pyramid, in that level's pixels, into
/// a new raster in the document's format: each level is the one below halved. Level 0 is
/// `bk_img_renderer_render`. The level tiles are kept in the renderer's cache (one of its own when it was made
/// without one), so after a change only those over changed canvas tiles are made again.
#[no_mangle]
pub unsafe extern "C" fn bk_img_renderer_render_level(
    renderer: *mut BkImgRenderer,
    doc: *const BkImgDoc,
    level: u32,
    rect: *const BkImgRect,
    control: *const BkImgControl,
    raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(raster, "the new raster")?;
        let d = self::doc(doc)?;
        let (lw, lh) =
            Renderer::level_size(&d, level).ok_or_else(|| bad(format!("the pyramid has no level {level}")))?;
        let rc = rect_of(rect)?.unwrap_or(Rect { x: 0, y: 0, w: lw as i32, h: lh as i32 });
        let (threads, cancel) = ctl(control)?;
        let s = find(&RENDERERS, renderer as usize, "renderer")?;
        let r = lock(&s).render_level(&d, level, rc, &RenderOptions { threads, cancel }).map_err(ierr)?;
        *o = new_raster(r);
        Ok(BK_OK)
    })
}

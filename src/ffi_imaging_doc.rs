//! The C API for layered documents (`bk_img_doc_*`) and their renderer (`bk_img_renderer_*`).
//!
//! A document handle holds a `Document`; layers are named by their ids (`uint64_t`, never 0), and a parent of 0
//! is the document's own stack. Each call locks the document only while it reads or changes it: drawing works on
//! a copy (its tiles shared), so other threads may use the handle meanwhile. Adjustment steps are given as text,
//! as a pipeline document's `steps` holds them (`{"levels": {"master": {"gamma": 1.2}}}`).
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, list, lock, out, put, yes};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{
    bad, copy_out, ctl, free_keep, ierr, input, irun, meta_or_default, new_meta, new_raster, opt_text, pixel_format,
    raster, terr, BkControl, BkImgMeta, BkImgPixelFormat, BkImgRaster, BkImgRect,
};
use crate::ffi_imaging_ops::sources_only;
use crate::imaging::batch::{Sources, Step};
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{
    Content, Document, History, HistoryLimits, Layer, LayerId, LayerMask, RenderOptions, Renderer,
};
use crate::imaging::{Depth, Raster};
use crate::surface::Rect;
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;
use std::sync::Mutex;

// ------------------------------------------------------------------ constants

/// Layer kind (`BkImgLayerInfo.kind`): pixels.
pub const BK_IMG_LAYER_PIXELS: u32 = 1;
/// A group of layers.
pub const BK_IMG_LAYER_GROUP: u32 = 2;
/// A colour adjustment applied to what is below.
pub const BK_IMG_LAYER_ADJUSTMENT: u32 = 3;
/// A text layer (`x`, `y`, `width` and `height` give the pixels it draws).
pub const BK_IMG_LAYER_TEXT: u32 = 4;

/// Layer blend mode (`BkImgLayerInfo.blend`): normal.
pub const BK_IMG_LAYER_BLEND_NORMAL: u32 = 0;
/// Multiply.
pub const BK_IMG_LAYER_BLEND_MULTIPLY: u32 = 1;
/// Screen.
pub const BK_IMG_LAYER_BLEND_SCREEN: u32 = 2;
/// Overlay.
pub const BK_IMG_LAYER_BLEND_OVERLAY: u32 = 3;
/// Darken.
pub const BK_IMG_LAYER_BLEND_DARKEN: u32 = 4;
/// Lighten.
pub const BK_IMG_LAYER_BLEND_LIGHTEN: u32 = 5;
/// Colour dodge.
pub const BK_IMG_LAYER_BLEND_COLOR_DODGE: u32 = 6;
/// Colour burn.
pub const BK_IMG_LAYER_BLEND_COLOR_BURN: u32 = 7;
/// Hard light.
pub const BK_IMG_LAYER_BLEND_HARD_LIGHT: u32 = 8;
/// Soft light.
pub const BK_IMG_LAYER_BLEND_SOFT_LIGHT: u32 = 9;
/// Difference.
pub const BK_IMG_LAYER_BLEND_DIFFERENCE: u32 = 10;
/// Exclusion.
pub const BK_IMG_LAYER_BLEND_EXCLUSION: u32 = 11;
/// Add.
pub const BK_IMG_LAYER_BLEND_ADD: u32 = 12;
/// Subtract.
pub const BK_IMG_LAYER_BLEND_SUBTRACT: u32 = 13;
/// Divide.
pub const BK_IMG_LAYER_BLEND_DIVIDE: u32 = 14;
/// Hue.
pub const BK_IMG_LAYER_BLEND_HUE: u32 = 15;
/// Saturation.
pub const BK_IMG_LAYER_BLEND_SATURATION: u32 = 16;
/// Colour.
pub const BK_IMG_LAYER_BLEND_COLOR: u32 = 17;
/// Luminosity.
pub const BK_IMG_LAYER_BLEND_LUMINOSITY: u32 = 18;

/// Field of `bk_img_doc_layer_update` (a bit of its `fields`): `visible`.
pub const BK_IMG_LAYER_SET_VISIBLE: u32 = 1;
/// `locked`.
pub const BK_IMG_LAYER_SET_LOCKED: u32 = 2;
/// `clip`.
pub const BK_IMG_LAYER_SET_CLIP: u32 = 4;
/// `blend`.
pub const BK_IMG_LAYER_SET_BLEND: u32 = 8;
/// `opacity`.
pub const BK_IMG_LAYER_SET_OPACITY: u32 = 16;
/// `x` and `y` (pixel layers; ignored for other kinds).
pub const BK_IMG_LAYER_SET_OFFSET: u32 = 32;
/// `pass_through` (groups; ignored for other kinds).
pub const BK_IMG_LAYER_SET_PASS_THROUGH: u32 = 64;
/// Every field `bk_img_doc_layer_set_info` sets.
pub const BK_IMG_LAYER_SET_ALL: u32 = 127;

// ------------------------------------------------------------------ types

/// A layered document. Free with `bk_img_doc_free`.
#[allow(dead_code)]
pub struct BkImgDoc {
    _private: [u8; 0],
}

/// Draws documents, keeping the canvas tiles it drew. Free with `bk_img_renderer_free`.
#[allow(dead_code)]
pub struct BkImgRenderer {
    _private: [u8; 0],
}

/// A layer's settings (`bk_img_doc_layer_info`, `bk_img_doc_layer_set_info`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgLayerInfo {
    /// `BK_IMG_LAYER_*` (read only).
    pub kind: u32,
    /// Non-zero: drawn.
    pub visible: u8,
    /// Non-zero: locked (for editors; the document does not check it).
    pub locked: u8,
    /// Non-zero: clipped to the base below.
    pub clip: u8,
    /// Groups: non-zero draws the group straight onto what is below (ignored for other kinds).
    pub pass_through: u8,
    /// `BK_IMG_LAYER_BLEND_*`.
    pub blend: u32,
    /// From 0 to 1.
    pub opacity: f32,
    /// Pixel layers: the left edge on the canvas (ignored for other kinds).
    pub x: i32,
    /// Pixel layers: the top edge.
    pub y: i32,
    /// Pixel layers: the size of the pixels (read only; 0 for other kinds).
    pub width: u32,
    /// See `width`.
    pub height: u32,
    /// Groups: how many layers are in it (read only).
    pub children: usize,
    /// Non-zero when the layer has a mask (read only).
    pub has_mask: u8,
}

/// Where a new layer goes and its name (`bk_img_doc_add_pixels`, `_add_group`, `_add_adjustment`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgNewLayer {
    /// The group to add it to (0: the document's own stack).
    pub parent: u64,
    /// Its place in that stack: 0 is the bottom, the stack's length the top.
    pub index: usize,
    /// The name (UTF-8, `name_len` bytes; null with 0: no name).
    pub name: *const c_char,
    /// See `name`.
    pub name_len: usize,
}

/// Where a layer's mask is and how it applies (`bk_img_doc_layer_mask`, `bk_img_doc_layer_set_mask`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgLayerMask {
    /// The mask's left edge on the canvas.
    pub x: i32,
    /// Its top edge.
    pub y: i32,
    /// Non-zero: outside its rectangle the layer shows (zero: it is hidden there).
    pub reveal_outside: u8,
    /// Zero turns the mask off without removing it.
    pub enabled: u8,
}

/// How much a document's history keeps (`bk_img_doc_history_on`); the oldest steps go first.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgHistoryLimits {
    /// The most bytes the steps may keep (tiles the document no longer holds, and layer records).
    pub max_bytes: u64,
    /// The most steps kept, to undo and to redo.
    pub max_steps: usize,
}

/// Where a document's history stands (`bk_img_doc_history_info`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgHistoryInfo {
    /// Non-zero when the history is on.
    pub on: u8,
    /// Non-zero while a step is open.
    pub in_step: u8,
    /// Steps there are to undo (an open step not counted).
    pub undo_steps: usize,
    /// Steps there are to redo.
    pub redo_steps: usize,
    /// The bytes counted for the steps kept.
    pub bytes: u64,
    /// The limits.
    pub max_bytes: u64,
    /// See `max_bytes`.
    pub max_steps: usize,
    /// Steps dropped because each alone held more than `max_bytes`.
    pub oversize: u64,
}

/// Documents with their history (untracked until `bk_img_doc_history_on`).
pub(crate) static DOCS: Mutex<Option<Table<History>>> = Mutex::new(None);
pub(crate) static RENDERERS: Mutex<Option<Table<Renderer>>> = Mutex::new(None);

// ------------------------------------------------------------------ helpers

pub(crate) fn doc(h: *const BkImgDoc) -> Result<Document, i32> {
    let s = find(&DOCS, h as usize, "document")?;
    let d = lock(&s).document().clone();
    Ok(d)
}

/// A new handle for a document (its history off).
pub(crate) fn new_doc(d: Document) -> *mut BkImgDoc {
    add(&DOCS, History::untracked(d)) as *mut BkImgDoc
}

pub(crate) fn with_doc(h: *const BkImgDoc, f: impl FnOnce(&Document) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&DOCS, h as usize, "document")?;
        let d = lock(&s);
        f(d.document())
    })
}

/// Changes go through the history (which keeps no steps while it is off).
pub(crate) fn with_hist(h: *const BkImgDoc, f: impl FnOnce(&mut History) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&DOCS, h as usize, "document")?;
        let mut d = lock(&s);
        f(&mut d)
    })
}

fn depth_in(v: u32) -> Result<Depth, i32> {
    match v {
        crate::ffi_imaging::BK_IMG_DEPTH_U8 => Ok(Depth::U8),
        crate::ffi_imaging::BK_IMG_DEPTH_U16 => Ok(Depth::U16),
        d => Err(bad(format!("a document is BK_IMG_DEPTH_U8 or BK_IMG_DEPTH_U16 deep, not {d}"))),
    }
}

fn depth_num(d: Depth) -> u32 {
    match d {
        Depth::U16 => crate::ffi_imaging::BK_IMG_DEPTH_U16,
        _ => crate::ffi_imaging::BK_IMG_DEPTH_U8,
    }
}

fn parent_in(p: u64) -> Option<LayerId> {
    (p != 0).then(|| LayerId::from_u64(p))
}

fn blend_in(v: u32) -> Result<BlendMode, i32> {
    BlendMode::ALL.get(v as usize).copied().ok_or_else(|| bad(format!("unknown blend mode {v} (BK_IMG_LAYER_BLEND_*)")))
}

fn blend_num(b: BlendMode) -> u32 {
    BlendMode::ALL.iter().position(|&m| m == b).unwrap_or(0) as u32
}

fn layer_of(d: &Document, id: u64) -> Result<&Layer, i32> {
    d.layer(LayerId::from_u64(id)).ok_or_else(|| bad(format!("the document has no layer {id}")))
}

fn name_in(p: *const c_char, len: usize) -> Result<String, i32> {
    Ok(opt_text(p, len, "name")?.unwrap_or("").to_string())
}

fn step_in(p: *const c_char, len: usize) -> Result<Step, i32> {
    let t = opt_text(p, len, "step text")?.ok_or_else(|| bad("the step text is empty"))?;
    Step::from_text(t, &sources_only(), &mut Sources::default()).map_err(terr)
}

fn rect_in(p: *const BkImgRect, w: u32, h: u32) -> Result<Rect, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let Some(c) = (unsafe { p.as_ref() }) else {
        return Ok(Rect { x: 0, y: 0, w: w as i32, h: h as i32 });
    };
    let fits = |v: u32| v <= i32::MAX as u32;
    if !(fits(c.x) && fits(c.y) && fits(c.w) && fits(c.h)) {
        return Err(bad("rectangle is outside the canvas"));
    }
    Ok(Rect { x: c.x as i32, y: c.y as i32, w: c.w as i32, h: c.h as i32 })
}

pub(crate) fn add_layer(
    doc: *mut BkImgDoc,
    new: *const BkImgNewLayer,
    layer: impl FnOnce(String) -> Result<Layer, i32>,
    id: *mut u64,
) -> i32 {
    with_hist(doc, |d| {
        let o = out(id, "the new layer's id")?;
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let n = (unsafe { new.as_ref() }).copied().ok_or_else(|| fail(BK_ERR_NULL, "the new layer's place is null"))?;
        let l = layer(name_in(n.name, n.name_len)?)?;
        *o = d.insert(parent_in(n.parent), n.index, l).map_err(ierr)?.get();
        Ok(BK_OK)
    })
}

fn edit(doc: *mut BkImgDoc, id: u64, f: impl FnOnce(&mut Layer) -> Result<(), i32>) -> i32 {
    with_hist(doc, |d| {
        layer_of(d.document(), id)?;
        let mut err = None;
        d.edit(LayerId::from_u64(id), |l| err = f(l).err()).map_err(ierr)?;
        match err {
            Some(e) => Err(e),
            None => Ok(BK_OK),
        }
    })
}

fn new_render(r: Raster, raster: *mut *mut BkImgRaster) -> Result<i32, i32> {
    *out(raster, "the new raster")? = new_raster(r);
    Ok(BK_OK)
}

fn render_opts(control: *const BkControl) -> Result<RenderOptions, i32> {
    let (threads, cancel) = ctl(control)?;
    Ok(RenderOptions { threads, cancel })
}

// ------------------------------------------------------------------ documents

/// Makes an empty `w` x `h` document at `depth` (`BK_IMG_DEPTH_U8` or `BK_IMG_DEPTH_U16`). Free with
/// `bk_img_doc_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_new(w: u32, h: u32, depth: u32, out_doc: *mut *mut BkImgDoc) -> i32 {
    irun(|| {
        let o = out(out_doc, "the new document")?;
        let d = Document::new(w, h, depth_in(depth)?).map_err(ierr)?;
        *o = new_doc(d);
        Ok(BK_OK)
    })
}

/// Makes a copy of a document as it is now (cheap: its rasters share their tiles), with its history off. Free
/// with `bk_img_doc_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_clone(src: *const BkImgDoc, out_doc: *mut *mut BkImgDoc) -> i32 {
    irun(|| {
        let o = out(out_doc, "the new document")?;
        let d = self::doc(src)?;
        *o = new_doc(d);
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_free(doc: *mut BkImgDoc) -> i32 {
    if doc.is_null() {
        return BK_OK;
    }
    free_keep(&DOCS, doc as usize, "document")
}

/// How many document handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_doc_live_handles() -> usize {
    table(&DOCS, |t| t.len())
}

/// 1 when the two documents have the same size, depth, metadata and layers (ids included), 0 when not.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_equal(a: *const BkImgDoc, b: *const BkImgDoc) -> i32 {
    irun(|| {
        let (x, y) = (doc(a)?, doc(b)?);
        Ok(yes(x == y))
    })
}

/// The canvas size and depth (`BK_IMG_DEPTH_*`); null pointers are skipped.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_info(doc: *const BkImgDoc, w: *mut u32, h: *mut u32, depth: *mut u32) -> i32 {
    with_doc(doc, |d| {
        put(w, d.width());
        put(h, d.height());
        put(depth, depth_num(d.depth()));
        Ok(BK_OK)
    })
}

/// Changes the depth, converting every layer's pixels and masks.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_depth(doc: *mut BkImgDoc, depth: u32) -> i32 {
    with_hist(doc, |d| {
        d.set_depth(depth_in(depth)?).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// A copy of the document's metadata, as a new handle (free with `bk_img_meta_free`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_meta(doc: *const BkImgDoc, out_meta: *mut *mut BkImgMeta) -> i32 {
    with_doc(doc, |d| {
        *out(out_meta, "the new metadata")? = new_meta(d.meta().clone());
        Ok(BK_OK)
    })
}

/// Replaces the document's metadata with a copy of `meta` (null: empty metadata).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_meta(doc: *mut BkImgDoc, meta: *const BkImgMeta) -> i32 {
    irun(|| {
        let m = meta_or_default(meta)?;
        let s = find(&DOCS, doc as usize, "document")?;
        lock(&s).set_meta(m).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// How many layers are in the stack of `parent` (0: the document's own; else a group's id).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_count(doc: *const BkImgDoc, parent: u64, count: *mut usize) -> i32 {
    with_doc(doc, |d| {
        let o = out(count, "the count")?;
        *o = match parent_in(parent) {
            None => d.layers().len(),
            Some(p) => d.layer(p).ok_or_else(|| bad(format!("the document has no layer {parent}")))?.children().len(),
        };
        Ok(BK_OK)
    })
}

/// The id of layer `index` (0: the bottom) of the stack of `parent` (0: the document's own).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_at(doc: *const BkImgDoc, parent: u64, index: usize, id: *mut u64) -> i32 {
    with_doc(doc, |d| {
        let o = out(id, "the id")?;
        let s = match parent_in(parent) {
            None => d.layers(),
            Some(_) => layer_of(d, parent)?.children(),
        };
        let l = s.get(index).ok_or_else(|| bad(format!("the stack has {} layers: no layer {index}", s.len())))?;
        *o = l.id().get();
        Ok(BK_OK)
    })
}

/// Where a layer is: the group holding it (0: the document's own stack) and its index there.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_location(
    doc: *const BkImgDoc,
    id: u64,
    parent: *mut u64,
    index: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        let (p, i) = d.location(LayerId::from_u64(id)).ok_or_else(|| bad(format!("the document has no layer {id}")))?;
        put(parent, p.map_or(0, LayerId::get));
        put(index, i);
        Ok(BK_OK)
    })
}

/// Every layer's id, depth first (each stack bottom up, a group before the layers in it), into `(ids, cap)`;
/// `*count` is how many there are.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_ids(doc: *const BkImgDoc, ids: *mut u64, cap: usize, count: *mut usize) -> i32 {
    with_doc(doc, |d| {
        let v: Vec<u64> = d.ids().into_iter().map(LayerId::get).collect();
        list(&v, ids, cap, count)
    })
}

/// Adds a layer of pixels (a copy of `raster`, converted to the document's format) with its top-left pixel at
/// `(x, y)`, where and as `*new` says; `*id` is its id.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_add_pixels(
    doc: *mut BkImgDoc,
    new: *const BkImgNewLayer,
    raster: *const BkImgRaster,
    x: i32,
    y: i32,
    id: *mut u64,
) -> i32 {
    add_layer(doc, new, |name| Ok(Layer::pixels_at(&name, self::raster(raster)?, x, y)), id)
}

/// Adds an empty group (`pass_through` non-zero: drawn straight onto what is below).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_add_group(
    doc: *mut BkImgDoc,
    new: *const BkImgNewLayer,
    pass_through: u8,
    id: *mut u64,
) -> i32 {
    add_layer(
        doc,
        new,
        |name| {
            let mut l = Layer::group(&name);
            l.content = Content::Group { children: Vec::new(), pass_through: pass_through != 0 };
            Ok(l)
        },
        id,
    )
}

/// Adds an adjustment layer applying a colour adjustment step given as text (`{"hsl": {"hue": 30}}`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_add_adjustment(
    doc: *mut BkImgDoc,
    new: *const BkImgNewLayer,
    step: *const c_char,
    step_len: usize,
    id: *mut u64,
) -> i32 {
    add_layer(doc, new, |name| Ok(Layer::adjustment(&name, step_in(step, step_len)?)), id)
}

/// Removes a layer, with everything in it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_remove(doc: *mut BkImgDoc, id: u64) -> i32 {
    with_hist(doc, |d| {
        layer_of(d.document(), id)?;
        d.remove(LayerId::from_u64(id)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Moves a layer to `index` of the stack of `parent` (0: the document's own), counted once it has left its place.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_move(doc: *mut BkImgDoc, id: u64, parent: u64, index: usize) -> i32 {
    with_hist(doc, |d| {
        layer_of(d.document(), id)?;
        d.move_layer(LayerId::from_u64(id), parent_in(parent), index).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Adds a copy of a layer (everything in it with new ids) right above it; `*copy` is the copy's id.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_duplicate(doc: *mut BkImgDoc, id: u64, copy: *mut u64) -> i32 {
    with_hist(doc, |d| {
        let o = out(copy, "the copy's id")?;
        layer_of(d.document(), id)?;
        *o = d.duplicate(LayerId::from_u64(id)).map_err(ierr)?.get();
        Ok(BK_OK)
    })
}

/// A layer's settings.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_info(doc: *const BkImgDoc, id: u64, info: *mut BkImgLayerInfo) -> i32 {
    with_doc(doc, |d| {
        let o = out(info, "the layer info")?;
        let l = layer_of(d, id)?;
        let mut i = BkImgLayerInfo {
            visible: l.visible as u8,
            locked: l.locked as u8,
            clip: l.clip as u8,
            blend: blend_num(l.blend),
            opacity: l.opacity,
            has_mask: l.mask.is_some() as u8,
            ..BkImgLayerInfo::default()
        };
        match &l.content {
            Content::Pixels { raster, x, y } => {
                (i.kind, i.x, i.y, i.width, i.height) = (BK_IMG_LAYER_PIXELS, *x, *y, raster.width(), raster.height());
            }
            Content::Group { children, pass_through } => {
                (i.kind, i.children, i.pass_through) = (BK_IMG_LAYER_GROUP, children.len(), *pass_through as u8);
            }
            Content::Adjustment(_) => i.kind = BK_IMG_LAYER_ADJUSTMENT,
            Content::Text(t) => {
                let (w, h, x, y) = t.drawn().map_or((0, 0, 0, 0), |(r, x, y)| (r.width(), r.height(), x, y));
                (i.kind, i.x, i.y, i.width, i.height) = (BK_IMG_LAYER_TEXT, x, y, w, h);
            }
        }
        *o = i;
        Ok(BK_OK)
    })
}

/// Sets a layer's visibility, lock, clipping, blend mode and opacity, and the offset of a pixel layer or how a
/// group draws; the read-only fields are not used. Nothing changes when a value is out of range.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_set_info(doc: *mut BkImgDoc, id: u64, info: *const BkImgLayerInfo) -> i32 {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let Some(i) = (unsafe { info.as_ref() }).copied() else {
        return fail(BK_ERR_NULL, "the layer info is null");
    };
    edit(doc, id, |l| {
        l.blend = blend_in(i.blend)?;
        (l.visible, l.locked, l.clip, l.opacity) = (i.visible != 0, i.locked != 0, i.clip != 0, i.opacity);
        match &mut l.content {
            Content::Pixels { x, y, .. } => (*x, *y) = (i.x, i.y),
            Content::Group { pass_through, .. } => *pass_through = i.pass_through != 0,
            _ => {}
        }
        Ok(())
    })
}

/// Sets only the settings that `fields` names (`BK_IMG_LAYER_SET_*` bits) from `*info`, reading and writing the
/// layer under the document's lock, so calls from several threads changing different fields never lose one
/// (`bk_img_doc_layer_set_info` sets every field). Nothing changes when a named value is out of range or `fields`
/// has an unknown bit; `fields` 0 changes nothing (one history step either way, as `bk_img_doc_layer_set_info`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_update(
    doc: *mut BkImgDoc,
    id: u64,
    info: *const BkImgLayerInfo,
    fields: u32,
) -> i32 {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let Some(i) = (unsafe { info.as_ref() }).copied() else {
        return fail(BK_ERR_NULL, "the layer info is null");
    };
    if fields & !BK_IMG_LAYER_SET_ALL != 0 {
        return bad(format!("unknown layer fields {fields:#x} (BK_IMG_LAYER_SET_*)"));
    }
    let has = |bit: u32| fields & bit != 0;
    edit(doc, id, |l| {
        if has(BK_IMG_LAYER_SET_BLEND) {
            l.blend = blend_in(i.blend)?;
        }
        if has(BK_IMG_LAYER_SET_VISIBLE) {
            l.visible = i.visible != 0;
        }
        if has(BK_IMG_LAYER_SET_LOCKED) {
            l.locked = i.locked != 0;
        }
        if has(BK_IMG_LAYER_SET_CLIP) {
            l.clip = i.clip != 0;
        }
        if has(BK_IMG_LAYER_SET_OPACITY) {
            l.opacity = i.opacity;
        }
        match &mut l.content {
            Content::Pixels { x, y, .. } if has(BK_IMG_LAYER_SET_OFFSET) => (*x, *y) = (i.x, i.y),
            Content::Group { pass_through, .. } if has(BK_IMG_LAYER_SET_PASS_THROUGH) => {
                *pass_through = i.pass_through != 0
            }
            _ => {}
        }
        Ok(())
    })
}

/// The layer's name (UTF-8, not terminated) into `(buf, cap)`; `*len` is its full length.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_name(
    doc: *const BkImgDoc,
    id: u64,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        copy_out(layer_of(d, id)?.name.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Renames a layer (`len` 0: no name).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_set_name(
    doc: *mut BkImgDoc,
    id: u64,
    name: *const c_char,
    len: usize,
) -> i32 {
    edit(doc, id, |l| {
        l.name = name_in(name, len)?;
        Ok(())
    })
}

/// A copy of a pixel layer's raster, or of the pixels a text layer draws (its tiles shared), as a new handle.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_pixels(
    doc: *const BkImgDoc,
    id: u64,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    with_doc(doc, |d| match layer_of(d, id)?.content.placed() {
        Some((r, _, _)) => new_render(r.clone(), out_raster),
        None => Err(bad(format!("layer {id} holds no pixels"))),
    })
}

/// Replaces a pixel layer's raster with a copy of `raster` (converted to the document's format).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_set_pixels(doc: *mut BkImgDoc, id: u64, raster: *const BkImgRaster) -> i32 {
    irun(|| {
        let r = self::raster(raster)?;
        Ok(edit(doc, id, |l| match &mut l.content {
            Content::Pixels { raster, .. } => {
                *raster = r;
                Ok(())
            }
            _ => Err(bad(format!("layer {id} holds no pixels"))),
        }))
    })
}

/// Writes pixels in `format` into a rectangle of a pixel layer (in the layer's own coordinates; null: all of it),
/// as `bk_img_raster_write` does; only that part of the canvas is marked changed.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_write(
    doc: *mut BkImgDoc,
    id: u64,
    rect: *const BkImgRect,
    format: *const BkImgPixelFormat,
    data: *const u8,
    len: usize,
    stride: usize,
) -> i32 {
    with_hist(doc, |d| {
        let f = pixel_format(format)?;
        let (w, h) = match &layer_of(d.document(), id)?.content {
            Content::Pixels { raster, .. } => (raster.width(), raster.height()),
            _ => return Err(bad(format!("layer {id} holds no pixels"))),
        };
        let rc = rect_in(rect, w, h)?;
        let px = input(data, len, "pixel data")?;
        let stride = if stride == 0 { rc.w as usize * f.bytes_per_pixel() } else { stride };
        d.edit_pixels(LayerId::from_u64(id), rc, |r| r.write_rect(rc, f, px, stride)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// An adjustment layer's step as text (free with `bk_buffer_free`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_step(
    doc: *const BkImgDoc,
    id: u64,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| match &layer_of(d, id)?.content {
        Content::Adjustment(s) => {
            let t = s.to_text("".as_ref(), &Sources::default()).map_err(terr)?;
            let od = out(data, "the data")?;
            let ol = out(len, "the length")?;
            crate::ffi_handle::give_bytes(t.into_bytes(), od, ol);
            Ok(BK_OK)
        }
        _ => Err(bad(format!("layer {id} is not an adjustment"))),
    })
}

/// Replaces an adjustment layer's step (text, checked as `bk_img_doc_add_adjustment` checks it).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_set_step(
    doc: *mut BkImgDoc,
    id: u64,
    text: *const c_char,
    len: usize,
) -> i32 {
    irun(|| {
        let st = step_in(text, len)?;
        Ok(edit(doc, id, |l| match &mut l.content {
            Content::Adjustment(s) => {
                *s = st;
                Ok(())
            }
            _ => Err(bad(format!("layer {id} is not an adjustment"))),
        }))
    })
}

/// A layer's mask: where it is into `*mask`, and a copy of its raster as a new handle into `*out_raster` (null:
/// not wanted). Fails for a layer without a mask.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_mask(
    doc: *const BkImgDoc,
    id: u64,
    mask: *mut BkImgLayerMask,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    with_doc(doc, |d| {
        let m = layer_of(d, id)?.mask.as_ref().ok_or_else(|| bad(format!("layer {id} has no mask")))?;
        put(mask, BkImgLayerMask { x: m.x, y: m.y, reveal_outside: m.reveal_outside as u8, enabled: m.enabled as u8 });
        if !out_raster.is_null() {
            new_render(m.raster.clone(), out_raster)?;
        }
        Ok(BK_OK)
    })
}

/// Gives a layer a mask: a copy of `raster` (converted to grey at the document's depth) placed and applied as
/// `*mask` says (null: at the canvas origin, enabled, hiding the layer outside it).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_set_mask(
    doc: *mut BkImgDoc,
    id: u64,
    mask: *const BkImgLayerMask,
    raster: *const BkImgRaster,
) -> i32 {
    irun(|| {
        let r = self::raster(raster)?;
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let m = (unsafe { mask.as_ref() }).copied().unwrap_or(BkImgLayerMask { enabled: 1, ..Default::default() });
        Ok(edit(doc, id, |l| {
            l.mask = Some(LayerMask {
                raster: r,
                x: m.x,
                y: m.y,
                reveal_outside: m.reveal_outside != 0,
                enabled: m.enabled != 0,
            });
            Ok(())
        }))
    })
}

/// Removes a layer's mask (a layer without one is left as it is).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_remove_mask(doc: *mut BkImgDoc, id: u64) -> i32 {
    edit(doc, id, |l| {
        l.mask = None;
        Ok(())
    })
}

/// Draws a rectangle of the canvas (null: all of it) into a new raster in the document's format (sRGB RGBA at its
/// depth); the control's threads and cancel flag apply.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_render(
    doc: *const BkImgDoc,
    rect: *const BkImgRect,
    control: *const BkControl,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let d = self::doc(doc)?;
        let o = render_opts(control)?;
        let rc = rect_in(rect, d.width(), d.height())?;
        new_render(d.render(rc, &o).map_err(ierr)?, out_raster)
    })
}

/// Draws the whole canvas (`bk_img_doc_render` with a null rectangle).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_flatten(
    doc: *const BkImgDoc,
    control: *const BkControl,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    unsafe { bk_img_doc_render(doc, std::ptr::null(), control, out_raster) }
}

/// The stamp of the document's latest change (a number from a counter of the whole process).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_stamp(doc: *const BkImgDoc, stamp: *mut u64) -> i32 {
    with_doc(doc, |d| {
        *out(stamp, "the stamp")? = d.stamp();
        Ok(BK_OK)
    })
}

/// The canvas tiles (256 pixels square, cut to the canvas) changed after the change of stamp `since`, into
/// `(rects, cap)`; `*count` is how many there are.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_changed_since(
    doc: *const BkImgDoc,
    since: u64,
    rects: *mut BkImgRect,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        let v: Vec<BkImgRect> = d
            .changed_since(since)
            .into_iter()
            .map(|r| BkImgRect { x: r.x as u32, y: r.y as u32, w: r.w as u32, h: r.h as u32 })
            .collect();
        list(&v, rects, cap, count)
    })
}

/// Writes grey values in `format` into a rectangle of a layer's mask (in the mask's own coordinates; null: all of
/// it), as `bk_img_raster_write` does; only that part of the canvas is marked changed. Fails for a layer without a
/// mask.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_layer_write_mask(
    doc: *mut BkImgDoc,
    id: u64,
    rect: *const BkImgRect,
    format: *const BkImgPixelFormat,
    data: *const u8,
    len: usize,
    stride: usize,
) -> i32 {
    with_hist(doc, |d| {
        let f = pixel_format(format)?;
        let m = layer_of(d.document(), id)?.mask.as_ref().ok_or_else(|| bad(format!("layer {id} has no mask")))?;
        let rc = rect_in(rect, m.raster.width(), m.raster.height())?;
        let px = input(data, len, "mask data")?;
        let stride = if stride == 0 { rc.w as usize * f.bytes_per_pixel() } else { stride };
        d.edit_mask(LayerId::from_u64(id), rc, |r| r.write_rect(rc, f, px, stride)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ history

/// Turns the document's history on with these limits (null: 1 GiB and 100 steps); when it is on already, only
/// the limits change (the oldest steps are dropped until they hold). Every change through `bk_img_doc_*` is then
/// a step of its own, or part of the step `bk_img_doc_step_begin` opened.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_history_on(doc: *mut BkImgDoc, limits: *const BkImgHistoryLimits) -> i32 {
    with_hist(doc, |d| {
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let l = (unsafe { limits.as_ref() })
            .map_or_else(HistoryLimits::default, |l| HistoryLimits { max_bytes: l.max_bytes, max_steps: l.max_steps });
        d.track(l);
        Ok(BK_OK)
    })
}

/// Turns the history off, dropping every step (an open step is closed; its changes stay).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_history_off(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |d| {
        d.untrack();
        Ok(BK_OK)
    })
}

/// Where the history stands.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_history_info(doc: *const BkImgDoc, info: *mut BkImgHistoryInfo) -> i32 {
    with_hist(doc, |d| {
        let o = out(info, "the history info")?;
        let l = d.limits();
        *o = BkImgHistoryInfo {
            on: d.tracking() as u8,
            in_step: d.in_step() as u8,
            undo_steps: d.undo_count(),
            redo_steps: d.redo_count(),
            bytes: d.bytes(),
            max_bytes: l.max_bytes,
            max_steps: l.max_steps,
            oversize: d.oversize(),
        };
        Ok(BK_OK)
    })
}

/// Step `index` of the history, in the order the steps were made: the `undo_steps` to undo first (oldest first),
/// then those to redo (the next first). Its name (UTF-8, not terminated) into `(name, cap)` with `*len` its full
/// length, and its bytes into `*bytes` (null pointers are skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_history_step(
    doc: *const BkImgDoc,
    index: usize,
    name: *mut u8,
    cap: usize,
    len: *mut usize,
    bytes: *mut u64,
) -> i32 {
    with_hist(doc, |d| {
        let steps = d.steps();
        let s =
            steps.get(index).ok_or_else(|| bad(format!("the history has {} steps: no step {index}", steps.len())))?;
        copy_out(s.name.as_bytes(), name, cap, len);
        put(bytes, s.bytes);
        Ok(BK_OK)
    })
}

/// Drops every step to undo and redo (an open step stays open).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_history_clear(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |d| {
        d.clear();
        Ok(BK_OK)
    })
}

/// Ends the open step if there is one, then undoes the newest step: 1 when it did, 0 when there was none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_undo(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |d| Ok(yes(d.undo().map_err(ierr)?)))
}

/// Redoes the step undone last: 1 when it did, 0 when there was none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_redo(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |d| Ok(yes(d.redo().map_err(ierr)?)))
}

/// Opens a step named `name` (UTF-8, `len` bytes): the changes until `bk_img_doc_step_end` go into it (inside an
/// open step, only one more end is expected). With a merge key (`merge`, `merge_len` bytes; null with 0: none),
/// the newest step is continued when it has the same key and nothing is left to redo.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_step_begin(
    doc: *mut BkImgDoc,
    name: *const c_char,
    len: usize,
    merge: *const c_char,
    merge_len: usize,
) -> i32 {
    with_hist(doc, |d| {
        let n = name_in(name, len)?;
        match opt_text(merge, merge_len, "merge key")? {
            Some(k) => d.begin_merging(&n, k),
            None => d.begin(&n),
        }
        Ok(BK_OK)
    })
}

/// Ends the open step (one end per begin). Fails when no step is open.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_step_end(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |d| {
        d.end().map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Undoes the changes of the open step and closes it. Fails when no step is open.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_step_cancel(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |d| {
        d.cancel().map_err(ierr)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ renderers

/// Makes a renderer holding no tiles. Free with `bk_img_renderer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_renderer_new(out_renderer: *mut *mut BkImgRenderer) -> i32 {
    irun(|| {
        *out(out_renderer, "the new renderer")? = add(&RENDERERS, Renderer::new()) as *mut BkImgRenderer;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_renderer_free(renderer: *mut BkImgRenderer) -> i32 {
    if renderer.is_null() {
        return BK_OK;
    }
    free_keep(&RENDERERS, renderer as usize, "renderer")
}

/// How many renderer handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_renderer_live_handles() -> usize {
    table(&RENDERERS, |t| t.len())
}

/// Draws a rectangle of a document's canvas (null: all of it) as `bk_img_doc_render` does, redrawing only the
/// tiles that changed since the renderer last drew them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_renderer_render(
    renderer: *mut BkImgRenderer,
    doc: *const BkImgDoc,
    rect: *const BkImgRect,
    control: *const BkControl,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let d = self::doc(doc)?;
        let o = render_opts(control)?;
        let rc = rect_in(rect, d.width(), d.height())?;
        let s = find(&RENDERERS, renderer as usize, "renderer")?;
        let r = lock(&s).render(&d, rc, &o).map_err(ierr)?;
        new_render(r, out_raster)
    })
}

/// Forgets every tile the renderer kept.
#[no_mangle]
pub unsafe extern "C" fn bk_img_renderer_clear(renderer: *mut BkImgRenderer) -> i32 {
    irun(|| {
        let s = find(&RENDERERS, renderer as usize, "renderer")?;
        lock(&s).clear();
        Ok(BK_OK)
    })
}

/// How many canvas tiles the renderer has drawn in all, and how many it keeps (null pointers are skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_img_renderer_stats(
    renderer: *const BkImgRenderer,
    drawn: *mut u64,
    kept: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&RENDERERS, renderer as usize, "renderer")?;
        let r = lock(&s);
        put(drawn, r.tiles_drawn());
        put(kept, r.tiles_kept());
        Ok(BK_OK)
    })
}

//! The C API for selections (`bk_img_doc_select*`, 0.34): the selection a document holds, made from shapes,
//! the magic wand, a colour range, a layer's alpha or mask or a mask given, and changed (inverted, grown,
//! shrunk, feathered, bordered); each change is a step of the document's history when it is on. The wand's and
//! colour range's settings are given as text (`{"tolerance": 40, "contiguous": false, "layer": 3}`), as a
//! session script writes them.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, out};
use crate::ffi_imaging::{bad, ierr, input, new_raster, opt_text, raster, terr, BkImgRaster};
use crate::ffi_imaging_doc::{with_hist, BkImgDoc};
use crate::imaging::batch::text_edit::{range_from_text, wand_from_text};
use crate::imaging::doc::{Combine, History, LayerId, LayerSource, SelectOp};
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;

/// How a new selection meets the one there is: it replaces it.
pub const BK_IMG_SELECT_REPLACE: u32 = 0;
/// Selected where either is (the larger value).
pub const BK_IMG_SELECT_ADD: u32 = 1;
/// The old one with the new one taken out (old times one minus new).
pub const BK_IMG_SELECT_SUBTRACT: u32 = 2;
/// Selected where both are (the smaller value).
pub const BK_IMG_SELECT_INTERSECT: u32 = 3;

/// What `bk_img_doc_select_from_layer` reads: a pixel layer's alpha.
pub const BK_IMG_SELECT_FROM_ALPHA: u32 = 0;
/// The layer's mask.
pub const BK_IMG_SELECT_FROM_MASK: u32 = 1;

fn combine_in(v: u32) -> Result<Combine, i32> {
    Ok(match v {
        BK_IMG_SELECT_REPLACE => Combine::Replace,
        BK_IMG_SELECT_ADD => Combine::Add,
        BK_IMG_SELECT_SUBTRACT => Combine::Subtract,
        BK_IMG_SELECT_INTERSECT => Combine::Intersect,
        _ => return Err(bad(format!("unknown combine {v} (BK_IMG_SELECT_*)"))),
    })
}

fn select(doc: *mut BkImgDoc, f: impl FnOnce(&History) -> Result<(SelectOp, Combine), i32>) -> i32 {
    with_hist(doc, |h| {
        let (op, c) = f(h)?;
        h.select(op, c).map_err(ierr)?;
        Ok(BK_OK)
    })
}

fn points_in(p: *const f32, count: usize) -> Result<Vec<[f32; 2]>, i32> {
    let n = count.checked_mul(8).ok_or_else(|| bad("too many points"))?;
    if count > 0 && p.is_null() {
        return Err(fail(BK_ERR_NULL, "the points are null"));
    }
    let b = input(p as *const u8, n, "points")?;
    Ok(b.as_chunks::<8>()
        .0
        .iter()
        .map(|c| [f32::from_ne_bytes([c[0], c[1], c[2], c[3]]), f32::from_ne_bytes([c[4], c[5], c[6], c[7]])])
        .collect())
}

/// A copy of the selection as a new grey raster handle at the document's depth into `*out_raster`, or null when
/// nothing is selected.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_selection(doc: *const BkImgDoc, out_raster: *mut *mut BkImgRaster) -> i32 {
    with_hist(doc as *mut BkImgDoc, |h| {
        let o = out(out_raster, "the selection")?;
        *o = match h.document().selection() {
            Some(s) => new_raster(s.clone()),
            None => std::ptr::null_mut(),
        };
        Ok(BK_OK)
    })
}

/// The stamp of the selection's latest change into `*stamp` (a change of the selection marks no canvas tiles).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_selection_stamp(doc: *const BkImgDoc, stamp: *mut u64) -> i32 {
    with_hist(doc as *mut BkImgDoc, |h| {
        *out(stamp, "the stamp")? = h.document().selection_stamp();
        Ok(BK_OK)
    })
}

/// Sets the selection to a canvas-sized mask (converted to grey at the document's depth), met with the one there
/// is by `combine` (`BK_IMG_SELECT_*`); a null `mask` deselects.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_selection(doc: *mut BkImgDoc, mask: *const BkImgRaster, combine: u32) -> i32 {
    select(doc, |_| {
        let c = combine_in(combine)?;
        if mask.is_null() {
            return Ok((SelectOp::None, Combine::Replace));
        }
        Ok((SelectOp::Set(Some(raster(mask)?)), c))
    })
}

/// Selects the rectangle `(x, y, w, h)` (canvas pixels, any fraction), antialiased (`antialias` not 0: edges
/// by covered area) or not (by pixel centre).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_rect(
    doc: *mut BkImgDoc,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    combine: u32,
    antialias: u8,
) -> i32 {
    select(doc, |_| Ok((SelectOp::Rect { x, y, w, h, antialias: antialias != 0 }, combine_in(combine)?)))
}

/// Selects the ellipse filling the rectangle `(x, y, w, h)`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_ellipse(
    doc: *mut BkImgDoc,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    combine: u32,
    antialias: u8,
) -> i32 {
    select(doc, |_| Ok((SelectOp::Ellipse { x, y, w, h, antialias: antialias != 0 }, combine_in(combine)?)))
}

/// Selects the closed polygon through `count` points (`points` holds `x, y` pairs, `2 * count` floats; the
/// nonzero rule).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_polygon(
    doc: *mut BkImgDoc,
    points: *const f32,
    count: usize,
    combine: u32,
    antialias: u8,
) -> i32 {
    select(doc, |_| {
        Ok((SelectOp::Polygon { points: points_in(points, count)?, antialias: antialias != 0 }, combine_in(combine)?))
    })
}

/// The lasso: `bk_img_doc_select_polygon` through the points drawn, as a step named "lasso".
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_lasso(
    doc: *mut BkImgDoc,
    points: *const f32,
    count: usize,
    combine: u32,
    antialias: u8,
) -> i32 {
    select(doc, |_| {
        Ok((SelectOp::Lasso { points: points_in(points, count)?, antialias: antialias != 0 }, combine_in(combine)?))
    })
}

/// The magic wand at canvas pixel `(x, y)`; `options` (UTF-8, `len` bytes; empty for the defaults) holds
/// `tolerance` (0 to 255 in 8-bit units, default 32), `contiguous` (default true), `diagonal` (default false)
/// and `layer` (the pixel layer read; 0 or left out: the merged image).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_wand(
    doc: *mut BkImgDoc,
    x: i32,
    y: i32,
    options: *const c_char,
    len: usize,
    combine: u32,
) -> i32 {
    select(doc, |_| {
        let t = opt_text(options, len, "wand options")?.unwrap_or("{}");
        Ok((SelectOp::Wand(wand_from_text(t, x, y).map_err(terr)?), combine_in(combine)?))
    })
}

/// Selects a colour range: `options` holds `color` (straight RGBA from 0 to 1, required), `tolerance` (0 to 255,
/// default 32), `softness` (0 to 255, default 0) and `layer` (as for the wand).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_color_range(
    doc: *mut BkImgDoc,
    options: *const c_char,
    len: usize,
    combine: u32,
) -> i32 {
    select(doc, |_| {
        let t = opt_text(options, len, "colour range options")?.ok_or_else(|| bad("the colour range needs a color"))?;
        Ok((SelectOp::ColorRange(range_from_text(t).map_err(terr)?), combine_in(combine)?))
    })
}

/// Selects a layer's alpha (`BK_IMG_SELECT_FROM_ALPHA`, pixel layers) or mask (`BK_IMG_SELECT_FROM_MASK`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_from_layer(doc: *mut BkImgDoc, id: u64, source: u32, combine: u32) -> i32 {
    select(doc, |_| {
        let source = match source {
            BK_IMG_SELECT_FROM_ALPHA => LayerSource::Alpha,
            BK_IMG_SELECT_FROM_MASK => LayerSource::Mask,
            s => return Err(bad(format!("unknown layer source {s} (BK_IMG_SELECT_FROM_*)"))),
        };
        Ok((SelectOp::FromLayer { id: LayerId::from_u64(id), source }, combine_in(combine)?))
    })
}

/// Selects everything.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_all(doc: *mut BkImgDoc) -> i32 {
    select(doc, |_| Ok((SelectOp::All, Combine::Replace)))
}

/// Deselects (no selection: tools work on the whole canvas).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_none(doc: *mut BkImgDoc) -> i32 {
    select(doc, |_| Ok((SelectOp::None, Combine::Replace)))
}

/// Inverts the selection (with none, selects everything).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_invert(doc: *mut BkImgDoc) -> i32 {
    select(doc, |_| Ok((SelectOp::Invert, Combine::Replace)))
}

/// Grows the selection by `radius` pixels (0 to 500).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_grow(doc: *mut BkImgDoc, radius: u32) -> i32 {
    select(doc, |_| Ok((SelectOp::Grow(radius), Combine::Replace)))
}

/// Shrinks the selection by `radius` pixels (0 to 500; the canvas's edge does not wear it away).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_shrink(doc: *mut BkImgDoc, radius: u32) -> i32 {
    select(doc, |_| Ok((SelectOp::Shrink(radius), Combine::Replace)))
}

/// Feathers the selection: a Gaussian blur of standard deviation `radius / 2` (`radius` 0 to 1000).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_feather(doc: *mut BkImgDoc, radius: f32) -> i32 {
    select(doc, |_| Ok((SelectOp::Feather(radius), Combine::Replace)))
}

/// Makes the selection a band `width` pixels wide along its edges (1 to 200).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_border(doc: *mut BkImgDoc, width: u32) -> i32 {
    select(doc, |_| Ok((SelectOp::Border(width), Combine::Replace)))
}

/// Sets a layer's mask to the selection (canvas-sized at the origin); fails when nothing is selected or the layer
/// is locked.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_selection_to_mask(doc: *mut BkImgDoc, id: u64) -> i32 {
    with_hist(doc, |h| {
        h.selection_to_mask(LayerId::from_u64(id)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Replaces a pixel layer's alpha with the selection, its colour kept; fails when nothing is selected or the
/// layer is locked.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_selection_to_alpha(doc: *mut BkImgDoc, id: u64) -> i32 {
    with_hist(doc, |h| {
        h.selection_to_alpha(LayerId::from_u64(id)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Sets how many threads the selection and painting tools use (0, the default: one per core); results never
/// depend on it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_threads(doc: *mut BkImgDoc, threads: u32) -> i32 {
    with_hist(doc, |h| {
        h.set_threads(threads as usize);
        Ok(BK_OK)
    })
}

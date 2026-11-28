//! The C API for painting (`bk_img_doc_stroke*`, `bk_img_doc_pick`, 0.34 2c1; `bk_img_doc_fill`,
//! `bk_img_doc_gradient`, `bk_img_doc_shape`, 2c2): brush, eraser and clone stamp strokes, given whole or live
//! (begun, added to point by point, ended or cancelled), colour picking, bucket fills, gradients and shapes. Each
//! change is a step of the document's history when it is on. Settings are given as text
//! (`{"tool": "brush", "color": [1, 0, 0, 1], "brush": {"size": 12, "hardness": 0.8}}`), as a session script
//! writes them; a stroke's points as `x, y, pressure` triples of floats, a shape's as `x, y` pairs.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{out, yes};
use crate::ffi_imaging::{bad, ierr, input, opt_text, raster, terr, BkImgRaster};
use crate::ffi_imaging_doc::{with_hist, BkImgDoc};
use crate::imaging::batch::text_edit::{
    fill_from_text, gradient_from_text, pick_from_text, shape_from_text, stroke_from_text, StrokeSet,
};
use crate::imaging::doc::{Command, LayerId, ShapeKind, Stroke, StrokePoint, Tip};
use crate::BK_OK;
use std::os::raw::c_char;

fn points_in(p: *const f32, count: usize) -> Result<Vec<StrokePoint>, i32> {
    let n = count.checked_mul(12).ok_or_else(|| bad("too many points"))?;
    let b = input(p as *const u8, n, "points")?;
    let f = |c: &[u8]| f32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
    Ok(b.as_chunks::<12>()
        .0
        .iter()
        .map(|c| StrokePoint::with_pressure(f(&c[0..4]), f(&c[4..8]), f(&c[8..12])))
        .collect())
}

fn settings(options: *const c_char, len: usize, tip: *const BkImgRaster) -> Result<StrokeSet, i32> {
    let t = opt_text(options, len, "stroke options")?.unwrap_or("{}");
    let mut s = stroke_from_text(t).map_err(terr)?;
    if !tip.is_null() {
        s.brush.tip = Tip::Image(raster(tip)?);
    }
    Ok(s)
}

/// Paints a whole stroke on layer `id`: `count` points at `points` (`x, y, pressure` triples of floats;
/// pressure 0 to 1). `options` (UTF-8, `len` bytes; empty for the defaults) holds `mask` (paint the layer's mask,
/// default false), `tool` (`brush`, the default; `eraser`; `clone`), the brush's `color` (straight RGBA 0 to 1,
/// default opaque black) and `blend` (a blend mode's name), the clone's `layer` (the pixel layer read; 0 or left
/// out: the merged image), `dx`, `dy` (the offset to the source) and `blend`, and `brush`: `size` (0 to 4096,
/// default 10), `hardness`, `opacity`, `flow` (0 to 1, default 1), `spacing` (0.01 to 10, default 0.25),
/// `size_pressure` and `opacity_pressure` (0 to 1, default 0). `tip` is an image tip (its alpha, else its grey),
/// or null for a round one. Fails for a locked layer, a layer without pixels (or mask) and bad values; a stroke
/// that changes nothing makes no step.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_stroke(
    doc: *mut BkImgDoc,
    id: u64,
    options: *const c_char,
    len: usize,
    tip: *const BkImgRaster,
    points: *const f32,
    count: usize,
) -> i32 {
    with_hist(doc, |h| {
        let StrokeSet { mask, tool, brush } = settings(options, len, tip)?;
        let mut s = Stroke::new(LayerId::from_u64(id), tool, brush, points_in(points, count)?);
        s.mask = mask;
        h.stroke(s).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Starts a live stroke on layer `id` with the settings of `bk_img_doc_stroke`: points come with
/// `bk_img_doc_stroke_add` (each call painting at once) and `bk_img_doc_stroke_end` makes it one step, as one
/// `bk_img_doc_stroke` call with every point would. While a stroke is live every other change fails.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_stroke_begin(
    doc: *mut BkImgDoc,
    id: u64,
    options: *const c_char,
    len: usize,
    tip: *const BkImgRaster,
) -> i32 {
    with_hist(doc, |h| {
        let StrokeSet { mask, tool, brush } = settings(options, len, tip)?;
        h.stroke_begin(LayerId::from_u64(id), mask, tool, brush).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Adds `count` points (`x, y, pressure` triples) to the live stroke and paints them; a failure (bad points, a
/// stroke past its limits) changes nothing and the stroke stays live.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_stroke_add(doc: *mut BkImgDoc, points: *const f32, count: usize) -> i32 {
    with_hist(doc, |h| {
        let p = points_in(points, count)?;
        h.stroke_add(&p).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Ends the live stroke: one step (none when it changed nothing).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_stroke_end(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |h| {
        h.stroke_end().map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Ends the live stroke leaving the layer as it was before it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_stroke_cancel(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |h| {
        h.stroke_cancel().map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// 1 while a stroke is live, 0 when not.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_stroke_active(doc: *const BkImgDoc) -> i32 {
    with_hist(doc as *mut BkImgDoc, |h| Ok(yes(h.stroke_active())))
}

/// The colour at canvas pixel `(x, y)` into `rgba` (four floats, straight RGBA 0 to 1). `options` holds `radius`
/// (0, the default: the pixel; up to 500: the mean of the square of side `2 * radius + 1`, weighted by alpha)
/// and `layer` (a pixel layer's own pixels; 0 or left out: the merged image). Fails outside the canvas.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_pick(
    doc: *const BkImgDoc,
    x: i32,
    y: i32,
    options: *const c_char,
    len: usize,
    rgba: *mut f32,
) -> i32 {
    with_hist(doc as *mut BkImgDoc, |h| {
        let o = out(rgba, "the colour")?;
        let t = opt_text(options, len, "pick options")?.unwrap_or("{}");
        let (radius, sample) = pick_from_text(t).map_err(terr)?;
        let c = h.document().pick(x, y, radius, sample).map_err(ierr)?;
        let p = o as *mut f32;
        for (i, v) in c.iter().enumerate() {
            *p.add(i) = *v;
        }
        Ok(BK_OK)
    })
}

/// Fills from canvas pixel `(x, y)` on layer `id`: the pixels whose colour is within the tolerance of its colour,
/// joined to it or anywhere, painted with a colour. `options` holds `mask` (fill the layer's mask), `color`
/// (straight RGBA 0 to 1, default opaque black), `tolerance` (0 to 255 in 8-bit units, default 32),
/// `contiguous` (default true), `diagonal` (default false), `sample` (`target`, the default: the layer's own
/// pixels or mask; `merged`; `layer` with `layer` a pixel layer's id), `opacity` (0 to 1) and `blend`. A fill that
/// changes nothing makes no step.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_fill(
    doc: *mut BkImgDoc,
    id: u64,
    x: i32,
    y: i32,
    options: *const c_char,
    len: usize,
) -> i32 {
    with_hist(doc, |h| {
        let t = opt_text(options, len, "fill options")?.unwrap_or("{}");
        let f = fill_from_text(t, LayerId::from_u64(id), x, y).map_err(terr)?;
        h.apply(Command::Fill(f)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Paints a gradient on layer `id` under the selection: `options` holds `mask`, `kind` (`linear`, the default;
/// `radial`), `start` and `end` (`[x, y]`, required), `stops` (`[[position, [r, g, b, a]], ...]`, 1 to 256,
/// positions 0 to 1 in order, required), `spread` (`pad`, the default; `repeat`; `reflect`), `opacity` and
/// `blend`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_gradient(doc: *mut BkImgDoc, id: u64, options: *const c_char, len: usize) -> i32 {
    with_hist(doc, |h| {
        let t = opt_text(options, len, "gradient options")?.ok_or_else(|| bad("a gradient needs its options"))?;
        let g = gradient_from_text(t, LayerId::from_u64(id)).map_err(terr)?;
        h.apply(Command::Gradient(g)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Draws a shape on layer `id`, filled and stroked by the in-house rasterizer: `options` holds `mask`, `shape`
/// (`rect` or `ellipse` with `x`, `y`, `w`, `h`; `polygon` or `line`, whose `count` points come at `points` as
/// `x, y` float pairs), `fill` and `stroke` (colours; left out: none; a line is not filled), `width` (0 to 4096,
/// default 1), `join` (`miter`, the default, with `miter_limit` 1 to 100, default 4; `round`; `bevel`), `cap`
/// (`butt`, the default; `round`; `square`), `antialias` (default true), `opacity` and `blend`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_shape(
    doc: *mut BkImgDoc,
    id: u64,
    options: *const c_char,
    len: usize,
    points: *const f32,
    count: usize,
) -> i32 {
    with_hist(doc, |h| {
        let t = opt_text(options, len, "shape options")?.ok_or_else(|| bad("a shape needs its options"))?;
        let n = count.checked_mul(8).ok_or_else(|| bad("too many points"))?;
        let b = input(points as *const u8, n, "points")?;
        let f = |c: &[u8]| f32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
        let pts: Vec<[f32; 2]> = b.as_chunks::<8>().0.iter().map(|c| [f(&c[0..4]), f(&c[4..8])]).collect();
        let s = shape_from_text(t, LayerId::from_u64(id), Some(pts)).map_err(terr)?;
        if count > 0 && matches!(s.kind, ShapeKind::Rect { .. } | ShapeKind::Ellipse { .. }) {
            return Err(bad("a rectangle or an ellipse takes no points"));
        }
        h.apply(Command::Shape(s)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

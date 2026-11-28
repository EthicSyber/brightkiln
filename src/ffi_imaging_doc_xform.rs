//! The C API for projective maps and layer transforms (0.34 2d2): `bk_img_projective_*` build and use the nine
//! numbers of a map (`a, b, c, d, e, f, g, h, i`, row by row: x' = (a·x + b·y + c) / w, y' = (d·x + e·y + f) / w,
//! w = g·x + h·y + i); `bk_img_doc_translate`, `_transform`, `_orient_layer`, `_move_selected`,
//! `_transform_selected`, `_select_translate` and `_select_transform` move and map layers, the selection's
//! contents and the selection, each a step of the document's history when it is on. Settings are given as text
//! (`{"sampler": "bilinear", "parts": "mask"}`), as a session script writes them. Images are mapped through a
//! projective map with the `project` step (`bk_img_apply`).
#![allow(clippy::missing_safety_doc)]

use crate::ffi_imaging::{bad, ierr, input, irun, opt_text, output, terr};
use crate::ffi_imaging_doc::{with_doc, with_hist, BkImgDoc};
use crate::imaging::batch::text_edit::{xform_from_text, XformSet};
use crate::imaging::doc::{Combine, LayerId, SelectOp};
use crate::imaging::resample::{Affine, Projective};
use crate::imaging::Orientation;
use crate::BK_OK;
use std::os::raw::c_char;

/// `n` doubles at `p`.
fn doubles<const N: usize>(p: *const f64, what: &str) -> Result<[f64; N], i32> {
    let b = input(p as *const u8, N * 8, what)?;
    let mut v = [0.0; N];
    for (o, c) in v.iter_mut().zip(b.as_chunks::<8>().0) {
        *o = f64::from_ne_bytes(*c);
    }
    Ok(v)
}

/// Writes `v` to `n` doubles at `p`.
fn put<const N: usize>(p: *mut f64, v: [f64; N], what: &str) -> Result<(), i32> {
    let o = output(p as *mut u8, N * 8, what)?;
    for (d, x) in o.as_chunks_mut::<8>().0.iter_mut().zip(v) {
        *d = x.to_ne_bytes();
    }
    Ok(())
}

fn map_in(m: *const f64) -> Result<Projective, i32> {
    let [a, b, c, d, e, f, g, h, i] = doubles::<9>(m, "map")?;
    Ok(Projective { a, b, c, d, e, f, g, h, i })
}

fn map_out(p: *mut f64, m: &Projective) -> Result<(), i32> {
    put(p, [m.a, m.b, m.c, m.d, m.e, m.f, m.g, m.h, m.i], "result")
}

fn settings(options: *const c_char, len: usize) -> Result<XformSet, i32> {
    match opt_text(options, len, "transform options")? {
        Some(t) => xform_from_text(t).map_err(terr),
        None => Ok(XformSet::default()),
    }
}

fn orientation(v: u32) -> Result<Orientation, i32> {
    u16::try_from(v)
        .ok()
        .and_then(Orientation::from_exif)
        .ok_or_else(|| bad(format!("an orientation is 1 to 8, not {v}")))
}

/// The map of the affine `[a, b, c, d, e, f]` (x' = a·x + b·y + c, y' = d·x + e·y + f) into `out[9]`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_projective_from_affine(affine: *const f64, out: *mut f64) -> i32 {
    irun(|| {
        let [a, b, c, d, e, f] = doubles::<6>(affine, "affine map")?;
        map_out(out, &Projective::from(Affine { a, b, c, d, e, f }))?;
        Ok(BK_OK)
    })
}

/// The map taking the rectangle `rect[4]` (`x, y, w, h`) onto the quad `corners[8]` (`x, y` of the corners the
/// rectangle's top-left, top-right, bottom-right and bottom-left go to) into `out[9]`; affine exactly when the quad
/// is a parallelogram. Fails for a rectangle without area, numbers that are not finite, three corners on a line
/// and quads that fold over.
#[no_mangle]
pub unsafe extern "C" fn bk_img_projective_quad(rect: *const f64, corners: *const f64, out: *mut f64) -> i32 {
    irun(|| {
        let r = doubles::<4>(rect, "rectangle")?;
        let c = doubles::<8>(corners, "corners")?;
        let to = [[c[0], c[1]], [c[2], c[3]], [c[4], c[5]], [c[6], c[7]]];
        map_out(out, &Projective::quad(r, to).map_err(ierr)?)?;
        Ok(BK_OK)
    })
}

/// The map `first` followed by `next` into `out[9]` (which may be either of them).
#[no_mangle]
pub unsafe extern "C" fn bk_img_projective_then(first: *const f64, next: *const f64, out: *mut f64) -> i32 {
    irun(|| {
        let m = map_in(first)?.then(&map_in(next)?);
        map_out(out, &m)?;
        Ok(BK_OK)
    })
}

/// The map undoing `map` into `out[9]` (which may be `map`); fails for a singular or non-finite map.
#[no_mangle]
pub unsafe extern "C" fn bk_img_projective_inverse(map: *const f64, out: *mut f64) -> i32 {
    irun(|| {
        let m = map_in(map)?.inverse().ok_or_else(|| bad("the map is singular or not finite"))?;
        map_out(out, &m)?;
        Ok(BK_OK)
    })
}

/// Where `map` takes the point `(x, y)`, into `out[2]`; fails behind the horizon (w ≤ 0).
#[no_mangle]
pub unsafe extern "C" fn bk_img_projective_apply(map: *const f64, x: f64, y: f64, out: *mut f64) -> i32 {
    irun(|| {
        let (u, v) = map_in(map)?.apply(x, y).ok_or_else(|| bad("the point lies behind the horizon"))?;
        put(out, [u, v], "result")?;
        Ok(BK_OK)
    })
}

/// The smallest rectangle holding what parts of layer `id` show (pixels with alpha above 0, mask values other than
/// the mask's outside value) into `rect[4]` (`x, y, w, h`; `w` and `h` 0 when nothing shows). `options` (UTF-8,
/// `len` bytes; empty for the default) holds `parts`: `both` (the default), `content` or `mask`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_content_bounds(
    doc: *const BkImgDoc,
    id: u64,
    options: *const c_char,
    len: usize,
    rect: *mut i32,
) -> i32 {
    with_doc(doc, |d| {
        let s = settings(options, len)?;
        let b = d.content_bounds(LayerId::from_u64(id), s.parts).map_err(ierr)?;
        let v = b.map_or([0; 4], |r| [r.x, r.y, r.w, r.h]);
        let o = output(rect as *mut u8, 16, "rectangle")?;
        for (d, x) in o.as_chunks_mut::<4>().0.iter_mut().zip(v) {
            *d = x.to_ne_bytes();
        }
        Ok(BK_OK)
    })
}

/// Moves parts of layer `id` by `(dx, dy)` whole pixels (a group every layer in it, an adjustment its mask).
/// `options` as for `bk_img_doc_content_bounds`. Fails for a locked layer (or one holding a locked layer) and
/// parts it lacks.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_translate(
    doc: *mut BkImgDoc,
    id: u64,
    dx: i32,
    dy: i32,
    options: *const c_char,
    len: usize,
) -> i32 {
    with_hist(doc, |h| {
        let s = settings(options, len)?;
        h.translate(LayerId::from_u64(id), dx, dy, s.parts).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Maps parts of layer `id` through `map[9]` (canvas to canvas), every raster resampled into its fitted bounds.
/// `options` holds `sampler` (`nearest`, `bilinear`, `catmull_rom`, `mitchell`, `lanczos3`, the default, or
/// `box`) and `parts`. A map moving by whole pixels is `bk_img_doc_translate`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_transform(
    doc: *mut BkImgDoc,
    id: u64,
    map: *const f64,
    options: *const c_char,
    len: usize,
) -> i32 {
    with_hist(doc, |h| {
        let m = map_in(map)?;
        let s = settings(options, len)?;
        h.transform(LayerId::from_u64(id), &m, &s.how, s.parts).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Turns and mirrors parts of layer `id` as EXIF `orientation` 1 to 8 says, exactly, about the box of what it
/// shows (the turned box keeps its centre, rounded down). `options` holds `parts`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_orient_layer(
    doc: *mut BkImgDoc,
    id: u64,
    orientation: u32,
    options: *const c_char,
    len: usize,
) -> i32 {
    with_hist(doc, |h| {
        let o = self::orientation(orientation)?;
        let s = settings(options, len)?;
        h.orient_layer(LayerId::from_u64(id), o, s.parts).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Moves the selected part of layer `id`'s pixels (its mask with `mask` not 0) by `(dx, dy)` whole pixels, the
/// selection with it; fails when nothing is selected.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_move_selected(doc: *mut BkImgDoc, id: u64, mask: u8, dx: i32, dy: i32) -> i32 {
    with_hist(doc, |h| {
        h.move_selected(LayerId::from_u64(id), mask != 0, dx, dy).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Lifts the selected part of layer `id`'s pixels (its mask with `mask` not 0), maps it through `map[9]` and
/// composites it over what is left, the selection mapped with it. `options` holds `sampler`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_transform_selected(
    doc: *mut BkImgDoc,
    id: u64,
    mask: u8,
    map: *const f64,
    options: *const c_char,
    len: usize,
) -> i32 {
    with_hist(doc, |h| {
        let m = map_in(map)?;
        let s = settings(options, len)?;
        h.transform_selected(LayerId::from_u64(id), mask != 0, &m, &s.how).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Moves the selection by `(dx, dy)` whole pixels.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_translate(doc: *mut BkImgDoc, dx: i32, dy: i32) -> i32 {
    with_hist(doc, |h| {
        h.select(SelectOp::Translate { dx, dy }, Combine::Replace).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Maps the selection through `map[9]` onto the canvas, bilinearly (with the nearest pixel when `nearest` is not
/// 0).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_select_transform(doc: *mut BkImgDoc, map: *const f64, nearest: u8) -> i32 {
    with_hist(doc, |h| {
        let m = map_in(map)?;
        h.select(SelectOp::Transform { map: m, nearest: nearest != 0 }, Combine::Replace).map_err(ierr)?;
        Ok(BK_OK)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_round_trip_through_their_numbers() {
        let a = [2.0, 0.5, 3.0, -0.25, 1.5, -1.0];
        let mut m = [0.0; 9];
        assert_eq!(unsafe { bk_img_projective_from_affine(a.as_ptr(), m.as_mut_ptr()) }, BK_OK);
        assert_eq!(m, [2.0, 0.5, 3.0, -0.25, 1.5, -1.0, 0.0, 0.0, 1.0]);
        let mut inv = [0.0; 9];
        assert_eq!(unsafe { bk_img_projective_inverse(m.as_ptr(), inv.as_mut_ptr()) }, BK_OK);
        let mut id = [0.0; 9];
        assert_eq!(unsafe { bk_img_projective_then(m.as_ptr(), inv.as_ptr(), id.as_mut_ptr()) }, BK_OK);
        let mut p = [0.0; 2];
        assert_eq!(unsafe { bk_img_projective_apply(id.as_ptr(), 3.0, 4.0, p.as_mut_ptr()) }, BK_OK);
        assert!((p[0] - 3.0).abs() < 1e-12 && (p[1] - 4.0).abs() < 1e-12);
    }
}

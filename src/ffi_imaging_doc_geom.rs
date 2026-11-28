//! The C API for a document's geometry (`bk_img_doc_crop`, `_canvas_size`, `_image_size`, `_orient`, `_rotate`,
//! 0.34 2d1): the canvas cropped, resized or turned with every layer, mask and the selection. Each change is a step
//! of the document's history when it is on. Settings are given as text (`{"anchor": "top_left", "delete": true}`,
//! `{"sampler": "bilinear"}`), as a session script writes them.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::out;
use crate::ffi_imaging::{bad, ierr, opt_text, terr, BkImgRect};
use crate::ffi_imaging_doc::{with_doc, with_hist, BkImgDoc};
use crate::imaging::batch::text_edit::{canvas_from_text, resampling_from_text, CanvasSet};
use crate::imaging::doc::Resampling;
use crate::imaging::Orientation;
use crate::surface::Rect;
use crate::BK_OK;
use std::os::raw::c_char;

fn how(options: *const c_char, len: usize) -> Result<Resampling, i32> {
    match opt_text(options, len, "resampling options")? {
        Some(t) => resampling_from_text(t).map_err(terr),
        None => Ok(Resampling::default()),
    }
}

/// The smallest rectangle holding every selected pixel into `*rect` (`w` and `h` 0 when nothing is selected).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_selection_bounds(doc: *const BkImgDoc, rect: *mut BkImgRect) -> i32 {
    with_doc(doc, |d| {
        let r = out(rect, "the rectangle")?;
        *r = match d.selection_bounds() {
            Some(b) => BkImgRect { x: b.x as u32, y: b.y as u32, w: b.w as u32, h: b.h as u32 },
            None => BkImgRect { x: 0, y: 0, w: 0, h: 0 },
        };
        Ok(BK_OK)
    })
}

/// Crops the canvas to the `w` x `h` rectangle at `(x, y)` (canvas pixels; it may reach outside the canvas,
/// which then grows there): every layer and mask moves by `(-x, -y)` and the selection is cut to the new canvas.
/// With `delete_outside` not 0, the parts of rasters outside the new canvas are dropped; with 0 they are kept
/// outside it. Fails for an empty rectangle and a canvas past `BK_MAX_PIXELS`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_crop(
    doc: *mut BkImgDoc,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    delete_outside: u8,
) -> i32 {
    with_hist(doc, |hs| {
        if w == 0 || h == 0 || w > i32::MAX as u32 || h > i32::MAX as u32 {
            return Err(bad("a crop keeps at least one pixel"));
        }
        hs.crop(Rect { x, y, w: w as i32, h: h as i32 }, delete_outside != 0).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Crops the canvas to the selection's bounds (`bk_img_doc_selection_bounds`), as `bk_img_doc_crop` does; fails
/// when nothing is selected.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_crop_to_selection(doc: *mut BkImgDoc, delete_outside: u8) -> i32 {
    with_hist(doc, |hs| {
        hs.crop_to_selection(delete_outside != 0).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Makes the canvas `w` x `h`. `options` (UTF-8, `len` bytes; empty for the defaults) holds `anchor` (where the
/// old canvas goes: `top_left`, `top`, `top_right`, `left`, `centre` (the default, a middle rounded down),
/// `right`, `bottom_left`, `bottom`, `bottom_right`) and `delete` (drop the parts of rasters outside the new
/// canvas, default false).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_canvas_size(
    doc: *mut BkImgDoc,
    w: u32,
    h: u32,
    options: *const c_char,
    len: usize,
) -> i32 {
    with_hist(doc, |hs| {
        let s = match opt_text(options, len, "canvas size options")? {
            Some(t) => canvas_from_text(t).map_err(terr)?,
            None => CanvasSet::default(),
        };
        hs.canvas_size(w, h, s.anchor, s.delete).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Resamples the document to a `w` x `h` canvas: every layer and mask is scaled about the canvas's top-left
/// corner, the selection with it. `options` (UTF-8, `len` bytes; empty for the defaults) holds `sampler`
/// (`nearest`, `bilinear`, `catmull_rom`, `mitchell`, `lanczos3`, the default, or `box`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_image_size(
    doc: *mut BkImgDoc,
    w: u32,
    h: u32,
    options: *const c_char,
    len: usize,
) -> i32 {
    with_hist(doc, |hs| {
        let how = how(options, len)?;
        hs.image_size(w, h, &how).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Turns and mirrors the whole document as EXIF `orientation` 1 to 8 says (6: a quarter turn clockwise, 2: a
/// mirror left to right, ...), exactly: every layer and mask moves by whole pixels, the selection with them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_orient(doc: *mut BkImgDoc, orientation: u32) -> i32 {
    with_hist(doc, |hs| {
        let o = u16::try_from(orientation)
            .ok()
            .and_then(Orientation::from_exif)
            .ok_or_else(|| bad(format!("an orientation is 1 to 8, not {orientation}")))?;
        hs.orient(o).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Turns the document by `degrees` clockwise about the canvas's centre, the canvas growing to fit; the corners
/// the old canvas leaves are transparent. Multiples of 90 are exact (`bk_img_doc_orient`). `options` as for
/// `bk_img_doc_image_size`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_rotate(
    doc: *mut BkImgDoc,
    degrees: f64,
    options: *const c_char,
    len: usize,
) -> i32 {
    with_hist(doc, |hs| {
        let how = how(options, len)?;
        hs.rotate(degrees, &how).map_err(ierr)?;
        Ok(BK_OK)
    })
}

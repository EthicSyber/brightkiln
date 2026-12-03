//! C API for a document's guides and a view's rulers (0.34 5a1).

use crate::ffi_collide::{fail, list, lock, out};
use crate::ffi_ecs::find;
use crate::ffi_imaging::{bad, irun, opt_text, terr};
use crate::ffi_imaging_doc::{with_doc, with_hist, BkImgDoc, DOCS};
use crate::ffi_imaging_doc_view::{BkImgView, VIEWS};
use crate::imaging::batch::text_view::{guides_from_text, guides_to_text};
use crate::imaging::doc::{RulerMark, RulerUnits};
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;

/// `bk_img_view_ruler_marks`: canvas pixels.
pub const BK_IMG_RULER_PIXELS: u32 = 0;
/// Inches.
pub const BK_IMG_RULER_INCHES: u32 = 1;
/// Centimetres.
pub const BK_IMG_RULER_CENTIMETERS: u32 = 2;
/// Millimetres.
pub const BK_IMG_RULER_MILLIMETERS: u32 = 3;

/// One mark of a ruler (`bk_img_view_ruler_marks`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgRulerMark {
    /// Where it falls along the ruler, in logical pixels from the view's left (or top) edge.
    pub at: f64,
    /// The length it stands for, in the ruler's units.
    pub value: f64,
    /// 1 for a major mark (with a number), 0 for a minor one.
    pub major: u8,
    /// The number written at a major mark, NUL-terminated (empty for a minor mark).
    pub label: [c_char; 24],
}

fn units_in(u: u32) -> Result<RulerUnits, i32> {
    match u {
        BK_IMG_RULER_PIXELS => Ok(RulerUnits::Pixels),
        BK_IMG_RULER_INCHES => Ok(RulerUnits::Inches),
        BK_IMG_RULER_CENTIMETERS => Ok(RulerUnits::Centimeters),
        BK_IMG_RULER_MILLIMETERS => Ok(RulerUnits::Millimeters),
        _ => Err(fail(crate::BK_ERR_INVALID, format!("{u} is not a BK_IMG_RULER_* value"))),
    }
}

fn mark_of(m: &RulerMark) -> BkImgRulerMark {
    let mut label = [0 as c_char; 24];
    if let Some(l) = &m.label {
        // a label is a short number; it always fits with its NUL
        for (k, b) in l.bytes().take(23).enumerate() {
            label[k] = b as c_char;
        }
    }
    BkImgRulerMark { at: m.at, value: m.value, major: m.major as u8, label }
}

/// The document's guides as JSON text, `[{"vertical": x}, {"horizontal": y}, ...]` (canvas pixels, in the order
/// given; `[]` for none), in a buffer to free with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_guides(doc: *const BkImgDoc, data: *mut *mut u8, len: *mut usize) -> i32 {
    with_doc(doc, |d| {
        let s = guides_to_text(d.guides()).map_err(terr)?;
        let od = out(data, "the data")?;
        let ol = out(len, "the length")?;
        let b = s.into_bytes().into_boxed_slice();
        *ol = b.len();
        *od = Box::into_raw(b) as *mut u8;
        Ok(BK_OK)
    })
}

/// Replaces the document's guides with those in JSON text (`len` bytes, as `bk_img_doc_guides` gives; null or
/// empty: none): a step named `"guides"` when the history is on and they change. Fails, changing nothing, for more
/// than 4096 guides or a position that is not a finite number within 1e9 of the canvas's origin. Crops, canvas and
/// image sizes and quarter turns move the guides with the canvas.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_guides(doc: *mut BkImgDoc, text: *const c_char, len: usize) -> i32 {
    let g = match irun_text(text, len) {
        Ok(g) => g,
        Err(e) => return e,
    };
    with_hist(doc, |h| h.set_guides(g).map(|_| BK_OK).map_err(crate::ffi_imaging::ierr))
}

fn irun_text(text: *const c_char, len: usize) -> Result<Vec<crate::imaging::doc::Guide>, i32> {
    let mut v = Vec::new();
    let r = irun(|| {
        v = match opt_text(text, len, "guides text")? {
            Some(t) if !t.trim().is_empty() => guides_from_text(t).map_err(terr)?,
            _ => Vec::new(),
        };
        Ok(BK_OK)
    });
    if r == BK_OK {
        Ok(v)
    } else {
        Err(r)
    }
}

/// The marks of the view's ruler along its top edge (`vertical` 0: canvas x) or left edge (1: canvas y), in `units`
/// (`BK_IMG_RULER_*`), for the view as it is and the document's density (72 pixels per inch without one): at most
/// `cap` into `marks`, how many there are in `count` (`cap` 0 to count them). A turned view's rulers have none.
/// Major marks are at least 64 logical pixels apart (1, 2 or 5 times a power of ten; whole pixels for pixels),
/// minor marks at least 6.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_ruler_marks(
    view: *const BkImgView,
    doc: *const BkImgDoc,
    vertical: u8,
    units: u32,
    marks: *mut BkImgRulerMark,
    cap: usize,
    count: *mut usize,
) -> i32 {
    irun(|| {
        if vertical > 1 {
            return Err(bad(format!("vertical is 0 or 1, not {vertical}")));
        }
        let u = units_in(units)?;
        // the document, then the view (the order every call taking both locks them in)
        let ds = find(&DOCS, doc as usize, "document")?;
        let d = lock(&ds);
        let vs = find(&VIEWS, view as usize, "view")?;
        let v = lock(&vs);
        if marks.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the marks are null"));
        }
        let m: Vec<BkImgRulerMark> = v.ruler_marks(d.document(), vertical == 1, u).iter().map(mark_of).collect();
        list(&m, marks, cap, count)
    })
}

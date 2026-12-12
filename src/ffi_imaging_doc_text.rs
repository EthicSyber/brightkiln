//! The C API for text layers (0.34): `bk_img_doc_add_text` adds one, `bk_img_doc_set_text` and
//! `bk_img_doc_set_text_font` change its text, settings and font, `bk_img_doc_text`, `bk_img_doc_text_font` and
//! `bk_img_doc_text_layout` read them, and `bk_img_doc_rasterize` turns it into a pixel layer, each change a step of
//! the document's history when it is on. Text and settings are given as text (`{"text": "Hello", "style":
//! "font-size: 24px", "align": "centre", "placement": [1, 0, 10, 0, 1, 5]}`), as a session script writes them; a
//! font as its file's bytes (`BkImgTextFont`; null: the built-in bk_sans).
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::out;
use crate::ffi_imaging::{bad, ierr, input, irun, opt_text, terr};
use crate::ffi_imaging_doc::{with_doc, with_hist, BkImgDoc, BkImgNewLayer};
use crate::imaging::batch::text_edit::{layout_to_text, text_from_text, text_to_text};
use crate::imaging::doc::{Content, Document, Layer, LayerId, TextFont, TextLayer, TextLayerFont};
use crate::BK_OK;
use std::os::raw::c_char;

/// A font file for a text layer: `len` bytes of a TrueType or OpenType file at `data`, and the face in it (0 for a
/// single font).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgTextFont {
    /// The file's bytes.
    pub data: *const u8,
    /// See `data`.
    pub len: usize,
    /// The face (0 for a file of one font).
    pub face: u32,
}

/// The font a pointer gives (null: the built-in one), sharing the bytes of an equal font the document already uses.
fn font_in(d: &Document, f: *const BkImgTextFont) -> Result<TextFont, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let Some(f) = (unsafe { f.as_ref() }).copied() else { return Ok(TextFont::builtin()) };
    let b = input(f.data, f.len, "font data")?;
    for id in d.ids() {
        if let Some(Content::Text(t)) = d.layer(id).map(|l| &l.content) {
            if let Some(lf) = t.fonts.iter().find(|lf| lf.font.face() == f.face && lf.font.data() == b) {
                return Ok(lf.font.clone());
            }
        }
    }
    TextFont::from_bytes(b, f.face).map_err(ierr)
}

fn text_of(d: &Document, id: u64) -> Result<&TextLayer, i32> {
    match d.layer(LayerId::from_u64(id)).map(|l| &l.content) {
        Some(Content::Text(t)) => Ok(t),
        Some(_) => Err(bad(format!("layer {id} is not a text layer"))),
        None => Err(bad(format!("the document has no layer {id}"))),
    }
}

/// Bytes handed out (free with `bk_buffer_free`).
fn bytes_out(b: Vec<u8>, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    let od = out(data, "the data")?;
    let ol = out(len, "the length")?;
    let b = b.into_boxed_slice();
    *ol = b.len();
    *od = Box::into_raw(b) as *mut u8;
    Ok(BK_OK)
}

/// Adds a text layer at `new`'s place: its text and settings from `settings` (`text`; `style`, the root style as CSS
/// declarations; `spans`, `[{"start", "end", "style"}]` byte ranges with their styles; `frame`, `"point"` or
/// `{"area": {"width", "height"}}`; `align`, `left`, `centre`, `right` or `justify`; `placement`; `antialias`; and,
/// read as 0.34 wrote them, `size`, `color` and `line_spacing` for the root style; each optional, null with 0 for
/// all the defaults: bk_sans at 32 pixels, opaque black, point text left aligned at the canvas's origin), in `font`
/// (null: the built-in font; else the layer's one font, the root's family). `*id` gets the new layer's id. A step
/// named `"add text"` when the history is on.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_add_text(
    doc: *mut BkImgDoc,
    new: *const BkImgNewLayer,
    settings: *const c_char,
    len: usize,
    font: *const BkImgTextFont,
    id: *mut u64,
) -> i32 {
    irun(|| {
        let f = with_doc_value(doc, |d| font_in(d, font))?;
        let mut t = TextLayer::new("");
        t.set_font(f);
        if let Some(s) = opt_text(settings, len, "text settings")? {
            t = text_from_text(s, t).map_err(terr)?;
        }
        Ok(crate::ffi_imaging_doc::add_layer(doc, new, |name| Ok(Layer::text(&name, t)), id))
    })
}

/// A value read from a document.
fn with_doc_value<T>(doc: *const BkImgDoc, f: impl FnOnce(&Document) -> Result<T, i32>) -> Result<T, i32> {
    let mut v = None;
    let r = with_doc(doc, |d| {
        v = Some(f(d)?);
        Ok(BK_OK)
    });
    v.ok_or(r)
}

/// Changes a text layer's text and settings: the keys `settings` gives (as `bk_img_doc_add_text` reads them) change,
/// the others stay. A step named `"edit text"` when the history is on (none when nothing changes).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_text(doc: *mut BkImgDoc, id: u64, settings: *const c_char, len: usize) -> i32 {
    with_hist(doc, |h| {
        let t = text_of(h.document(), id)?.clone();
        let t = match opt_text(settings, len, "text settings")? {
            Some(s) => text_from_text(s, t).map_err(terr)?,
            None => t,
        };
        h.set_text(LayerId::from_u64(id), t).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Makes a font a text layer's only font and its root style's family (null: the built-in one, no fonts). A step named
/// `"edit text"` when the history is on.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_text_font(doc: *mut BkImgDoc, id: u64, font: *const BkImgTextFont) -> i32 {
    with_hist(doc, |h| {
        let mut t = text_of(h.document(), id)?.clone();
        t.set_font(font_in(h.document(), font)?);
        h.set_text(LayerId::from_u64(id), t).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// A text layer's text and settings as text (`{"text": ..., "style": ..., "spans": ...}`, settings at their defaults
/// left out; free with `bk_buffer_free`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_text(doc: *const BkImgDoc, id: u64, data: *mut *mut u8, len: *mut usize) -> i32 {
    with_doc(doc, |d| {
        let t = text_to_text(text_of(d, id)?).map_err(terr)?;
        bytes_out(t.into_bytes(), data, len)
    })
}

/// A text layer's main font (the first family of its root style that one of its fonts has, else the built-in one):
/// a copy of its file's bytes (free with `bk_buffer_free`), its face into `*face` and into
/// `*builtin` 1 for the built-in font (whose bytes are given too), else 0. `face` and `builtin` may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_text_font(
    doc: *const BkImgDoc,
    id: u64,
    data: *mut *mut u8,
    len: *mut usize,
    face: *mut u32,
    builtin: *mut u8,
) -> i32 {
    with_doc(doc, |d| {
        let f = &text_of(d, id)?.font();
        crate::ffi_collide::put(face, f.face());
        crate::ffi_collide::put(builtin, f.is_builtin() as u8);
        bytes_out(f.data().to_vec(), data, len)
    })
}

/// Where a text layer's lines go in text space, as text: `width`, `height`, `shown` (the lines an area's height
/// shows) and `lines` (each line's `start` and `end`, byte offsets in the text without its line break, `top`,
/// `height`, `baseline`, `x`, `width`, and the `offsets` of its grapheme cluster boundaries with the `carets` at
/// them); free with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_text_layout(
    doc: *const BkImgDoc,
    id: u64,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        let l = text_of(d, id)?.layout().map_err(ierr)?;
        bytes_out(layout_to_text(&l).map_err(terr)?.into_bytes(), data, len)
    })
}

/// Turns a text layer into a pixel layer of the pixels it draws. A step named `"rasterize"` when the history is on.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_rasterize(doc: *mut BkImgDoc, id: u64) -> i32 {
    with_hist(doc, |h| {
        text_of(h.document(), id)?;
        h.rasterize(LayerId::from_u64(id)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// One of a text layer's fonts (`bk_img_doc_text_font_at`): its file's bytes (a copy; free with `bk_buffer_free`),
/// the face, and whether bk_sans stands in for it (a file the reader cannot read: its bytes are kept and saved
/// unchanged).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgTextFontInfo {
    /// The file's bytes.
    pub data: *mut u8,
    /// See `data`.
    pub len: usize,
    /// The face in the file.
    pub face: u32,
    /// 1 when bk_sans stands in for the font, else 0.
    pub stand_in: u32,
}

/// Adds a font to a text layer's fonts under a family name (UTF-8, `family_len` bytes, not empty; matched ASCII
/// case-insensitively, several fonts may share one, matched as CSS matches a family's faces), for its styles'
/// `font-family` to name. `font` is required here. A step named `"edit text"` when the history is on.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_add_text_font(
    doc: *mut BkImgDoc,
    id: u64,
    family: *const c_char,
    family_len: usize,
    font: *const BkImgTextFont,
) -> i32 {
    with_hist(doc, |h| {
        let name = crate::ffi_tiles::text(family, family_len, "family name")?;
        if name.is_empty() {
            return Err(bad("the family name is empty"));
        }
        if font.is_null() {
            return Err(crate::ffi_collide::fail(crate::BK_ERR_NULL, "the font is null"));
        }
        let mut t = text_of(h.document(), id)?.clone();
        t.fonts.push(TextLayerFont::new(name, font_in(h.document(), font)?));
        h.set_text(LayerId::from_u64(id), t).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The number of a text layer's fonts (bk_sans, always there, not counted), to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_text_font_count(doc: *const BkImgDoc, id: u64, count: *mut usize) -> i32 {
    with_doc(doc, |d| {
        let n = text_of(d, id)?.fonts.len();
        *out(count, "the count")? = n;
        Ok(BK_OK)
    })
}

/// A text layer's font `index` (in the order added): its family name as `bk_ui_text` gives text (at most `cap`
/// bytes to `buf`, its full length to `*family_len`) and the font to `*info`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_text_font_at(
    doc: *const BkImgDoc,
    id: u64,
    index: usize,
    buf: *mut u8,
    cap: usize,
    family_len: *mut usize,
    info: *mut BkImgTextFontInfo,
) -> i32 {
    with_doc(doc, |d| {
        out(family_len, "the family name's length")?;
        let o = out(info, "the font")?;
        let fonts = &text_of(d, id)?.fonts;
        let f =
            fonts.get(index).ok_or_else(|| bad(format!("the layer has {} fonts, not {}", fonts.len(), index + 1)))?;
        let (mut data, mut len) = (std::ptr::null_mut(), 0usize);
        bytes_out(f.font.data().to_vec(), &mut data, &mut len)?;
        *o = BkImgTextFontInfo { data, len, face: f.font.face(), stand_in: u32::from(f.font.is_stand_in()) };
        crate::ffi_ui::text_out(&f.family, buf, cap, family_len);
        Ok(BK_OK)
    })
}

/// Where a text layer's layout goes (`bk_img_doc_text_layout_handle`): its origin in text space, the lines shown
/// and the layer's placement (text space to canvas: x' = a·x + b·y + c, y' = d·x + e·y + f).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkImgTextLayoutInfo {
    /// The layout's origin in text space (add it to the layout's positions).
    pub offset_x: f64,
    /// See `offset_x`.
    pub offset_y: f64,
    /// The lines drawn: all of them, or those that fit an area's height.
    pub shown: usize,
    /// The placement `[a, b, c, d, e, f]`.
    pub placement: [f64; 6],
}

/// A text layer laid out, as a layout handle (lines, glyphs, decorations, hit testing; free with `bk_layout_free`)
/// to `*out_layout`, and where it goes to `*info` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_text_layout_handle(
    doc: *const BkImgDoc,
    id: u64,
    out_layout: *mut *mut crate::ffi_text::BkLayout,
    info: *mut BkImgTextLayoutInfo,
) -> i32 {
    with_doc(doc, |d| {
        let o = out(out_layout, "the layout")?;
        let t = text_of(d, id)?;
        let (l, set) = t.layout_and_fonts().map_err(ierr)?;
        let p = t.placement;
        crate::ffi_collide::put(
            info,
            BkImgTextLayoutInfo {
                offset_x: l.offset.0,
                offset_y: l.offset.1,
                shown: l.shown,
                placement: [p.a, p.b, p.c, p.d, p.e, p.f],
            },
        );
        *o = crate::ffi_text::new_layout(set, l.layout);
        Ok(BK_OK)
    })
}

//! The C API for the text engine (0.35): font sets (`BkFontSet`), rich text (`BkRichText`) and layouts
//! (`BkLayout`), styles as CSS declaration text, positions as byte offsets into UTF-8 text.
//!
//! Handles live in tables of their own kind, as the UI's do: a freed handle, one never made or one of another kind
//! gives `BK_ERR_HANDLE`. Every call copies what it is given; a layout owns a copy of the font set it was laid out
//! with (glyph bitmaps shared) and its text, so it outlives both. Each handle is behind its own lock, so handles
//! may be used from any thread.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, invalid, list, lock, out, put};
use crate::ffi_imaging::opt_text;
use crate::ffi_tiles::text;
use crate::ffi_ui::text_out;
use crate::font::GlyphId;
use crate::text::{
    Affinity, DecorationKind, DecorationRect, DecorationStyle, FaceId, FontSet, Layout, LayoutOptions, Line, LineEnd,
    Pen, PositionedGlyph, Rgba, RichText, Style, Synthesis, TextRect, MAX_CACHED_PX,
};
use crate::{next_handle, Color, Rect, Surface, BK_ERR_HANDLE, BK_ERR_NULL, BK_ERR_PANIC, BK_OK};
use std::collections::HashMap;
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

/// A set of fonts that styles match faces in (bk_sans first). Free with `bk_font_set_free`.
#[allow(dead_code)]
pub struct BkFontSet {
    _private: [u8; 0],
}

/// Text with a root style and nested spans, each style CSS declaration text. Free with `bk_rich_text_free`.
#[allow(dead_code)]
pub struct BkRichText {
    _private: [u8; 0],
}

/// Rich text laid out in lines, owning its text and a copy of its font set. Free with `bk_layout_free`.
#[allow(dead_code)]
pub struct BkLayout {
    _private: [u8; 0],
}

/// `bk_layout_offset_at`, `bk_layout_caret`: the offset goes with the text after it (at a wrap point, the start
/// of the next line).
pub const BK_TEXT_DOWNSTREAM: u32 = 0;
/// The offset goes with the text before it (at a wrap point, the end of the line before).
pub const BK_TEXT_UPSTREAM: u32 = 1;

/// `BkTextLine.end_kind`: the line wraps.
pub const BK_TEXT_LINE_WRAP: u32 = 0;
/// The line ends at a mandatory break (its last grapheme cluster).
pub const BK_TEXT_LINE_BREAK: u32 = 1;
/// The line ends the text.
pub const BK_TEXT_LINE_END: u32 = 2;

/// `BkTextDecoration.kind`: below the baseline.
pub const BK_TEXT_UNDERLINE: u32 = 0;
/// At the ascent.
pub const BK_TEXT_OVERLINE: u32 = 1;
/// Through the middle.
pub const BK_TEXT_LINE_THROUGH: u32 = 2;

/// `BkTextDecoration.style`: one line.
pub const BK_TEXT_DECORATION_SOLID: u32 = 0;
/// Two lines, a thickness apart.
pub const BK_TEXT_DECORATION_DOUBLE: u32 = 1;
/// Dots.
pub const BK_TEXT_DECORATION_DOTTED: u32 = 2;
/// Dashes.
pub const BK_TEXT_DECORATION_DASHED: u32 = 3;
/// A wave.
pub const BK_TEXT_DECORATION_WAVY: u32 = 4;

/// A rectangle in a layout's pixels (y down).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkTextRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

/// One line of a layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkTextLine {
    /// The bytes it holds (its hanging white space and its mandatory break included): from `start`...
    pub start: usize,
    /// ... to `end`.
    pub end: usize,
    /// The top of its line box.
    pub top: f32,
    /// Its baseline.
    pub baseline: f32,
    /// The height of its line box.
    pub height: f32,
    /// Where its first grapheme cluster starts (its alignment).
    pub x: f32,
    /// Its width, without the white space hanging at its end.
    pub width: f32,
    /// The width of the white space hanging after `width`.
    pub hanging: f32,
    /// How it ends: a `BK_TEXT_LINE_*`.
    pub end_kind: u32,
    /// 0 (for later versions).
    pub flags: u32,
    /// 0 (room for later fields).
    pub reserved: [u32; 2],
}

/// One glyph, placed: in a layout's pixels (`bk_layout_glyphs`) or a draw command's physical pixels
/// (`bk_ui_draw_layout_glyphs`). Pass it to `bk_layout_glyph_bitmap` or `bk_ui_glyph_bitmap` for its bitmap.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkTextGlyph {
    /// The face in the font set that laid it out.
    pub face: u32,
    /// The glyph id in the face.
    pub glyph: u32,
    /// A number naming the face across every font set while the program runs (key glyph caches by it).
    pub face_uid: u64,
    /// The font size in pixels.
    pub size: f32,
    /// Synthesized oblique: degrees of shear (positive leans right), 0 for none.
    pub oblique: f32,
    /// Synthesized bold: 1, else 0.
    pub bold: u32,
    /// The pen's quarter pixel right of `pen_x` (0 to 3): the bitmap to draw.
    pub quarter: u32,
    /// The pen's whole pixel: x rounded to the nearest quarter pixel, less `quarter / 4`.
    pub pen_x: i32,
    /// The baseline rounded to the nearest whole pixel.
    pub pen_y: i32,
    /// The pen position along x, unrounded.
    pub x: f32,
    /// The baseline, unrounded.
    pub baseline: f32,
    /// Where its grapheme cluster starts in the text (a byte offset).
    pub cluster: usize,
    /// The line it is on.
    pub line: usize,
    /// Its colour (red, green, blue, alpha, 0 to 1).
    pub color: [f32; 4],
    /// 0 (for later versions).
    pub flags: u32,
    /// 0 (room for later fields).
    pub reserved: [u32; 3],
}

/// One decoration line across a piece of one line: where the font puts it, its thickness, style and colour (solid
/// ones are rectangles; the C API guide says how the other styles are drawn around the stroke).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkTextDecoration {
    /// The line of the layout.
    pub line: usize,
    /// A `BK_TEXT_UNDERLINE`, `_OVERLINE` or `_LINE_THROUGH`.
    pub kind: u32,
    /// A `BK_TEXT_DECORATION_*`.
    pub style: u32,
    /// Its colour (red, green, blue, alpha, 0 to 1).
    pub color: [f32; 4],
    /// Where it starts along x.
    pub x0: f32,
    /// Where it ends along x.
    pub x1: f32,
    /// The top edge of the (first) stroke.
    pub top: f32,
    /// The thickness of a stroke.
    pub thickness: f32,
    /// 0 (for later versions).
    pub flags: u32,
    /// 0 (room for later fields).
    pub reserved: [u32; 3],
}

/// A glyph's bitmap: `width` x `height` coverage bytes (0 to 255, row-major), its left edge `left` pixels right of
/// the pen's whole pixel and its top edge `top` pixels above the baseline's.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkTextGlyphBitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixels from the pen's whole pixel to the left edge.
    pub left: i32,
    /// Pixels from the baseline up to the top edge.
    pub top: i32,
}

// ------------------------------------------------------------------ plumbing

/// A layout and the font set it was laid out with.
pub(crate) struct LayoutObj {
    pub(crate) set: FontSet,
    pub(crate) layout: Layout,
}

type Table<T> = Mutex<Option<HashMap<usize, Arc<Mutex<T>>>>>;
static SETS: Table<FontSet> = Mutex::new(None);
static RICH: Table<RichText> = Mutex::new(None);
static LAYOUTS: Table<LayoutObj> = Mutex::new(None);

fn insert<T>(t: &Table<T>, v: T) -> usize {
    let h = next_handle();
    lock(t).get_or_insert_with(HashMap::new).insert(h, Arc::new(Mutex::new(v)));
    h
}

fn find<T>(t: &Table<T>, h: usize, what: &str) -> Result<Arc<Mutex<T>>, i32> {
    if h == 0 {
        return Err(fail(BK_ERR_NULL, format!("the {what} handle is null")));
    }
    lock(t).get_or_insert_with(HashMap::new).get(&h).cloned().ok_or_else(|| {
        fail(
            BK_ERR_HANDLE,
            format!("that is not a live {what} handle: it was freed already, never made, or is another kind"),
        )
    })
}

/// A C `_free`: null is `BK_OK`, a handle not live `BK_ERR_HANDLE`.
fn remove<T>(t: &Table<T>, h: usize, what: &str) -> i32 {
    if h == 0 {
        return BK_OK;
    }
    let v = lock(t).as_mut().and_then(|m| m.remove(&h));
    match v {
        Some(v) => {
            drop(v);
            BK_OK
        }
        None => fail(
            BK_ERR_HANDLE,
            format!("that is not a live {what} handle: it was freed already, never made, or is another kind"),
        ),
    }
}

fn live<T>(t: &Table<T>) -> usize {
    lock(t).as_ref().map_or(0, |m| m.len())
}

/// Runs the body of a C function: errors are codes (message set), a panic is `BK_ERR_PANIC`.
pub(crate) fn trun(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's text code panicked (this is a bug; please report it)")
        }
    }
}

pub(crate) fn set_of(h: *const BkFontSet) -> Result<Arc<Mutex<FontSet>>, i32> {
    find(&SETS, h as usize, "font set")
}

pub(crate) fn rich_of(h: *const BkRichText) -> Result<Arc<Mutex<RichText>>, i32> {
    find(&RICH, h as usize, "rich text")
}

fn layout_of(h: *const BkLayout) -> Result<Arc<Mutex<LayoutObj>>, i32> {
    find(&LAYOUTS, h as usize, "layout")
}

/// A new font set handle.
pub(crate) fn new_set(set: FontSet) -> *mut BkFontSet {
    insert(&SETS, set) as *mut BkFontSet
}

/// A new rich text handle.
pub(crate) fn new_rich(r: RichText) -> *mut BkRichText {
    insert(&RICH, r) as *mut BkRichText
}

/// A new layout handle.
pub(crate) fn new_layout(set: FontSet, layout: Layout) -> *mut BkLayout {
    insert(&LAYOUTS, LayoutObj { set, layout }) as *mut BkLayout
}

fn with_set(h: *const BkFontSet, f: impl FnOnce(&mut FontSet) -> Result<i32, i32>) -> i32 {
    trun(|| f(&mut lock(&*set_of(h)?)))
}

fn with_rich(h: *const BkRichText, f: impl FnOnce(&mut RichText) -> Result<i32, i32>) -> i32 {
    trun(|| f(&mut lock(&*rich_of(h)?)))
}

fn with_layout(h: *const BkLayout, f: impl FnOnce(&mut LayoutObj) -> Result<i32, i32>) -> i32 {
    trun(|| f(&mut lock(&*layout_of(h)?)))
}

/// A style read from CSS declaration text (empty: no declarations).
pub(crate) fn css_arg(p: *const c_char, len: usize, what: &str) -> Result<Style, i32> {
    let t = text(p, len, what)?;
    Style::from_css(t).map_err(|e| invalid(format!("the {what}: {}", e.message())))
}

/// Checks that `at` is a byte offset on a character boundary of `s`.
pub(crate) fn offset_ok(s: &str, at: usize, what: &str) -> Result<usize, i32> {
    if at > s.len() {
        return Err(invalid(format!("the {what} ({at}) is past the text's end ({})", s.len())));
    }
    if !s.is_char_boundary(at) {
        return Err(invalid(format!("the {what} ({at}) is inside a UTF-8 sequence")));
    }
    Ok(at)
}

/// Checks a byte range of `s`: on character boundaries, `start` at most `end`.
pub(crate) fn range_ok(s: &str, start: usize, end: usize) -> Result<std::ops::Range<usize>, i32> {
    offset_ok(s, start, "start")?;
    offset_ok(s, end, "end")?;
    if start > end {
        return Err(invalid(format!("the range starts ({start}) after it ends ({end})")));
    }
    Ok(start..end)
}

fn affinity_arg(a: u32) -> Result<Affinity, i32> {
    match a {
        BK_TEXT_DOWNSTREAM => Ok(Affinity::Downstream),
        BK_TEXT_UPSTREAM => Ok(Affinity::Upstream),
        _ => Err(invalid(format!("unknown affinity {a} (BK_TEXT_DOWNSTREAM or BK_TEXT_UPSTREAM)"))),
    }
}

fn c_affinity(a: Affinity) -> u32 {
    match a {
        Affinity::Downstream => BK_TEXT_DOWNSTREAM,
        Affinity::Upstream => BK_TEXT_UPSTREAM,
    }
}

pub(crate) fn c_rect(r: TextRect) -> BkTextRect {
    BkTextRect { x: r.x, y: r.y, w: r.w, h: r.h }
}

fn c_line(l: &Line) -> BkTextLine {
    BkTextLine {
        start: l.range.start,
        end: l.range.end,
        top: l.top,
        baseline: l.baseline,
        height: l.height,
        x: l.x,
        width: l.width,
        hanging: l.hanging,
        end_kind: match l.end {
            LineEnd::Wrap => BK_TEXT_LINE_WRAP,
            LineEnd::Break => BK_TEXT_LINE_BREAK,
            LineEnd::End => BK_TEXT_LINE_END,
        },
        ..BkTextLine::default()
    }
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// A colour of 8-bit channels as 0-1 floats.
pub(crate) fn color_floats(c: Color) -> Rgba {
    [c.r, c.g, c.b, c.a].map(|v| f32::from(v) / 255.0)
}

/// A glyph placed with its layout's top-left corner at (ox, oy), in `color`: its pen rounded as the renderers
/// round it (from `ox + g.x` and `oy + g.baseline` in `f32`, as they compute them).
pub(crate) fn c_glyph(set: &FontSet, g: &PositionedGlyph, ox: f32, oy: f32, color: Rgba) -> BkTextGlyph {
    let (x, baseline) = (ox + g.x, oy + g.baseline);
    let pen = Pen::at(x, baseline);
    BkTextGlyph {
        face: g.face_id.0,
        glyph: u32::from(g.glyph.0),
        face_uid: set.face_uid(g.face_id),
        size: g.size,
        oblique: g.synthesis.oblique,
        bold: u32::from(g.synthesis.bold),
        quarter: u32::from(pen.quarter),
        pen_x: clamp_i32(pen.x),
        pen_y: clamp_i32(pen.baseline),
        x,
        baseline,
        cluster: g.cluster,
        line: g.line,
        color,
        ..BkTextGlyph::default()
    }
}

/// A decoration moved by (ox, oy), in `color`.
pub(crate) fn c_decoration(d: &DecorationRect, ox: f32, oy: f32, color: Rgba) -> BkTextDecoration {
    BkTextDecoration {
        line: d.line,
        kind: match d.kind {
            DecorationKind::Underline => BK_TEXT_UNDERLINE,
            DecorationKind::Overline => BK_TEXT_OVERLINE,
            DecorationKind::LineThrough => BK_TEXT_LINE_THROUGH,
        },
        style: match d.style {
            DecorationStyle::Solid => BK_TEXT_DECORATION_SOLID,
            DecorationStyle::Double => BK_TEXT_DECORATION_DOUBLE,
            DecorationStyle::Dotted => BK_TEXT_DECORATION_DOTTED,
            DecorationStyle::Dashed => BK_TEXT_DECORATION_DASHED,
            DecorationStyle::Wavy => BK_TEXT_DECORATION_WAVY,
        },
        color,
        x0: ox + d.x0,
        x1: ox + d.x1,
        top: oy + d.top,
        thickness: d.thickness,
        ..BkTextDecoration::default()
    }
}

/// The bitmap of a C glyph from a set's faces (its cache for sizes up to 512 pixels; larger ones are rasterized
/// each time, within 4096 pixels of the pen), copied out as `bk_layout_glyph_bitmap` says.
pub(crate) fn glyph_bitmap_out(
    set: &FontSet,
    g: *const BkTextGlyph,
    buf: *mut u8,
    cap: usize,
    info: *mut BkTextGlyphBitmap,
) -> Result<i32, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let g = *unsafe { g.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the glyph is null"))?;
    let info = out(info, "the bitmap's size")?;
    if buf.is_null() && cap > 0 {
        return Err(fail(BK_ERR_NULL, "the buffer is null"));
    }
    let face = FaceId(g.face);
    if set.face(face).is_none() {
        return Err(invalid(format!("the font set has no face {}", g.face)));
    }
    let glyph = u16::try_from(g.glyph).map_err(|_| invalid(format!("glyph {} is past 65535", g.glyph)))?;
    if !(g.size.is_finite() && g.size > 0.0 && g.size <= 4096.0) {
        return Err(invalid("a glyph's size is above 0 and at most 4096 pixels"));
    }
    if g.quarter > 3 {
        return Err(invalid("a glyph's quarter is 0 to 3"));
    }
    if !(g.oblique.is_finite() && g.oblique.abs() < 90.0) {
        return Err(invalid("a glyph's oblique angle is above -90 and below 90 degrees"));
    }
    if g.bold > 1 {
        return Err(invalid("a glyph's bold is 0 or 1"));
    }
    let syn = Synthesis { oblique: g.oblique, bold: g.bold == 1 };
    let reach = if g.size > MAX_CACHED_PX { 4096 } else { i32::MAX / 4 };
    let clip = Rect { x: -reach, y: -reach, w: 2 * reach, h: 2 * reach };
    let b = set.glyph_bitmap_at(face, GlyphId(glyph), g.size, g.quarter as u8, syn, clip);
    *info = BkTextGlyphBitmap { width: b.width as u32, height: b.height as u32, left: b.left, top: b.top };
    let n = b.coverage.len().min(cap);
    if n > 0 {
        // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
        unsafe { std::ptr::copy_nonoverlapping(b.coverage.as_ptr(), buf, n) };
    }
    Ok(BK_OK)
}

/// Layout options from options text (null with 0: the defaults).
fn options_arg(p: *const c_char, len: usize, base: LayoutOptions) -> Result<LayoutOptions, i32> {
    match opt_text(p, len, "layout options")? {
        Some(t) => crate::imaging::batch::text::edit::layout_options_from_text(t, base)
            .map_err(|e| invalid(format!("the layout options: {e}"))),
        None => Ok(base),
    }
}

// ------------------------------------------------------------------ styles

/// Checks a style's CSS declaration text (`font-size: 24px; color: #c00`; read strictly) and writes its normal
/// form (longhands, in a fixed order, numbers and colours as the C API guide says; empty for no declarations): at
/// most `cap` bytes to `buf`, its full length to `*out_len`. `BK_ERR_INVALID` with the reason for text that does
/// not read.
#[no_mangle]
pub unsafe extern "C" fn bk_text_css_normalize(
    css: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    trun(|| {
        out(out_len, "the length")?;
        let s = css_arg(css, len, "style")?;
        text_out(&s.to_css(), buf, cap, out_len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ font sets

/// Makes a font set holding bk_sans (family `bk_sans`, which the generic families give until set otherwise).
/// Free with `bk_font_set_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_new(out_set: *mut *mut BkFontSet) -> i32 {
    trun(|| {
        let o = out(out_set, "the new font set")?;
        *o = new_set(FontSet::new());
        Ok(BK_OK)
    })
}

/// A copy of a font set (its fonts and settings; glyph bitmaps are shared). Free with `bk_font_set_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_clone(set: *const BkFontSet, out_set: *mut *mut BkFontSet) -> i32 {
    trun(|| {
        let o = out(out_set, "the copy")?;
        let s = lock(&*set_of(set)?).clone();
        *o = new_set(s);
        Ok(BK_OK)
    })
}

/// Frees a font set (layouts made from it keep their own copy). Null is `BK_OK`; a handle not live is
/// `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_free(set: *mut BkFontSet) -> i32 {
    remove(&SETS, set as usize, "font set")
}

/// How many font set handles are live.
#[no_mangle]
pub extern "C" fn bk_font_set_live_handles() -> usize {
    live(&SETS)
}

/// Adds every face of a TrueType or OpenType file (`len` bytes at `data`, copied; one face for `.ttf` and `.otf`,
/// each of a collection's): under `family` (UTF-8, `family_len` bytes, not empty; matched ASCII
/// case-insensitively) when given, else each under the family its `name` table gives. The faces get consecutive
/// ids: the first to `*first`, their number to `*count` (either may be null). Nothing is added if any face fails
/// to read (`BK_ERR_DECODE`) or the set would pass 65 536 faces (`BK_ERR_LIMIT`).
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_add_bytes(
    set: *mut BkFontSet,
    data: *const u8,
    len: usize,
    family: *const c_char,
    family_len: usize,
    first: *mut u32,
    count: *mut u32,
) -> i32 {
    with_set(set, |s| {
        let b = crate::ffi_imaging::input(data, len, "font data")?;
        let fam = match family_len {
            0 => None,
            _ => Some(text(family, family_len, "family name")?),
        };
        let n = crate::font::face_count(b).map_err(font_err)?;
        let shared: Arc<[u8]> = b.into();
        let faces = (0..n).map(|i| crate::font::Face::new(shared.clone(), i)).collect::<Result<Vec<_>, _>>();
        let faces = faces.map_err(font_err)?;
        let mut copy = s.clone();
        let mut ids = Vec::new();
        for f in faces {
            let r = match fam {
                Some(name) => copy.add_as(f, name),
                None => copy.add(f),
            };
            ids.push(r.map_err(font_err)?);
        }
        *s = copy;
        put(first, ids.first().map_or(0, |i| i.0));
        put(count, ids.len() as u32);
        Ok(BK_OK)
    })
}

fn font_err(e: crate::font::FontError) -> i32 {
    let code = match e.kind() {
        crate::font::FontErrorKind::Limit => crate::BK_ERR_LIMIT,
        _ => crate::BK_ERR_DECODE,
    };
    fail(code, format!("the font: {e}"))
}

/// The number of families in a set, to `*count` (bk_sans included).
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_family_count(set: *const BkFontSet, count: *mut usize) -> i32 {
    with_set(set as *mut BkFontSet, |s| {
        *out(count, "the count")? = s.families().len();
        Ok(BK_OK)
    })
}

/// Family `index` of a set's (in the order first added; bk_sans is 0), as text: at most `cap` bytes to `buf`, its
/// full length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_family(
    set: *const BkFontSet,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_set(set as *mut BkFontSet, |s| {
        out(len, "the length")?;
        let f = s.families();
        let name =
            f.get(index).ok_or_else(|| invalid(format!("the set has {} families, not {}", f.len(), index + 1)))?;
        text_out(name, buf, cap, len);
        Ok(BK_OK)
    })
}

fn family_arg<'a>(p: *const c_char, len: usize) -> Result<&'a str, i32> {
    let t = text(p, len, "family name")?;
    if t.is_empty() {
        return Err(invalid("the family name is empty"));
    }
    Ok(t)
}

fn known(ok: bool, family: &str) -> Result<i32, i32> {
    if ok {
        Ok(BK_OK)
    } else {
        Err(invalid(format!("the font set has no family \"{family}\"")))
    }
}

/// Makes a CSS generic family (`serif`, `sans-serif`, `monospace`, `cursive`, `fantasy`, `system-ui`, `ui-serif`,
/// `ui-sans-serif`, `ui-monospace`, `ui-rounded`, `math`, `emoji`, `fangsong`; UTF-8, `generic_len` bytes) give one
/// of the set's families. `BK_ERR_INVALID` for an unknown keyword or family.
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_set_generic(
    set: *mut BkFontSet,
    generic: *const c_char,
    generic_len: usize,
    family: *const c_char,
    family_len: usize,
) -> i32 {
    with_set(set, |s| {
        let g = text(generic, generic_len, "generic family")?;
        let g = crate::text::Generic::from_keyword(g)
            .ok_or_else(|| invalid(format!("\"{g}\" is not a CSS generic family")))?;
        let f = family_arg(family, family_len)?;
        known(s.set_generic(g, f), f)
    })
}

/// Makes one of the set's families the default: what the generic families give when not set (bk_sans until then).
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_set_default_family(
    set: *mut BkFontSet,
    family: *const c_char,
    family_len: usize,
) -> i32 {
    with_set(set, |s| {
        let f = family_arg(family, family_len)?;
        known(s.set_default_family(f), f)
    })
}

/// Adds one of the set's families to its fallback list: tried, in the order added, for characters none of a
/// style's families has, before bk_sans.
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_push_fallback(
    set: *mut BkFontSet,
    family: *const c_char,
    family_len: usize,
) -> i32 {
    with_set(set, |s| {
        let f = family_arg(family, family_len)?;
        known(s.push_fallback(f), f)
    })
}

// ------------------------------------------------------------------ rich text

/// Makes rich text of `text` (UTF-8, `len` bytes) with a root style (CSS declaration text; null with 0 for none:
/// the set's default family at 16 pixels, opaque black). Free with `bk_rich_text_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_new(
    text_ptr: *const c_char,
    len: usize,
    root_css: *const c_char,
    root_len: usize,
    out_rich: *mut *mut BkRichText,
) -> i32 {
    trun(|| {
        let o = out(out_rich, "the new rich text")?;
        let t = text(text_ptr, len, "text")?;
        let root = css_arg(root_css, root_len, "root style")?;
        *o = new_rich(RichText::new(t, root));
        Ok(BK_OK)
    })
}

/// A copy of rich text. Free with `bk_rich_text_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_clone(rich: *const BkRichText, out_rich: *mut *mut BkRichText) -> i32 {
    trun(|| {
        let o = out(out_rich, "the copy")?;
        let r = lock(&*rich_of(rich)?).clone();
        *o = new_rich(r);
        Ok(BK_OK)
    })
}

/// Frees rich text. Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_free(rich: *mut BkRichText) -> i32 {
    remove(&RICH, rich as usize, "rich text")
}

/// How many rich text handles are live.
#[no_mangle]
pub extern "C" fn bk_rich_text_live_handles() -> usize {
    live(&RICH)
}

/// Adds a span: bytes `start` to `end` (on character boundaries) styled by CSS declaration text. Spans nest: a new
/// one lies apart from, inside or around each one there (`BK_ERR_INVALID` if it crosses one's edge); one with the
/// same range as one there is inside it, overriding it.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_push_span(
    rich: *mut BkRichText,
    start: usize,
    end: usize,
    css: *const c_char,
    len: usize,
) -> i32 {
    with_rich(rich, |r| {
        let style = css_arg(css, len, "span's style")?;
        let range = range_ok(r.text(), start, end)?;
        r.push_span(range, style).map_err(|e| invalid(e.message().to_string()))?;
        Ok(BK_OK)
    })
}

/// Adds a span with a tag (0.36), as `bk_rich_text_push_span` adds one: `tag` is a number of your own (0: none)
/// that layout ignores and hit testing reports (`bk_layout_span_at`); in a UI label, a tagged span is a link.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_push_span_tagged(
    rich: *mut BkRichText,
    start: usize,
    end: usize,
    css: *const c_char,
    len: usize,
    tag: u64,
) -> i32 {
    with_rich(rich, |r| {
        let style = css_arg(css, len, "span's style")?;
        let range = range_ok(r.text(), start, end)?;
        r.push_tagged_span(range, style, tag).map_err(|e| invalid(e.message().to_string()))?;
        Ok(BK_OK)
    })
}

/// Span `index`'s tag (0: none; 0.36) to `*tag`.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_span_tag(rich: *const BkRichText, index: usize, tag: *mut u64) -> i32 {
    with_rich(rich as *mut BkRichText, |r| {
        let o = out(tag, "the tag")?;
        let n = r.spans().len();
        let s =
            r.spans().get(index).ok_or_else(|| invalid(format!("the rich text has {n} spans, not {}", index + 1)))?;
        *o = s.tag;
        Ok(BK_OK)
    })
}

/// Replaces the root style (CSS declaration text).
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_set_root(rich: *mut BkRichText, css: *const c_char, len: usize) -> i32 {
    with_rich(rich, |r| {
        r.set_root(css_arg(css, len, "root style")?);
        Ok(BK_OK)
    })
}

/// Replaces bytes `start` to `end` (on character boundaries) with `text` (UTF-8, `len` bytes), carrying the spans
/// along as an editor does (the C API guide has the rules); spans left empty are dropped.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_replace_range(
    rich: *mut BkRichText,
    start: usize,
    end: usize,
    text_ptr: *const c_char,
    len: usize,
) -> i32 {
    with_rich(rich, |r| {
        let t = text(text_ptr, len, "text")?;
        let range = range_ok(r.text(), start, end)?;
        r.replace_range(range, t).map_err(|e| invalid(e.message().to_string()))?;
        Ok(BK_OK)
    })
}

/// The text: at most `cap` bytes to `buf`, its full length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_text(rich: *const BkRichText, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with_rich(rich as *mut BkRichText, |r| {
        out(len, "the length")?;
        text_out(r.text(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The root style as CSS declaration text (its normal form), as `bk_rich_text_text` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_root(rich: *const BkRichText, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with_rich(rich as *mut BkRichText, |r| {
        out(len, "the length")?;
        text_out(&r.root().to_css(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The number of spans, to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_span_count(rich: *const BkRichText, count: *mut usize) -> i32 {
    with_rich(rich as *mut BkRichText, |r| {
        *out(count, "the count")? = r.spans().len();
        Ok(BK_OK)
    })
}

/// Span `index` (in the order added): its bytes to `*start` and `*end` (either may be null), its style as CSS
/// declaration text (normal form) as `bk_rich_text_text` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_rich_text_span(
    rich: *const BkRichText,
    index: usize,
    start: *mut usize,
    end: *mut usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_rich(rich as *mut BkRichText, |r| {
        out(len, "the length")?;
        let n = r.spans().len();
        let s =
            r.spans().get(index).ok_or_else(|| invalid(format!("the rich text has {n} spans, not {}", index + 1)))?;
        put(start, s.range.start);
        put(end, s.range.end);
        text_out(&s.style.to_css(), buf, cap, len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ layouts

/// Lays rich text out in lines with a font set's faces: `options` is options text (`{"width": 200, "align":
/// "center", "tab_size": 4}`; `width` in pixels, left out for no wrapping; `align` one of `start` (`left`), `end`
/// (`right`), `center`, `justify`; `tab_size` in spaces, 8 by default; null with 0 for the defaults). The layout
/// owns a copy of the text and the set. Free with `bk_layout_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_font_set_layout(
    set: *const BkFontSet,
    rich: *const BkRichText,
    options: *const c_char,
    len: usize,
    out_layout: *mut *mut BkLayout,
) -> i32 {
    trun(|| {
        let o = out(out_layout, "the new layout")?;
        let opts = options_arg(options, len, LayoutOptions::new())?;
        let s = lock(&*set_of(set)?).clone();
        let r = lock(&*rich_of(rich)?).clone();
        let l = s.layout(&r, &opts);
        *o = new_layout(s, l);
        Ok(BK_OK)
    })
}

/// Frees a layout. Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_free(layout: *mut BkLayout) -> i32 {
    remove(&LAYOUTS, layout as usize, "layout")
}

/// How many layout handles are live.
#[no_mangle]
pub extern "C" fn bk_layout_live_handles() -> usize {
    live(&LAYOUTS)
}

/// Lays the text out again with options changed: the keys `options` gives change, the others stay.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_relayout(layout: *mut BkLayout, options: *const c_char, len: usize) -> i32 {
    with_layout(layout, |l| {
        let opts = options_arg(options, len, l.layout.options())?;
        l.layout.relayout(&l.set, &opts);
        Ok(BK_OK)
    })
}

/// Lays the text out again at another width, other options unchanged: `width` in pixels (0 to 1e9), or below 0
/// for no wrapping. `BK_ERR_INVALID` for NaN or past 1e9.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_set_width(layout: *mut BkLayout, width: f32) -> i32 {
    with_layout(layout, |l| {
        if width.is_nan() || width > 1e9 {
            return Err(invalid("a layout's width is at most 1e9 pixels (below 0 for no wrapping)"));
        }
        let mut o = l.layout.options();
        o.width = (width >= 0.0).then_some(width);
        l.layout.relayout(&l.set, &o);
        Ok(BK_OK)
    })
}

/// The text laid out: at most `cap` bytes to `buf`, its full length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_text(layout: *const BkLayout, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with_layout(layout, |l| {
        out(len, "the length")?;
        text_out(l.layout.text(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The layout's width (its widest line, hanging white space left out) and height (its line boxes), in pixels;
/// either pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_size(layout: *const BkLayout, width: *mut f32, height: *mut f32) -> i32 {
    with_layout(layout, |l| {
        let (w, h) = l.layout.size();
        put(width, w);
        put(height, h);
        Ok(BK_OK)
    })
}

/// The first line's baseline, in pixels from the top.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_first_baseline(layout: *const BkLayout, baseline: *mut f32) -> i32 {
    with_layout(layout, |l| {
        *out(baseline, "the baseline")? = l.layout.first_baseline();
        Ok(BK_OK)
    })
}

/// The lines (at least one): up to `cap` to `arr`, their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_lines(
    layout: *const BkLayout,
    arr: *mut BkTextLine,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_layout(layout, |l| {
        let v: Vec<BkTextLine> = l.layout.lines().iter().map(c_line).collect();
        list(&v, arr, cap, count)
    })
}

/// The glyphs, placed, in line order: up to `cap` to `arr`, their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_glyphs(
    layout: *const BkLayout,
    arr: *mut BkTextGlyph,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_layout(layout, |l| {
        let v: Vec<BkTextGlyph> = l.layout.glyphs().iter().map(|g| c_glyph(&l.set, g, 0.0, 0.0, g.color)).collect();
        list(&v, arr, cap, count)
    })
}

/// The decoration lines (underlines, overlines, line-throughs): up to `cap` to `arr`, their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_decorations(
    layout: *const BkLayout,
    arr: *mut BkTextDecoration,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_layout(layout, |l| {
        let v: Vec<BkTextDecoration> =
            l.layout.decorations().iter().map(|d| c_decoration(d, 0.0, 0.0, d.color)).collect();
        list(&v, arr, cap, count)
    })
}

/// The grapheme cluster boundary nearest a point (pixels from the top-left corner): its byte offset to `*offset`
/// and its affinity (`BK_TEXT_UPSTREAM` past a wrapped line's end) to `*affinity` (may be null). `BK_ERR_INVALID`
/// for NaN.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_offset_at(
    layout: *const BkLayout,
    x: f32,
    y: f32,
    offset: *mut usize,
    affinity: *mut u32,
) -> i32 {
    with_layout(layout, |l| {
        let o = out(offset, "the offset")?;
        if x.is_nan() || y.is_nan() {
            return Err(invalid("the point is not a number"));
        }
        let (at, a) = l.layout.offset_at(x, y);
        *o = at;
        put(affinity, c_affinity(a));
        Ok(BK_OK)
    })
}

/// The innermost tagged span under a point (pixels from the top-left corner; 0.36): the grapheme cluster whose box
/// holds the point, then of the tagged spans holding it the innermost. Its tag to `*tag` and its whole range to
/// `*start` and `*end` (any may be null), returning 1; 0 when no tagged span lies under the point (between a line's
/// end and the box's edge, above or below the lines, over a line break). `BK_ERR_INVALID` for NaN.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_span_at(
    layout: *const BkLayout,
    x: f32,
    y: f32,
    tag: *mut u64,
    start: *mut usize,
    end: *mut usize,
) -> i32 {
    with_layout(layout, |l| {
        if x.is_nan() || y.is_nan() {
            return Err(invalid("the point is not a number"));
        }
        match l.layout.span_at(x, y) {
            Some(s) => {
                put(tag, s.tag);
                put(start, s.range.start);
                put(end, s.range.end);
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// The caret at a byte offset (on a character boundary; inside a grapheme cluster it goes to the cluster's start)
/// with an affinity: a rectangle one pixel wide, its line box's height.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_caret(
    layout: *const BkLayout,
    offset: usize,
    affinity: u32,
    rect: *mut BkTextRect,
) -> i32 {
    with_layout(layout, |l| {
        let r = out(rect, "the rectangle")?;
        let a = affinity_arg(affinity)?;
        let at = offset_ok(l.layout.text(), offset, "offset")?;
        *r = c_rect(l.layout.caret(at, a));
        Ok(BK_OK)
    })
}

/// The rectangles a selection of bytes `start` to `end` (on character boundaries) covers, one per line: up to
/// `cap` to `arr`, their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_selection_rects(
    layout: *const BkLayout,
    start: usize,
    end: usize,
    arr: *mut BkTextRect,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_layout(layout, |l| {
        let range = range_ok(l.layout.text(), start, end)?;
        let v: Vec<BkTextRect> = l.layout.selection_rects(range).into_iter().map(c_rect).collect();
        list(&v, arr, cap, count)
    })
}

/// Draws the layout onto a surface with its top-left corner at (x, y): underlines and overlines, glyphs,
/// line-throughs, each in its colour.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_draw(layout: *const BkLayout, dst: *mut Surface, x: i32, y: i32) -> i32 {
    with_layout(layout, |l| {
        crate::with_surface(dst, |s| l.layout.draw(&l.set, s, x, y))?;
        Ok(BK_OK)
    })
}

/// The bitmap of one of the layout's glyphs (or any glyph of its set's faces, as `BkTextGlyph` gives it): its size
/// and placement to `*info`, its `width * height` coverage bytes to `buf` (at most `cap`; call with 0 first for the
/// size). Bitmaps up to 512 pixels come from the set's cache; larger ones are drawn each time, within 4096 pixels
/// of the pen. `BK_ERR_INVALID` for a face not in the set, a size outside 0 to 4096, a quarter past 3, an oblique
/// angle of 90 degrees or more, or a bold past 1.
#[no_mangle]
pub unsafe extern "C" fn bk_layout_glyph_bitmap(
    layout: *const BkLayout,
    glyph: *const BkTextGlyph,
    buf: *mut u8,
    cap: usize,
    info: *mut BkTextGlyphBitmap,
) -> i32 {
    with_layout(layout, |l| glyph_bitmap_out(&l.set, glyph, buf, cap, info))
}

/// Draws a layout onto a GPU canvas with its top-left corner at (x, y), as `bk_layout_draw` draws it.
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_draw_layout(
    c: *mut crate::gpu::Canvas,
    layout: *const BkLayout,
    x: i32,
    y: i32,
) -> i32 {
    with_layout(layout, |l| {
        crate::ffi_gpu::with_canvas(c, |c| c.draw_layout(&l.set, &l.layout, x, y))?;
        Ok(BK_OK)
    })
}

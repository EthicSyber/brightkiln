//! The C API for the UI's text (0.35): the glyphs and decorations of `BK_UI_DRAW_LAYOUT` lines for renderers
//! of one's own, the UI's font set, labels that wrap, align, cut with an ellipsis or keep to a number of lines, rich
//! labels, text-field alignment, placeholders and the window's focus; rich text areas and styling their text
//! (0.36). Positions are byte offsets, as layouts and rich text count them (0.36; before, characters).
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, list, lock, out, yes};
use crate::ffi_text::{
    c_decoration, c_glyph, color_floats, css_arg, glyph_bitmap_out, new_rich, new_set, rich_of, BkFontSet, BkRichText,
    BkTextDecoration, BkTextGlyph, BkTextGlyphBitmap,
};
use crate::ffi_tiles::text;
use crate::ffi_ui::{c_layout_line, missing, new_id, ok, text_out, with, BkUi};
use crate::text::{painted, Align};
use crate::ui::{DrawCmd, TextOverflow, Ui, WidgetId};
use crate::{Surface, BK_OK};
use std::os::raw::c_char;

/// `bk_ui_set_text_align`: lines against the start (left) edge (the default).
pub const BK_TEXT_ALIGN_START: u32 = 0;
/// Against the end (right) edge.
pub const BK_TEXT_ALIGN_END: u32 = 1;
/// Centred.
pub const BK_TEXT_ALIGN_CENTER: u32 = 2;
/// Wrapped lines but the last stretched to both edges.
pub const BK_TEXT_ALIGN_JUSTIFY: u32 = 3;

/// `bk_ui_set_text_overflow`: text that does not fit is clipped at the box's edges (the default).
pub const BK_UI_TEXT_OVERFLOW_CLIP: u32 = 0;
/// Cut at a grapheme cluster boundary with an ellipsis after it.
pub const BK_UI_TEXT_OVERFLOW_ELLIPSIS: u32 = 1;

/// The laid-out line of draw command `index` of the last built draw list.
fn layout_cmd(u: &Ui, index: usize) -> Result<(&DrawCmd, usize), i32> {
    c_layout_line(u.last_draw_list(), index).map_err(|none| {
        if none {
            invalid(format!("the draw list has no command {index}"))
        } else {
            invalid(format!("draw command {index} is not a BK_UI_DRAW_LAYOUT line"))
        }
    })
}

/// The glyphs of a `BK_UI_DRAW_LAYOUT` line (command `index` of the last built draw list), placed in physical
/// pixels with the command's position added and their colours as drawn (the command's colour, or a span's own
/// with its alpha scaled by the command's): up to `cap` to `arr`, their number to `*count`. Draw each with the
/// bitmap `bk_ui_glyph_bitmap` gives at (`pen_x + left`, `pen_y - top`); `bk_ui_draw` draws the same pixels.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_draw_layout_glyphs(
    ui: *const BkUi,
    index: usize,
    arr: *mut BkTextGlyph,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(ui as *mut BkUi, |u| {
        let (c, li) = layout_cmd(u, index)?;
        let DrawCmd::Layout { x, y, layout, color, .. } = c else { unreachable!("a layout line") };
        let (ox, oy) = (*x as f32, *y as f32);
        let set = u.font_set();
        let v: Vec<BkTextGlyph> = layout
            .glyphs()
            .iter()
            .filter(|g| g.line == li)
            .map(|g| c_glyph(set, g, ox, oy, color_floats(painted(g.color, Some(*color)))))
            .collect();
        list(&v, arr, cap, count)
    })
}

/// The decoration lines of a `BK_UI_DRAW_LAYOUT` line (command `index`), placed and coloured as
/// `bk_ui_draw_layout_glyphs` places glyphs: up to `cap` to `arr`, their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_draw_layout_decorations(
    ui: *const BkUi,
    index: usize,
    arr: *mut BkTextDecoration,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(ui as *mut BkUi, |u| {
        let (c, li) = layout_cmd(u, index)?;
        let DrawCmd::Layout { x, y, layout, color, .. } = c else { unreachable!("a layout line") };
        let (ox, oy) = (*x as f32, *y as f32);
        let v: Vec<BkTextDecoration> = layout
            .decorations()
            .iter()
            .filter(|d| d.line == li)
            .map(|d| c_decoration(d, ox, oy, color_floats(painted(d.color, Some(*color)))))
            .collect();
        list(&v, arr, cap, count)
    })
}

/// Draws a `BK_UI_DRAW_LAYOUT` line (command `index` of the last built draw list) onto a surface, as
/// `bk_ui_draw` draws it (clips are the caller's).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_draw_layout_to(ui: *const BkUi, index: usize, dst: *mut Surface) -> i32 {
    with(ui as *mut BkUi, |u| {
        let (c, li) = layout_cmd(u, index)?;
        let DrawCmd::Layout { x, y, layout, color, .. } = c else { unreachable!("a layout line") };
        crate::with_surface(dst, |s| layout.draw_lines(u.font_set(), s, *x, *y, li..li + 1, Some(*color)))?;
        Ok(BK_OK)
    })
}

/// The bitmap of a glyph of the UI's font set (as `bk_ui_draw_layout_glyphs` gives it), as `bk_layout_glyph_bitmap`
/// gives bitmaps.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_glyph_bitmap(
    ui: *const BkUi,
    glyph: *const BkTextGlyph,
    buf: *mut u8,
    cap: usize,
    info: *mut BkTextGlyphBitmap,
) -> i32 {
    with(ui as *mut BkUi, |u| glyph_bitmap_out(u.font_set(), glyph, buf, cap, info))
}

/// A copy of the UI's font set (bk_sans and the fonts registered, each a family of its own), for laying text out
/// as the UI does. Free with `bk_font_set_free`; changing it does not change the UI's.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_font_set(ui: *const BkUi, out_set: *mut *mut BkFontSet) -> i32 {
    with(ui as *mut BkUi, |u| {
        let o = out(out_set, "the font set")?;
        *o = new_set(u.font_set().clone());
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ labels

/// Wraps a label at a fixed width in logical pixels (1 to 1e6; its box asks for that width), or 0 to stop (it then
/// wraps at its box's width if `bk_ui_set_wrap` is on). Lines break where Unicode's line breaking allows.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_wrap_width(ui: *mut BkUi, id: u32, width: f32) -> i32 {
    with(ui, |u| ok(u.set_wrap_width(WidgetId(id), (width != 0.0).then_some(width))))
}

/// A label's fixed wrap width to `*width` (0 for none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_wrap_width(ui: *const BkUi, id: u32, width: *mut f32) -> i32 {
    with(ui as *mut BkUi, |u| {
        let o = out(width, "the width")?;
        label(u, id)?;
        *o = u.wrap_width(WidgetId(id)).unwrap_or(0.0);
        Ok(BK_OK)
    })
}

fn label(u: &Ui, id: u32) -> Result<(), i32> {
    if u.kind(WidgetId(id)) == Some(crate::ui::WidgetKind::Label) {
        Ok(())
    } else {
        Err(missing(u, id))
    }
}

/// How a label's lines sit in its box (or its wrap width), or a text input's or text area's in its text box: a
/// `BK_TEXT_ALIGN_*`. A line wider than the box starts at its start.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_text_align(ui: *mut BkUi, id: u32, align: u32) -> i32 {
    with(ui, |u| {
        let a = match align {
            BK_TEXT_ALIGN_START => Align::Start,
            BK_TEXT_ALIGN_END => Align::End,
            BK_TEXT_ALIGN_CENTER => Align::Center,
            BK_TEXT_ALIGN_JUSTIFY => Align::Justify,
            _ => return Err(invalid(format!("unknown text alignment {align} (a BK_TEXT_ALIGN_*)"))),
        };
        ok(u.set_text_align(WidgetId(id), a))
    })
}

/// A label's, text input's or text area's text alignment (a `BK_TEXT_ALIGN_*`) to `*align`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_align(ui: *const BkUi, id: u32, align: *mut u32) -> i32 {
    with(ui as *mut BkUi, |u| {
        let o = out(align, "the alignment")?;
        *o = match u.text_align(WidgetId(id)).ok_or_else(|| missing(u, id))? {
            Align::Start => BK_TEXT_ALIGN_START,
            Align::End => BK_TEXT_ALIGN_END,
            Align::Center => BK_TEXT_ALIGN_CENTER,
            Align::Justify => BK_TEXT_ALIGN_JUSTIFY,
        };
        Ok(BK_OK)
    })
}

/// What a label does with text that does not fit: a `BK_UI_TEXT_OVERFLOW_*`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_text_overflow(ui: *mut BkUi, id: u32, overflow: u32) -> i32 {
    with(ui, |u| {
        let o = match overflow {
            BK_UI_TEXT_OVERFLOW_CLIP => TextOverflow::Clip,
            BK_UI_TEXT_OVERFLOW_ELLIPSIS => TextOverflow::Ellipsis,
            _ => return Err(invalid(format!("unknown text overflow {overflow} (a BK_UI_TEXT_OVERFLOW_*)"))),
        };
        ok(u.set_text_overflow(WidgetId(id), o))
    })
}

/// A label's overflow setting (a `BK_UI_TEXT_OVERFLOW_*`) to `*overflow`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_overflow(ui: *const BkUi, id: u32, overflow: *mut u32) -> i32 {
    with(ui as *mut BkUi, |u| {
        let o = out(overflow, "the overflow")?;
        *o = match u.text_overflow(WidgetId(id)).ok_or_else(|| missing(u, id))? {
            TextOverflow::Clip => BK_UI_TEXT_OVERFLOW_CLIP,
            TextOverflow::Ellipsis => BK_UI_TEXT_OVERFLOW_ELLIPSIS,
        };
        Ok(BK_OK)
    })
}

/// Shows at most `lines` lines of a label (its box asks for no more), or all with 0. With an ellipsis overflow
/// the last line shown ends in one when lines are left out.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_max_lines(ui: *mut BkUi, id: u32, lines: usize) -> i32 {
    with(ui, |u| ok(u.set_max_lines(WidgetId(id), (lines != 0).then_some(lines))))
}

/// A label's line limit to `*lines` (0 for none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_max_lines(ui: *const BkUi, id: u32, lines: *mut usize) -> i32 {
    with(ui as *mut BkUi, |u| {
        let o = out(lines, "the line limit")?;
        label(u, id)?;
        *o = u.max_lines(WidgetId(id)).unwrap_or(0);
        Ok(BK_OK)
    })
}

/// 1 if a label's text was not all shown at the last draw (cut with an ellipsis, lines left out, or clipped by its
/// box), else 0 (also for other widgets).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_truncated(ui: *const BkUi, id: u32) -> i32 {
    with(ui as *mut BkUi, |u| Ok(yes(u.is_truncated(WidgetId(id)))))
}

/// Adds a label showing rich text (copied): its spans' styles over the label's font, the theme's text size and
/// colour (text without a colour of its own takes the theme's) and line height. `bk_ui_text` gives its plain text,
/// and `bk_ui_set_text` makes it plain again.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_rich_label(
    ui: *mut BkUi,
    parent: u32,
    rich: *const BkRichText,
    id: *mut u32,
) -> i32 {
    let mut r = None;
    let code = crate::ffi_text::trun(|| {
        r = Some(lock(&*rich_of(rich)?).clone());
        Ok(BK_OK)
    });
    let Some(r) = r else { return code };
    with(ui, |u| new_id(u.add_rich_label(WidgetId(parent), &r), id))
}

/// Shows rich text (copied) in a label, or in a text area (0.36: its spans folded into flat runs, its text going
/// in as typed text does, the caret to the end, the history cleared; see `bk_ui_add_rich_text_area`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_rich_text(ui: *mut BkUi, id: u32, rich: *const BkRichText) -> i32 {
    let mut r = None;
    let code = crate::ffi_text::trun(|| {
        r = Some(lock(&*rich_of(rich)?).clone());
        Ok(BK_OK)
    });
    let Some(r) = r else { return code };
    with(ui, |u| ok(u.set_rich_text(WidgetId(id), &r)))
}

/// A copy of a rich label's rich text, or of a rich text area's read back (0.36: flat, one span per run of one
/// style, links as tagged spans around them), as a new handle to `*out_rich` (free with `bk_rich_text_free`), or
/// null for a plain label or text area.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_rich_text(ui: *const BkUi, id: u32, out_rich: *mut *mut BkRichText) -> i32 {
    with(ui as *mut BkUi, |u| {
        let o = out(out_rich, "the rich text")?;
        if u.kind(WidgetId(id)) != Some(crate::ui::WidgetKind::TextArea) {
            label(u, id)?;
        }
        *o = u.rich_text(WidgetId(id)).map_or(std::ptr::null_mut(), |r| new_rich(r.clone()));
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ rich text areas (0.36)

/// Adds a text area showing rich text (copied; 0.36): its spans folded into flat runs of one style and one tag
/// each, under its root style (over the area's font, size and colour). `bk_ui_rich_text` reads it back flat: the
/// same look, not the same nesting. Typed text takes the style of the character before it (at a line's start, the
/// one after), and a link's tag only inside the link.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_rich_text_area(
    ui: *mut BkUi,
    parent: u32,
    rich: *const BkRichText,
    id: *mut u32,
) -> i32 {
    let mut r = None;
    let code = crate::ffi_text::trun(|| {
        r = Some(lock(&*rich_of(rich)?).clone());
        Ok(BK_OK)
    });
    let Some(r) = r else { return code };
    with(ui, |u| new_id(u.add_rich_text_area(WidgetId(parent), &r), id))
}

/// Applies a style (CSS declaration text, `len` bytes) to bytes `start` to `end` of a text area, property by
/// property: what it sets replaces what the text had, what it leaves out stays (`em` sizes of the area's root size,
/// `bolder` from the root's weight). One undo step (none when nothing changes); the selection stays; no event. With
/// `start == end` at the caret and nothing selected, the style is merged into what the next typed text takes.
/// `BK_ERR_INVALID` for widgets other than text areas.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_apply_text_style(
    ui: *mut BkUi,
    id: u32,
    start: usize,
    end: usize,
    css: *const c_char,
    len: usize,
) -> i32 {
    with(ui, |u| {
        let st = css_arg(css, len, "style")?;
        ok(u.apply_text_style(WidgetId(id), start, end, &st))
    })
}

/// `bk_ui_apply_text_style` on a text area's selection.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_style_selection(ui: *mut BkUi, id: u32, css: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let st = css_arg(css, len, "style")?;
        ok(u.style_selection(WidgetId(id), &st))
    })
}

/// Takes properties off bytes `start` to `end` of a text area, back to its root style's: `properties` is a
/// comma-separated list of CSS property names (`len` bytes; `font` and `text-decoration` name all of theirs), empty
/// for every property. Links stay. One undo step, as `bk_ui_apply_text_style`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_clear_text_style(
    ui: *mut BkUi,
    id: u32,
    start: usize,
    end: usize,
    properties: *const c_char,
    len: usize,
) -> i32 {
    with(ui, |u| {
        let t = if len == 0 { "" } else { text(properties, len, "property list")? };
        let names: Vec<&str> = t.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
        ok(u.clear_text_style(WidgetId(id), start, end, &names))
    })
}

/// Makes bytes `start` to `end` of a text area a link with `tag` (a number of the program's own), or no link with
/// 0, as one undo step.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_text_link(ui: *mut BkUi, id: u32, start: usize, end: usize, tag: u64) -> i32 {
    with(ui, |u| ok(u.set_text_link(WidgetId(id), start, end, tag)))
}

/// The style of bytes `start` to `end` of a text area as CSS declaration text (at most `cap` bytes to `buf`, its
/// full length to `*len`), for a toolbar: every property with its value there, resolved (`font-weight: 400`, the
/// size in pixels, the theme's text colour), and left out where the range's text differs in it. With
/// `start == end`, the style text typed there would take. `BK_ERR_INVALID` for other widgets.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_style_at(
    ui: *mut BkUi,
    id: u32,
    start: usize,
    end: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        if u.kind(WidgetId(id)) != Some(crate::ui::WidgetKind::TextArea) {
            return Err(missing(u, id));
        }
        let n = u.text_len(WidgetId(id)).unwrap_or(0);
        let st = u.text_style_at(WidgetId(id), start, end).ok_or_else(|| {
            invalid(format!("the range {start}..{end} is not one of the text's {n} bytes on character boundaries"))
        })?;
        text_out(&st.to_css(), buf, cap, len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ text fields and the window

/// Sets a text input's or text area's placeholder: text shown, in the style's disabled text colour, while the field
/// is empty (until typing; empty for none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_placeholder(ui: *mut BkUi, id: u32, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "placeholder")?;
        ok(u.set_placeholder(WidgetId(id), t))
    })
}

/// A text input's or text area's placeholder, as `bk_ui_text` gives text (empty for none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_placeholder(ui: *const BkUi, id: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(ui as *mut BkUi, |u| {
        out(len, "the length")?;
        let p = u.placeholder(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        text_out(p, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Tells the UI whether its window has the keyboard focus (`focused` not 0; true at first): while it does not, the
/// focused text field's caret is hidden and does not blink. `bk_ui_handle_event` does this for the focus events.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_window_focus(ui: *mut BkUi, focused: i32) -> i32 {
    with(ui, |u| {
        u.set_window_focus(focused != 0);
        Ok(BK_OK)
    })
}

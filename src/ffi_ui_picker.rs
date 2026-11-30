//! C interface to the UI's colour picker, the colour dialog, recent colours and the images the UI owns (see
//! `ui/picker.rs` and `ui/owned.rs` for how they behave; the conventions are those of `ffi_ui.rs`). Colours are four
//! `uint16_t` codes (red, green, blue, alpha) at a depth of 8 or 16 bits; recent colours are always 16-bit codes.

use crate::ffi_collide::{invalid, out, put};
use crate::ffi_tiles::text;
use crate::ffi_ui::{err, live, new_id, ok, read, text_out, with, BkUi};
use crate::surface::Surface;
use crate::ui::{ImageId, PickerPart, Ui, WidgetId};
use crate::{Color, BK_OK};
use std::os::raw::c_char;

/// `bk_ui_color_picker_part`: the HSV square.
pub const BK_UI_PICKER_SQUARE: u32 = 0;
/// The hue strip.
pub const BK_UI_PICKER_HUE: u32 = 1;
/// The alpha strip.
pub const BK_UI_PICKER_ALPHA: u32 = 2;
/// The old colour's swatch.
pub const BK_UI_PICKER_OLD: u32 = 3;
/// The new colour's swatch.
pub const BK_UI_PICKER_NEW: u32 = 4;
/// The red field.
pub const BK_UI_PICKER_RED: u32 = 5;
/// The green field.
pub const BK_UI_PICKER_GREEN: u32 = 6;
/// The blue field.
pub const BK_UI_PICKER_BLUE: u32 = 7;
/// The alpha field.
pub const BK_UI_PICKER_OPACITY: u32 = 8;
/// The hue field (degrees).
pub const BK_UI_PICKER_HUE_FIELD: u32 = 9;
/// The saturation field (percent).
pub const BK_UI_PICKER_SATURATION: u32 = 10;
/// The value field (percent).
pub const BK_UI_PICKER_VALUE: u32 = 11;
/// The hex field.
pub const BK_UI_PICKER_HEX: u32 = 12;

fn part(p: u32) -> Result<PickerPart, i32> {
    use PickerPart::*;
    const ALL: [PickerPart; 13] =
        [Square, Hue, Alpha, Old, New, Red, Green, Blue, Opacity, HueField, Saturation, Value, Hex];
    ALL.get(p as usize).copied().ok_or_else(|| invalid(format!("{p} is not a BK_UI_PICKER_* value")))
}

fn picker(u: &Ui, id: u32) -> Result<WidgetId, i32> {
    let w = live(u, id)?;
    u.color_picker_depth(w).ok_or_else(|| invalid(format!("widget {id} is not a colour picker")))?;
    Ok(w)
}

fn codes(p: *const u16) -> Result<[u16; 4], i32> {
    let p = read(p as *const [u16; 4], "colour")?;
    Ok(*p)
}

fn bits(b: u32) -> Result<u8, i32> {
    match b {
        8 | 16 => Ok(b as u8),
        _ => Err(invalid(format!("{b} is not a depth (8 or 16 bits)"))),
    }
}

// ------------------------------------------------------------------ the picker

/// Adds a colour picker holding `rgba` (four codes at `depth` bits: 8 or 16) and gives its id.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_color_picker(
    ui: *mut BkUi,
    parent: u32,
    rgba: *const u16,
    depth: u32,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let c = codes(rgba)?;
        let b = bits(depth)?;
        new_id(u.add_color_picker(WidgetId(parent), c, b), id)
    })
}

/// A picker's colour: four codes into `rgba`, and its depth into `*depth` (8 or 16; null to skip).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_color_picker_value(ui: *const BkUi, id: u32, rgba: *mut u16, depth: *mut u32) -> i32 {
    with(ui, |u| {
        let p = picker(u, id)?;
        let o = out(rgba as *mut [u16; 4], "colour")?;
        *o = u.color_picker_value(p).unwrap_or_default();
        put(depth, u32::from(u.color_picker_depth(p).unwrap_or(8)));
        Ok(BK_OK)
    })
}

/// Sets a picker's colour (four codes at its depth); it also becomes the old colour. Queues nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_color_picker_value(ui: *mut BkUi, id: u32, rgba: *const u16) -> i32 {
    with(ui, |u| {
        let p = picker(u, id)?;
        ok(u.set_color_picker_value(p, codes(rgba)?))
    })
}

/// A picker's colour as four floats from 0 to 1 (code / largest code).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_color_picker_float(ui: *const BkUi, id: u32, rgba: *mut f32) -> i32 {
    with(ui, |u| {
        let p = picker(u, id)?;
        *out(rgba as *mut [f32; 4], "colour")? = u.color_picker_f32(p).unwrap_or_default();
        Ok(BK_OK)
    })
}

/// Sets a picker's colour from four floats from 0 to 1 (each rounded to the nearest code; NaN refused).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_color_picker_float(ui: *mut BkUi, id: u32, rgba: *const f32) -> i32 {
    with(ui, |u| {
        let p = picker(u, id)?;
        let c = *read(rgba as *const [f32; 4], "colour")?;
        ok(u.set_color_picker_f32(p, c))
    })
}

/// A picker's hue (degrees), saturation and value (0 to 1) into `hsv[3]`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_color_picker_hsv(ui: *const BkUi, id: u32, hsv: *mut f64) -> i32 {
    with(ui, |u| {
        let p = picker(u, id)?;
        *out(hsv as *mut [f64; 3], "hsv")? = u.color_picker_hsv(p).unwrap_or_default();
        Ok(BK_OK)
    })
}

/// Changes a picker's depth (8 or 16 bits); its codes convert (16 to 8 rounds to the nearest).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_color_picker_depth(ui: *mut BkUi, id: u32, depth: u32) -> i32 {
    with(ui, |u| {
        let p = picker(u, id)?;
        ok(u.set_color_picker_depth(p, bits(depth)?))
    })
}

/// Sets a picker's preset swatches: `n` colours as `0xRRGGBBAA` (at most 16).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_color_picker_swatches(ui: *mut BkUi, id: u32, colors: *const u32, n: usize) -> i32 {
    with(ui, |u| {
        let p = picker(u, id)?;
        if n > 16 {
            return Err(invalid("at most 16 swatches"));
        }
        let cs: Vec<Color> = if n == 0 {
            Vec::new()
        } else {
            read(colors, "colours")?;
            // SAFETY: the caller promises `n` readable values at a non-null `colors`.
            unsafe { std::slice::from_raw_parts(colors, n) }.iter().map(|&c| Color::from_u32(c)).collect()
        };
        ok(u.set_color_picker_swatches(p, &cs))
    })
}

/// The widget a picker is made of for a `BK_UI_PICKER_*` part (to focus or style it).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_color_picker_part(ui: *const BkUi, id: u32, which: u32, widget: *mut u32) -> i32 {
    with(ui, |u| {
        let p = picker(u, id)?;
        let o = out(widget, "the widget id")?;
        *o = u.color_picker_part(p, part(which)?).map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

/// Reads colour text (`#rrggbb`, `#rrggbbaa`, `#rrrrggggbbbb` or `#rrrrggggbbbbaaaa`, `#` optional) into four codes at
/// `depth` bits.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_parse_color(s: *const c_char, len: usize, depth: u32, rgba: *mut u16) -> i32 {
    crate::ffi_collide::run(|| {
        let t = text(s, len, "colour text")?;
        let b = bits(depth)?;
        let o = out(rgba as *mut [u16; 4], "colour")?;
        *o = crate::ui::parse_color_text(t, b).map_err(err)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ recent colours and the colour dialog

/// The recent colours (16-bit codes, newest first), four codes each, as `(rgba, cap, *count)`: `cap` colours fit
/// in `rgba` (`4 * cap` values).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_recent_colors(ui: *const BkUi, rgba: *mut u16, cap: usize, count: *mut usize) -> i32 {
    with(ui, |u| {
        let all = u.recent_colors().to_vec();
        let n = out(count, "the count")?;
        *n = all.len();
        if all.len() <= cap && !all.is_empty() {
            let o = out(rgba, "colours")?;
            // SAFETY: the caller promises `4 * cap` writable values at a non-null `rgba`.
            let dst = unsafe { std::slice::from_raw_parts_mut(o as *mut u16, 4 * all.len()) };
            for (d, c) in dst.as_chunks_mut::<4>().0.iter_mut().zip(&all) {
                *d = *c;
            }
        }
        Ok(BK_OK)
    })
}

/// Puts a colour (16-bit codes) first in the recent colours.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_recent_color(ui: *mut BkUi, rgba: *const u16) -> i32 {
    with(ui, |u| {
        u.add_recent_color(codes(rgba)?);
        Ok(BK_OK)
    })
}

/// Replaces the recent colours with `n` colours (16-bit codes, four each; at most 16).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_recent_colors(ui: *mut BkUi, rgba: *const u16, n: usize) -> i32 {
    with(ui, |u| {
        if n > 16 {
            return Err(invalid("at most 16 recent colours"));
        }
        let cs: Vec<[u16; 4]> = if n == 0 {
            Vec::new()
        } else {
            read(rgba, "colours")?;
            // SAFETY: the caller promises `4 * n` readable values at a non-null `rgba`.
            let all = unsafe { std::slice::from_raw_parts(rgba, 4 * n) };
            all.as_chunks::<4>().0.to_vec()
        };
        ok(u.set_recent_colors(&cs))
    })
}

/// The recent colours as text (one `#rrrrggggbbbb[aaaa]` per line, alpha only when not opaque), as `bk_ui_text`
/// gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_recent_colors_text(ui: *const BkUi, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(ui, |u| {
        text_out(&u.recent_colors_text(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Reads the recent colours from text (one colour per line); all or nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_recent_colors_text(ui: *mut BkUi, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "recent colours text")?;
        ok(u.set_recent_colors_text(t))
    })
}

/// Opens a colour dialog (a picker holding `rgba` at `depth` bits, OK answering 1 and Cancel 2) and gives its id; read
/// the colour from `bk_ui_dialog_color_picker` when it closes (OK also adds it to the recent colours). It stays until
/// removed.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_color_dialog(
    ui: *mut BkUi,
    title: *const c_char,
    len: usize,
    rgba: *const u16,
    depth: u32,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(title, len, "dialog title")?;
        let c = codes(rgba)?;
        let b = bits(depth)?;
        new_id(u.color_dialog(t, c, b), id)
    })
}

/// The picker of a colour dialog (0 for other dialogs).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dialog_color_picker(ui: *const BkUi, dialog: u32, picker: *mut u32) -> i32 {
    with(ui, |u| {
        let d = live(u, dialog)?;
        *out(picker, "the picker id")? = u.dialog_color_picker(d).map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ images

/// The size of an image: a registered one, or one the UI owns (ids from `0x80000000`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_image_size(ui: *const BkUi, image: u32, width: *mut u32, height: *mut u32) -> i32 {
    with(ui, |u| {
        let w = out(width, "the width")?;
        let h = out(height, "the height")?;
        let s = u.image_pixels(ImageId(image)).ok_or_else(|| err(crate::ui::UiError::NoSuchImage))?;
        (*w, *h) = (s.width(), s.height());
        Ok(BK_OK)
    })
}

/// Copies an image's pixels (a registered one, or one the UI owns) into `dst`, which takes its size (for drawing the
/// draw list yourself).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_image_read(ui: *const BkUi, image: u32, dst: *mut Surface) -> i32 {
    with(ui, |u| {
        read(dst as *const Surface, "surface")?;
        let s = u.image_pixels(ImageId(image)).ok_or_else(|| err(crate::ui::UiError::NoSuchImage))?;
        // SAFETY: `read` checked it is not null; the caller promises a writable surface.
        let d = unsafe { &mut *dst };
        *d = s.clone();
        Ok(BK_OK)
    })
}

/// The widget an image the UI owns was made for: 1 with it in `*widget`, or 0 for a registered image or a freed id.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_image_owner(ui: *const BkUi, image: u32, widget: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(widget, "the widget id")?;
        Ok(match u.image_owner(ImageId(image)) {
            Some(w) => {
                *o = w.0;
                1
            }
            None => 0,
        })
    })
}

/// How many images the UI owns now (freed with their widgets; for finding leaks).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_owned_image_count(ui: *const BkUi, count: *mut usize) -> i32 {
    with(ui, |u| {
        *out(count, "the count")? = u.owned_image_count();
        Ok(BK_OK)
    })
}

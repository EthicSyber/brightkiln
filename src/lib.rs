//! brightkiln: C ABI over the safe core.
//!
//! Conventions: handles are opaque and owned by the caller until the matching `*_free`;
//! every call null-checks, validates lengths, never unwinds across the boundary, and
//! returns 0 on success or a negative `BK_ERR_*` code.

#![allow(clippy::missing_safety_doc)]
// Newer clippy (1.88+) suggests `as_chunks` here, which does not exist on older toolchains.
// Revisit when the minimum supported Rust version is raised.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

mod image_io;
pub mod present;
mod surface;
mod text;

#[cfg(feature = "gpu")]
pub mod gpu;

#[cfg(feature = "gpu")]
mod ffi_gpu;
#[cfg(feature = "window")]
mod ffi_window;

#[cfg(feature = "window")]
mod display;
#[cfg(feature = "window")]
pub use display::{
    Display, InputEvent, RunEvent, BK_EV_KEYDOWN, BK_EV_KEYUP, BK_EV_MOUSEDOWN, BK_EV_MOUSEMOTION, BK_EV_MOUSEUP,
    BK_EV_QUIT, BK_EV_RESIZED,
};

pub use surface::{Color, Rect, Surface, BK_MAX_PIXELS};
pub use text::Font;

pub mod imageio {
    pub use crate::image_io::{decode, encode_png};
}

use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};

pub const BK_OK: i32 = 0;
pub const BK_ERR_NULL: i32 = -1;
pub const BK_ERR_PANIC: i32 = -2;
pub const BK_ERR_DISPLAY: i32 = -3;
pub const BK_ERR_INVALID: i32 = -4;
pub const BK_ERR_DECODE: i32 = -5;
/// The GPU reported a failure; `bk_last_error_message` says what.
pub const BK_ERR_GPU: i32 = -6;

/// Maximum polygon vertex count accepted over the C ABI.
pub const BK_MAX_POLY_POINTS: usize = 1 << 20;

thread_local! {
    static LAST_ERROR: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Remember a human-readable message for the most recent failure on this thread.
#[cfg_attr(not(any(feature = "window", feature = "gpu")), allow(dead_code))] // only the window and GPU paths report errors
pub(crate) fn set_last_error(msg: impl Into<String>) {
    LAST_ERROR.with(|e| *e.borrow_mut() = msg.into());
}

/// Copy `s` into `buf` (at most `cap` bytes, no terminator) and return the full length of `s`.
pub(crate) unsafe fn copy_out(s: &str, buf: *mut u8, cap: usize) -> usize {
    let b = s.as_bytes();
    if !buf.is_null() && cap > 0 {
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len().min(cap));
    }
    b.len()
}

/// Message describing the last failure on this thread (UTF-8, not NUL-terminated). Returns its full
/// length; pass a null buffer to ask for the length first.
#[no_mangle]
pub unsafe extern "C" fn bk_last_error_message(buf: *mut u8, cap: usize) -> usize {
    LAST_ERROR.with(|e| copy_out(&e.borrow(), buf, cap))
}

fn guard<F: FnOnce() -> i32>(f: F) -> i32 {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(BK_ERR_PANIC)
}

unsafe fn bytes<'a>(p: *const u8, len: usize) -> Option<&'a [u8]> {
    if len > isize::MAX as usize {
        None
    } else if len == 0 {
        Some(&[])
    } else if p.is_null() {
        None
    } else {
        Some(std::slice::from_raw_parts(p, len))
    }
}

unsafe fn text_arg<'a>(p: *const c_char, len: usize) -> Option<&'a str> {
    std::str::from_utf8(bytes(p as *const u8, len)?).ok()
}

macro_rules! surf {
    ($p:expr) => {
        match unsafe { $p.as_mut() } {
            Some(s) => s,
            None => return BK_ERR_NULL,
        }
    };
}

#[no_mangle]
pub extern "C" fn bk_version() -> u32 {
    0x0000_0b00
}

// ------------------------------------------------------------------ surfaces

/// Returns null if the size is too large (see `BK_MAX_PIXELS`) or allocation fails.
#[no_mangle]
pub extern "C" fn bk_surface_new(w: u32, h: u32) -> *mut Surface {
    catch_unwind(|| Surface::try_new(w, h).map_or(std::ptr::null_mut(), |s| Box::into_raw(Box::new(s))))
        .unwrap_or(std::ptr::null_mut())
}

/// Copies `len` RGBA bytes; `len` must equal w*h*4.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_from_rgba(w: u32, h: u32, data: *const u8, len: usize) -> *mut Surface {
    let Some(d) = bytes(data, len) else { return std::ptr::null_mut() };
    catch_unwind(AssertUnwindSafe(|| {
        Surface::from_rgba(w, h, d.to_vec()).map_or(std::ptr::null_mut(), |s| Box::into_raw(Box::new(s)))
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Decode PNG/JPEG bytes. Returns null on any failure.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_load(data: *const u8, len: usize) -> *mut Surface {
    let Some(d) = bytes(data, len) else { return std::ptr::null_mut() };
    catch_unwind(AssertUnwindSafe(|| image_io::decode(d).map_or(std::ptr::null_mut(), |s| Box::into_raw(Box::new(s)))))
        .unwrap_or(std::ptr::null_mut())
}

/// Encode as PNG. On success `*out`/`*out_len` describe a buffer to release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_encode_png(s: *const Surface, out: *mut *mut u8, out_len: *mut usize) -> i32 {
    let (Some(s), false, false) = (s.as_ref(), out.is_null(), out_len.is_null()) else { return BK_ERR_NULL };
    guard(|| match image_io::encode_png(s) {
        Ok(v) => {
            let b = v.into_boxed_slice();
            *out_len = b.len();
            *out = Box::into_raw(b) as *mut u8;
            BK_OK
        }
        Err(_) => BK_ERR_DECODE,
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_buffer_free(p: *mut u8, len: usize) {
    if !p.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len)));
    }
}

#[no_mangle]
pub unsafe extern "C" fn bk_surface_free(s: *mut Surface) {
    if !s.is_null() {
        drop(Box::from_raw(s));
    }
}

#[no_mangle]
pub unsafe extern "C" fn bk_surface_width(s: *const Surface) -> u32 {
    s.as_ref().map_or(0, |s| s.width())
}

#[no_mangle]
pub unsafe extern "C" fn bk_surface_height(s: *const Surface) -> u32 {
    s.as_ref().map_or(0, |s| s.height())
}

/// Pointer to w*h*4 RGBA bytes; valid until the surface is freed.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_pixels(s: *const Surface) -> *const u8 {
    s.as_ref().map_or(std::ptr::null(), |s| s.as_bytes().as_ptr())
}

#[no_mangle]
pub unsafe extern "C" fn bk_surface_fill(s: *mut Surface, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.fill(Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_surface_set_pixel(s: *mut Surface, x: i32, y: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.set(x, y, Color::from_u32(rgba));
        BK_OK
    })
}

/// Writes the pixel as 0xRRGGBBAA to `*out`; BK_ERR_INVALID if out of bounds.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_get_pixel(s: *const Surface, x: i32, y: i32, out: *mut u32) -> i32 {
    let (Some(s), false) = (s.as_ref(), out.is_null()) else { return BK_ERR_NULL };
    match s.get(x, y) {
        Some(c) => {
            *out = c.to_u32();
            BK_OK
        }
        None => BK_ERR_INVALID,
    }
}

// ------------------------------------------------------------------- drawing

#[no_mangle]
pub unsafe extern "C" fn bk_draw_rect(s: *mut Surface, x: i32, y: i32, w: i32, h: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.rect(Rect { x, y, w, h }, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_draw_rect_outline(
    s: *mut Surface,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    thickness: i32,
    rgba: u32,
) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.rect_outline(Rect { x, y, w, h }, thickness, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_draw_line(s: *mut Surface, x0: i32, y0: i32, x1: i32, y1: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.line(x0, y0, x1, y1, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_draw_line_thick(
    s: *mut Surface,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    width: f32,
    rgba: u32,
) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.line_thick(x0, y0, x1, y1, width, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_draw_circle(s: *mut Surface, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.circle(cx, cy, r, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_draw_circle_outline(s: *mut Surface, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.circle_outline(cx, cy, r, Color::from_u32(rgba));
        BK_OK
    })
}

/// `pts` holds `n` (x, y) pairs, i.e. 2*n i32 values.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_polygon(s: *mut Surface, pts: *const i32, n: usize, rgba: u32) -> i32 {
    let s = surf!(s);
    if n > BK_MAX_POLY_POINTS {
        return BK_ERR_INVALID;
    }
    if n > 0 && pts.is_null() {
        return BK_ERR_NULL;
    }
    let raw: &[i32] = if n == 0 { &[] } else { std::slice::from_raw_parts(pts, n * 2) };
    guard(|| {
        let v: Vec<(i32, i32)> = raw.chunks_exact(2).map(|c| (c[0], c[1])).collect();
        s.polygon(&v, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_blit(dst: *mut Surface, src: *const Surface, x: i32, y: i32) -> i32 {
    if dst.is_null() || src.is_null() {
        return BK_ERR_NULL;
    }
    // Compare the raw pointers *before* creating any references: a `&mut` and a `&` to the same
    // surface existing together is undefined behaviour in Rust, even if we return right after.
    if std::ptr::eq(dst as *const Surface, src) {
        return BK_ERR_INVALID; // a surface cannot be blitted onto itself
    }
    let (dst, src) = (&mut *dst, &*src);
    guard(|| {
        dst.blit(src, x, y);
        BK_OK
    })
}

// --------------------------------------------------------------------- fonts

/// Parse TTF/OTF bytes. Returns null on failure.
#[no_mangle]
pub unsafe extern "C" fn bk_font_load(data: *const u8, len: usize) -> *mut Font {
    let Some(d) = bytes(data, len) else { return std::ptr::null_mut() };
    catch_unwind(AssertUnwindSafe(|| Font::from_bytes(d).map_or(std::ptr::null_mut(), |f| Box::into_raw(Box::new(f)))))
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub unsafe extern "C" fn bk_font_free(f: *mut Font) {
    if !f.is_null() {
        drop(Box::from_raw(f));
    }
}

/// Draw UTF-8 `text` (`len` bytes) with its top-left at (x, y).
#[no_mangle]
pub unsafe extern "C" fn bk_font_draw(
    f: *mut Font,
    dst: *mut Surface,
    text: *const c_char,
    len: usize,
    x: i32,
    y: i32,
    px: f32,
    rgba: u32,
) -> i32 {
    let (Some(f), Some(dst)) = (f.as_mut(), dst.as_mut()) else { return BK_ERR_NULL };
    let Some(t) = text_arg(text, len) else { return BK_ERR_INVALID };
    guard(|| {
        f.draw(dst, t, x, y, px, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_font_measure(
    f: *mut Font,
    text: *const c_char,
    len: usize,
    px: f32,
    w: *mut i32,
    h: *mut i32,
) -> i32 {
    let (Some(f), false, false) = (f.as_mut(), w.is_null(), h.is_null()) else { return BK_ERR_NULL };
    let Some(t) = text_arg(text, len) else { return BK_ERR_INVALID };
    guard(|| {
        let (mw, mh) = f.measure(t, px);
        *w = mw;
        *h = mh;
        BK_OK
    })
}

// ---------------------------------------------------------------- display

#[cfg(feature = "window")]
mod display_ffi {
    use super::*;
    use std::ffi::{c_char, CStr};

    unsafe fn cstr(p: *const c_char) -> String {
        if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }

    /// Must be called on the main thread (required on macOS). Returns null on failure.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_open(w: u32, h: u32, title: *const c_char) -> *mut Display {
        let title = cstr(title);
        match catch_unwind(AssertUnwindSafe(|| Display::open(w, h, &title))) {
            Ok(Ok(d)) => Box::into_raw(Box::new(d)),
            Ok(Err(e)) => {
                set_last_error(format!("display open failed: {e}"));
                eprintln!("brightkiln: display open failed: {e}");
                std::ptr::null_mut()
            }
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn bk_display_close(d: *mut Display) {
        if !d.is_null() {
            drop(Box::from_raw(d));
        }
    }

    /// The window's framebuffer; owned by the display, valid until `bk_display_close`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_surface(d: *mut Display) -> *mut Surface {
        if d.is_null() {
            std::ptr::null_mut()
        } else {
            (*d).surface_ptr()
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn bk_display_flip(d: *mut Display) -> i32 {
        if d.is_null() {
            return BK_ERR_NULL;
        }
        match catch_unwind(AssertUnwindSafe(|| (*d).flip())) {
            Ok(Ok(())) => BK_OK,
            Ok(Err(_)) => -3,
            Err(_) => BK_ERR_PANIC,
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_title(d: *mut Display, title: *const c_char) -> i32 {
        if d.is_null() {
            return BK_ERR_NULL;
        }
        (*d).set_title(&cstr(title));
        BK_OK
    }

    /// 1 = event written to `out`, 0 = queue empty, <0 = error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_poll(d: *mut Display, out: *mut InputEvent) -> i32 {
        if d.is_null() || out.is_null() {
            return BK_ERR_NULL;
        }
        match catch_unwind(AssertUnwindSafe(|| (*d).poll())) {
            Ok(Some(e)) => {
                *out = e;
                1
            }
            Ok(None) => 0,
            Err(_) => BK_ERR_PANIC,
        }
    }
}

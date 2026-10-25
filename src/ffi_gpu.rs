//! C ABI for the GPU renderer (feature `gpu`).
//!
//! Same conventions as the rest of the ABI: opaque handles owned by the caller until the matching
//! `*_free` / `*_close`, null checks on every pointer, no unwinding across the boundary, and a status
//! code (0 or negative `BK_ERR_*`). On failure `bk_last_error_message` explains what went wrong.
//!
//! Images and canvases keep their GPU context alive, so a context may be freed before them.

#![allow(clippy::missing_safety_doc)]

use crate::ffi_sprite::{blit_options, write_rect, CBlitOptions};
use crate::gpu::{Canvas, GpuContext, GpuError, GpuImage};
use crate::{
    copy_out, guard, set_last_error, Color, Rect, Surface, BK_ERR_GPU, BK_ERR_INVALID, BK_ERR_NULL, BK_MAX_POLY_POINTS,
    BK_OK,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// A GPU device. Create canvases and images from it.
pub struct GpuContextHandle(Arc<GpuContext>);

fn failed(e: &GpuError) -> i32 {
    set_last_error(e.to_string());
    match e {
        GpuError::InvalidSize { .. } => BK_ERR_INVALID,
        _ => BK_ERR_GPU,
    }
}

fn boxed<T>(r: Result<Result<T, GpuError>, Box<dyn std::any::Any + Send>>) -> *mut T {
    match r {
        Ok(Ok(v)) => Box::into_raw(Box::new(v)),
        Ok(Err(e)) => {
            failed(&e);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_last_error("internal panic");
            std::ptr::null_mut()
        }
    }
}

macro_rules! canvas {
    ($p:expr) => {
        match unsafe { $p.as_mut() } {
            Some(c) => c,
            None => return BK_ERR_NULL,
        }
    };
}

// ------------------------------------------------------------------ context

/// Create a headless GPU context (software fallback if no GPU). Null on failure.
#[no_mangle]
pub extern "C" fn bk_gpu_context_new() -> *mut GpuContextHandle {
    boxed(catch_unwind(|| GpuContext::new_headless().map(GpuContextHandle)))
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_context_free(c: *mut GpuContextHandle) {
    if !c.is_null() {
        drop(Box::from_raw(c));
    }
}

/// Adapter description, e.g. "Apple M4 Pro (Metal, IntegratedGpu)". Returns the full length.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_context_adapter_name(c: *const GpuContextHandle, buf: *mut u8, cap: usize) -> usize {
    c.as_ref().map_or(0, |c| copy_out(&c.0.adapter_name(), buf, cap))
}

// ------------------------------------------------------------------- canvas

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_new(ctx: *const GpuContextHandle, w: u32, h: u32) -> *mut Canvas {
    let Some(ctx) = ctx.as_ref() else { return std::ptr::null_mut() };
    boxed(catch_unwind(AssertUnwindSafe(|| Canvas::new(&ctx.0, w, h))))
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_free(c: *mut Canvas) {
    if !c.is_null() {
        drop(Box::from_raw(c));
    }
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_width(c: *const Canvas) -> u32 {
    c.as_ref().map_or(0, |c| c.width())
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_height(c: *const Canvas) -> u32 {
    c.as_ref().map_or(0, |c| c.height())
}

/// Fill the whole canvas, discarding anything drawn before it.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_clear(c: *mut Canvas, rgba: u32) -> i32 {
    let c = canvas!(c);
    guard(|| {
        c.clear(Color::from_u32(rgba));
        BK_OK
    })
}

/// Send queued drawing to the GPU.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_flush(c: *mut Canvas) -> i32 {
    let c = canvas!(c);
    guard(|| c.flush().map_or_else(|e| failed(&e), |()| BK_OK))
}

/// Flush and copy the canvas into a new software surface (free it with `bk_surface_free`). Null on failure.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_read(c: *mut Canvas) -> *mut Surface {
    let Some(c) = c.as_mut() else { return std::ptr::null_mut() };
    boxed(catch_unwind(AssertUnwindSafe(|| c.read_pixels())))
}

/// Flush and copy the canvas, as it is now, into a new image on the same context (render to texture; free it with
/// `bk_gpu_image_free`). The copy stays on the GPU and draws exactly what `bk_gpu_canvas_read` would show; later
/// drawing on the canvas does not change it, and it may be drawn onto this canvas too. Null on failure.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_to_image(c: *mut Canvas) -> *mut GpuImage {
    let Some(c) = c.as_mut() else { return std::ptr::null_mut() };
    boxed(catch_unwind(AssertUnwindSafe(|| c.to_image())))
}

// ------------------------------------------------------------------ drawing

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_fill_rect(c: *mut Canvas, x: i32, y: i32, w: i32, h: i32, rgba: u32) -> i32 {
    let c = canvas!(c);
    guard(|| {
        c.fill_rect(Rect { x, y, w, h }, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_rect_outline(
    c: *mut Canvas,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    thickness: i32,
    rgba: u32,
) -> i32 {
    let c = canvas!(c);
    guard(|| {
        c.rect_outline(Rect { x, y, w, h }, thickness, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_line(c: *mut Canvas, x0: i32, y0: i32, x1: i32, y1: i32, rgba: u32) -> i32 {
    let c = canvas!(c);
    guard(|| {
        c.line(x0, y0, x1, y1, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_line_thick(
    c: *mut Canvas,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    width: f32,
    rgba: u32,
) -> i32 {
    let c = canvas!(c);
    guard(|| {
        c.line_thick(x0, y0, x1, y1, width, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_fill_circle(c: *mut Canvas, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    let c = canvas!(c);
    guard(|| {
        c.fill_circle(cx, cy, r, Color::from_u32(rgba));
        BK_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_circle_outline(c: *mut Canvas, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    let c = canvas!(c);
    guard(|| {
        c.circle_outline(cx, cy, r, Color::from_u32(rgba));
        BK_OK
    })
}

/// `pts` holds `n` (x, y) pairs, i.e. 2*n i32 values. Even-odd fill.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_fill_polygon(c: *mut Canvas, pts: *const i32, n: usize, rgba: u32) -> i32 {
    let c = canvas!(c);
    if n > BK_MAX_POLY_POINTS {
        return BK_ERR_INVALID;
    }
    if n > 0 && pts.is_null() {
        return BK_ERR_NULL;
    }
    let raw: &[i32] = if n == 0 { &[] } else { std::slice::from_raw_parts(pts, n * 2) };
    guard(|| {
        let v: Vec<(i32, i32)> = raw.chunks_exact(2).map(|p| (p[0], p[1])).collect();
        c.fill_polygon(&v, Color::from_u32(rgba));
        BK_OK
    })
}

/// Draw UTF-8 `text` (`len` bytes) with its top-left at (x, y), at pixel size `px`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_font_draw(
    c: *mut Canvas,
    f: *mut crate::Font,
    text: *const std::os::raw::c_char,
    len: usize,
    x: i32,
    y: i32,
    px: f32,
    rgba: u32,
) -> i32 {
    let c = canvas!(c);
    let Some(f) = f.as_mut() else { return BK_ERR_NULL };
    let Some(t) = crate::text_arg(text, len) else { return BK_ERR_INVALID };
    guard(|| {
        c.draw_text(f, t, x, y, px, Color::from_u32(rgba));
        BK_OK
    })
}

// -------------------------------------------------------------------- images

/// Upload a software surface to the GPU. Null on failure.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_image_new(ctx: *const GpuContextHandle, s: *const Surface) -> *mut GpuImage {
    let (Some(ctx), Some(s)) = (ctx.as_ref(), s.as_ref()) else { return std::ptr::null_mut() };
    boxed(catch_unwind(AssertUnwindSafe(|| GpuImage::from_surface(&ctx.0, s))))
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_image_free(i: *mut GpuImage) {
    if !i.is_null() {
        drop(Box::from_raw(i));
    }
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_image_width(i: *const GpuImage) -> u32 {
    i.as_ref().map_or(0, |i| i.width())
}

#[no_mangle]
pub unsafe extern "C" fn bk_gpu_image_height(i: *const GpuImage) -> u32 {
    i.as_ref().map_or(0, |i| i.height())
}

/// Draw an image onto a canvas. They must belong to the same context (`BK_ERR_INVALID` otherwise).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_blit(c: *mut Canvas, img: *const GpuImage, x: i32, y: i32) -> i32 {
    let c = canvas!(c);
    let Some(img) = img.as_ref() else { return BK_ERR_NULL };
    if !Arc::ptr_eq(img.context(), c.context()) {
        set_last_error("the image and the canvas belong to different GPU contexts");
        return BK_ERR_INVALID;
    }
    guard(|| {
        c.blit(img, x, y);
        BK_OK
    })
}

/// Draw `img` (or part of it) onto the canvas with its pivot at (`x`, `y`), scaled, rotated, flipped and faded as
/// `opts` says (`NULL` for none): the same pixels as `bk_surface_blit_ex`. They must belong to the same context
/// (`BK_ERR_INVALID` otherwise).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_blit_ex(
    c: *mut Canvas,
    img: *const GpuImage,
    x: f32,
    y: f32,
    opts: *const CBlitOptions,
) -> i32 {
    let c = canvas!(c);
    let Some(img) = img.as_ref() else { return BK_ERR_NULL };
    if !Arc::ptr_eq(img.context(), c.context()) {
        set_last_error("the image and the canvas belong to different GPU contexts");
        return BK_ERR_INVALID;
    }
    let o = match blit_options(opts) {
        Ok(o) => o,
        Err(e) => return e,
    };
    guard(|| {
        c.blit_ex(img, x, y, &o);
        BK_OK
    })
}

/// Limit all drawing on the canvas (including `bk_gpu_canvas_clear` and blits) to the rectangle, cut to the
/// canvas, like `bk_surface_set_clip`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_set_clip(c: *mut Canvas, x: i32, y: i32, w: i32, h: i32) -> i32 {
    let c = canvas!(c);
    c.set_clip(Some(Rect { x, y, w, h }));
    BK_OK
}

/// Remove the canvas's clip rectangle.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_reset_clip(c: *mut Canvas) -> i32 {
    let c = canvas!(c);
    c.set_clip(None);
    BK_OK
}

/// Write the canvas's clip rectangle (the whole canvas when there is none) to the non-null outputs.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_clip(
    c: *const Canvas,
    x: *mut i32,
    y: *mut i32,
    w: *mut i32,
    h: *mut i32,
) -> i32 {
    let Some(c) = c.as_ref() else { return BK_ERR_NULL };
    write_rect(c.clip(), x, y, w, h);
    BK_OK
}

// ------------------------------------------------------------------- windows

#[cfg(feature = "window")]
mod window {
    use super::*;
    use crate::ffi_window::BkEventCallback;
    use crate::gpu::GpuDisplay;
    use crate::InputEvent;
    use crate::{RunEvent, BK_EV_QUIT};
    use std::ffi::{c_char, c_void, CStr};

    /// Called when a frame is due. Draw on the window's canvas, then return nonzero to present it and keep
    /// going, or 0 to stop. Do not call `bk_gpu_window_flip` from inside it.
    pub type BkGpuFrameCallback = Option<unsafe extern "C" fn(user: *mut c_void, window: *mut GpuDisplay) -> i32>;

    /// Run the main loop until a callback returns 0 (see `bk_display_run`). `fps` 0 paces frames by vsync.
    /// Frames keep coming while the window is being resized. Main thread only.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_run(
        d: *mut GpuDisplay,
        on_event: BkEventCallback,
        on_frame: BkGpuFrameCallback,
        user: *mut c_void,
        fps: u32,
    ) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        let r = catch_unwind(AssertUnwindSafe(|| {
            d.run(fps, |win, step| match step {
                RunEvent::Input(e) => match on_event {
                    Some(f) => f(user, &e) != 0,
                    None => e.kind != BK_EV_QUIT,
                },
                RunEvent::Frame => match on_frame {
                    Some(f) => f(user, win as *mut GpuDisplay) != 0,
                    None => true,
                },
            })
        }));
        match r {
            Ok(Ok(())) => BK_OK,
            Ok(Err(e)) => failed(&e),
            Err(_) => {
                set_last_error("a callback panicked");
                crate::BK_ERR_PANIC
            }
        }
    }

    /// Ask for the window to be resized to `w` x `h` logical pixels (the window system may decline).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_size(d: *mut GpuDisplay, w: u32, h: u32) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        d.set_size(w, h);
        BK_OK
    }

    /// Is the key with code `key` (a `BK_K_*` value) held? 1 or 0, negative on error. The answer is as of the
    /// last event you were given, so poll events every frame.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_key_down(d: *const GpuDisplay, key: i32) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        d.key_down(key) as i32
    }

    /// Write up to `cap` of the codes of the keys now held to `out` (in code order). Returns how many keys are
    /// held in all, which may be more than `cap`. `out` may be null to just count.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_pressed_keys(d: *const GpuDisplay, out: *mut i32, cap: usize) -> usize {
        let Some(d) = d.as_ref() else { return 0 };
        let keys = d.pressed_keys();
        if !out.is_null() {
            for (i, k) in keys.iter().take(cap).enumerate() {
                *out.add(i) = *k;
            }
        }
        keys.len()
    }

    /// Where the pointer is, which mouse buttons and modifiers are held, and whether the window has the focus.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_pointer_state(
        d: *const GpuDisplay,
        out: *mut crate::display::PointerState,
    ) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        if out.is_null() {
            return BK_ERR_NULL;
        }
        *out = d.pointer_state();
        BK_OK
    }

    /// Report auto-repeating key presses as repeated `BK_EV_KEYDOWN` events (nonzero) or not (0, the default).
    /// Text input events always repeat.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_key_repeat(d: *mut GpuDisplay, enabled: i32) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        d.set_key_repeat(enabled != 0);
        BK_OK
    }

    /// Show (nonzero) or hide (0) the mouse cursor while it is over the window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_cursor_visible(d: *const GpuDisplay, visible: i32) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        d.set_cursor_visible(visible != 0);
        BK_OK
    }

    /// Grab the mouse cursor: 0 free, 1 confined to the window, 2 locked in place. `BK_ERR_DISPLAY` (with a
    /// message from `bk_last_error_message`) if the platform does not support that mode.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_cursor_grab(d: *const GpuDisplay, mode: u32) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        match d.set_cursor_grab(mode) {
            Ok(()) => BK_OK,
            Err(e) => {
                crate::set_last_error(e);
                crate::BK_ERR_DISPLAY
            }
        }
    }

    /// Open a window showing a GPU canvas. Must run on the main thread. Null on failure.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_open(w: u32, h: u32, title: *const c_char) -> *mut GpuDisplay {
        let title = if title.is_null() { String::new() } else { CStr::from_ptr(title).to_string_lossy().into_owned() };
        boxed(catch_unwind(AssertUnwindSafe(|| GpuDisplay::open(w, h, &title))))
    }

    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_close(d: *mut GpuDisplay) {
        if !d.is_null() {
            drop(Box::from_raw(d));
        }
    }

    /// The window's canvas. Owned by the window: valid until `bk_gpu_window_close`; do not free it.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_canvas(d: *mut GpuDisplay) -> *mut Canvas {
        d.as_mut().map_or(std::ptr::null_mut(), |d| d.canvas() as *mut Canvas)
    }

    /// Upload a surface as an image usable on this window's canvas. Free it with `bk_gpu_image_free`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_image_new(d: *mut GpuDisplay, s: *const Surface) -> *mut GpuImage {
        let (Some(d), Some(s)) = (d.as_ref(), s.as_ref()) else { return std::ptr::null_mut() };
        boxed(catch_unwind(AssertUnwindSafe(|| GpuImage::from_surface(d.context(), s))))
    }

    /// A new handle to the window's GPU context (free it with `bk_gpu_context_free`; the window keeps working), for
    /// offscreen canvases and images that can be drawn onto the window's canvas. Null for a null window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_context(d: *const GpuDisplay) -> *mut GpuContextHandle {
        d.as_ref().map_or(std::ptr::null_mut(), |d| Box::into_raw(Box::new(GpuContextHandle(d.context().clone()))))
    }

    /// Present the canvas (blocks for vsync).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_flip(d: *mut GpuDisplay) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        guard(|| d.flip().map_or_else(|e| failed(&e), |()| BK_OK))
    }

    /// 1 = event written to `out`, 0 = none pending, <0 = error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_poll(d: *mut GpuDisplay, out: *mut InputEvent) -> i32 {
        if d.is_null() || out.is_null() {
            return BK_ERR_NULL;
        }
        match catch_unwind(AssertUnwindSafe(|| (*d).poll())) {
            Ok(Some(e)) => {
                *out = e;
                1
            }
            Ok(None) => 0,
            Err(_) => crate::BK_ERR_PANIC,
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_title(d: *mut GpuDisplay, title: *const c_char) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        let t = if title.is_null() { String::new() } else { CStr::from_ptr(title).to_string_lossy().into_owned() };
        d.set_title(&t);
        BK_OK
    }

    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_adapter_name(d: *const GpuDisplay, buf: *mut u8, cap: usize) -> usize {
        d.as_ref().map_or(0, |d| copy_out(&d.adapter_name(), buf, cap))
    }
}

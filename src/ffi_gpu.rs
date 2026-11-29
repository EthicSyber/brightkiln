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

pub(crate) fn failed(e: &GpuError) -> i32 {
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

/// Change the canvas's size, like `bk_surface_resize`: pixels in both sizes keep their place at the top left, new
/// pixels are transparent, the clip is lifted, and queued drawing is done first. `BK_ERR_INVALID` (canvas unchanged)
/// for a size the device cannot make. A window's canvas can be resized too, but a following one takes the window's
/// size again at the next `BK_EV_RESIZED`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_resize(c: *mut Canvas, w: u32, h: u32) -> i32 {
    let c = canvas!(c);
    guard(|| c.resize(w, h).map_or_else(|e| failed(&e), |()| BK_OK))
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
    use crate::display::{close_raw, join_raw, CRelease};
    use crate::ffi_window::{default_event, BkEventCallback};
    use crate::gpu::GpuDisplay;
    use crate::window_size::{MonitorInfo, VideoMode, WindowOptions};
    use crate::InputEvent;
    use crate::{RunEvent, BK_ERR_PANIC, BK_SURFACE_FIXED, BK_SURFACE_FOLLOW};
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
                    None => default_event(&e, win.id()),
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

    /// Show the mouse cursor as `shape` (a `BK_CURSOR_*` value) while it is over the window. Cheap to call every
    /// frame: the window system is asked only when the shape changes. A hidden cursor keeps its shape. `BK_ERR_INVALID`
    /// (with a message) for a value that is not a shape.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_cursor(d: *const GpuDisplay, shape: u32) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        match d.set_cursor(shape) {
            Ok(()) => BK_OK,
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    }

    /// The cursor shape set for the window (`BK_CURSOR_ARROW` until `bk_gpu_window_set_cursor`, and for a null window).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_cursor(d: *const GpuDisplay) -> u32 {
        d.as_ref().map_or(0, |d| d.cursor())
    }

    /// The full path of a file dropped on (`BK_EV_DROPFILE`) or dragged over (`BK_EV_DROPHOVER`) the window, by the
    /// serial in its event's `c`, as UTF-8 copied into `buf` (at most `cap` bytes, no terminator; `buf` may be null to
    /// ask the length). Returns the path's full length (the event's `d`); 0 for a serial the window does not keep (it
    /// keeps its last 256 paths) or a null window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_drop_path(
        d: *const GpuDisplay,
        serial: u32,
        buf: *mut u8,
        cap: usize,
    ) -> usize {
        d.as_ref().and_then(|d| d.drop_path(serial)).map_or(0, |p| copy_out(&p, buf, cap))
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

    /// Open a GPU window as `opts` says (see `bk_window_options`; with `BK_SURFACE_FOLLOW` the canvas follows the
    /// window's size, and `opts->vsync` picks how frames are presented), titled with `title_len` bytes of UTF-8 at
    /// `title` (null with 0 for no title). Main thread only. Null on failure, with the reason in `bk_last_error`.
    #[no_mangle]
    ///
    /// A window opened while other GPU windows are open shares the GPU context of the first of them that can
    /// present to it (images and canvases made for one then work in all); if none can, it gets its own.
    pub unsafe extern "C" fn bk_gpu_window_open_ex(
        opts: *const WindowOptions,
        title: *const c_char,
        title_len: usize,
    ) -> *mut GpuDisplay {
        gpu_window_open(opts, title, title_len, None)
    }

    /// Like `bk_gpu_window_open_ex`, on the GPU context `ctx` (from `bk_gpu_context_new` or
    /// `bk_gpu_window_context`; the window keeps what it needs, so `ctx` may be freed afterwards): images and
    /// canvases made on it work in this window. Null if `ctx` is null or its adapter cannot present to the window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_open_shared(
        opts: *const WindowOptions,
        title: *const c_char,
        title_len: usize,
        ctx: *const GpuContextHandle,
    ) -> *mut GpuDisplay {
        let Some(c) = ctx.as_ref() else {
            set_last_error("GPU window open failed: the context is null");
            return std::ptr::null_mut();
        };
        gpu_window_open(opts, title, title_len, Some(&c.0))
    }

    unsafe fn gpu_window_open(
        opts: *const WindowOptions,
        title: *const c_char,
        title_len: usize,
        ctx: Option<&Arc<GpuContext>>,
    ) -> *mut GpuDisplay {
        let fail = |e: String| {
            set_last_error(format!("GPU window open failed: {e}"));
            std::ptr::null_mut()
        };
        let Some(o) = opts.as_ref() else { return fail("the options are null".to_string()) };
        if let Err(e) = o.validate() {
            return fail(e);
        }
        let t = if title.is_null() {
            if title_len != 0 {
                return fail("the title is null".to_string());
            }
            &[][..]
        } else {
            std::slice::from_raw_parts(title as *const u8, title_len)
        };
        let title = String::from_utf8_lossy(t).into_owned();
        let open = || match ctx {
            Some(c) => GpuDisplay::open_on(o, &title, c),
            None => GpuDisplay::open_with(o, &title),
        };
        match catch_unwind(AssertUnwindSafe(open)) {
            Ok(Ok(d)) => Box::into_raw(Box::new(d)),
            Ok(Err(e)) => fail(e.to_string()),
            Err(_) => fail("internal panic".to_string()),
        }
    }

    /// `BK_SURFACE_FIXED` or `BK_SURFACE_FOLLOW` (or an error).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_surface_mode(d: *const GpuDisplay) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.surface_mode() as i32)
    }

    /// The window's id: the `window` field of its events (from 1, never reused; software and GPU windows share
    /// the numbering). 0 if `d` is null.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_id(d: *const GpuDisplay) -> u32 {
        d.as_ref().map_or(0, |d| d.id())
    }

    /// 1 if a following canvas has one pixel per screen pixel, 0 if one per logical pixel.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_high_dpi(d: *const GpuDisplay) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.high_dpi() as i32)
    }

    /// Switch the canvas between fixed and following the window's size. Switching to `BK_SURFACE_FOLLOW` resizes it
    /// at once (keeping the top-left pixels; the canvas pointer stays valid) and queues a `BK_EV_RESIZED` event;
    /// switching to `BK_SURFACE_FIXED` keeps its current size.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_surface_mode(d: *mut GpuDisplay, mode: u32, high_dpi: i32) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        if !matches!(high_dpi, 0 | 1) {
            set_last_error("high_dpi must be 0 or 1");
            return BK_ERR_INVALID;
        }
        if mode != BK_SURFACE_FIXED && mode != BK_SURFACE_FOLLOW {
            set_last_error("the surface mode must be BK_SURFACE_FIXED (0) or BK_SURFACE_FOLLOW (1)");
            return BK_ERR_INVALID;
        }
        guard(|| d.set_surface_mode(mode, high_dpi == 1).map_or_else(|e| failed(&e), |()| BK_OK))
    }

    /// The window's scale factor: screen pixels per logical pixel (2 on most high-DPI screens).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_scale_factor(d: *const GpuDisplay, out: *mut f64) -> i32 {
        let (Some(d), Some(out)) = (d.as_ref(), out.as_mut()) else { return BK_ERR_NULL };
        *out = d.scale_factor();
        BK_OK
    }

    /// The window's inner size in screen (physical) pixels.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_window_size(d: *const GpuDisplay, w: *mut u32, h: *mut u32) -> i32 {
        let (Some(d), Some(w), Some(h)) = (d.as_ref(), w.as_mut(), h.as_mut()) else { return BK_ERR_NULL };
        (*w, *h) = d.window_size();
        BK_OK
    }

    /// Let the user resize the window (1) or not (0).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_resizable(d: *mut GpuDisplay, resizable: i32) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        d.set_resizable(resizable != 0);
        BK_OK
    }

    /// The smallest size the user can make the window, in logical pixels (0 on a side: no limit there).
    /// `BK_ERR_INVALID` if it is larger than the maximum.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_min_size(d: *mut GpuDisplay, w: u32, h: u32) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        match d.set_min_size(w, h) {
            Ok(()) => BK_OK,
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    }

    /// The largest size the user can make the window, in logical pixels (0 on a side: no limit there).
    /// `BK_ERR_INVALID` if it is smaller than the minimum.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_max_size(d: *mut GpuDisplay, w: u32, h: u32) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        match d.set_max_size(w, h) {
            Ok(()) => BK_OK,
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    }

    /// How frames are presented now: `BK_VSYNC_FIFO`, `BK_VSYNC_MAILBOX` or `BK_VSYNC_IMMEDIATE`; negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_vsync(d: *const GpuDisplay) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.vsync() as i32)
    }

    /// Choose how frames are presented (see `BK_VSYNC_FIFO`). A mode the system lacks falls back to
    /// `BK_VSYNC_FIFO`. Returns the mode now in use, or `BK_ERR_INVALID` for an unknown mode.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_vsync(d: *mut GpuDisplay, mode: u32) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        match catch_unwind(AssertUnwindSafe(|| d.set_vsync(mode))) {
            Ok(Ok(m)) => m as i32,
            Ok(Err(e)) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
            Err(_) => BK_ERR_PANIC,
        }
    }

    /// Write up to `cap` of the vsync modes this window's system offers to `out`, in number order (always including
    /// `BK_VSYNC_FIFO`). Returns how many there are in all. `out` may be null to count.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_vsync_modes(d: *const GpuDisplay, out: *mut u32, cap: usize) -> usize {
        let Some(d) = d.as_ref() else { return 0 };
        let modes = d.vsync_modes();
        if !out.is_null() {
            for (k, m) in modes.iter().take(cap).enumerate() {
                *out.add(k) = *m;
            }
        }
        modes.len()
    }

    /// The window's mode now: `BK_WINDOW_WINDOWED`, `BK_WINDOW_BORDERLESS`, `BK_WINDOW_MAXIMIZED` or
    /// `BK_WINDOW_EXCLUSIVE`, as the system reports it (the user may have changed it); negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_window_mode(d: *const GpuDisplay) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.window_mode() as i32)
    }

    /// Change the window's mode. `monitor` (borderless and exclusive fullscreen) is a monitor number from 0, or -1
    /// for the window's own monitor. Exclusive fullscreen needs `video`, one of that monitor's modes from
    /// `bk_gpu_window_video_modes`; the other modes ignore it (it may be null). `BK_ERR_INVALID` for an unknown mode,
    /// monitor or video mode. The window system answers with a `BK_EV_RESIZED` event once the size has changed.
    /// Asked for while an earlier change is under way, it waits (see `bk_gpu_window_window_mode_changing`).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_window_mode(
        d: *const GpuDisplay,
        mode: u32,
        monitor: i32,
        video: *const VideoMode,
    ) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        let mon = match monitor {
            -1 => None,
            m if m >= 0 => Some(m as u32),
            _ => {
                set_last_error("the monitor must be a number from 0, or -1 for the window's own");
                return BK_ERR_INVALID;
            }
        };
        match catch_unwind(AssertUnwindSafe(|| d.set_window_mode(mode, mon, video.as_ref()))) {
            Ok(Ok(())) => BK_OK,
            Ok(Err(e)) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
            Err(_) => BK_ERR_PANIC,
        }
    }

    /// 1 while a mode change from `bk_gpu_window_set_window_mode` is still under way or waiting for an earlier one,
    /// else 0 (also for null). A change asked for during another (a fullscreen animation, say) is held until the window
    /// has settled, and only the last one asked for is kept, so the window ends in the mode asked for last. Changes are
    /// carried on while the program polls or runs the window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_window_mode_changing(d: *const GpuDisplay) -> i32 {
        d.as_ref().map_or(0, |d| d.mode_changing() as i32)
    }

    /// How many monitors there are (numbered from 0, in the order the system lists them); negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_monitor_count(d: *const GpuDisplay) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.monitor_count() as i32)
    }

    /// Write the number of the monitor the window is on to `out`. `BK_ERR_INVALID` if the system does not say.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_current_monitor(d: *const GpuDisplay, out: *mut u32) -> i32 {
        let (Some(d), Some(out)) = (d.as_ref(), out.as_mut()) else { return BK_ERR_NULL };
        match d.current_monitor() {
            Some(i) => {
                *out = i;
                BK_OK
            }
            None => {
                set_last_error("the system does not say which monitor the window is on");
                BK_ERR_INVALID
            }
        }
    }

    /// Where monitor `i` is on the desktop and how large (screen pixels). `BK_ERR_INVALID` if there is no such monitor.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_monitor_info(d: *const GpuDisplay, i: u32, out: *mut MonitorInfo) -> i32 {
        let (Some(d), Some(out)) = (d.as_ref(), out.as_mut()) else { return BK_ERR_NULL };
        match d.monitor_info(i) {
            Ok(m) => {
                *out = m;
                BK_OK
            }
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    }

    /// Monitor `i`'s name as UTF-8, copied into `buf` (at most `cap` bytes, no terminator). Returns the name's
    /// full length; 0 if it has none, or there is no such monitor.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_monitor_name(
        d: *const GpuDisplay,
        i: u32,
        buf: *mut u8,
        cap: usize,
    ) -> usize {
        d.as_ref().and_then(|d| d.monitor_name(i).ok()).map_or(0, |n| copy_out(&n, buf, cap))
    }

    /// Write up to `cap` of monitor `i`'s video modes to `out` (largest first, then highest refresh rate), for
    /// exclusive fullscreen. Returns how many it has in all (0 for no such monitor). `out` may be null to count.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_video_modes(
        d: *const GpuDisplay,
        i: u32,
        out: *mut VideoMode,
        cap: usize,
    ) -> usize {
        let Some(modes) = d.as_ref().and_then(|d| d.video_modes(i).ok()) else { return 0 };
        if !out.is_null() {
            for (k, m) in modes.iter().take(cap).enumerate() {
                *out.add(k) = *m;
            }
        }
        modes.len()
    }

    /// Open a window showing a GPU canvas. Must run on the main thread. Null on failure.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_open(w: u32, h: u32, title: *const c_char) -> *mut GpuDisplay {
        let title = if title.is_null() { String::new() } else { CStr::from_ptr(title).to_string_lossy().into_owned() };
        boxed(catch_unwind(AssertUnwindSafe(|| GpuDisplay::open(w, h, &title))))
    }

    /// Close a window opened with `bk_gpu_window_open*` and free it. Inside a run loop: a window closed from its
    /// own frame callback vanishes at once and is freed when the callback returns; the window running the loop
    /// cannot be closed (`BK_ERR_INVALID`: return 0 to stop the loop, then close it). Returns 0 (also for null)
    /// or `BK_ERR_INVALID`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_close(d: *mut GpuDisplay) -> i32 {
        if d.is_null() {
            return BK_OK;
        }
        match catch_unwind(AssertUnwindSafe(|| close_raw(d))) {
            Ok(Ok(())) => BK_OK,
            Ok(Err(e)) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
            Err(_) => crate::BK_ERR_PANIC,
        }
    }

    /// A frame callback for a GPU window that run loops draw (see `bk_gpu_window_set_on_frame`).
    #[repr(C)]
    pub struct BkGpuFrameFn {
        /// Passed back to `frame` and `release`.
        pub user: *mut c_void,
        /// Called when a frame is due: draw on the window's canvas, return nonzero to present it and keep going,
        /// or 0 to stop the loop. Required.
        pub frame: Option<unsafe extern "C" fn(user: *mut c_void, window: *mut GpuDisplay) -> i32>,
        /// Called once when the callback is dropped (replaced, cleared, or its window closed); may be null.
        pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
    }

    /// Have every run loop (`bk_gpu_window_run`, `bk_display_run`) draw this window too; the GPU twin of
    /// `bk_display_set_on_frame`, with the same rules. With `BK_VSYNC_FIFO` each present waits for the display,
    /// so several such windows at `fps` 0 share its rate: give the loop an `fps`, or use `BK_VSYNC_IMMEDIATE`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_on_frame(d: *mut GpuDisplay, cb: *const BkGpuFrameFn) -> i32 {
        let Some(win) = d.as_mut() else { return BK_ERR_NULL };
        let Some(cb) = cb.as_ref() else {
            win.clear_on_frame();
            return BK_OK;
        };
        let Some(frame) = cb.frame else {
            set_last_error("a frame callback needs its frame function");
            return BK_ERR_INVALID;
        };
        let keep = CRelease { user: cb.user, release: cb.release };
        // `keep` (not just its field) moves into the callback, so `release` runs when the callback is dropped.
        join_raw(
            d,
            Box::new(move |w: &mut GpuDisplay| {
                let keep = &keep;
                frame(keep.user, w as *mut GpuDisplay) != 0
            }),
        );
        BK_OK
    }

    /// 1 if the window has a frame callback (`bk_gpu_window_set_on_frame`), 0 if not or null.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_has_on_frame(d: *const GpuDisplay) -> i32 {
        d.as_ref().map_or(0, |d| d.has_on_frame() as i32)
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

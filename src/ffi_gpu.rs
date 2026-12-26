//! C ABI for the GPU renderer (feature `gpu`).
//!
//! Same conventions as the rest of the ABI: opaque handles owned by the caller until the matching
//! `*_free` / `*_close`, null checks on every pointer, no unwinding across the boundary, and a status
//! code (0 or negative `BK_ERR_*`). On failure `bk_last_error_message` explains what went wrong.
//!
//! Images and canvases keep their GPU context alive, so a context may be freed before them.

#![allow(clippy::missing_safety_doc)]

use crate::ffi_handle::{as_ptr, handle_table, out_ptr, run, Table};
use crate::ffi_sprite::{blit_options, write_rect, CBlitOptions};
use crate::gpu::{Canvas, GpuContext, GpuError, GpuImage};
use crate::{
    set_last_error, with_font, with_surface, Color, Rect, Surface, BK_ERR_GPU, BK_ERR_INVALID, BK_ERR_NULL,
    BK_MAX_POLY_POINTS, BK_OK,
};
use std::sync::Arc;

/// A GPU device. Create canvases and images from it.
pub struct GpuContextHandle(Arc<GpuContext>);

handle_table!(pub(crate) CONTEXTS: GpuContextHandle, "GPU context");
handle_table!(pub(crate) CANVASES: Canvas, "GPU canvas");
handle_table!(pub(crate) GPU_IMAGES: GpuImage, "GPU image");

pub(crate) fn failed(e: &GpuError) -> i32 {
    set_last_error(e.to_string());
    match e {
        GpuError::InvalidSize { .. } => BK_ERR_INVALID,
        _ => BK_ERR_GPU,
    }
}

/// Gives a new object to C as a handle in `*out`.
fn give<T>(t: &Table<T>, v: Result<T, GpuError>, out: *mut *mut T, what: &str) -> Result<i32, i32> {
    let o = out_ptr(out, what)?;
    *o = as_ptr(t.insert(v.map_err(|e| failed(&e))?));
    Ok(BK_OK)
}

/// The context behind a handle (a clone of its `Arc`).
pub(crate) fn context(c: *const GpuContextHandle) -> Result<Arc<GpuContext>, i32> {
    CONTEXTS.with(c as usize, |c| c.0.clone())
}

/// Runs `f` with the canvas behind a handle.
pub(crate) fn with_canvas<R>(c: *const Canvas, f: impl FnOnce(&mut Canvas) -> R) -> Result<R, i32> {
    CANVASES.with(c as usize, f)
}

/// Runs a drawing call on a canvas.
fn draw(c: *const Canvas, f: impl FnOnce(&mut Canvas)) -> i32 {
    run(|| with_canvas(c, f).map(|()| BK_OK))
}

// ------------------------------------------------------------------ context

/// Creates a headless GPU context in `*out_context` (software fallback if no GPU). `BK_ERR_GPU` with the reason
/// on failure.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_context_new(out_context: *mut *mut GpuContextHandle) -> i32 {
    run(|| give(&CONTEXTS, GpuContext::new_headless().map(GpuContextHandle), out_context, "out_context"))
}

/// Frees a context handle (from `bk_gpu_context_new` or `bk_gpu_window_context`; canvases, images and windows keep
/// the device alive). Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_context_free(c: *mut GpuContextHandle) -> i32 {
    CONTEXTS.free(c as usize)
}

/// How many GPU context handles are live.
#[no_mangle]
pub extern "C" fn bk_gpu_context_live_handles() -> usize {
    CONTEXTS.live()
}

/// Adapter description, e.g. "Apple M4 Pro (Metal, IntegratedGpu)", copied into `buf` (at most `cap` bytes, no
/// terminator), its full length in `*out_len`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_context_adapter_name(
    c: *const GpuContextHandle,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    if out_len.is_null() {
        return BK_ERR_NULL;
    }
    run(|| {
        crate::ffi_imaging::copy_out(context(c)?.adapter_name().as_bytes(), buf, cap, out_len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------- canvas

/// Creates a `w` x `h` canvas on a context in `*out_canvas`. `BK_ERR_INVALID` for a size the device cannot make.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_new(
    ctx: *const GpuContextHandle,
    w: u32,
    h: u32,
    out_canvas: *mut *mut Canvas,
) -> i32 {
    run(|| {
        let ctx = context(ctx)?;
        give(&CANVASES, Canvas::new(&ctx, w, h), out_canvas, "out_canvas")
    })
}

/// Frees a canvas. Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`; a window's canvas is `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_free(c: *mut Canvas) -> i32 {
    CANVASES.free(c as usize)
}

/// How many canvas handles are live (windows' included).
#[no_mangle]
pub extern "C" fn bk_gpu_canvas_live_handles() -> usize {
    CANVASES.live()
}

/// The canvas's width (0 for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_width(c: *const Canvas) -> u32 {
    with_canvas(c, |c| c.width()).unwrap_or(0)
}

/// The canvas's height (0 for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_height(c: *const Canvas) -> u32 {
    with_canvas(c, |c| c.height()).unwrap_or(0)
}

/// Fill the whole canvas, discarding anything drawn before it.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_clear(c: *mut Canvas, rgba: u32) -> i32 {
    draw(c, |c| c.clear(Color::from_u32(rgba)))
}

/// Send queued drawing to the GPU.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_flush(c: *mut Canvas) -> i32 {
    run(|| with_canvas(c, |c| c.flush())?.map(|()| BK_OK).map_err(|e| failed(&e)))
}

/// Flushes and copies the canvas into a new software surface in `*out_surface` (free it with `bk_surface_free`).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_read(c: *mut Canvas, out_surface: *mut *mut Surface) -> i32 {
    run(|| {
        ffi_null(out_surface, "out_surface")?;
        let s = with_canvas(c, |c| c.read_pixels())?.map_err(|e| failed(&e))?;
        crate::surface_out(s, out_surface)
    })
}

fn ffi_null<T>(p: *mut T, what: &str) -> Result<(), i32> {
    out_ptr(p as *mut *mut u8, what).map(|_| ())
}

/// Flushes and copies the canvas, as it is now, into a new image on the same context in `*out_image` (render to
/// texture; free it with `bk_gpu_image_free`). The copy stays on the GPU and draws exactly what `bk_gpu_canvas_read`
/// would show; later drawing on the canvas does not change it, and it may be drawn onto this canvas too.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_to_image(c: *mut Canvas, out_image: *mut *mut GpuImage) -> i32 {
    run(|| {
        ffi_null(out_image, "out_image")?;
        let img = with_canvas(c, |c| c.to_image())?;
        give(&GPU_IMAGES, img, out_image, "out_image")
    })
}

// ------------------------------------------------------------------ drawing

/// Fills a rectangle (clipped to the canvas and its clip rectangle), as `bk_draw_rect` does on a surface.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_fill_rect(c: *mut Canvas, x: i32, y: i32, w: i32, h: i32, rgba: u32) -> i32 {
    draw(c, |c| c.fill_rect(Rect { x, y, w, h }, Color::from_u32(rgba)))
}

/// Draws a rectangle's outline, `thickness` pixels wide, inside the rectangle.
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
    draw(c, |c| c.rect_outline(Rect { x, y, w, h }, thickness, Color::from_u32(rgba)))
}

/// Draws a one-pixel line from (`x0`, `y0`) to (`x1`, `y1`).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_line(c: *mut Canvas, x0: i32, y0: i32, x1: i32, y1: i32, rgba: u32) -> i32 {
    draw(c, |c| c.line(x0, y0, x1, y1, Color::from_u32(rgba)))
}

/// Draws a line `width` pixels wide (a width of 1 or less draws a one-pixel line).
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
    draw(c, |c| c.line_thick(x0, y0, x1, y1, width, Color::from_u32(rgba)))
}

/// Fills a circle of radius `r` around (`cx`, `cy`).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_fill_circle(c: *mut Canvas, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    draw(c, |c| c.fill_circle(cx, cy, r, Color::from_u32(rgba)))
}

/// Draws a circle's one-pixel outline.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_circle_outline(c: *mut Canvas, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    draw(c, |c| c.circle_outline(cx, cy, r, Color::from_u32(rgba)))
}

/// `pts` holds `n` (x, y) pairs, i.e. 2*n i32 values. Even-odd fill.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_fill_polygon(c: *mut Canvas, pts: *const i32, n: usize, rgba: u32) -> i32 {
    if n > BK_MAX_POLY_POINTS {
        return BK_ERR_INVALID;
    }
    if n > 0 && pts.is_null() {
        return BK_ERR_NULL;
    }
    let raw: &[i32] = if n == 0 { &[] } else { std::slice::from_raw_parts(pts, n * 2) };
    let v: Vec<(i32, i32)> = raw.chunks_exact(2).map(|p| (p[0], p[1])).collect();
    draw(c, |c| c.fill_polygon(&v, Color::from_u32(rgba)))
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
    let Some(t) = crate::text_arg(text, len) else { return BK_ERR_INVALID };
    run(|| {
        with_font(f, |f| with_canvas(c, |c| c.draw_text(f, t, x, y, px, Color::from_u32(rgba))))??;
        Ok(BK_OK)
    })
}

// -------------------------------------------------------------------- images

/// Uploads a software surface to the GPU as an image in `*out_image`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_image_new(
    ctx: *const GpuContextHandle,
    s: *const Surface,
    out_image: *mut *mut GpuImage,
) -> i32 {
    run(|| {
        ffi_null(out_image, "out_image")?;
        let ctx = context(ctx)?;
        let img = with_surface(s, |s| GpuImage::from_surface(&ctx, s))?;
        give(&GPU_IMAGES, img, out_image, "out_image")
    })
}

/// Frees an image (from `bk_gpu_image_new`, `bk_gpu_canvas_to_image` or `bk_gpu_window_image_new`). Null is
/// `BK_OK`; a handle not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_image_free(i: *mut GpuImage) -> i32 {
    GPU_IMAGES.free(i as usize)
}

/// How many GPU image handles are live.
#[no_mangle]
pub extern "C" fn bk_gpu_image_live_handles() -> usize {
    GPU_IMAGES.live()
}

/// The image's width (0 for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_image_width(i: *const GpuImage) -> u32 {
    GPU_IMAGES.with(i as usize, |i| i.width()).unwrap_or(0)
}

/// The image's height (0 for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_image_height(i: *const GpuImage) -> u32 {
    GPU_IMAGES.with(i as usize, |i| i.height()).unwrap_or(0)
}

/// Runs `f` with a canvas and an image of the same context (`BK_ERR_INVALID` otherwise).
fn with_canvas_image(c: *const Canvas, img: *const GpuImage, f: impl FnOnce(&mut Canvas, &GpuImage)) -> i32 {
    run(|| {
        with_canvas(c, |c| {
            GPU_IMAGES.with(img as usize, |img| {
                if !Arc::ptr_eq(img.context(), c.context()) {
                    set_last_error("the image and the canvas belong to different GPU contexts");
                    return Err(BK_ERR_INVALID);
                }
                f(c, img);
                Ok(BK_OK)
            })
        })??
    })
}

/// Draw an image onto a canvas. They must belong to the same context (`BK_ERR_INVALID` otherwise).
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_blit(c: *mut Canvas, img: *const GpuImage, x: i32, y: i32) -> i32 {
    with_canvas_image(c, img, |c, img| c.blit(img, x, y))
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
    let o = match blit_options(opts) {
        Ok(o) => o,
        Err(e) => return e,
    };
    with_canvas_image(c, img, |c, img| c.blit_ex(img, x, y, &o))
}

/// Limit all drawing on the canvas (including `bk_gpu_canvas_clear` and blits) to the rectangle, cut to the
/// canvas, like `bk_surface_set_clip`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_set_clip(c: *mut Canvas, x: i32, y: i32, w: i32, h: i32) -> i32 {
    draw(c, |c| c.set_clip(Some(Rect { x, y, w, h })))
}

/// Change the canvas's size, like `bk_surface_resize`: pixels in both sizes keep their place at the top left, new
/// pixels are transparent, the clip is lifted, and queued drawing is done first. `BK_ERR_INVALID` (canvas unchanged)
/// for a size the device cannot make. A window's canvas can be resized too, but a following one takes the window's
/// size again at the next `BK_EV_RESIZED`.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_resize(c: *mut Canvas, w: u32, h: u32) -> i32 {
    run(|| with_canvas(c, |c| c.resize(w, h))?.map(|()| BK_OK).map_err(|e| failed(&e)))
}

/// Remove the canvas's clip rectangle.
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_reset_clip(c: *mut Canvas) -> i32 {
    draw(c, |c| c.set_clip(None))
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
    run(|| {
        write_rect(with_canvas(c, |c| c.clip())?, x, y, w, h);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------- windows

#[cfg(feature = "window")]
pub use window::*;

#[cfg(feature = "window")]
mod window {
    use super::*;
    use crate::display::{close_raw, join_raw, CRelease};
    use crate::ffi_window::{default_event, BkEventCallback};
    use crate::gpu::GpuDisplay;
    use crate::window_size::{MonitorInfo, VideoMode, WindowOptions};
    use crate::InputEvent;
    use crate::{RunEvent, BK_ERR_PANIC};
    use std::ffi::{c_char, c_void, CStr};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    pub(crate) static GPU_WINDOWS: crate::ffi_handle::RawTable<GpuDisplay> =
        crate::ffi_handle::RawTable::new("GPU window");

    /// Each GPU window's canvas handle (`bk_gpu_window_canvas`), by window handle.
    static WINDOW_CANVASES: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

    /// The GPU window behind a C handle (a raw entry, used on the main thread).
    fn gwin<'a>(d: *const GpuDisplay) -> Result<&'a mut GpuDisplay, i32> {
        // SAFETY: the window lives while its handle is in the table (removed when it is closed).
        GPU_WINDOWS.get(d as usize).map(|p| unsafe { &mut *p })
    }

    macro_rules! gwin_or {
        ($d:expr) => {
            match gwin($d) {
                Ok(d) => d,
                Err(e) => return e,
            }
        };
    }

    fn handle_of(d: &GpuDisplay) -> *mut GpuDisplay {
        as_ptr(GPU_WINDOWS.handle_of(d).unwrap_or(0))
    }

    /// Gives an opened GPU window to C: its handle in `*out`, and a handle for its canvas.
    fn window_out(d: GpuDisplay, out: *mut *mut GpuDisplay) -> Result<i32, i32> {
        let o = out_ptr(out, "out_window")?;
        let p = Box::into_raw(Box::new(d));
        let h = GPU_WINDOWS.insert(p);
        // SAFETY: `p` was just made and its canvas lives inside it while the window lives.
        let c = CANVASES.insert_raw(unsafe { (*p).canvas() as *mut Canvas });
        crate::ffi_handle::lock(&WINDOW_CANVASES).push((h, c));
        *o = as_ptr(h);
        Ok(BK_OK)
    }

    fn forget_window(h: usize) {
        GPU_WINDOWS.remove(h);
        let mut v = crate::ffi_handle::lock(&WINDOW_CANVASES);
        if let Some(i) = v.iter().position(|&(d, _)| d == h) {
            CANVASES.remove(v.swap_remove(i).1);
        }
    }

    /// How many GPU window handles are live.
    #[no_mangle]
    pub extern "C" fn bk_gpu_window_live_handles() -> usize {
        GPU_WINDOWS.live()
    }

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
        let d = gwin_or!(d);
        let r = catch_unwind(AssertUnwindSafe(|| {
            d.run(fps, |win, step| match step {
                RunEvent::Input(e) => match on_event {
                    Some(f) => f(user, &e) != 0,
                    None => default_event(&e, win.id()),
                },
                RunEvent::Frame => match on_frame {
                    Some(f) => f(user, handle_of(win)) != 0,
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
        let d = gwin_or!(d);
        d.set_size(w, h);
        BK_OK
    }

    /// Is the key with code `key` (a `BK_K_*` value) held? 1 or 0, negative on error. The answer is as of the
    /// last event you were given, so poll events every frame.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_key_down(d: *const GpuDisplay, key: i32) -> i32 {
        let d = gwin_or!(d);
        d.key_down(key) as i32
    }

    /// `bk_display_pressed_keys` for a GPU window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_pressed_keys(
        d: *const GpuDisplay,
        out: *mut i32,
        cap: usize,
        out_count: *mut usize,
    ) -> i32 {
        if out_count.is_null() {
            return BK_ERR_NULL;
        }
        let d = gwin_or!(d);
        crate::ffi_collide::list(&d.pressed_keys(), out, cap, out_count).unwrap_or_else(|e| e)
    }

    /// Where the pointer is, which mouse buttons and modifiers are held, and whether the window has the focus.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_pointer_state(
        d: *const GpuDisplay,
        out: *mut crate::display::PointerState,
    ) -> i32 {
        let d = gwin_or!(d);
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
        let d = gwin_or!(d);
        d.set_key_repeat(enabled != 0);
        BK_OK
    }

    /// Show (nonzero) or hide (0) the mouse cursor while it is over the window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_cursor_visible(d: *const GpuDisplay, visible: i32) -> i32 {
        let d = gwin_or!(d);
        d.set_cursor_visible(visible != 0);
        BK_OK
    }

    /// Show the mouse cursor as `shape` (a `BK_CURSOR_*` value) while it is over the window. Cheap to call every
    /// frame: the window system is asked only when the shape changes. A hidden cursor keeps its shape. `BK_ERR_INVALID`
    /// (with a message) for a value that is not a shape.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_cursor(d: *const GpuDisplay, shape: u32) -> i32 {
        let d = gwin_or!(d);
        match crate::cursor::CursorShape::try_from(shape) {
            Ok(s) => {
                d.set_cursor(s);
                BK_OK
            }
            Err(e) => e.fail(),
        }
    }

    /// The cursor shape set for the window (`BK_CURSOR_ARROW` until `bk_gpu_window_set_cursor`, and for a null window).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_cursor(d: *const GpuDisplay) -> u32 {
        gwin(d).map_or(0, |d| d.cursor().into())
    }

    /// `bk_display_drop_path` for a GPU window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_drop_path(
        d: *const GpuDisplay,
        serial: u32,
        buf: *mut u8,
        cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if out_len.is_null() {
            return BK_ERR_NULL;
        }
        let d = gwin_or!(d);
        crate::ffi_window::drop_path_out(d.drop_path(serial), serial, buf, cap, out_len)
    }

    /// Grab the mouse cursor: `BK_GRAB_NONE` (free), `BK_GRAB_CONFINED` (to the window) or `BK_GRAB_LOCKED` (in place).
    /// `BK_ERR_DISPLAY` (with a message from `bk_last_error_message`) if the platform does not support that mode,
    /// `BK_ERR_INVALID` for another mode.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_cursor_grab(d: *const GpuDisplay, mode: u32) -> i32 {
        let d = gwin_or!(d);
        match crate::window_size::CursorGrab::try_from(mode).and_then(|m| d.set_cursor_grab(m)) {
            Ok(()) => BK_OK,
            Err(e) => e.fail(),
        }
    }

    /// Opens a GPU window in `*out_window` as `opts` says (see `bk_window_options`; with `BK_SURFACE_FOLLOW` the
    /// canvas follows the window's size, and `opts->vsync` picks how frames are presented), titled with `title_len`
    /// bytes of UTF-8 at `title` (null with 0 for no title). Main thread only. `BK_ERR_INVALID` for options that
    /// cannot be, `BK_ERR_GPU` or `BK_ERR_DISPLAY` when it cannot be opened, with the reason in
    /// `bk_last_error_message`.
    ///
    /// A window opened while other GPU windows are open shares the GPU context of the first of them that can
    /// present to it (images and canvases made for one then work in all); if none can, it gets its own.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_open_ex(
        opts: *const WindowOptions,
        title: *const c_char,
        title_len: usize,
        out_window: *mut *mut GpuDisplay,
    ) -> i32 {
        run(|| gpu_window_open(opts, title, title_len, None, out_window))
    }

    /// Like `bk_gpu_window_open_ex`, on the GPU context `ctx` (from `bk_gpu_context_new` or
    /// `bk_gpu_window_context`; the window keeps what it needs, so `ctx` may be freed afterwards): images and
    /// canvases made on it work in this window. `BK_ERR_GPU` if its adapter cannot present to the window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_open_shared(
        opts: *const WindowOptions,
        title: *const c_char,
        title_len: usize,
        ctx: *const GpuContextHandle,
        out_window: *mut *mut GpuDisplay,
    ) -> i32 {
        run(|| {
            let c = context(ctx)?;
            gpu_window_open(opts, title, title_len, Some(&c), out_window)
        })
    }

    unsafe fn gpu_window_open(
        opts: *const WindowOptions,
        title: *const c_char,
        title_len: usize,
        ctx: Option<&Arc<GpuContext>>,
        out_window: *mut *mut GpuDisplay,
    ) -> Result<i32, i32> {
        out_ptr(out_window, "out_window")?;
        let fail = |code: i32, e: String| crate::ffi_collide::fail(code, format!("GPU window open failed: {e}"));
        let o = opts.as_ref().ok_or_else(|| fail(BK_ERR_NULL, "the options are null".to_string()))?;
        o.validate().map_err(crate::WindowError::fail)?;
        let t = if title.is_null() {
            if title_len != 0 {
                return Err(fail(BK_ERR_NULL, "the title is null".to_string()));
            }
            &[][..]
        } else {
            std::slice::from_raw_parts(title as *const u8, title_len)
        };
        let title = String::from_utf8_lossy(t).into_owned();
        let d = match ctx {
            Some(c) => GpuDisplay::open_on(o, &title, c),
            None => GpuDisplay::open_with(o, &title),
        }
        .map_err(|e| {
            let code = failed(&e);
            fail(code, e.to_string())
        })?;
        window_out(d, out_window)
    }

    /// `BK_SURFACE_FIXED` or `BK_SURFACE_FOLLOW` (or an error).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_surface_mode(d: *const GpuDisplay) -> i32 {
        gwin(d).map_or_else(|e| e, |d| d.surface_mode() as i32)
    }

    /// The window's id: the `window` field of its events (from 1, never reused; software and GPU windows share
    /// the numbering). 0 if `d` is null.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_id(d: *const GpuDisplay) -> u32 {
        gwin(d).map_or(0, |d| d.id())
    }

    /// 1 if a following canvas has one pixel per screen pixel, 0 if one per logical pixel.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_high_dpi(d: *const GpuDisplay) -> i32 {
        gwin(d).map_or_else(|e| e, |d| d.high_dpi() as i32)
    }

    /// Switch the canvas between fixed and following the window's size. Switching to `BK_SURFACE_FOLLOW` resizes it
    /// at once (keeping the top-left pixels; the canvas pointer stays valid) and queues a `BK_EV_RESIZED` event;
    /// switching to `BK_SURFACE_FIXED` keeps its current size.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_surface_mode(d: *mut GpuDisplay, mode: u32, high_dpi: i32) -> i32 {
        let d = gwin_or!(d);
        if !matches!(high_dpi, 0 | 1) {
            set_last_error("high_dpi must be 0 or 1");
            return BK_ERR_INVALID;
        }
        let mode = match crate::window_size::SurfaceMode::try_from(mode) {
            Ok(m) => m,
            Err(e) => return e.fail(),
        };
        run(|| d.set_surface_mode(mode, high_dpi == 1).map(|()| BK_OK).map_err(|e| failed(&e)))
    }

    /// The window's scale factor: screen pixels per logical pixel (2 on most high-DPI screens).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_scale_factor(d: *const GpuDisplay, out: *mut f64) -> i32 {
        let Some(out) = out.as_mut() else { return BK_ERR_NULL };
        let d = gwin_or!(d);
        *out = d.scale_factor();
        BK_OK
    }

    /// The window's inner size in screen (physical) pixels.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_window_size(d: *const GpuDisplay, w: *mut u32, h: *mut u32) -> i32 {
        let (Some(w), Some(h)) = (w.as_mut(), h.as_mut()) else { return BK_ERR_NULL };
        let d = gwin_or!(d);
        (*w, *h) = d.window_size();
        BK_OK
    }

    /// Let the user resize the window (1) or not (0).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_resizable(d: *mut GpuDisplay, resizable: i32) -> i32 {
        let d = gwin_or!(d);
        d.set_resizable(resizable != 0);
        BK_OK
    }

    /// The smallest size the user can make the window, in logical pixels (0 on a side: no limit there).
    /// `BK_ERR_INVALID` if it is larger than the maximum.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_min_size(d: *mut GpuDisplay, w: u32, h: u32) -> i32 {
        let d = gwin_or!(d);
        match d.set_min_size(w, h) {
            Ok(()) => BK_OK,
            Err(e) => e.fail(),
        }
    }

    /// The largest size the user can make the window, in logical pixels (0 on a side: no limit there).
    /// `BK_ERR_INVALID` if it is smaller than the minimum.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_max_size(d: *mut GpuDisplay, w: u32, h: u32) -> i32 {
        let d = gwin_or!(d);
        match d.set_max_size(w, h) {
            Ok(()) => BK_OK,
            Err(e) => e.fail(),
        }
    }

    /// How frames are presented now: `BK_VSYNC_FIFO`, `BK_VSYNC_MAILBOX` or `BK_VSYNC_IMMEDIATE`; negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_vsync(d: *const GpuDisplay) -> i32 {
        gwin(d).map_or_else(|e| e, |d| u32::from(d.vsync()) as i32)
    }

    /// Choose how frames are presented (see `BK_VSYNC_FIFO`). A mode the system lacks falls back to
    /// `BK_VSYNC_FIFO`. Returns the mode now in use, or `BK_ERR_INVALID` for an unknown mode.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_vsync(d: *mut GpuDisplay, mode: u32) -> i32 {
        let d = gwin_or!(d);
        let mode = match crate::window_size::VsyncMode::try_from(mode) {
            Ok(m) => m,
            Err(e) => return e.fail(),
        };
        match catch_unwind(AssertUnwindSafe(|| d.set_vsync(mode))) {
            Ok(m) => u32::from(m) as i32,
            Err(_) => BK_ERR_PANIC,
        }
    }

    /// Writes up to `cap` of the window's present modes (`BK_VSYNC_*`) that its device supports to `out`, and how
    /// many it has in all to `*out_count`. `out` may be null with `cap` 0 to count.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_vsync_modes(
        d: *const GpuDisplay,
        out: *mut u32,
        cap: usize,
        out_count: *mut usize,
    ) -> i32 {
        if out_count.is_null() {
            return BK_ERR_NULL;
        }
        let d = gwin_or!(d);
        let modes: Vec<u32> = d.vsync_modes().into_iter().map(u32::from).collect();
        crate::ffi_collide::list(&modes, out, cap, out_count).unwrap_or_else(|e| e)
    }

    /// The window's mode now: `BK_WINDOW_WINDOWED`, `BK_WINDOW_BORDERLESS`, `BK_WINDOW_MAXIMIZED` or
    /// `BK_WINDOW_EXCLUSIVE`, as the system reports it (the user may have changed it); negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_window_mode(d: *const GpuDisplay) -> i32 {
        gwin(d).map_or_else(|e| e, |d| u32::from(d.window_mode()) as i32)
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
        let d = gwin_or!(d);
        let mon = match monitor {
            -1 => None,
            m if m >= 0 => Some(m as u32),
            _ => {
                set_last_error("the monitor must be a number from 0, or -1 for the window's own");
                return BK_ERR_INVALID;
            }
        };
        let mode = match crate::window_size::WindowMode::try_from(mode) {
            Ok(m) => m,
            Err(e) => return e.fail(),
        };
        match catch_unwind(AssertUnwindSafe(|| d.set_window_mode(mode, mon, video.as_ref()))) {
            Ok(Ok(())) => BK_OK,
            Ok(Err(e)) => e.fail(),
            Err(_) => BK_ERR_PANIC,
        }
    }

    /// 1 while a mode change from `bk_gpu_window_set_window_mode` is still under way or waiting for an earlier one,
    /// else 0 (also for null). A change asked for during another (a fullscreen animation, say) is held until the window
    /// has settled, and only the last one asked for is kept, so the window ends in the mode asked for last. Changes are
    /// carried on while the program polls or runs the window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_window_mode_changing(d: *const GpuDisplay) -> i32 {
        gwin(d).map_or(0, |d| d.mode_changing() as i32)
    }

    /// How many monitors there are (numbered from 0, in the order the system lists them); negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_monitor_count(d: *const GpuDisplay) -> i32 {
        gwin(d).map_or_else(|e| e, |d| d.monitor_count() as i32)
    }

    /// Write the number of the monitor the window is on to `out`. `BK_ERR_INVALID` if the system does not say.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_current_monitor(d: *const GpuDisplay, out: *mut u32) -> i32 {
        let Some(out) = out.as_mut() else { return BK_ERR_NULL };
        let d = gwin_or!(d);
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
        let Some(out) = out.as_mut() else { return BK_ERR_NULL };
        let d = gwin_or!(d);
        match d.monitor_info(i) {
            Ok(m) => {
                *out = m;
                BK_OK
            }
            Err(e) => e.fail(),
        }
    }

    /// `bk_display_monitor_name` for a GPU window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_monitor_name(
        d: *const GpuDisplay,
        i: u32,
        buf: *mut u8,
        cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if out_len.is_null() {
            return BK_ERR_NULL;
        }
        let d = gwin_or!(d);
        match d.monitor_name(i) {
            Ok(n) => {
                crate::ffi_imaging::copy_out(n.as_bytes(), buf, cap, out_len);
                BK_OK
            }
            Err(e) => e.fail(),
        }
    }

    /// `bk_display_drag_files` for a GPU window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_drag_files(
        d: *const GpuDisplay,
        paths: *const *const std::os::raw::c_char,
        lens: *const usize,
        n: usize,
    ) -> i32 {
        let d = gwin_or!(d);
        crate::ffi_handle::run(|| {
            let files = crate::ffi_imaging::path_list(paths, lens, n)?;
            d.drag_files(&files).map(|()| BK_OK).map_err(crate::WindowError::fail)
        })
    }

    /// `bk_display_monitor_profile` for a GPU window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_monitor_profile(
        d: *const GpuDisplay,
        i: u32,
        out_data: *mut *mut u8,
        out_len: *mut usize,
    ) -> i32 {
        let d = gwin_or!(d);
        crate::ffi_platform::profile_out(d.monitor_profile(i), out_data, out_len)
    }

    /// `bk_display_pixel_profile` for a GPU window: the monitor's profile on every system.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_pixel_profile(
        d: *const GpuDisplay,
        out_profile: *mut *mut crate::BkImgProfile,
    ) -> i32 {
        let d = gwin_or!(d);
        crate::ffi_platform::pixel_profile_out(d.pixel_profile(), out_profile)
    }

    /// `bk_display_video_modes` for a GPU window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_video_modes(
        d: *const GpuDisplay,
        i: u32,
        out: *mut VideoMode,
        cap: usize,
        out_count: *mut usize,
    ) -> i32 {
        if out_count.is_null() {
            return BK_ERR_NULL;
        }
        let d = gwin_or!(d);
        match d.video_modes(i) {
            Ok(modes) => crate::ffi_collide::list(&modes, out, cap, out_count).unwrap_or_else(|e| e),
            Err(e) => e.fail(),
        }
    }

    /// Opens a window showing a GPU canvas in `*out_window`. Must run on the main thread. `BK_ERR_GPU` or
    /// `BK_ERR_DISPLAY` with the reason on failure.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_open(
        w: u32,
        h: u32,
        title: *const c_char,
        out_window: *mut *mut GpuDisplay,
    ) -> i32 {
        let title = if title.is_null() { String::new() } else { CStr::from_ptr(title).to_string_lossy().into_owned() };
        run(|| {
            out_ptr(out_window, "out_window")?;
            let d = GpuDisplay::open(w, h, &title).map_err(|e| failed(&e))?;
            window_out(d, out_window)
        })
    }

    /// Close a window opened with `bk_gpu_window_open*` and free it (its canvas handle goes with it). Inside a run
    /// loop: a window closed from its own frame callback vanishes at once and is freed when the callback returns; the
    /// window running the loop cannot be closed (`BK_ERR_INVALID`: return 0 to stop the loop, then close it).
    /// Returns 0 (also for null), `BK_ERR_HANDLE` for a window closed already, or `BK_ERR_INVALID`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_close(d: *mut GpuDisplay) -> i32 {
        if d.is_null() {
            return BK_OK;
        }
        let h = d as usize;
        let p: *mut GpuDisplay = gwin_or!(d);
        match catch_unwind(AssertUnwindSafe(|| close_raw(p))) {
            Ok(Ok(())) => {
                forget_window(h);
                BK_OK
            }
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
        let win = gwin_or!(d);
        let d: *mut GpuDisplay = win;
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
                frame(keep.user, handle_of(w)) != 0
            }),
        );
        BK_OK
    }

    /// 1 if the window has a frame callback (`bk_gpu_window_set_on_frame`), 0 if not or null.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_has_on_frame(d: *const GpuDisplay) -> i32 {
        gwin(d).map_or(0, |d| d.has_on_frame() as i32)
    }

    /// The window's canvas in `*out_canvas`: the same handle every time, owned by the window, valid until
    /// `bk_gpu_window_close` (`bk_gpu_canvas_free` refuses it).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_canvas(d: *mut GpuDisplay, out_canvas: *mut *mut Canvas) -> i32 {
        let Some(o) = out_canvas.as_mut() else { return BK_ERR_NULL };
        let d = gwin_or!(d);
        let h = handle_of(d) as usize;
        match crate::ffi_handle::lock(&WINDOW_CANVASES).iter().find(|&&(w, _)| w == h) {
            Some(&(_, c)) => {
                *o = as_ptr(c);
                BK_OK
            }
            None => crate::ffi_collide::fail(crate::BK_ERR_HANDLE, "the window has no canvas handle"),
        }
    }

    /// Uploads a surface as an image usable on this window's canvas, in `*out_image`. Free it with
    /// `bk_gpu_image_free`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_image_new(
        d: *mut GpuDisplay,
        s: *const Surface,
        out_image: *mut *mut GpuImage,
    ) -> i32 {
        run(|| {
            out_ptr(out_image, "out_image")?;
            let ctx = gwin(d)?.context().clone();
            let img = with_surface(s, |s| GpuImage::from_surface(&ctx, s))?;
            give(&GPU_IMAGES, img, out_image, "out_image")
        })
    }

    /// A new handle to the window's GPU context in `*out_context` (free it with `bk_gpu_context_free`; the window
    /// keeps working), for offscreen canvases and images that can be drawn onto the window's canvas.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_context(
        d: *const GpuDisplay,
        out_context: *mut *mut GpuContextHandle,
    ) -> i32 {
        run(|| {
            let ctx = gwin(d)?.context().clone();
            give(&CONTEXTS, Ok(GpuContextHandle(ctx)), out_context, "out_context")
        })
    }

    /// Present the canvas (blocks for vsync).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_flip(d: *mut GpuDisplay) -> i32 {
        let d = gwin_or!(d);
        run(|| d.flip().map(|()| BK_OK).map_err(|e| failed(&e)))
    }

    /// 1 = event written to `out`, 0 = none pending, <0 = error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_poll(d: *mut GpuDisplay, out: *mut InputEvent) -> i32 {
        if out.is_null() {
            return BK_ERR_NULL;
        }
        let d = gwin_or!(d);
        match catch_unwind(AssertUnwindSafe(|| d.poll())) {
            Ok(Some(e)) => {
                *out = e;
                1
            }
            Ok(None) => 0,
            Err(_) => crate::BK_ERR_PANIC,
        }
    }

    /// Sets the window's title (zero-terminated UTF-8; null for none).
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_set_title(d: *mut GpuDisplay, title: *const c_char) -> i32 {
        let d = gwin_or!(d);
        let t = if title.is_null() { String::new() } else { CStr::from_ptr(title).to_string_lossy().into_owned() };
        d.set_title(&t);
        BK_OK
    }

    /// The window's adapter description, copied into `buf` (at most `cap` bytes, no terminator), its full length in
    /// `*out_len`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_window_adapter_name(
        d: *const GpuDisplay,
        buf: *mut u8,
        cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if out_len.is_null() {
            return BK_ERR_NULL;
        }
        let d = gwin_or!(d);
        crate::ffi_imaging::copy_out(d.adapter_name().as_bytes(), buf, cap, out_len);
        BK_OK
    }
}

//! The C calls that changed shape in 0.36 1c1, in their old shapes (a handle or null, a value), built on the new
//! ones, so the older ABI tests keep checking behaviour unchanged. Imported by name, so they shadow the glob import
//! of `brightkiln::*`. The new shapes themselves are tested in `tests/ffi_handles.rs`.
#![allow(dead_code, clippy::missing_safety_doc)]

use brightkiln::{Animation, Font, Surface, BK_OK};
use std::ptr::null_mut;

fn made<T>(code: i32, p: *mut T) -> *mut T {
    if code == BK_OK {
        p
    } else {
        null_mut()
    }
}

pub unsafe fn bk_surface_new(w: u32, h: u32) -> *mut Surface {
    let mut p = null_mut();
    made(brightkiln::bk_surface_new(w, h, &mut p), p)
}

pub unsafe fn bk_surface_from_rgba(w: u32, h: u32, data: *const u8, len: usize) -> *mut Surface {
    let mut p = null_mut();
    made(brightkiln::bk_surface_from_rgba(w, h, data, len, &mut p), p)
}

pub unsafe fn bk_surface_load(data: *const u8, len: usize) -> *mut Surface {
    let mut p = null_mut();
    made(brightkiln::bk_surface_load(data, len, &mut p), p)
}

pub unsafe fn bk_font_load(data: *const u8, len: usize) -> *mut Font {
    let mut p = null_mut();
    made(brightkiln::bk_font_load(data, len, &mut p), p)
}

pub unsafe fn bk_font_builtin() -> *mut Font {
    let mut p = null_mut();
    made(brightkiln::bk_font_builtin(&mut p), p)
}

pub unsafe fn bk_animation_new(frames: *const u32, seconds: *const f64, n: usize, playback: u32) -> *mut Animation {
    let mut p = null_mut();
    made(brightkiln::bk_animation_new(frames, seconds, n, playback, &mut p), p)
}

pub unsafe fn bk_animation_time(a: *const Animation) -> f64 {
    let mut v = 0.0;
    brightkiln::bk_animation_time(a, &mut v);
    v
}

pub unsafe fn bk_animation_frame(a: *const Animation) -> u32 {
    let mut v = 0;
    brightkiln::bk_animation_frame(a, &mut v);
    v
}

pub unsafe fn bk_animation_step(a: *const Animation) -> usize {
    let mut v = 0;
    brightkiln::bk_animation_step(a, &mut v);
    v
}

/// A copy of the surface behind a handle (what dereferencing a surface pointer gave before 0.36).
pub unsafe fn surface_copy(s: *const Surface) -> Surface {
    let (w, h) = (brightkiln::bk_surface_width(s), brightkiln::bk_surface_height(s));
    let n = w as usize * h as usize * 4;
    let p = brightkiln::bk_surface_pixels(s);
    let bytes = if n == 0 { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() };
    let mut c = Surface::from_rgba(w, h, bytes).expect("a surface's own pixels");
    let (mut x, mut y, mut cw, mut ch) = (0, 0, 0, 0);
    brightkiln::bk_surface_clip(s, &mut x, &mut y, &mut cw, &mut ch);
    if (x, y, cw as u32, ch as u32) != (0, 0, w, h) {
        c.set_clip(Some(brightkiln::Rect { x, y, w: cw, h: ch }));
    }
    c
}

/// A new surface handle holding a copy of `s` (what `Box::into_raw` gave before 0.36).
pub unsafe fn surface_handle(s: &Surface) -> *mut Surface {
    let b = s.as_bytes();
    bk_surface_from_rgba(s.width(), s.height(), b.as_ptr(), b.len())
}

/// Runs `f` with a handle holding a copy of `s`, then copies the handle's surface back into `s` (for tests that
/// draw into a Rust `Surface` through the C API, as passing `&mut s` did before 0.36).
pub unsafe fn via_handle<R>(s: &mut Surface, f: impl FnOnce(*mut Surface) -> R) -> R {
    let h = surface_handle(s);
    assert!(!h.is_null(), "a surface handle for the test");
    let r = f(h);
    *s = surface_copy(h);
    assert_eq!(brightkiln::bk_surface_free(h), BK_OK);
    r
}

/// Runs `f` with a handle holding a copy of `s` (read only).
pub unsafe fn via_handle_ref<R>(s: &Surface, f: impl FnOnce(*mut Surface) -> R) -> R {
    let h = surface_handle(s);
    assert!(!h.is_null(), "a surface handle for the test");
    let r = f(h);
    assert_eq!(brightkiln::bk_surface_free(h), BK_OK);
    r
}

/// A headless GPU context handle, or `None` where there is no adapter.
#[cfg(feature = "gpu")]
pub unsafe fn context_handle() -> Option<*mut brightkiln::GpuContextHandle> {
    let mut p = null_mut();
    (brightkiln::bk_gpu_context_new(&mut p) == BK_OK).then_some(p)
}

/// A `w` x `h` canvas handle on a context handle.
#[cfg(feature = "gpu")]
pub unsafe fn canvas_handle(ctx: *const brightkiln::GpuContextHandle, w: u32, h: u32) -> *mut brightkiln::gpu::Canvas {
    let mut p = null_mut();
    assert_eq!(brightkiln::bk_gpu_canvas_new(ctx, w, h, &mut p), BK_OK);
    p
}

/// The pixels of a canvas handle, as a Rust surface.
#[cfg(feature = "gpu")]
pub unsafe fn canvas_copy(c: *mut brightkiln::gpu::Canvas) -> Surface {
    let mut s = null_mut();
    assert_eq!(brightkiln::bk_gpu_canvas_read(c, &mut s), BK_OK);
    let copy = surface_copy(s);
    assert_eq!(brightkiln::bk_surface_free(s), BK_OK);
    copy
}

/// A GPU image handle holding `s`, on a context handle.
#[cfg(feature = "gpu")]
pub unsafe fn gpu_image_handle(
    ctx: *const brightkiln::GpuContextHandle,
    s: &Surface,
) -> *mut brightkiln::gpu::GpuImage {
    via_handle_ref(s, |h| {
        let mut p = null_mut();
        assert_eq!(brightkiln::bk_gpu_image_new(ctx, h, &mut p), BK_OK);
        p
    })
}

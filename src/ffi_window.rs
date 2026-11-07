//! C ABI for the callback-driven main loop of the software window (feature `window`).
//!
//! Instead of polling `bk_display_poll` + `bk_display_flip`, hand the window your callbacks and let it call
//! them. This keeps frames flowing while the operating system is busy with the window itself, such as
//! dragging its edge to resize it on macOS.

#![allow(clippy::missing_safety_doc)]

use crate::display::{close_raw, join_raw, leave_loop, CRelease};
use crate::{
    copy_out, set_last_error, Display, InputEvent, RunEvent, BK_ERR_DISPLAY, BK_ERR_INVALID, BK_ERR_NULL, BK_ERR_PANIC,
    BK_EV_QUIT, BK_OK,
};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Called for each input event (of the window running the loop and of every window with a frame callback; see
/// the event's `window`). Return 0 to stop the loop, nonzero to keep going. With no callback, the loop stops
/// when the window running it is closed, and a closed window with a frame callback is hidden and leaves the loop
/// (close it yourself afterwards).
pub type BkEventCallback = Option<unsafe extern "C" fn(user: *mut c_void, event: *const InputEvent) -> i32>;

/// Called when a frame is due. Draw on the display's surface, then return nonzero to present it and keep
/// going, or 0 to stop. Do not call `bk_display_flip` from inside it.
pub type BkDisplayFrameCallback = Option<unsafe extern "C" fn(user: *mut c_void, display: *mut Display) -> i32>;

/// Run the main loop until a callback returns 0. `fps` 0 means as fast as possible. Must be called from the
/// main thread. Returns 0 or a negative `BK_ERR_*`. Windows with a frame callback (`bk_display_set_on_frame`,
/// `bk_gpu_window_set_on_frame`) are drawn by the loop too. Windows can be opened and closed from the callbacks;
/// calling a run call again from inside one fails.
#[no_mangle]
pub unsafe extern "C" fn bk_display_run(
    d: *mut Display,
    on_event: BkEventCallback,
    on_frame: BkDisplayFrameCallback,
    user: *mut c_void,
    fps: u32,
) -> i32 {
    let Some(d) = d.as_mut() else { return BK_ERR_NULL };
    let r = catch_unwind(AssertUnwindSafe(|| {
        d.run(fps, |disp, step| match step {
            RunEvent::Input(e) => match on_event {
                Some(f) => f(user, &e) != 0,
                None => default_event(&e, disp.id()),
            },
            RunEvent::Frame => match on_frame {
                Some(f) => f(user, disp as *mut Display) != 0,
                None => true,
            },
        })
    }));
    match r {
        Ok(Ok(())) => BK_OK,
        Ok(Err(e)) => {
            set_last_error(e);
            BK_ERR_DISPLAY
        }
        Err(_) => {
            set_last_error("a callback panicked");
            BK_ERR_PANIC
        }
    }
}

/// Ask for the window to be resized to `w` x `h` logical pixels (the window system may decline).
#[no_mangle]
pub unsafe extern "C" fn bk_display_set_size(d: *mut Display, w: u32, h: u32) -> i32 {
    let Some(d) = d.as_ref() else { return BK_ERR_NULL };
    d.set_size(w, h);
    BK_OK
}

/// Is the key with code `key` (a `BK_K_*` value) held? 1 or 0, negative on error. The answer is as of the last
/// event you were given, so poll events every frame.
#[no_mangle]
pub unsafe extern "C" fn bk_display_key_down(d: *const Display, key: i32) -> i32 {
    let Some(d) = d.as_ref() else { return BK_ERR_NULL };
    d.key_down(key) as i32
}

/// Write up to `cap` of the codes of the keys now held to `out` (in code order). Returns how many keys are
/// held in all, which may be more than `cap`. `out` may be null to just count.
#[no_mangle]
pub unsafe extern "C" fn bk_display_pressed_keys(d: *const Display, out: *mut i32, cap: usize) -> usize {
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
pub unsafe extern "C" fn bk_display_pointer_state(d: *const Display, out: *mut crate::display::PointerState) -> i32 {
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
pub unsafe extern "C" fn bk_display_set_key_repeat(d: *mut Display, enabled: i32) -> i32 {
    let Some(d) = d.as_mut() else { return BK_ERR_NULL };
    d.set_key_repeat(enabled != 0);
    BK_OK
}

/// Show (nonzero) or hide (0) the mouse cursor while it is over the window.
#[no_mangle]
pub unsafe extern "C" fn bk_display_set_cursor_visible(d: *const Display, visible: i32) -> i32 {
    let Some(d) = d.as_ref() else { return BK_ERR_NULL };
    d.set_cursor_visible(visible != 0);
    BK_OK
}

/// Show the mouse cursor as `shape` (a `BK_CURSOR_*` value) while it is over the window. Cheap to call every
/// frame: the window system is asked only when the shape changes. A hidden cursor keeps its shape. `BK_ERR_INVALID`
/// (with a message) for a value that is not a shape.
#[no_mangle]
pub unsafe extern "C" fn bk_display_set_cursor(d: *const Display, shape: u32) -> i32 {
    let Some(d) = d.as_ref() else { return BK_ERR_NULL };
    match d.set_cursor(shape) {
        Ok(()) => BK_OK,
        Err(e) => {
            set_last_error(e);
            BK_ERR_INVALID
        }
    }
}

/// The cursor shape set for the window (`BK_CURSOR_ARROW` until `bk_display_set_cursor`, and for a null window).
#[no_mangle]
pub unsafe extern "C" fn bk_display_cursor(d: *const Display) -> u32 {
    d.as_ref().map_or(0, |d| d.cursor())
}

/// The full path of a file dropped on (`BK_EV_DROPFILE`) or dragged over (`BK_EV_DROPHOVER`) the window, by the
/// serial in its event's `c`, as UTF-8 copied into `buf` (at most `cap` bytes, no terminator; `buf` may be null to
/// ask the length). Returns the path's full length (the event's `d`); 0 for a serial the window does not keep (it
/// keeps its last 256 paths) or a null window.
#[no_mangle]
pub unsafe extern "C" fn bk_display_drop_path(d: *const Display, serial: u32, buf: *mut u8, cap: usize) -> usize {
    d.as_ref().and_then(|d| d.drop_path(serial)).map_or(0, |p| copy_out(&p, buf, cap))
}

/// Grab the mouse cursor: 0 free, 1 confined to the window, 2 locked in place. `BK_ERR_DISPLAY` (with a
/// message from `bk_last_error_message`) if the platform does not support that mode.
#[no_mangle]
pub unsafe extern "C" fn bk_display_set_cursor_grab(d: *const Display, mode: u32) -> i32 {
    let Some(d) = d.as_ref() else { return BK_ERR_NULL };
    match d.set_cursor_grab(mode) {
        Ok(()) => BK_OK,
        Err(e) => {
            crate::set_last_error(e);
            crate::BK_ERR_DISPLAY
        }
    }
}

/// What a run call does with an event when it has no event callback: stop when the window running the loop is
/// closed; hide a closed window with a frame callback and take it out of the loop.
pub(crate) fn default_event(e: &InputEvent, running: u32) -> bool {
    if e.kind != BK_EV_QUIT {
        return true;
    }
    if e.window != running && leave_loop(e.window) {
        return true;
    }
    false
}

/// A frame callback for a software window that `run()` loops draw (see `bk_display_set_on_frame`).
#[repr(C)]
pub struct BkDisplayFrameFn {
    /// Passed back to `frame` and `release`.
    pub user: *mut c_void,
    /// Called when a frame is due: draw on the window's surface, return nonzero to present it and keep going, or
    /// 0 to stop the loop. Required.
    pub frame: Option<unsafe extern "C" fn(user: *mut c_void, display: *mut Display) -> i32>,
    /// Called once when the callback is dropped (replaced, cleared, or its window closed); may be null.
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

/// Have every run loop (`bk_display_run`, `bk_gpu_window_run`) draw this window too: when a frame is due,
/// `cb->frame` is called with it and the loop presents it, and its events go to the loop's event callback
/// instead of its queue. A hidden, minimised or covered window is not drawn meanwhile. Replaces any earlier
/// callback (whose `release` runs); null `cb` clears it. The struct is copied. Outside a loop nothing changes.
/// Returns 0, `BK_ERR_NULL` for a null window, or `BK_ERR_INVALID` when `cb->frame` is null (then `cb` is not
/// taken: its `release` is not called).
#[no_mangle]
pub unsafe extern "C" fn bk_display_set_on_frame(d: *mut Display, cb: *const BkDisplayFrameFn) -> i32 {
    let Some(disp) = d.as_mut() else { return BK_ERR_NULL };
    let Some(cb) = cb.as_ref() else {
        disp.clear_on_frame();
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
        Box::new(move |w: &mut Display| {
            let keep = &keep;
            frame(keep.user, w as *mut Display) != 0
        }),
    );
    BK_OK
}

/// 1 if the window has a frame callback (`bk_display_set_on_frame`), 0 if not or null.
#[no_mangle]
pub unsafe extern "C" fn bk_display_has_on_frame(d: *const Display) -> i32 {
    d.as_ref().map_or(0, |d| d.has_on_frame() as i32)
}

/// Close a window opened with `bk_display_open` or `bk_display_open_ex` and free it. Inside a run loop: a window
/// closed from its own frame callback vanishes at once and is freed when the callback returns; the window
/// running the loop cannot be closed (`BK_ERR_INVALID`: return 0 to stop the loop, then close it). Returns 0 (also
/// for null) or `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_display_close(d: *mut Display) -> i32 {
    if d.is_null() {
        return BK_OK;
    }
    match catch_unwind(AssertUnwindSafe(|| close_raw(d))) {
        Ok(Ok(())) => BK_OK,
        Ok(Err(e)) => {
            set_last_error(e);
            BK_ERR_INVALID
        }
        Err(_) => BK_ERR_PANIC,
    }
}

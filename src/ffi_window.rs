//! C ABI for the callback-driven main loop of the software window (feature `window`).
//!
//! Instead of polling `bk_display_poll` + `bk_display_flip`, hand the window your callbacks and let it call
//! them. This keeps frames flowing while the operating system is busy with the window itself, such as
//! dragging its edge to resize it on macOS.

#![allow(clippy::missing_safety_doc)]

use crate::{
    set_last_error, Display, InputEvent, RunEvent, BK_ERR_DISPLAY, BK_ERR_NULL, BK_ERR_PANIC, BK_EV_QUIT, BK_OK,
};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Called for each input event. Return 0 to stop the loop, nonzero to keep going. With no callback, the
/// loop stops when the window is closed.
pub type BkEventCallback = Option<unsafe extern "C" fn(user: *mut c_void, event: *const InputEvent) -> i32>;

/// Called when a frame is due. Draw on the display's surface, then return nonzero to present it and keep
/// going, or 0 to stop. Do not call `bk_display_flip` from inside it.
pub type BkDisplayFrameCallback = Option<unsafe extern "C" fn(user: *mut c_void, display: *mut Display) -> i32>;

/// Run the main loop until a callback returns 0. `fps` 0 means as fast as possible. Must be called from the
/// main thread. Returns 0 or a negative `BK_ERR_*`.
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
                None => e.kind != BK_EV_QUIT,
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

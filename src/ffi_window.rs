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

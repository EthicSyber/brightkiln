//! Knowing when macOS is switching a window into or out of its fullscreen.
//!
//! All of it is called on the main thread, where windows live.

use super::objc::*;
use std::ffi::{c_char, c_void};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// The longest a switch counts as under way: macOS says nothing here when it gives one up.
const SWITCH_LIMIT: Duration = Duration::from_secs(2);

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSWindowWillEnterFullScreenNotification: Id;
    static NSWindowDidEnterFullScreenNotification: Id;
    static NSWindowWillExitFullScreenNotification: Id;
    static NSWindowDidExitFullScreenNotification: Id;
}

/// The windows (`NSWindow`s, never followed) that macOS is switching, and since when.
static SWITCHES: Mutex<Vec<(usize, Instant)>> = Mutex::new(Vec::new());

fn note(window: usize, starts: bool, now: Instant) {
    let mut s = SWITCHES.lock().unwrap_or_else(|p| p.into_inner());
    s.retain(|&(w, _)| w != window);
    if starts {
        s.push((window, now));
    }
}

fn under_way(window: usize, now: Instant) -> bool {
    let mut s = SWITCHES.lock().unwrap_or_else(|p| p.into_inner());
    s.retain(|&(_, since)| now.saturating_duration_since(since) < SWITCH_LIMIT);
    s.iter().any(|&(w, _)| w == window)
}

unsafe extern "C" fn starts(_: Id, _: Sel, notification: Id) {
    // SAFETY: AppKit gives a notification, whose object is the window.
    note(unsafe { send!(notification, "object"; Id) } as usize, true, Instant::now());
}

unsafe extern "C" fn ends(_: Id, _: Sel, notification: Id) {
    // SAFETY: as in `starts`.
    note(unsafe { send!(notification, "object"; Id) } as usize, false, Instant::now());
}

/// Asks to be told of every window's switches, once for the program. The observer is never freed.
pub fn watch() {
    static ONCE: OnceLock<()> = OnceLock::new();
    // SAFETY: the runtime's calls to make a class, in their order, with functions of the types given; then documented
    // messages with AppKit's own names.
    ONCE.get_or_init(|| unsafe {
        let c =
            objc_allocateClassPair(class("NSObject\0"), crate::platform::c_text("BrightkilnFullscreenObserver\0"), 0);
        if c.is_null() {
            return;
        }
        let sel = |name: &str| sel_registerName(name.as_ptr() as *const c_char);
        let (start, end) = (sel("switchStarts:\0"), sel("switchEnds:\0"));
        class_addMethod(c, start, starts as *const c_void, crate::platform::c_text("v@:@\0"));
        class_addMethod(c, end, ends as *const c_void, crate::platform::c_text("v@:@\0"));
        objc_registerClassPair(c);
        let observer = send!(send!(c, "alloc"; Id), "init"; Id);
        let center = send!(class("NSNotificationCenter\0"), "defaultCenter"; Id);
        for (name, what) in [
            (NSWindowWillEnterFullScreenNotification, start),
            (NSWindowDidEnterFullScreenNotification, end),
            (NSWindowWillExitFullScreenNotification, start),
            (NSWindowDidExitFullScreenNotification, end),
        ] {
            send!(center, "addObserver:selector:name:object:",
                observer => Id, what => Sel, name => Id, std::ptr::null_mut() => Id; ());
        }
    });
}

/// Whether macOS is switching this window into or out of its fullscreen now (see [`watch`]).
pub fn switching(w: &Window) -> bool {
    if SWITCHES.lock().unwrap_or_else(|p| p.into_inner()).is_empty() {
        return false;
    }
    let Ok(RawWindowHandle::AppKit(h)) = w.window_handle().map(|h| h.as_raw()) else { return false };
    // SAFETY: the window's own view, alive as long as `w`.
    let window = unsafe { send!(h.ns_view.as_ptr() as Id, "window"; Id) };
    under_way(window as usize, Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_under_way_until_it_ends_or_is_given_up() {
        let t = Instant::now();
        let (a, b) = (usize::MAX, usize::MAX - 1); // no window's address
        note(a, true, t);
        assert!(under_way(a, t) && !under_way(b, t));
        note(b, true, t);
        note(a, false, t);
        assert!(!under_way(a, t) && under_way(b, t));
        assert!(under_way(b, t + SWITCH_LIMIT / 2));
        assert!(!under_way(b, t + SWITCH_LIMIT));
    }
}

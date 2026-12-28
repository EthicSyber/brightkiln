//! The Mac's application object, where winit alone does not do what brightkiln's windows need: ending a loop with the
//! windows left open.
//!
//! All of it is called on the main thread, where windows live.

use super::objc::*;
use std::ffi::c_void;

const NS_EVENT_TYPE_APPLICATION_DEFINED: usize = 15;

fn application() -> Id {
    // SAFETY: a documented message, on the main thread; winit has made the application by the time a window exists.
    unsafe { send!(class("NSApplication\0"), "sharedApplication"; Id) }
}

/// Ends the application's loop (`-[NSApplication run]`), and with it winit's. winit's own way out (`exit`) closes every
/// window of the program (since 0.30.10), and brightkiln's stay open after a loop.
pub fn stop() {
    // SAFETY: documented messages with the types AppKit's headers declare; the event is autoreleased into the pool.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let app = application();
        send!(app, "stop:", std::ptr::null_mut() => Id; ());
        // The loop looks at `stop:` only once it has handled an event: give it one.
        let event = send!(class("NSEvent\0"),
            "otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:",
            NS_EVENT_TYPE_APPLICATION_DEFINED => usize, Point { x: 0.0, y: 0.0 } => Point, 0 => usize, 0.0 => f64,
            0 => isize, std::ptr::null_mut() => Id, 0 => i16, 0 => isize, 0 => isize; Id);
        if !event.is_null() {
            send!(app, "postEvent:atStart:", event => Id, 1 => i8; ());
        }
        objc_autoreleasePoolPop(pool);
    }
}

unsafe extern "C" fn no_windows(_: Id, _: Sel) -> Id {
    // SAFETY: a documented message.
    unsafe { send!(class("NSArray\0"), "array"; Id) }
}

/// While it lives, the application lists no windows. A polling session ends only through winit's `exit`, which closes
/// every window the application lists: this is held for that one pump, and nothing else of it runs meanwhile.
pub struct Unlisted {
    method: Method,
    was: *const c_void,
}

impl Unlisted {
    pub fn new() -> Option<Unlisted> {
        // SAFETY: the method is looked up on the application's own class, and its replacement has its type.
        unsafe {
            let name = sel_registerName(crate::platform::c_text("windows\0"));
            let method = class_getInstanceMethod(object_getClass(application()), name);
            if method.is_null() {
                return None;
            }
            Some(Unlisted { method, was: method_setImplementation(method, no_windows as *const c_void) })
        }
    }
}

impl Drop for Unlisted {
    fn drop(&mut self) {
        // SAFETY: the method and what it was, from `new`.
        unsafe { method_setImplementation(self.method, self.was) };
    }
}

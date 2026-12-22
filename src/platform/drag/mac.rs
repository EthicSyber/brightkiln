//! Dragging files out on macOS: an `NSDraggingSession` from the window's view, with the files as URLs under their
//! Finder icons, and a dragging source class of brightkiln's own, made through the Objective-C runtime.

use super::*;
use std::ffi::{c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::sync::OnceLock;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

type Id = *mut c_void;
type Class = *mut c_void;
type Sel = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    origin: Point,
    size: Point,
}

const NS_EVENT_TYPE_LEFT_MOUSE_DOWN: usize = 1;
const NS_EVENT_TYPE_LEFT_MOUSE_DRAGGED: usize = 6;
const NS_DRAG_OPERATION_COPY: usize = 1;
/// The icons' side, in points, and how far each file's lies from the last one's.
const ICON: f64 = 32.0;
const STEP: f64 = 4.0;
/// Files past this many are dragged without an icon of their own to ask the system for.
const ICONS: usize = 20;

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> Class;
    fn objc_getProtocol(name: *const c_char) -> *mut c_void;
    fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra: usize) -> Class;
    fn objc_registerClassPair(class: Class);
    fn class_addMethod(class: Class, name: Sel, imp: *const c_void, types: *const c_char) -> bool;
    fn class_addProtocol(class: Class, protocol: *mut c_void) -> bool;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

/// Sends a message: `send!(object, "selector", (argument: type, ...) -> result)`.
macro_rules! send {
    ($to:expr, $sel:literal $(, $arg:expr => $ty:ty)* ; $ret:ty) => {{
        let f: unsafe extern "C" fn(Id, Sel $(, $ty)*) -> $ret =
            std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn(Id, Sel $(, $ty)*) -> $ret>(objc_msgSend);
        f($to, sel_registerName(crate::platform::c_text(concat!($sel, "\0"))) $(, $arg)*)
    }};
}

fn class(name: &str) -> Class {
    // SAFETY: a name ending in NUL.
    unsafe { objc_getClass(name.as_ptr() as *const c_char) }
}

/// The drag under way: one at a time on the whole system.
static NOW: Mutex<Option<Arc<Slot>>> = Mutex::new(None);

unsafe extern "C" fn mask(_: Id, _: Sel, _session: Id, _context: isize) -> usize {
    NS_DRAG_OPERATION_COPY
}

unsafe extern "C" fn ended(_: Id, _: Sel, _session: Id, _at: Point, operation: usize) {
    if let Some(s) = NOW.lock().unwrap_or_else(|p| p.into_inner()).take() {
        s.end(operation != 0);
    }
}

unsafe extern "C" fn ignore_modifiers(_: Id, _: Sel, _session: Id) -> i8 {
    1
}

/// The one dragging source, never freed.
fn source() -> Id {
    static S: OnceLock<usize> = OnceLock::new();
    // SAFETY: the runtime's calls to make a class, in their order, with method types as AppKit's header declares them;
    // the functions have those types.
    *S.get_or_init(|| unsafe {
        let c = objc_allocateClassPair(class("NSObject\0"), crate::platform::c_text("BrightkilnDraggingSource\0"), 0);
        if c.is_null() {
            return 0;
        }
        let add = |name: &str, f: *const c_void, types: &str| {
            class_addMethod(c, sel_registerName(name.as_ptr() as *const c_char), f, types.as_ptr() as *const c_char)
        };
        add("draggingSession:sourceOperationMaskForDraggingContext:\0", mask as *const c_void, "Q@:@q\0");
        add("draggingSession:endedAtPoint:operation:\0", ended as *const c_void, "v@:@{CGPoint=dd}Q\0");
        add("ignoreModifierKeysForDraggingSession:\0", ignore_modifiers as *const c_void, "c@:@\0");
        let p = objc_getProtocol(crate::platform::c_text("NSDraggingSource\0"));
        if !p.is_null() {
            class_addProtocol(c, p);
        }
        objc_registerClassPair(c);
        send!(send!(c, "alloc"; Id), "init"; Id) as usize
    }) as Id
}

pub fn start(w: &Window, files: Vec<PathBuf>, slot: Arc<Slot>) -> Result<(), WindowError> {
    let none = || WindowError::display("the drag did not start");
    let view = match w.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::AppKit(h)) => h.ns_view.as_ptr() as Id,
        _ => return Err(none()),
    };
    if source().is_null() {
        return Err(none());
    }
    // SAFETY: AppKit's documented messages with the types its headers declare, on the main thread (windows live there);
    // objects made here are autoreleased into the pool or released, and the view is the window's.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let r = begin(view, &files, slot);
        objc_autoreleasePoolPop(pool);
        r.ok_or_else(none)
    }
}

unsafe fn begin(view: Id, files: &[PathBuf], slot: Arc<Slot>) -> Option<()> {
    // SAFETY: see `start`.
    unsafe {
        let window = send!(view, "window"; Id);
        if window.is_null() {
            return None;
        }
        let at = send!(window, "mouseLocationOutsideOfEventStream"; Point);
        let place = send!(view, "convertPoint:fromView:", at => Point, std::ptr::null_mut() => Id; Point);
        let flipped = send!(view, "isFlipped"; i8) != 0;
        let items = send!(class("NSMutableArray\0"), "array"; Id);
        let workspace = send!(class("NSWorkspace\0"), "sharedWorkspace"; Id);
        for (i, f) in files.iter().enumerate() {
            let path = std::ffi::CString::new(f.as_os_str().as_bytes()).ok()?;
            let url = send!(class("NSURL\0"),
                "fileURLWithFileSystemRepresentation:isDirectory:relativeToURL:",
                path.as_ptr() => *const c_char, i8::from(f.is_dir()) => i8, std::ptr::null_mut() => Id; Id);
            if url.is_null() {
                return None;
            }
            let item = send!(class("NSDraggingItem\0"), "alloc"; Id);
            let item = send!(item, "initWithPasteboardWriter:", url => Id; Id);
            if item.is_null() {
                return None;
            }
            let item = send!(item, "autorelease"; Id);
            let shift = STEP * (i.min(ICONS) as f64);
            let origin = Point {
                x: place.x - ICON / 2.0 + shift,
                y: place.y - ICON / 2.0 + if flipped { shift } else { -shift },
            };
            let icon = if i < ICONS {
                let name = send!(url, "path"; Id);
                send!(workspace, "iconForFile:", name => Id; Id)
            } else {
                std::ptr::null_mut()
            };
            let frame = Rect { origin, size: Point { x: ICON, y: ICON } };
            send!(item, "setDraggingFrame:contents:", frame => Rect, icon => Id; ());
            send!(items, "addObject:", item => Id; ());
        }
        // The press or move that led here; a program asking later gets one made up at the pointer.
        let app = send!(class("NSApplication\0"), "sharedApplication"; Id);
        let mut event = send!(app, "currentEvent"; Id);
        let kind = if event.is_null() { 0 } else { send!(event, "type"; usize) };
        if !matches!(kind, NS_EVENT_TYPE_LEFT_MOUSE_DOWN | NS_EVENT_TYPE_LEFT_MOUSE_DRAGGED) {
            let info = send!(class("NSProcessInfo\0"), "processInfo"; Id);
            let time = send!(info, "systemUptime"; f64);
            let number = send!(window, "windowNumber"; isize);
            event = send!(class("NSEvent\0"),
                "mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:",
                NS_EVENT_TYPE_LEFT_MOUSE_DRAGGED => usize, at => Point, 0 => usize, time => f64, number => isize,
                std::ptr::null_mut() => Id, 0 => isize, 1 => isize, 1.0 => f32; Id);
        }
        if event.is_null() {
            return None;
        }
        *NOW.lock().unwrap_or_else(|p| p.into_inner()) = Some(slot);
        let session = send!(view, "beginDraggingSessionWithItems:event:source:",
            items => Id, event => Id, source() => Id; Id);
        if session.is_null() {
            NOW.lock().unwrap_or_else(|p| p.into_inner()).take();
            return None;
        }
        Some(())
    }
}

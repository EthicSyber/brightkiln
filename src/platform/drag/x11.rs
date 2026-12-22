//! The X11 side of a drag: a thread with a connection of its own, which holds the pointer until the button is
//! released, talks to the windows under it and gives the files to the one they are dropped on.

use super::xdnd::{uri_list, Kind, Message, Source, Target};
use super::*;
use crate::platform::xcb::{Connection, Event};
use std::ffi::{c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::time::{Duration, Instant};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

/// How long a target may take to say whether it takes the drop, and then to take it.
const ANSWER: Duration = Duration::from_secs(3);
const FINISH: Duration = Duration::from_secs(20);
/// Escape's key code on every PC keyboard under X.
const ESCAPE: u8 = 9;

mod xlib {
    use super::*;
    pub const RTLD_NOW: c_int = 2;
    extern "C" {
        pub fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    pub type XUngrabPointer = unsafe extern "C" fn(*mut c_void, std::ffi::c_ulong) -> c_int;
    pub type XSync = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
}

/// Lets go of the pointer, which the window library's connection holds while a button is down. Whether the server
/// knows.
fn let_go(display: *mut c_void) -> bool {
    // SAFETY: names ending in NUL; the functions' own types (checked against Xlib's header); the window library's live
    // display, used on its own thread.
    unsafe {
        let h = xlib::dlopen(crate::platform::c_text("libX11.so.6\0"), xlib::RTLD_NOW);
        if h.is_null() {
            return false;
        }
        let ungrab = xlib::dlsym(h, crate::platform::c_text("XUngrabPointer\0"));
        let sync = xlib::dlsym(h, crate::platform::c_text("XSync\0"));
        if ungrab.is_null() || sync.is_null() {
            return false;
        }
        std::mem::transmute::<*mut c_void, xlib::XUngrabPointer>(ungrab)(display, 0);
        std::mem::transmute::<*mut c_void, xlib::XSync>(sync)(display, 0);
        true
    }
}

pub fn start(w: &Window, files: Vec<PathBuf>, slot: Arc<Slot>) -> Result<(), WindowError> {
    let none = |why: &str| WindowError::new(ErrorKind::Unsupported, format!("files cannot be dragged out: {why}"));
    let display = match w.display_handle().map(|h| h.as_raw()) {
        Ok(RawDisplayHandle::Xlib(x)) => x.display.map(|d| d.as_ptr()),
        _ => None,
    }
    .ok_or_else(|| none("only on X11, not on Wayland"))?;
    let c = Connection::open().ok_or_else(|| none("no connection to the display"))?;
    if !let_go(display) {
        return Err(none("libX11 was not found"));
    }
    let list = uri_list(files.iter().map(|p| p.as_os_str().as_bytes()));
    let d = Drag::begin(c, list).ok_or_else(|| WindowError::display("another program holds the pointer"))?;
    std::thread::Builder::new()
        .name("bk-file-drag".into())
        .spawn(move || {
            // (a panic must not leave the window waiting for the end)
            let taken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.run())).unwrap_or(false);
            slot.end(taken);
        })
        .map_err(|e| WindowError::display(format!("no thread for the drag: {e}")))?;
    Ok(())
}

/// The protocol's atoms.
struct Atoms {
    aware: u32,
    proxy: u32,
    selection: u32,
    /// `XdndEnter`, `XdndPosition`, `XdndLeave`, `XdndDrop`.
    messages: [u32; 4],
    status: u32,
    finished: u32,
    uris: u32,
    targets: u32,
}

struct Drag {
    c: Connection,
    window: u32,
    a: Atoms,
    cursors: [u32; 2],
    shown: bool,
    source: Source,
    list: Vec<u8>,
    /// The files were asked for.
    asked: bool,
}

impl Drag {
    /// Takes the pointer and the selection. `None` when the pointer is not to be had.
    fn begin(c: Connection, list: Vec<u8>) -> Option<Drag> {
        let atom = |n: &str| c.atom(n, false);
        let a = Atoms {
            aware: atom("XdndAware"),
            proxy: atom("XdndProxy"),
            selection: atom("XdndSelection"),
            messages: ["XdndEnter", "XdndPosition", "XdndLeave", "XdndDrop"].map(atom),
            status: atom("XdndStatus"),
            finished: atom("XdndFinished"),
            uris: atom("text/uri-list"),
            targets: atom("TARGETS"),
        };
        let copy = atom("XdndActionCopy");
        let window = c.make_window();
        // the cursor font's hand and "do not"
        let cursors = c.glyph_cursors([60, 24]);
        let held = c.grab_pointer(cursors[1]);
        c.grab_keyboard();
        if !held {
            return None;
        }
        c.own_selection(window, a.selection);
        let source = Source::new(window, a.uris, copy);
        Some(Drag { c, window, a, cursors, shown: false, source, list, asked: false })
    }

    /// The window under the pointer that takes drops, going down from the root, and the pointer's place and buttons.
    fn under(&self) -> Option<(Option<Target>, i16, i16, u16)> {
        let mut w = self.c.root;
        let (_, x, y, mask) = self.c.pointer(w)?;
        for _ in 0..32 {
            let Some((child, ..)) = self.c.pointer(w) else { break };
            if child == 0 {
                break;
            }
            if let Some(t) = self.target(child) {
                return Some((Some(t), x, y, mask));
            }
            w = child;
        }
        // (a desktop's root may take drops through a proxy)
        Some((self.target(self.c.root), x, y, mask))
    }

    fn word(&self, window: u32, name: u32) -> Option<u32> {
        let (_, format, b) = self.c.property(window, name, 4096)?;
        (format == 32 && b.len() >= 4).then(|| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn target(&self, window: u32) -> Option<Target> {
        // a proxy counts when it names itself
        let proxy = self.word(window, self.a.proxy).filter(|&p| self.word(p, self.a.proxy) == Some(p));
        let send_to = proxy.unwrap_or(window);
        let version = self.word(send_to, self.a.aware)?;
        Some(Target { window, version: version.min(255) as u8, send_to })
    }

    fn send(&mut self, m: Vec<Message>) {
        for m in m {
            let kind = match m.kind {
                Kind::Enter => 0,
                Kind::Position => 1,
                Kind::Leave => 2,
                Kind::Drop => 3,
            };
            self.c.client_message(m.target.send_to, m.target.window, self.a.messages[kind], m.data);
        }
        if self.source.accepts() != self.shown && !self.source.released() {
            self.shown = self.source.accepts();
            self.c.show_cursor(self.cursors[usize::from(!self.shown)]);
        }
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Moved { time } => {
                if let Some((t, x, y, _)) = self.under() {
                    let m = self.source.moved(t, x, y, time);
                    self.send(m);
                }
            }
            Event::Released { button: 1, time } => {
                let m = self.source.release(time);
                self.c.let_go();
                self.send(m);
            }
            Event::Key(ESCAPE) if !self.source.dropped() => {
                let m = self.source.give_up();
                self.send(m);
            }
            Event::Message { kind, data } if kind == self.a.status => {
                let m = self.source.status(data);
                self.send(m);
            }
            Event::Message { kind, data } if kind == self.a.finished => self.source.finished(data),
            Event::Asked { requestor, target, property, time, selection } if selection == self.a.selection => {
                // (an old client leaves the property out: the target's name is to be used)
                let p = if property == 0 { target } else { property };
                let given = if target == self.a.uris {
                    self.asked = true;
                    self.c.set_property(requestor, p, target, 8, &self.list)
                } else if target == self.a.targets {
                    let t = [self.a.targets, self.a.uris].map(u32::to_ne_bytes).concat();
                    // (4: the predefined atom ATOM)
                    self.c.set_property(requestor, p, 4, 32, &t)
                } else {
                    false
                };
                self.c.answer(requestor, selection, target, if given { p } else { 0 }, time);
            }
            Event::SelectionLost if !self.source.dropped() => {
                let m = self.source.give_up();
                self.send(m);
            }
            _ => {}
        }
    }

    fn run(mut self) -> bool {
        let mut looked = Instant::now();
        let mut since: Option<Instant> = None;
        while self.source.done().is_none() {
            if !self.c.alive() {
                return false;
            }
            while let Some(e) = self.c.event() {
                self.event(e);
            }
            // the button may have gone up before the pointer was ours, and a window may come under a pointer at rest
            if !self.source.released() && looked.elapsed() > Duration::from_millis(100) {
                looked = Instant::now();
                if let Some((t, x, y, mask)) = self.under() {
                    let m = self.source.moved(t, x, y, 0);
                    self.send(m);
                    if mask & 0x100 == 0 {
                        let m = self.source.release(0);
                        self.c.let_go();
                        self.send(m);
                    }
                }
            }
            if self.source.released() && self.source.done().is_none() {
                let waited = since.get_or_insert_with(Instant::now).elapsed();
                if self.source.dropped() && waited > FINISH {
                    self.source.silent(self.asked);
                } else if !self.source.dropped() && waited > ANSWER {
                    let m = self.source.give_up();
                    self.send(m);
                }
            }
            if self.source.done().is_none() {
                self.c.wait(Duration::from_millis(50));
            }
        }
        self.c.let_go();
        self.c.close_window(self.window);
        self.source.done() == Some(true)
    }
}

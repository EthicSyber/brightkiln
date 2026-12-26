//! X11 through the system's own `libxcb.so.1` (which every X11 desktop has), found when first needed, so the library
//! still runs without it. brightkiln's own connections, apart from the window library's: an error of ours comes to
//! us alone (Xlib would tell the whole program's handler).

use std::ffi::{c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

pub(super) type Raw = *mut c_void;

/// `xcb_void_cookie_t` and the other cookies: a request's number.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Cookie {
    sequence: u32,
}

#[repr(C)]
pub(super) struct ScreenIterator {
    data: *const Screen,
    rem: c_int,
    index: c_int,
}

/// `xcb_screen_t`, whose first field alone is read.
#[repr(C)]
pub(super) struct Screen {
    root: u32,
}

#[repr(C)]
pub(super) struct InternAtomReply {
    head: [u8; 8],
    atom: u32,
}

#[repr(C)]
pub(super) struct GetPropertyReply {
    response_type: u8,
    format: u8,
    sequence: u16,
    length: u32,
    kind: u32,
    bytes_after: u32,
    value_len: u32,
    pad: [u8; 12],
}

/// `xcb_grab_pointer_reply_t` and the keyboard's.
#[repr(C)]
pub(super) struct GrabReply {
    response_type: u8,
    status: u8,
}

#[repr(C)]
pub(super) struct QueryPointerReply {
    response_type: u8,
    same_screen: u8,
    sequence: u16,
    length: u32,
    root: u32,
    child: u32,
    root_x: i16,
    root_y: i16,
    win_x: i16,
    win_y: i16,
    mask: u16,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 1;
const BUTTON_RELEASE_AND_MOTION: u16 = 0x8 | 0x40;

/// What the server says, of what a drag needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Moved {
        time: u32,
    },
    Released {
        button: u8,
        time: u32,
    },
    Key(u8),
    Message {
        kind: u32,
        data: [u32; 5],
    },
    /// A `SelectionRequest`.
    Asked {
        requestor: u32,
        selection: u32,
        target: u32,
        property: u32,
        time: u32,
    },
    SelectionLost,
    Other,
}

impl Event {
    /// Reads the 32 bytes of an event.
    pub fn read(b: &[u8; 32]) -> Event {
        let n = |i: usize| u32::from_ne_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        match b[0] & 0x7f {
            2 => Event::Key(b[1]),
            5 => Event::Released { button: b[1], time: n(4) },
            6 => Event::Moved { time: n(4) },
            29 => Event::SelectionLost,
            30 => Event::Asked { time: n(4), requestor: n(12), selection: n(16), target: n(20), property: n(24) },
            33 if b[1] == 32 => Event::Message { kind: n(8), data: [n(12), n(16), n(20), n(24), n(28)] },
            _ => Event::Other,
        }
    }
}

mod dl {
    use std::ffi::{c_char, c_int, c_void};
    pub const RTLD_NOW: c_int = 2;
    extern "C" {
        pub fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        pub fn free(p: *mut c_void);
        pub(super) fn poll(fds: *mut super::PollFd, nfds: std::ffi::c_ulong, timeout: c_int) -> c_int;
    }
}

macro_rules! library {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// The functions of libxcb used here, by their own names.
        #[derive(Clone, Copy)]
        #[allow(non_snake_case)]
        pub(super) struct Lib {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Lib {
            fn load() -> Option<Lib> {
                // SAFETY: names ending in NUL; the library stays loaded for the rest of the program. Each address is
                // turned into the type declared for its name (checked against xcb's headers).
                unsafe {
                    let h = dl::dlopen(crate::platform::c_text("libxcb.so.1\0"), dl::RTLD_NOW);
                    if h.is_null() {
                        return None;
                    }
                    Some(Lib {
                        $($name: {
                            let p = dl::dlsym(h, crate::platform::c_text(concat!(stringify!($name), "\0")));
                            if p.is_null() {
                                return None;
                            }
                            std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(p)
                        },)*
                    })
                }
            }
        }
    };
}

library! {
    xcb_connect: fn(*const c_char, *mut c_int) -> Raw;
    xcb_disconnect: fn(Raw);
    xcb_connection_has_error: fn(Raw) -> c_int;
    xcb_get_setup: fn(Raw) -> *const c_void;
    xcb_setup_roots_iterator: fn(*const c_void) -> ScreenIterator;
    xcb_screen_next: fn(*mut ScreenIterator);
    xcb_intern_atom: fn(Raw, u8, u16, *const c_char) -> Cookie;
    xcb_intern_atom_reply: fn(Raw, Cookie, *mut *mut c_void) -> *mut InternAtomReply;
    xcb_get_property: fn(Raw, u8, u32, u32, u32, u32, u32) -> Cookie;
    xcb_get_property_reply: fn(Raw, Cookie, *mut *mut c_void) -> *mut GetPropertyReply;
    xcb_get_property_value: fn(*const GetPropertyReply) -> *const c_void;
    xcb_get_property_value_length: fn(*const GetPropertyReply) -> c_int;
    xcb_generate_id: fn(Raw) -> u32;
    xcb_flush: fn(Raw) -> c_int;
    xcb_get_file_descriptor: fn(Raw) -> c_int;
    xcb_poll_for_event: fn(Raw) -> *mut [u8; 36];
    xcb_create_window: fn(Raw, u8, u32, u32, i16, i16, u16, u16, u16, u16, u32, u32, *const c_void) -> Cookie;
    xcb_destroy_window: fn(Raw, u32) -> Cookie;
    xcb_change_property: fn(Raw, u8, u32, u32, u32, u8, u32, *const c_void) -> Cookie;
    xcb_set_selection_owner: fn(Raw, u32, u32, u32) -> Cookie;
    xcb_grab_pointer: fn(Raw, u8, u32, u16, u8, u8, u32, u32, u32) -> Cookie;
    xcb_grab_pointer_reply: fn(Raw, Cookie, *mut *mut c_void) -> *mut GrabReply;
    xcb_ungrab_pointer: fn(Raw, u32) -> Cookie;
    xcb_change_active_pointer_grab: fn(Raw, u32, u32, u16) -> Cookie;
    xcb_grab_keyboard: fn(Raw, u8, u32, u32, u8, u8) -> Cookie;
    xcb_grab_keyboard_reply: fn(Raw, Cookie, *mut *mut c_void) -> *mut GrabReply;
    xcb_ungrab_keyboard: fn(Raw, u32) -> Cookie;
    xcb_query_pointer: fn(Raw, u32) -> Cookie;
    xcb_query_pointer_reply: fn(Raw, Cookie, *mut *mut c_void) -> *mut QueryPointerReply;
    xcb_send_event: fn(Raw, u8, u32, u32, *const c_char) -> Cookie;
    xcb_open_font: fn(Raw, u32, u16, *const c_char) -> Cookie;
    xcb_create_glyph_cursor: fn(Raw, u32, u32, u32, u16, u16, u16, u16, u16, u16, u16, u16) -> Cookie;
}

/// The libraries a window on X11 is opened with (winit looks for them by these names), each with the packages it comes in
/// on Debian and Ubuntu, and on Fedora.
const WINDOW_LIBRARIES: [(&str, &str, &str); 6] = [
    ("libX11.so.6\0", "libx11-6", "libX11"),
    ("libX11-xcb.so.1\0", "libx11-xcb1", "libX11-xcb"),
    ("libXcursor.so.1\0", "libxcursor1", "libXcursor"),
    ("libXi.so.6\0", "libxi6", "libXi"),
    ("libxkbcommon.so.0\0", "libxkbcommon0", "libxkbcommon"),
    ("libxkbcommon-x11.so.0\0", "libxkbcommon-x11-0", "libxkbcommon-x11"),
];

/// What to install before a window can open on X11, if anything: without one of its libraries winit panics, or says only
/// that there is no display.
pub(crate) fn missing_window_libraries() -> Option<String> {
    missing(&WINDOW_LIBRARIES)
}

fn missing(libraries: &[(&'static str, &str, &str)]) -> Option<String> {
    // SAFETY: names ending in NUL; what is found stays loaded, as the window needs it next.
    let gone = |name| unsafe { dl::dlopen(crate::platform::c_text(name), dl::RTLD_NOW) }.is_null();
    let gone: Vec<_> = libraries.iter().filter(|l| gone(l.0)).collect();
    if gone.is_empty() {
        return None;
    }
    let list = |f: fn(&(&'static str, &str, &str)) -> String, between| {
        gone.iter().map(|l| f(l)).collect::<Vec<_>>().join(between)
    };
    Some(format!(
        "windows need {}, not found on this system: install {} (Debian, Ubuntu) or {} (Fedora)",
        list(|l| l.0.trim_end_matches('\0').to_string(), ", "),
        list(|l| l.1.to_string(), " "),
        list(|l| l.2.to_string(), " "),
    ))
}

fn lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(Lib::load).as_ref()
}

/// A connection to the display `DISPLAY` names, closed when dropped.
pub(super) struct Connection {
    pub lib: &'static Lib,
    pub raw: Raw,
    /// The root window of the display's screen.
    pub root: u32,
}

// SAFETY: xcb connections may be used from any thread.
unsafe impl Send for Connection {}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the connection is ours, and closed here only.
        unsafe { (self.lib.xcb_disconnect)(self.raw) };
    }
}

/// A reply, freed when dropped.
struct Reply<T>(*mut T);

impl<T> Reply<T> {
    fn new(p: *mut T) -> Option<Reply<T>> {
        (!p.is_null()).then_some(Reply(p))
    }

    fn get(&self) -> &T {
        // SAFETY: not null, and a whole reply until dropped.
        unsafe { &*self.0 }
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        // SAFETY: xcb's replies are the caller's to free.
        unsafe { dl::free(self.0 as *mut c_void) };
    }
}

impl Connection {
    /// `None` without the library or a display.
    pub fn open() -> Option<Connection> {
        let lib = lib()?;
        // SAFETY: a connection is never null, and is closed by `Connection`'s drop on every way out.
        unsafe {
            let mut screen = 0;
            let raw = (lib.xcb_connect)(null(), &mut screen);
            let mut c = Connection { lib, raw, root: 0 };
            if (lib.xcb_connection_has_error)(raw) != 0 {
                return None;
            }
            let mut it = (lib.xcb_setup_roots_iterator)((lib.xcb_get_setup)(raw));
            for _ in 0..screen {
                (lib.xcb_screen_next)(&mut it);
            }
            if it.rem <= 0 {
                return None;
            }
            c.root = (*it.data).root;
            Some(c)
        }
    }

    /// Whether the display still answers.
    pub fn alive(&self) -> bool {
        // SAFETY: a live connection.
        unsafe { (self.lib.xcb_connection_has_error)(self.raw) == 0 }
    }

    /// A name's atom (made if missing, unless `only_if_exists`: 0 then).
    pub fn atom(&self, name: &str, only_if_exists: bool) -> u32 {
        // SAFETY: the name's bytes are read before the request returns.
        unsafe {
            let c = (self.lib.xcb_intern_atom)(
                self.raw,
                only_if_exists.into(),
                name.len() as u16,
                name.as_ptr() as *const c_char,
            );
            Reply::new((self.lib.xcb_intern_atom_reply)(self.raw, c, null_mut())).map_or(0, |r| r.get().atom)
        }
    }

    /// A window's property: its type, its format (8, 16 or 32 bits) and its bytes. `None` when it has none, or it is
    /// larger than `most` bytes.
    pub fn property(&self, window: u32, name: u32, most: u32) -> Option<(u32, u8, Vec<u8>)> {
        // SAFETY: the value is copied while the reply that holds it lives.
        unsafe {
            let c = (self.lib.xcb_get_property)(self.raw, 0, window, name, 0, 0, most.div_ceil(4));
            let r = Reply::new((self.lib.xcb_get_property_reply)(self.raw, c, null_mut()))?;
            let h = r.get();
            if h.kind == 0 || h.bytes_after != 0 {
                return None;
            }
            let n = (self.lib.xcb_get_property_value_length)(r.0).max(0) as usize;
            let p = (self.lib.xcb_get_property_value)(r.0) as *const u8;
            let b = if n == 0 || p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() };
            Some((h.kind, h.format, b))
        }
    }

    // ---- what a drag needs (platform/drag/x11.rs)

    fn flush(&self) {
        // SAFETY: a live connection (here and in every call below; the pointers given live through the calls).
        unsafe { (self.lib.xcb_flush)(self.raw) };
    }

    fn id(&self) -> u32 {
        unsafe { (self.lib.xcb_generate_id)(self.raw) }
    }

    /// A window that never shows, for messages and a selection.
    pub fn make_window(&self) -> u32 {
        let w = self.id();
        // (class 2: input only; the root's own visual)
        unsafe { (self.lib.xcb_create_window)(self.raw, 0, w, self.root, -10, -10, 1, 1, 0, 2, 0, 0, null()) };
        w
    }

    pub fn close_window(&self, w: u32) {
        unsafe { (self.lib.xcb_destroy_window)(self.raw, w) };
        // (an answer comes once the server has done all that was asked before: a connection closed sooner may lose it)
        self.pointer(self.root);
    }

    /// Cursors of the X cursor font, by glyph.
    pub fn glyph_cursors<const N: usize>(&self, glyphs: [u16; N]) -> [u32; N] {
        let font = self.id();
        let name = "cursor";
        unsafe { (self.lib.xcb_open_font)(self.raw, font, name.len() as u16, name.as_ptr() as *const c_char) };
        glyphs.map(|g| {
            let c = self.id();
            let (lib, max) = (self.lib, u16::MAX);
            unsafe { (lib.xcb_create_glyph_cursor)(self.raw, c, font, font, g, g + 1, 0, 0, 0, max, max, max) };
            c
        })
    }

    /// Holds the pointer (its moves and releases come here, wherever it is): whether it could.
    pub fn grab_pointer(&self, cursor: u32) -> bool {
        // (another program may hold it for a moment)
        for i in 0..10 {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let r = unsafe {
                let m = BUTTON_RELEASE_AND_MOTION;
                let c = (self.lib.xcb_grab_pointer)(self.raw, 0, self.root, m, 1, 1, 0, cursor, 0);
                Reply::new((self.lib.xcb_grab_pointer_reply)(self.raw, c, null_mut()))
            };
            if r.is_some_and(|r| r.get().status == 0) {
                return true;
            }
        }
        false
    }

    /// Holds the keyboard too, when it can (for Escape).
    pub fn grab_keyboard(&self) {
        unsafe {
            let c = (self.lib.xcb_grab_keyboard)(self.raw, 0, self.root, 0, 1, 1);
            Reply::new((self.lib.xcb_grab_keyboard_reply)(self.raw, c, null_mut()));
        }
    }

    pub fn show_cursor(&self, cursor: u32) {
        let m = BUTTON_RELEASE_AND_MOTION;
        unsafe { (self.lib.xcb_change_active_pointer_grab)(self.raw, cursor, 0, m) };
        self.flush();
    }

    /// Lets go of the pointer and the keyboard.
    pub fn let_go(&self) {
        unsafe {
            (self.lib.xcb_ungrab_pointer)(self.raw, 0);
            (self.lib.xcb_ungrab_keyboard)(self.raw, 0);
        }
        self.flush();
    }

    pub fn own_selection(&self, window: u32, selection: u32) {
        unsafe { (self.lib.xcb_set_selection_owner)(self.raw, window, selection, 0) };
        self.flush();
    }

    /// The child of `w` the pointer is in (0: none), the pointer's place on the root, and the buttons held.
    pub fn pointer(&self, w: u32) -> Option<(u32, i16, i16, u16)> {
        let r = unsafe {
            let c = (self.lib.xcb_query_pointer)(self.raw, w);
            Reply::new((self.lib.xcb_query_pointer_reply)(self.raw, c, null_mut()))
        }?;
        let r = r.get();
        (r.same_screen != 0).then_some((r.child, r.root_x, r.root_y, r.mask))
    }

    /// Replaces a window's property: `data` in items of `format` bits. Whether there was room to ask.
    pub fn set_property(&self, w: u32, name: u32, kind: u32, format: u8, data: &[u8]) -> bool {
        let n = (data.len() / (format as usize / 8)) as u32;
        let p = data.as_ptr() as *const c_void;
        unsafe { (self.lib.xcb_change_property)(self.raw, 0, w, name, kind, format, n, p) };
        self.alive()
    }

    fn send(&self, to: u32, event: &[u8; 32]) {
        unsafe { (self.lib.xcb_send_event)(self.raw, 0, to, 0, event.as_ptr() as *const c_char) };
        self.flush();
    }

    /// A client message about `window`, sent to `to` (the same window, or its proxy).
    pub fn client_message(&self, to: u32, window: u32, kind: u32, data: [u32; 5]) {
        let mut b = [0u8; 32];
        (b[0], b[1]) = (33, 32);
        let words = [window, kind].into_iter().chain(data);
        for (i, v) in words.enumerate() {
            b[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_ne_bytes());
        }
        self.send(to, &b);
    }

    /// The answer to a selection's request (`property` 0: refused).
    pub fn answer(&self, requestor: u32, selection: u32, target: u32, property: u32, time: u32) {
        let mut b = [0u8; 32];
        b[0] = 31;
        for (i, v) in [time, requestor, selection, target, property].into_iter().enumerate() {
            b[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_ne_bytes());
        }
        self.send(requestor, &b);
    }

    /// The next event waiting, if any.
    pub fn event(&self) -> Option<Event> {
        let r = Reply::new(unsafe { (self.lib.xcb_poll_for_event)(self.raw) })?;
        let mut b = [0u8; 32];
        b.copy_from_slice(&r.get()[..32]);
        Some(Event::read(&b))
    }

    /// Sleeps until the server says something, at most `most`.
    pub fn wait(&self, most: std::time::Duration) {
        self.flush();
        let mut fd = PollFd { fd: unsafe { (self.lib.xcb_get_file_descriptor)(self.raw) }, events: POLLIN, revents: 0 };
        unsafe { dl::poll(&mut fd, 1, most.as_millis().min(1000) as c_int) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_window_library_is_named_with_its_packages() {
        let here = ("libc.so.6\0", "libc6", "glibc");
        assert_eq!(missing(&[here]), None);
        let gone =
            [here, ("libbk-none.so.1\0", "libbk-none1", "libbk-none"), ("libbk-no.so.2\0", "libbk-no2", "bk-no")];
        let want =
            "windows need libbk-none.so.1, libbk-no.so.2, not found on this system: install libbk-none1 libbk-no2 \
                    (Debian, Ubuntu) or libbk-none bk-no (Fedora)";
        assert_eq!(missing(&gone).as_deref(), Some(want));
        for (file, ..) in WINDOW_LIBRARIES {
            assert!(file.ends_with('\0'));
        }
    }

    #[test]
    fn events_read() {
        let mut b = [0u8; 32];
        let words = |b: &mut [u8; 32], from: usize, w: &[u32]| {
            for (i, v) in w.iter().enumerate() {
                b[from + 4 * i..from + 4 + 4 * i].copy_from_slice(&v.to_ne_bytes());
            }
        };
        (b[0], b[1]) = (33 | 0x80, 32);
        words(&mut b, 4, &[9, 77, 1, 2, 3, 4, 5]);
        assert_eq!(Event::read(&b), Event::Message { kind: 77, data: [1, 2, 3, 4, 5] });
        b[1] = 8;
        assert_eq!(Event::read(&b), Event::Other);
        b[0] = 30;
        let asked = Event::Asked { time: 9, requestor: 1, selection: 2, target: 3, property: 4 };
        assert_eq!(Event::read(&b), asked);
        (b[0], b[1]) = (5, 1);
        assert_eq!(Event::read(&b), Event::Released { button: 1, time: 9 });
    }
}

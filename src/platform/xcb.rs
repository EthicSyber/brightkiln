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

mod dl {
    use std::ffi::{c_char, c_int, c_void};
    pub const RTLD_NOW: c_int = 2;
    extern "C" {
        pub fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        pub fn free(p: *mut c_void);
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
                    let h = dl::dlopen(b"libxcb.so.1\0".as_ptr() as *const c_char, dl::RTLD_NOW);
                    if h.is_null() {
                        return None;
                    }
                    Some(Lib {
                        $($name: {
                            let p = dl::dlsym(h, concat!(stringify!($name), "\0").as_ptr() as *const c_char);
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
}

//! The Objective-C runtime's calls that brightkiln's own macOS code shares: sending messages and making classes.

use std::ffi::{c_char, c_void};

pub type Id = *mut c_void;
pub type Class = *mut c_void;
pub type Sel = *const c_void;
pub type Method = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[link(name = "objc")]
extern "C" {
    pub fn objc_getClass(name: *const c_char) -> Class;
    pub fn objc_getProtocol(name: *const c_char) -> *mut c_void;
    pub fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra: usize) -> Class;
    pub fn objc_registerClassPair(class: Class);
    pub fn object_getClass(object: Id) -> Class;
    pub fn class_addMethod(class: Class, name: Sel, imp: *const c_void, types: *const c_char) -> bool;
    pub fn class_addProtocol(class: Class, protocol: *mut c_void) -> bool;
    pub fn class_getInstanceMethod(class: Class, name: Sel) -> Method;
    pub fn method_setImplementation(method: Method, imp: *const c_void) -> *const c_void;
    pub fn sel_registerName(name: *const c_char) -> Sel;
    pub fn objc_msgSend();
    pub fn objc_autoreleasePoolPush() -> *mut c_void;
    pub fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

/// Sends a message: `send!(object, "selector", (argument: type, ...) -> result)`.
macro_rules! send {
    ($to:expr, $sel:literal $(, $arg:expr => $ty:ty)* ; $ret:ty) => {{
        use $crate::platform::objc as o;
        let f: unsafe extern "C" fn(o::Id, o::Sel $(, $ty)*) -> $ret = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(o::Id, o::Sel $(, $ty)*) -> $ret,
        >(o::objc_msgSend);
        f($to, o::sel_registerName($crate::platform::c_text(concat!($sel, "\0"))) $(, $arg)*)
    }};
}
pub(crate) use send;

pub fn class(name: &str) -> Class {
    // SAFETY: a name ending in NUL.
    unsafe { objc_getClass(name.as_ptr() as *const c_char) }
}

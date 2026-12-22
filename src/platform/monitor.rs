//! A monitor's colour profile as the system keeps it (0.36): CoreGraphics on macOS, the `_ICC_PROFILE` properties on
//! X11, `GetICMProfileW` on Windows.

use winit::monitor::MonitorHandle;

/// Profiles larger than this are not read (a calibrated monitor's are a few KiB, table ones a few MiB).
const LARGEST: usize = 16 << 20;

/// The profile's bytes. `None` when the system has none for the monitor. `number` is the monitor's place in
/// `all`, and `primary` the main one's.
pub(crate) fn profile(m: &MonitorHandle, number: usize, primary: Option<usize>) -> Option<Vec<u8>> {
    let b = sys::profile(m, number, primary)?;
    (!b.is_empty() && b.len() <= LARGEST).then_some(b)
}

/// The number in a monitor's X11 property: the main monitor is 0 (`_ICC_PROFILE`), the others follow in order
/// (`_ICC_PROFILE_1`, ...), as Xinerama numbers them.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn property_name(number: usize, primary: Option<usize>) -> String {
    let p = primary.unwrap_or(0);
    match number {
        n if n == p => "_ICC_PROFILE".into(),
        n if n < p => format!("_ICC_PROFILE_{}", n + 1),
        n => format!("_ICC_PROFILE_{n}"),
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use super::*;
    use crate::platform::xcb::Connection;
    use std::cell::RefCell;

    thread_local! {
        /// Kept, as a window asks again every few seconds.
        static X: RefCell<Option<Connection>> = const { RefCell::new(None) };
    }

    pub fn profile(_: &MonitorHandle, number: usize, primary: Option<usize>) -> Option<Vec<u8>> {
        X.with(|x| {
            let mut x = x.try_borrow_mut().ok()?;
            if !x.as_ref().is_some_and(Connection::alive) {
                *x = Connection::open();
            }
            let c = x.as_ref()?;
            let name = c.atom(&property_name(number, primary), true);
            let (_, format, b) = if name == 0 { return None } else { c.property(c.root, name, LARGEST as u32)? };
            (format == 8).then_some(b)
        })
    }
}

#[cfg(target_os = "macos")]
mod sys {
    use super::*;
    use std::ffi::c_void;
    use winit::platform::macos::MonitorHandleExtMacOS;

    type CFTypeRef = *const c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFDataGetLength(data: CFTypeRef) -> isize;
        fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGDisplayCopyColorSpace(display: u32) -> CFTypeRef;
        fn CGColorSpaceCopyICCData(space: CFTypeRef) -> CFTypeRef;
    }

    pub fn profile(m: &MonitorHandle, _: usize, _: Option<usize>) -> Option<Vec<u8>> {
        // SAFETY: a display's number (one that is gone gives null); what the Copy calls give is released once, and the
        // bytes are copied before that.
        unsafe {
            let space = CGDisplayCopyColorSpace(m.native_id());
            if space.is_null() {
                return None;
            }
            let data = CGColorSpaceCopyICCData(space);
            CFRelease(space);
            if data.is_null() {
                return None;
            }
            let (p, n) = (CFDataGetBytePtr(data), CFDataGetLength(data));
            let b = (!p.is_null() && n > 0).then(|| std::slice::from_raw_parts(p, n as usize).to_vec());
            CFRelease(data);
            b
        }
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use std::ffi::{c_void, OsString};
    use std::io::Read;
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::{null, null_mut};
    use winit::platform::windows::MonitorHandleExtWindows;

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateDCW(driver: *const u16, device: *const u16, output: *const u16, mode: *const c_void) -> *mut c_void;
        fn DeleteDC(dc: *mut c_void) -> i32;
        fn GetICMProfileW(dc: *mut c_void, size: *mut u32, name: *mut u16) -> i32;
    }

    pub fn profile(m: &MonitorHandle, _: usize, _: Option<usize>) -> Option<Vec<u8>> {
        let device: Vec<u16> = m.native_id().encode_utf16().chain([0]).collect();
        // SAFETY: names ending in NUL that live through the calls; the device context is deleted once; the buffer has
        // the size given.
        let path = unsafe {
            let dc = CreateDCW(device.as_ptr(), device.as_ptr(), null(), null());
            if dc.is_null() {
                return None;
            }
            let mut n = 0u32;
            GetICMProfileW(dc, &mut n, null_mut());
            let mut name = vec![0u16; (n as usize).clamp(260, 32_768)];
            n = name.len() as u32;
            let ok = GetICMProfileW(dc, &mut n, name.as_mut_ptr()) != 0;
            DeleteDC(dc);
            if !ok {
                return None;
            }
            let end = name.iter().position(|&c| c == 0)?;
            OsString::from_wide(&name[..end])
        };
        let mut b = Vec::new();
        std::fs::File::open(path).ok()?.take(LARGEST as u64 + 1).read_to_end(&mut b).ok()?;
        Some(b)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod sys {
    use super::*;

    pub fn profile(_: &MonitorHandle, _: usize, _: Option<usize>) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::property_name;

    #[test]
    fn x11_numbers_the_main_monitor_first() {
        let n = |p| (0..3).map(|i| property_name(i, p)).collect::<Vec<_>>();
        assert_eq!(n(None), ["_ICC_PROFILE", "_ICC_PROFILE_1", "_ICC_PROFILE_2"]);
        assert_eq!(n(Some(1)), ["_ICC_PROFILE_1", "_ICC_PROFILE", "_ICC_PROFILE_2"]);
        assert_eq!(n(Some(2)), ["_ICC_PROFILE_1", "_ICC_PROFILE_2", "_ICC_PROFILE"]);
    }
}

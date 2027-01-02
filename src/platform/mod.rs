//! What brightkiln asks the operating system itself (0.36): the local [`TimeZone`], and to
//! tell when a folder changes ([`FolderWatch`]).
//!
//! Every call is brightkiln's own, straight to the system (its files, its libraries), with the declarations checked
//! against the system's headers by `scripts/check_*_decls.sh`. No window is needed.
//!
//! ```
//! use brightkiln::platform::TimeZone;
//! use std::time::SystemTime;
//!
//! let now = TimeZone::local().at_system(SystemTime::now());
//! println!("{:02}:{:02} here, {} s from UTC", now.hour, now.minute, now.utc_offset);
//! let tokyo = TimeZone::fixed(9 * 3600).unwrap();
//! assert_eq!(tokyo.at(0).hour, 9); // 1970-01-01 00:00 UTC
//! ```

// The system's own calls are declared in here; they are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(all(target_os = "macos", feature = "window"))]
pub(crate) mod app;
// The system's own calls are declared in here; they are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(feature = "window")]
pub(crate) mod drag;
// The system's own calls are declared in here; they are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(all(target_os = "macos", feature = "window", feature = "gpu"))]
pub(crate) mod fullscreen;
// The system's own calls are declared in here; they are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(feature = "window")]
pub(crate) mod monitor;
// The system's own calls are declared in here; they are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(all(target_os = "macos", feature = "window"))]
pub(crate) mod objc;
mod posix_tz;
// The system's own calls are declared in here; they are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
mod system_tz;
// The system's own calls are declared in here; they are not part of the C interface (cbindgen: ignore). Linux numbers
// signals and modes differently on its rarer processors, so those are left out.
/// cbindgen:ignore
#[cfg(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            target_arch = "x86",
            target_arch = "arm",
            target_arch = "riscv64"
        )
    )
))]
#[path = "terminal/unix.rs"]
pub(crate) mod terminal;
#[cfg(not(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            target_arch = "x86",
            target_arch = "arm",
            target_arch = "riscv64"
        )
    )
)))]
#[path = "terminal/none.rs"]
pub(crate) mod terminal;
mod time_zone;
mod tzif;
mod watch;
// The system's own calls are declared in here; they are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(all(target_os = "linux", feature = "window"))]
pub(crate) mod xcb;

pub(crate) use time_zone::unix_seconds;
pub use time_zone::{LocalTime, TimeZone};
pub use watch::FolderWatch;

crate::error::area_error!(
    /// What went wrong in a [`platform`](crate::platform) call: a [`kind`](crate::ErrorKind) and a message.
    /// Data that is not what it should be is [`Decode`](crate::ErrorKind::Decode), a file or folder that cannot be
    /// read [`Io`](crate::ErrorKind::Io), a value out of range [`Invalid`](crate::ErrorKind::Invalid).
    PlatformError
);

/// Drives what reads the system's messages here (inotify's and X11's events, XDND's answers) with any bytes,
/// checking what must always hold: for the fuzzer.
#[doc(hidden)]
pub fn check_events(input: &[u8]) {
    #[cfg(feature = "window")]
    drag::xdnd::check(input);
    #[cfg(target_os = "linux")]
    watch::check_events(input);
    #[cfg(all(target_os = "linux", feature = "window"))]
    input.as_chunks::<32>().0.iter().for_each(|b| {
        let _ = xcb::Event::read(b);
    });
    let _ = input;
}

/// A C string from a text that ends in `\0`. (`c""` literals stop cbindgen 0.26.)
#[cfg_attr(any(windows, not(feature = "window")), allow(dead_code))]
pub(crate) fn c_text(s: &'static str) -> *const std::ffi::c_char {
    assert!(s.ends_with('\0'));
    s.as_ptr() as *const std::ffi::c_char
}

/// The date of a day counted from 1970-01-01 (Howard Hinnant's `civil_from_days`).
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// The day counted from 1970-01-01 of a date (`days_from_civil`); `m` is 1 to 12.
pub(crate) fn days(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Whether a year has a 29 February.
pub(crate) fn is_leap(y: i64) -> bool {
    y.rem_euclid(4) == 0 && (y.rem_euclid(100) != 0 || y.rem_euclid(400) == 0)
}

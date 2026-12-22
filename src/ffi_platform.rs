//! The C API of the platform services (0.36, `platform`): time zones (`bk_time_zone_*`) and folders watched
//! by the system (`bk_folder_watch_*`).

#[cfg(feature = "window")]
use crate::ffi_handle::give_bytes;
use crate::ffi_handle::{as_ptr, handle_table, out_ptr, out_ref, run};
use crate::ffi_imaging::{bad, copy_out, input, named_path, opt_text};
use crate::platform::{FolderWatch, LocalTime, PlatformError, TimeZone};
use crate::BK_OK;
use std::os::raw::c_char;
use std::sync::Arc;
use std::time::Duration;

/// A `utc_offset` that means the system's time zone, each date with the offset in force at its own time.
pub const BK_UTC_LOCAL: i32 = i32::MIN;

handle_table!(ZONES: TimeZone, "time zone");

/// A monitor's profile to C: a buffer, or null and 0.
#[cfg(feature = "window")]
pub(crate) fn profile_out(r: Result<Option<Vec<u8>>, crate::WindowError>, data: *mut *mut u8, len: *mut usize) -> i32 {
    run(|| {
        let (d, n) = (out_ref(data)?, out_ref(len)?);
        (*d, *n) = (std::ptr::null_mut(), 0);
        if let Some(b) = r.map_err(crate::WindowError::fail)? {
            give_bytes(b, d, n);
        }
        Ok(BK_OK)
    })
}

/// A window's pixel profile to C: a new handle, or null.
#[cfg(feature = "window")]
pub(crate) fn pixel_profile_out(
    r: Result<Option<crate::imaging::color::Profile>, crate::WindowError>,
    out_profile: *mut *mut crate::BkImgProfile,
) -> i32 {
    run(|| {
        let o = out_ptr(out_profile, "out_profile")?;
        *o = std::ptr::null_mut();
        match r.map_err(crate::WindowError::fail)? {
            Some(p) => crate::ffi_imaging_color::new_profile(p, o),
            None => Ok(BK_OK),
        }
    })
}

/// A C `utc_offset` as an option: `None` for `BK_UTC_LOCAL`.
pub(crate) fn offset_of(o: i32) -> Result<Option<i32>, i32> {
    if o == BK_UTC_LOCAL {
        return Ok(None);
    }
    if o.unsigned_abs() > 26 * 3600 {
        return Err(bad("a UTC offset is within 26 hours (93600 seconds), or BK_UTC_LOCAL"));
    }
    Ok(Some(o))
}

fn make(out_zone: *mut *mut TimeZone, f: impl FnOnce() -> Result<TimeZone, i32>) -> i32 {
    run(|| {
        let o = out_ptr(out_zone, "out_zone")?;
        *o = std::ptr::null_mut();
        *o = as_ptr(ZONES.insert(f()?));
        Ok(BK_OK)
    })
}

/// The system's time zone, as it is now, in `*out_zone`: on macOS and Linux what the `TZ` variable says, else
/// `/etc/localtime`; on Windows the one in its settings; UTC when none of these can be read. Free it with
/// `bk_time_zone_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_local(out_zone: *mut *mut TimeZone) -> i32 {
    make(out_zone, || Ok(TimeZone::local()))
}

/// A zone of the system's by its name (`len` bytes of UTF-8): on macOS and Linux the time zone database's
/// (`Europe/Paris`), on Windows its own (`W. Europe Standard Time`); `UTC` everywhere. `BK_ERR_IO` when the system
/// has none of that name.
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_named(name: *const c_char, len: usize, out_zone: *mut *mut TimeZone) -> i32 {
    make(out_zone, || {
        let n = opt_text(name, len, "name")?.unwrap_or("");
        TimeZone::named(n).map_err(PlatformError::fail)
    })
}

/// A zone from the POSIX `TZ` text (`len` bytes), such as `CET-1CEST,M3.5.0,M10.5.0/3`: an offset there counts west
/// of Greenwich. `BK_ERR_DECODE` when it is not one.
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_from_posix(text: *const c_char, len: usize, out_zone: *mut *mut TimeZone) -> i32 {
    make(out_zone, || {
        let t = opt_text(text, len, "text")?.unwrap_or("");
        TimeZone::from_posix(t).map_err(PlatformError::fail)
    })
}

/// A zone from a time zone file's `data_len` bytes (TZif, RFC 9636), under a name of your choice (may be null with
/// 0). `BK_ERR_DECODE` when it is not one.
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_from_tzif(
    name: *const c_char,
    len: usize,
    data: *const u8,
    data_len: usize,
    out_zone: *mut *mut TimeZone,
) -> i32 {
    make(out_zone, || {
        let n = opt_text(name, len, "name")?.unwrap_or("");
        let b = input(data, data_len, "data")?;
        TimeZone::from_tzif(n, b).map_err(PlatformError::fail)
    })
}

/// A zone with one offset from UTC at all times, in seconds (east positive, within 26 hours).
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_fixed(utc_offset: i32, out_zone: *mut *mut TimeZone) -> i32 {
    make(out_zone, || TimeZone::fixed(utc_offset).map_err(PlatformError::fail))
}

/// Frees a time zone. Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_free(z: *mut TimeZone) -> i32 {
    ZONES.free(z as usize)
}

/// How many time zone handles are live.
#[no_mangle]
pub extern "C" fn bk_time_zone_live_handles() -> usize {
    ZONES.live()
}

/// The zone's name (`Europe/Paris`): up to `cap` bytes into `buf`, its whole length in `*out_len` (0 when the system
/// gives its zone without a name).
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_name(z: *const TimeZone, buf: *mut u8, cap: usize, out_len: *mut usize) -> i32 {
    run(|| {
        ZONES.with(z as usize, |z| copy_out(z.name().as_bytes(), buf, cap, out_len))?;
        Ok(BK_OK)
    })
}

/// The date and time a clock there shows at `unix_sec` seconds from 1970 (negative before), with the offset from
/// UTC in force then.
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_at(z: *const TimeZone, unix_sec: i64, out: *mut LocalTime) -> i32 {
    run(|| {
        let o = out_ref(out)?;
        *o = ZONES.with(z as usize, |z| z.at(unix_sec))?;
        Ok(BK_OK)
    })
}

/// The zone's short name at a time: `CET` or `CEST`; `+01` where it has no letters (all of Windows'). Up to `cap`
/// bytes into `buf`, its whole length in `*out_len`.
#[no_mangle]
pub unsafe extern "C" fn bk_time_zone_abbreviation(
    z: *const TimeZone,
    unix_sec: i64,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    run(|| {
        ZONES.with(z as usize, |z| copy_out(z.abbreviation_at(unix_sec).as_bytes(), buf, cap, out_len))?;
        Ok(BK_OK)
    })
}

/// A folder watched through the system ([`FolderWatch`], shared so that a wait holds no lock).
pub struct BkFolderWatch(Arc<FolderWatch>);

handle_table!(WATCHES: BkFolderWatch, "folder watch");

fn watch(w: *const BkFolderWatch) -> Result<Arc<FolderWatch>, i32> {
    WATCHES.with(w as usize, |w| Arc::clone(&w.0))
}

/// Watches a folder (`path`, `len` bytes, the system's) through the system (FSEvents, inotify,
/// `ReadDirectoryChangesW`): whether anything directly inside it was added, removed, renamed or written. It says that,
/// not what: read the folder again to know (`bk_img_folder_open` does all of it). `BK_ERR_IO` when the folder cannot be
/// opened, `BK_ERR_UNSUPPORTED` on systems without watching. Free it with `bk_folder_watch_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_folder_watch_new(
    path: *const c_char,
    len: usize,
    out_watch: *mut *mut BkFolderWatch,
) -> i32 {
    run(|| {
        let o = out_ptr(out_watch, "out_watch")?;
        *o = std::ptr::null_mut();
        let w = FolderWatch::new(named_path(path, len, "folder path")?).map_err(PlatformError::fail)?;
        *o = as_ptr(WATCHES.insert(BkFolderWatch(Arc::new(w))));
        Ok(BK_OK)
    })
}

/// Frees a folder watch. Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`. A `bk_folder_watch_wait` under way on
/// another thread ends as it would have.
#[no_mangle]
pub unsafe extern "C" fn bk_folder_watch_free(w: *mut BkFolderWatch) -> i32 {
    WATCHES.free(w as usize)
}

/// How many folder watch handles are live.
#[no_mangle]
pub extern "C" fn bk_folder_watch_live_handles() -> usize {
    WATCHES.live()
}

/// 1 when something changed since this or `bk_folder_watch_wait` last gave 1, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_folder_watch_changed(w: *const BkFolderWatch) -> i32 {
    run(|| Ok(watch(w)?.changed().into()))
}

/// Waits until something changes, at most `ms` milliseconds: 1 when it did, 0 when it did not. Gives 0 at once when the
/// watch is over (`bk_folder_watch_is_live`).
#[no_mangle]
pub unsafe extern "C" fn bk_folder_watch_wait(w: *const BkFolderWatch, ms: u64) -> i32 {
    run(|| Ok(watch(w)?.wait(Duration::from_millis(ms)).into()))
}

/// 1 while the watch goes on, 0 once the folder itself was removed, renamed (not told on Windows) or unmounted.
#[no_mangle]
pub unsafe extern "C" fn bk_folder_watch_is_live(w: *const BkFolderWatch) -> i32 {
    run(|| Ok(watch(w)?.is_live().into()))
}

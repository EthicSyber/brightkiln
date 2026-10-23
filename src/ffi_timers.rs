//! C interface to the timer scheduler (see `timers.rs` for how timers behave).
//!
//! The scheduler holds no function pointers: you add a timer, get an id, and ask `bk_timers_poll` which ids are
//! due. Keep your own table of what each id means.

use crate::timers::Timers;
use crate::{guard, set_last_error, BK_ERR_INVALID, BK_ERR_NULL, BK_OK};
use std::panic::catch_unwind;

/// Make a timer scheduler. With `manual` nonzero its clock only moves when you call `bk_timers_advance` (for
/// tests and simulations); with 0 it follows real time. Free it with `bk_timers_free`.
#[no_mangle]
pub extern "C" fn bk_timers_new(manual: i32) -> *mut Timers {
    catch_unwind(|| Box::into_raw(Box::new(Timers::new(manual != 0)))).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub unsafe extern "C" fn bk_timers_free(t: *mut Timers) {
    if !t.is_null() {
        drop(Box::from_raw(t));
    }
}

/// Start a timer that is first due `delay_ms` from now and then, if `repeat_ms` is not 0, every `repeat_ms`.
/// Its id is written to `*out_id`. `BK_ERR_INVALID` if there are too many timers.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_add(t: *mut Timers, delay_ms: u64, repeat_ms: u64, out_id: *mut u32) -> i32 {
    guard(|| {
        let Some(t) = t.as_mut() else { return BK_ERR_NULL };
        if out_id.is_null() {
            return BK_ERR_NULL;
        }
        match t.add(delay_ms, repeat_ms) {
            Ok(id) => {
                *out_id = id;
                BK_OK
            }
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    })
}

/// Stop a timer: 1 if it was active, 0 if it was not (already fired, already cancelled, or never existed).
#[no_mangle]
pub unsafe extern "C" fn bk_timers_cancel(t: *mut Timers, id: u32) -> i32 {
    guard(|| t.as_mut().map_or(BK_ERR_NULL, |t| t.cancel(id) as i32))
}

/// 1 if the timer is still going to fire, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_is_active(t: *const Timers, id: u32) -> i32 {
    guard(|| t.as_ref().map_or(BK_ERR_NULL, |t| t.is_active(id) as i32))
}

/// Write the ids of the timers that are due now to `out` (at most `cap`, earliest first, ties in creation order)
/// and return how many. Repeating timers are rescheduled; a repeating timer that fell behind is reported once and
/// keeps its rhythm (missed ticks are skipped). If more than `cap` are due, the rest stay due for the next call.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_poll(t: *mut Timers, out: *mut u32, cap: usize) -> usize {
    let Some(t) = t.as_mut() else { return 0 };
    if out.is_null() || cap == 0 {
        return 0;
    }
    let fired = catch_unwind(std::panic::AssertUnwindSafe(|| t.poll(cap))).unwrap_or_default();
    for (i, id) in fired.iter().enumerate() {
        *out.add(i) = *id;
    }
    fired.len()
}

/// Milliseconds until the next timer is due (0 if one is due now), or -1 if there are no timers. Handy for
/// deciding how long your own loop may sleep.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_next_due(t: *mut Timers) -> i64 {
    let Some(t) = t.as_mut() else { return BK_ERR_NULL as i64 };
    catch_unwind(std::panic::AssertUnwindSafe(|| t.next_due_in_ms().map_or(-1, |ms| ms.min(i64::MAX as u64) as i64)))
        .unwrap_or(-1)
}

/// The scheduler's clock in milliseconds.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_now(t: *const Timers) -> u64 {
    t.as_ref().map_or(0, |t| t.now_ms())
}

/// Move a manual clock forward by `ms`. `BK_ERR_INVALID` for a scheduler that uses the real clock.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_advance(t: *mut Timers, ms: u64) -> i32 {
    guard(|| {
        let Some(t) = t.as_mut() else { return BK_ERR_NULL };
        match t.advance(ms) {
            Ok(()) => BK_OK,
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    })
}

/// How many timers are active.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_count(t: *const Timers) -> usize {
    t.as_ref().map_or(0, |t| t.len())
}

/// Cancel every timer.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_clear(t: *mut Timers) -> i32 {
    guard(|| {
        let Some(t) = t.as_mut() else { return BK_ERR_NULL };
        t.clear();
        BK_OK
    })
}

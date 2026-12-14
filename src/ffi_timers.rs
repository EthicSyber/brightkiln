//! C interface to the timer scheduler (see `timers.rs` for how timers behave).
//!
//! The scheduler holds no function pointers: you add a timer, get an id, and ask `bk_timers_poll` which ids are
//! due. Keep your own table of what each id means.

use crate::ffi_handle::{as_ptr, handle_table, out_ptr, out_ref, run};
use crate::timers::Timers;
use crate::timers::TimersError;
use crate::BK_OK;

handle_table!(TIMERS: Timers, "timer scheduler");

fn with<R>(t: *const Timers, f: impl FnOnce(&mut Timers) -> R) -> Result<R, i32> {
    TIMERS.with(t as usize, f)
}

/// Makes a timer scheduler in `*out_timers`. With `manual` nonzero its clock only moves when you call
/// `bk_timers_advance` (for tests and simulations); with 0 it follows real time. Free it with `bk_timers_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_new(manual: i32, out_timers: *mut *mut Timers) -> i32 {
    run(|| {
        let o = out_ptr(out_timers, "out_timers")?;
        *o = as_ptr(TIMERS.insert(Timers::new(manual != 0)));
        Ok(BK_OK)
    })
}

/// Frees a scheduler. Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_free(t: *mut Timers) -> i32 {
    TIMERS.free(t as usize)
}

/// How many scheduler handles are live.
#[no_mangle]
pub extern "C" fn bk_timers_live_handles() -> usize {
    TIMERS.live()
}

/// Start a timer that is first due `delay_ms` from now and then, if `repeat_ms` is not 0, every `repeat_ms`.
/// Its id is written to `*out_id`. `BK_ERR_LIMIT` if there are too many timers (0.36; was `BK_ERR_INVALID`).
#[no_mangle]
pub unsafe extern "C" fn bk_timers_add(t: *mut Timers, delay_ms: u64, repeat_ms: u64, out_id: *mut u32) -> i32 {
    run(|| {
        let o = out_ref(out_id)?;
        *o = with(t, |t| t.add(delay_ms, repeat_ms))?.map_err(TimersError::fail)?;
        Ok(BK_OK)
    })
}

/// Stop a timer: 1 if it was active, 0 if it was not (already fired, already cancelled, or never existed).
#[no_mangle]
pub unsafe extern "C" fn bk_timers_cancel(t: *mut Timers, id: u32) -> i32 {
    run(|| with(t, |t| t.cancel(id) as i32))
}

/// 1 if the timer is still going to fire, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_is_active(t: *const Timers, id: u32) -> i32 {
    run(|| with(t, |t| t.is_active(id) as i32))
}

/// Write the ids of the timers that are due now to `out` (at most `cap`, earliest first, ties in creation order)
/// and return how many (0 for a null or dead handle). Repeating timers are rescheduled; a repeating timer that fell
/// behind is reported once and keeps its rhythm (missed ticks are skipped). If more than `cap` are due, the rest stay
/// due for the next call.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_poll(t: *mut Timers, out: *mut u32, cap: usize) -> usize {
    if out.is_null() || cap == 0 {
        return 0;
    }
    let fired = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| with(t, |t| t.poll(cap)).unwrap_or_default()))
        .unwrap_or_default();
    for (i, id) in fired.iter().enumerate() {
        *out.add(i) = *id;
    }
    fired.len()
}

/// Milliseconds until the next timer is due (0 if one is due now), or -1 if there are no timers. Handy for
/// deciding how long your own loop may sleep. -1 for a null handle too (`BK_ERR_NULL`), `BK_ERR_HANDLE` for a dead one.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_next_due(t: *mut Timers) -> i64 {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| with(t, |t| t.next_due_in_ms()))) {
        Ok(Ok(d)) => d.map_or(-1, |ms| ms.min(i64::MAX as u64) as i64),
        Ok(Err(e)) => e as i64,
        Err(_) => -1,
    }
}

/// The scheduler's clock in milliseconds (0 for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_timers_now(t: *const Timers) -> u64 {
    with(t, |t| t.now_ms()).unwrap_or(0)
}

/// Move a manual clock forward by `ms`. `BK_ERR_INVALID` for a scheduler that uses the real clock.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_advance(t: *mut Timers, ms: u64) -> i32 {
    run(|| with(t, |t| t.advance(ms))?.map(|()| BK_OK).map_err(TimersError::fail))
}

/// How many timers are active (0 for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_timers_count(t: *const Timers) -> usize {
    with(t, |t| t.len()).unwrap_or(0)
}

/// Cancel every timer.
#[no_mangle]
pub unsafe extern "C" fn bk_timers_clear(t: *mut Timers) -> i32 {
    run(|| with(t, |t| t.clear()).map(|()| BK_OK))
}

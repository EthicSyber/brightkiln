//! The C API of `num::ode`: differential equations (`bk_ode_solve`, `bk_solution_*`), and motion that keeps its energy (`bk_motion`). (0.40)
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, lock, out, put};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_imaging::free_keep;
use crate::ffi_num::{give, nrun, BkArray};
use crate::ffi_num_linalg::give_all;
use crate::ffi_num_methods::{no_function, write};
use crate::num::ode::{self, Event, Method, Solution, Solving};
use crate::num::{Array, NumError};
use crate::BK_OK;
use std::ffi::c_void;
use std::sync::Mutex;

/// Writes how quickly each of `n` values changes at a time, to `change`, where all is 0 before. As `BkSolving.slopes`, it writes how much each change changes with each value instead: a row of `n` for
/// each change.
pub type BkChange =
    Option<unsafe extern "C" fn(time: f64, y: *const f64, n: usize, change: *mut f64, user: *mut c_void)>;
/// A number that depends on the time and the values, for an event.
pub type BkEventNumber = Option<unsafe extern "C" fn(time: f64, y: *const f64, n: usize, user: *mut c_void) -> f64>;

/// `BkSolving.method`: steps, until the equations turn out to be stiff; from there, `BK_ODE_STIFF`.
pub const BK_ODE_CHOOSE: u32 = 0;
/// From one place to the next, with 12 calls for each (Dormand and Prince's method of order 8). Quick and exact for most equations.
pub const BK_ODE_STEPS: u32 = 1;
/// By solving equations for each step (Radau's method of order 5). For stiff ones, where something would settle very quickly beside what is of interest.
pub const BK_ODE_STIFF: u32 = 2;

/// `BkEvent.way`: it happens whenever the number changes its sign.
pub const BK_EVENT_ANY: u32 = 0;
/// Only when the number goes from below 0 to above it, in the direction that the solution goes.
pub const BK_EVENT_RISING: u32 = 1;
/// Only when it goes from above 0 to below it.
pub const BK_EVENT_FALLING: u32 = 2;

/// Something that happens when a number goes through 0.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEvent {
    /// The number.
    pub of: BkEventNumber,
    /// What `of` gets.
    pub user: *mut c_void,
    /// A `BK_EVENT_*`.
    pub way: u32,
    /// Not 0 if the solution ends there.
    pub stops: i32,
}

/// How `bk_ode_solve` goes. All zeros is the usual way.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkSolving {
    /// A `BK_ODE_*`.
    pub method: u32,
    /// How exact each step is, as a part of each value; 0 stands for 1e-8.
    pub within: f64,
    /// Mistakes smaller than this do not matter, however small a value is; 0 stands for 1e-10.
    pub least: f64,
    /// The longest step; 0 is no limit.
    pub longest: f64,
    /// After so many steps it gives up; 0 stands for 100,000.
    pub most_steps: usize,
    /// What to look out for.
    pub events: *const BkEvent,
    /// How many events there are.
    pub n_events: usize,
    /// How much each change changes with each value, which `BK_ODE_STIFF` needs; null works it out from small differences. It gets the `user` of the equations.
    pub slopes: BkChange,
}

/// What `bk_ode_solve` found: the values at every time from the start to the end. Free with `bk_solution_free`.
#[allow(dead_code)]
pub struct BkSolution {
    _private: [u8; 0],
}

/// What `bk_solution_info` says.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkSolutionInfo {
    /// How many values there are at each time.
    pub values: usize,
    /// How many times there are: the start, and the end of each step.
    pub times: usize,
    /// How often an event happened.
    pub events: usize,
    /// Not 0 if an event ended it before its time.
    pub stopped: i32,
    /// Not 0 if it went on by `BK_ODE_STIFF`, or was told to.
    pub stiff: i32,
    /// How often the functions were asked.
    pub calls: usize,
    /// When it ends.
    pub end: f64,
}

static SOLUTIONS: Mutex<Option<Table<Solution>>> = Mutex::new(None);

fn solving<'a>(how: &BkSolving) -> Result<Solving<'a>, i32> {
    let usual = Solving::default();
    let mut all = Solving {
        method: match how.method {
            BK_ODE_CHOOSE => Method::Choose,
            BK_ODE_STEPS => Method::Steps,
            BK_ODE_STIFF => Method::Stiff,
            n => return Err(invalid(format!("{n} is no BK_ODE_*"))),
        },
        within: if how.within == 0.0 { usual.within } else { how.within },
        least: if how.least == 0.0 { usual.least } else { how.least },
        longest: how.longest,
        most_steps: how.most_steps,
        events: Vec::new(),
    };
    for &e in slice(how.events, how.n_events, "events")? {
        let of = e.of.ok_or_else(no_function)?;
        // SAFETY: here and in every call below, the caller's function gets its own `user` and pointers to as many numbers as it is told.
        let event = Event::new(move |t, y: &[f64]| unsafe { of(t, y.as_ptr(), y.len(), e.user) });
        let event = match e.way {
            BK_EVENT_ANY => event,
            BK_EVENT_RISING => event.rising(),
            BK_EVENT_FALLING => event.falling(),
            n => return Err(invalid(format!("{n} is no BK_EVENT_*"))),
        };
        all.events.push(if e.stops != 0 { event.stops() } else { event });
    }
    Ok(all)
}

/// Follows `n` values from the time `from` to `to`, which may be earlier, given how quickly each changes. `start` has the values at the start; `how` null is the usual way.
///
/// It chooses its steps by how exact the result is to be. A function that gives NaN makes the steps shorter until there is an error, which is also the way to break one off.
#[no_mangle]
pub unsafe extern "C" fn bk_ode_solve(
    f: BkChange,
    user: *mut c_void,
    from: f64,
    to: f64,
    start: *const f64,
    n: usize,
    how: *const BkSolving,
    out_solution: *mut *mut BkSolution,
) -> i32 {
    nrun(|| {
        let o = out(out_solution, "the solution")?;
        let f = f.ok_or_else(no_function)?;
        let start = slice(start, n, "start")?.to_vec();
        // SAFETY: the caller promises a null or readable pointer.
        let how = unsafe { how.as_ref() };
        let all = how.map_or_else(|| Ok(Solving::default()), solving)?;
        let ask = |f: unsafe extern "C" fn(f64, *const f64, usize, *mut f64, *mut c_void)| {
            move |t: f64, y: &[f64], o: &mut [f64]| unsafe { f(t, y.as_ptr(), y.len(), o.as_mut_ptr(), user) }
        };
        let r = match how.and_then(|h| h.slopes) {
            Some(slopes) => ode::solve_given(ask(f), ask(slopes), from, to, &start, &all),
            None => ode::solve(ask(f), from, to, &start, &all),
        };
        *o = add(&SOLUTIONS, r.map_err(NumError::fail)?) as *mut BkSolution;
        Ok(BK_OK)
    })
}

/// Frees a solution. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_solution_free(s: *mut BkSolution) -> i32 {
    if s.is_null() {
        return BK_OK;
    }
    free_keep(&SOLUTIONS, s as usize, "solution")
}

/// How many solutions are not freed yet.
#[no_mangle]
pub extern "C" fn bk_solution_live_handles() -> usize {
    table(&SOLUTIONS, |t| t.len())
}

/// Runs a call that looks at a solution.
fn with(s: *const BkSolution, f: impl FnOnce(&Solution) -> Result<(), i32>) -> i32 {
    nrun(|| {
        let h = find(&SOLUTIONS, s as usize, "solution")?;
        let s = lock(&h);
        f(&s).map(|()| BK_OK)
    })
}

/// How many values, times and events there are, and when it ends.
#[no_mangle]
pub unsafe extern "C" fn bk_solution_info(s: *const BkSolution, out_info: *mut BkSolutionInfo) -> i32 {
    with(s, |s| {
        *out(out_info, "the information")? = BkSolutionInfo {
            values: s.values.shape()[1],
            times: s.times.len(),
            events: s.events.len(),
            stopped: i32::from(s.stopped),
            stiff: i32::from(s.stiff),
            calls: s.calls,
            end: s.times[s.times.len() - 1],
        };
        Ok(())
    })
}

/// The times of the steps, and the values at each of them, a row for each time. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_solution_steps(
    s: *const BkSolution,
    out_times: *mut *mut BkArray,
    out_values: *mut *mut BkArray,
) -> i32 {
    with(s, |s| {
        give_all([out_times, out_values], [Array::from(s.times.clone()).into(), s.values.clone().into()]);
        Ok(())
    })
}

/// Which event happened as number `i`, in order, when, and the values then (room for all of them). Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_solution_event(
    s: *const BkSolution,
    i: usize,
    out_event: *mut usize,
    out_time: *mut f64,
    values: *mut f64,
) -> i32 {
    with(s, |s| {
        let e = s.events.get(i).ok_or_else(|| invalid(format!("event {i} of {}", s.events.len())))?;
        put(out_event, e.event);
        put(out_time, e.time);
        write(values, &e.values);
        Ok(())
    })
}

/// The values at any time from the start to the end, nearly as exact as at the steps, into `values`, which has room for all of them.
#[no_mangle]
pub unsafe extern "C" fn bk_solution_at(s: *const BkSolution, time: f64, values: *mut f64) -> i32 {
    with(s, |s| {
        out(values, "the values")?;
        write(values, &s.at(time).map_err(NumError::fail)?);
        Ok(())
    })
}

/// The values at `n` times, a row for each.
#[no_mangle]
pub unsafe extern "C" fn bk_solution_at_all(
    s: *const BkSolution,
    times: *const f64,
    n: usize,
    out_values: *mut *mut BkArray,
) -> i32 {
    give(out_values, || {
        let times = slice(times, n, "times")?;
        let h = find(&SOLUTIONS, s as usize, "solution")?;
        let s = lock(&h);
        Ok(s.at_all(times).map_err(NumError::fail)?.into())
    })
}

/// Follows `n` things that are pushed about by forces that depend on where they are, and on the time, but not on how quickly they move: planets, springs, a pendulum without friction. `force` writes the push on
/// each place (its acceleration). The energy is kept, over any number of rounds.
///
/// The steps are all of one length, `steps` of them, with nine calls each; some 30 for the quickest round or swing are enough for five digits, and twice as many for 64 times less off. `keep` says how many
/// steps lie between two rows of the result; the end is always there. Gives the times, and a row of places and one of speeds for each. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_motion(
    force: BkChange,
    user: *mut c_void,
    from: f64,
    to: f64,
    places: *const f64,
    speeds: *const f64,
    n: usize,
    steps: usize,
    keep: usize,
    out_times: *mut *mut BkArray,
    out_places: *mut *mut BkArray,
    out_speeds: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let force = force.ok_or_else(no_function)?;
        let (places, speeds) = (slice(places, n, "places")?.to_vec(), slice(speeds, n, "speeds")?.to_vec());
        let push = |t: f64, x: &[f64], o: &mut [f64]| unsafe { force(t, x.as_ptr(), x.len(), o.as_mut_ptr(), user) };
        let m = ode::motion(push, from, to, &places, &speeds, steps, keep).map_err(NumError::fail)?;
        give_all([out_times, out_places, out_speeds], [Array::from(m.times).into(), m.places.into(), m.speeds.into()]);
        Ok(BK_OK)
    })
}

//! Differential equations: where things go whose change is known (since 0.40).
//!
//! [`solve`] follows any number of values from a place in time to another, given how quickly each changes: cooling, circuits, reactions, populations, a ball with drag. It chooses its steps by how exact
//! the result is to be, and a solution can be asked for the values at any time between. [`Event`]s find the moments when something happens, such as a ball reaching the ground. [`motion`] is for what
//! moves for a long time without friction, such as planets: it keeps the energy.
//!
//! ```
//! use brightkiln::num::{math, ode};
//!
//! // a cup of tea cools down: by a tenth of what it is above the room's 20 degrees, each minute
//! let tea = ode::solve(|_, y, change| change[0] = -0.1 * (y[0] - 20.0), 0.0, 30.0, &[90.0], &Default::default())?;
//! assert!((tea.at(10.0)?[0] - (20.0 + 70.0 * math::exp(-1.0))).abs() < 1e-6);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! Equations with higher slopes are written as more values: for `x'' = -x`, `y[0]` is the place and `y[1]` the speed, whose changes are `y[1]` and `-y[0]`. The results are the same bits on every system,
//! if the function's are (such as one made of [`math`]).

mod motion;
mod numbers;
mod steps;
mod stiff;

pub use motion::{motion, Motion};

use super::array::room;
use super::autodiff::{Dual, Scalar};
use super::{math, optimize, Array, NumError};
use crate::ErrorKind;

/// The way that [`solve`] goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Method {
    /// [`Method::Steps`], until the equations turn out to be stiff; from there, [`Method::Stiff`].
    #[default]
    Choose,
    /// From one place to the next, with 12 calls of the function for each (Dormand and Prince's method of order 8). Quick and exact for most equations.
    Steps,
    /// By solving equations for each step (Radau's method of order 5). For stiff ones, where something would settle very quickly beside what is of interest, which makes other methods take tiny steps:
    /// reactions, circuits, strong springs with strong dampers. Each step costs more, the more values there are.
    Stiff,
}

/// What an event looks at.
type Number<'a> = dyn Fn(f64, &[f64]) -> f64 + 'a;

/// Something that happens when a number that depends on the time and the values goes through 0.
pub struct Event<'a> {
    of: Box<Number<'a>>,
    rising: bool,
    falling: bool,
    stops: bool,
}

impl<'a> Event<'a> {
    /// It happens whenever the number changes its sign.
    pub fn new(of: impl Fn(f64, &[f64]) -> f64 + 'a) -> Event<'a> {
        Event { of: Box::new(of), rising: true, falling: true, stops: false }
    }

    /// Only when the number goes from below 0 to above it, in the direction that the solution goes.
    pub fn rising(mut self) -> Event<'a> {
        (self.rising, self.falling) = (true, false);
        self
    }

    /// Only when it goes from above 0 to below it.
    pub fn falling(mut self) -> Event<'a> {
        (self.rising, self.falling) = (false, true);
        self
    }

    /// The solution ends there.
    pub fn stops(mut self) -> Event<'a> {
        self.stops = true;
        self
    }
}

impl std::fmt::Debug for Event<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let all = f.debug_struct("Event").field("rising", &self.rising).field("falling", &self.falling).finish();
        all.and_then(|()| write!(f, "{}", if self.stops { " stops" } else { "" }))
    }
}

/// How [`solve`] goes.
#[derive(Debug)]
pub struct Solving<'a> {
    /// The way.
    pub method: Method,
    /// How exact each step is, as a part of each value (1e-8 at first). The mistakes of the steps add up, so the end can be off by more.
    pub within: f64,
    /// Mistakes smaller than this do not matter, however small a value is (1e-10 at first). For values that are tiny in their units, make it smaller.
    pub least: f64,
    /// The longest step. 0, as at first, is no limit. It matters if the function has something short in it that a long step could miss.
    pub longest: f64,
    /// After so many steps it gives up, with an error. 0, as at first, is 100,000.
    pub most_steps: usize,
    /// What to look out for.
    pub events: Vec<Event<'a>>,
}

impl Default for Solving<'_> {
    fn default() -> Self {
        Solving { method: Method::Choose, within: 1e-8, least: 1e-10, longest: 0.0, most_steps: 0, events: Vec::new() }
    }
}

/// An [`Event`] that happened.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Happened {
    /// Which of the events, by its place in [`Solving::events`].
    pub event: usize,
    /// When.
    pub time: f64,
    /// The values then.
    pub values: Vec<f64>,
}

/// What [`solve`] found.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Solution {
    /// The times of its steps, from the start to the end.
    pub times: Vec<f64>,
    /// The values at each of them, a row for each time.
    pub values: Array<f64>,
    /// What happened on the way, in order.
    pub events: Vec<Happened>,
    /// Whether an event ended it before its time.
    pub stopped: bool,
    /// Whether it went on by [`Method::Stiff`], or was told to.
    pub stiff: bool,
    /// How often the function was asked.
    pub calls: usize,
    curves: Vec<Curve>,
}

impl Solution {
    /// The values at the end.
    pub fn end(&self) -> Vec<f64> {
        self.row(self.times.len() - 1)
    }

    fn row(&self, i: usize) -> Vec<f64> {
        let n = self.values.shape()[1];
        self.values.iter().skip(i * n).take(n).collect()
    }

    /// The values at any time from the start to the end, nearly as exact as at the steps.
    pub fn at(&self, time: f64) -> Result<Vec<f64>, NumError> {
        let (first, last) = (self.times[0], self.times[self.times.len() - 1]);
        if !(first.min(last)..=first.max(last)).contains(&time) {
            return Err(NumError::invalid(format!("the values at {time} of a solution from {first} to {last}")));
        }
        let up = last >= first;
        // the first step that ends at or after it
        let i = self.times.partition_point(|t| if up { *t < time } else { *t > time });
        Ok(match self.curves.get(i.saturating_sub(1)) {
            Some(curve) if self.times[i] != time => curve.at(time),
            _ => self.row(i),
        })
    }

    /// The values at many times, a row for each.
    pub fn at_all(&self, times: &[f64]) -> Result<Array<f64>, NumError> {
        let n = self.values.shape()[1];
        let mut all = room(super::array::count(&[times.len(), n], size_of::<f64>())?)?;
        for t in times {
            all.extend(self.at(*t)?);
        }
        Array::new(&[times.len(), n], all)
    }
}

/// The values between the ends of a step.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Curve {
    from: f64,
    long: f64,
    /// The values at its start, then the parts: for [`Method::Steps`] each goes with one more `x` or `1 - x` in turn, for [`Method::Stiff`] with one more `x`.
    parts: Vec<f64>,
    n: usize,
    turns: bool,
}

impl Curve {
    fn at(&self, time: f64) -> Vec<f64> {
        let x = (time - self.from) / self.long;
        let (start, parts) = self.parts.split_at(self.n);
        let many = parts.len() / self.n;
        (0..self.n)
            .map(|j| {
                let sum = (0..many).rev().fold(0.0, |s, k| {
                    let by = if self.turns && k % 2 == 1 { 1.0 - x } else { x };
                    (s + parts[k * self.n + j]) * by
                });
                start[j] + sum
            })
            .collect()
    }
}

impl Curve {
    /// How quickly each value changes along the curve.
    fn slope(&self, time: f64) -> Vec<f64> {
        let x = (time - self.from) / self.long;
        let parts = &self.parts[self.n..];
        (0..self.n)
            .map(|j| {
                let (_, slope) = (0..parts.len() / self.n).rev().fold((0.0, 0.0), |(s, d), k| {
                    let (by, turn) = if self.turns && k % 2 == 1 { (1.0 - x, -1.0) } else { (x, 1.0) };
                    let s = s + parts[k * self.n + j];
                    (s * by, d * by + s * turn)
                });
                slope / self.long
            })
            .collect()
    }
}

/// How the equations are asked.
trait Change {
    /// How quickly the values change.
    fn at(&mut self, t: f64, y: &[f64], out: &mut [f64]);
    /// How that changes with each value, a row for each change. `f` is the change at `y`, and `size` the smallest size of a value that matters, and how large each one may be.
    fn slopes(&mut self, t: f64, y: &[f64], f: &[f64], size: (f64, &[f64])) -> Result<Vec<f64>, NumError>;
    fn calls(&self) -> usize;
}

struct Plain<F>(F, usize);

impl<F: FnMut(f64, &[f64], &mut [f64])> Change for Plain<F> {
    fn at(&mut self, t: f64, y: &[f64], out: &mut [f64]) {
        self.1 += 1;
        out.fill(0.0);
        (self.0)(t, y, out);
    }

    fn slopes(&mut self, t: f64, y: &[f64], f: &[f64], size: (f64, &[f64])) -> Result<Vec<f64>, NumError> {
        let n = y.len();
        let mut all = vec![0.0; n * n];
        let (mut p, mut out) = (y.to_vec(), vec![0.0; n]);
        for j in 0..n {
            // (to the side where it is going: the other can be where the function has no values)
            // (a value near 0 says nothing about its size: as little as can matter at first, and more until the change shows)
            let mut by = 1.5e-8 * y[j].abs().max(size.0);
            loop {
                p[j] = y[j] + if f[j] >= 0.0 { by } else { -by };
                let gone = p[j] - y[j];
                self.at(t, &p, &mut out);
                p[j] = y[j];
                (0..n).for_each(|i| all[i * n + j] = (out[i] - f[i]) / gone);
                let most =
                    (0..n).map(|i| ((out[i] - f[i]).abs(), i)).fold((0.0, 0), |m, d| if d.0 > m.0 { d } else { m });
                let shows = most.0 > 1e-12 * f[most.1].abs();
                if (shows && gone != 0.0) || by >= 1.5e-8 * y[j].abs().max(size.1[j]) {
                    break;
                }
                by *= 1e3;
            }
        }
        Ok(all)
    }

    fn calls(&self) -> usize {
        self.1
    }
}

struct Exact<F>(F, usize, Vec<Dual<8>>, Vec<Dual<8>>);

impl<F: FnMut(f64, &[Dual<8>], &mut [Dual<8>])> Exact<F> {
    fn ask(&mut self, t: f64, y: impl Iterator<Item = Dual<8>>) {
        self.1 += 1;
        self.2.clear();
        self.2.extend(y);
        self.3.fill(Dual::constant(0.0));
        (self.0)(t, &self.2, &mut self.3);
    }
}

impl<F: FnMut(f64, &[Dual<8>], &mut [Dual<8>])> Change for Exact<F> {
    fn at(&mut self, t: f64, y: &[f64], out: &mut [f64]) {
        self.ask(t, y.iter().map(|y| Dual::constant(*y)));
        out.iter_mut().zip(&self.3).for_each(|(out, d)| *out = d.value);
    }

    fn slopes(&mut self, t: f64, y: &[f64], _: &[f64], _: (f64, &[f64])) -> Result<Vec<f64>, NumError> {
        let n = y.len();
        let mut all = vec![0.0; n * n];
        for from in (0..n).step_by(8) {
            self.ask(t, y.iter().enumerate().map(|(i, y)| Dual::variable(*y, i.wrapping_sub(from))));
            for (row, d) in all.chunks_exact_mut(n).zip(&self.3) {
                row[from..].iter_mut().zip(&d.slope).for_each(|(to, s)| *to = *s);
            }
        }
        Ok(all)
    }

    fn calls(&self) -> usize {
        self.1
    }
}

/// A function with another that writes the slopes, a row for each change.
struct Given<F, S>(F, S, usize);

impl<F: FnMut(f64, &[f64], &mut [f64]), S: FnMut(f64, &[f64], &mut [f64])> Change for Given<F, S> {
    fn at(&mut self, t: f64, y: &[f64], out: &mut [f64]) {
        self.2 += 1;
        out.fill(0.0);
        (self.0)(t, y, out);
    }

    fn slopes(&mut self, t: f64, y: &[f64], _: &[f64], _: (f64, &[f64])) -> Result<Vec<f64>, NumError> {
        self.2 += 1;
        let mut all = vec![0.0; y.len() * y.len()];
        (self.1)(t, y, &mut all);
        Ok(all)
    }

    fn calls(&self) -> usize {
        self.2
    }
}

/// [`solve`] with a function that works out the slopes, as C's do: `slopes(time, values, out)` writes how much each change changes with each value, a row for each change. What it does not write is 0.
pub(crate) fn solve_given(
    f: impl FnMut(f64, &[f64], &mut [f64]),
    slopes: impl FnMut(f64, &[f64], &mut [f64]),
    from: f64,
    to: f64,
    start: &[f64],
    how: &Solving,
) -> Result<Solution, NumError> {
    follow(Given(f, slopes, 0), from, to, start, how)
}

/// Follows values from the time `from` to `to`, which may be earlier. `f(time, values, change)` writes how quickly each value changes; what it does not write is 0.
///
/// ```
/// use brightkiln::num::ode::{solve, Event, Solving};
/// // a ball thrown up at 20 m/s, with the drag of the air: when does it land, and how high was it?
/// let events = vec![Event::new(|_, y| y[0]).falling().stops(), Event::new(|_, y| y[1]).falling()];
/// let how = Solving { events, ..Solving::default() };
/// let ball = solve(|_, y, change| {
///     change[0] = y[1];
///     change[1] = -9.81 - 0.01 * y[1] * y[1].abs();
/// }, 0.0, 60.0, &[0.0, 20.0], &how)?;
/// assert!(ball.stopped && ball.end()[0].abs() < 1e-9);
/// let (top, landing) = (&ball.events[0], &ball.events[1]);
/// assert!((top.values[0] - 17.1).abs() < 1e-3 && (landing.time - 3.735).abs() < 1e-3);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// An event is found if its number has another sign at the end of a step than at its start, or at one of nine places between; one that only touches 0 is not. A number that is 0 at the start
/// has not happened yet: to go on from a landing, start there with the new speed.
///
/// Values that grow beyond all numbers at some time are an error, which says when that was.
pub fn solve(
    f: impl FnMut(f64, &[f64], &mut [f64]),
    from: f64,
    to: f64,
    start: &[f64],
    how: &Solving,
) -> Result<Solution, NumError> {
    follow(Plain(f, 0), from, to, start, how)
}

/// [`solve`] with exact slopes that work themselves out ([`autodiff`](super::autodiff)), for a function written for [`Dual`]s or any [`Scalar`]. [`Method::Stiff`] needs them, and is the one to use it with:
/// it is surer for very stiff equations. For others it only makes each call longer.
///
/// ```
/// use brightkiln::num::ode::{solve_exact, Method, Solving};
/// // Robertson's reaction, with speeds from 0.04 to 30,000,000
/// let how = Solving { method: Method::Stiff, within: 1e-6, ..Solving::default() };
/// let r = solve_exact(|_, y, change| {
///     let (slow, back, fast) = (y[0] * 0.04, y[1] * y[2] * 1e4, y[1] * y[1] * 3e7);
///     (change[0], change[1], change[2]) = (back - slow, slow - back - fast, fast);
/// }, 0.0, 40.0, &[1.0, 0.0, 0.0], &how)?;
/// assert!((r.end()[0] - 0.7158).abs() < 1e-4 && r.times.len() < 100);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn solve_exact(
    f: impl FnMut(f64, &[Dual<8>], &mut [Dual<8>]),
    from: f64,
    to: f64,
    start: &[f64],
    how: &Solving,
) -> Result<Solution, NumError> {
    let out = vec![Dual::constant(0.0); start.len()];
    follow(Exact(f, 0, Vec::with_capacity(start.len()), out), from, to, start, how)
}

/// What the methods share: where they are, and how exact they are to be.
struct Going<C> {
    f: C,
    t: f64,
    y: Vec<f64>,
    /// The change at `y`.
    change: Vec<f64>,
    /// The size of the next step.
    next: f64,
    to: f64,
    within: f64,
    least: f64,
    longest: f64,
}

/// The root of the mean square of values, each by its size.
fn size(v: impl Iterator<Item = f64>, n: usize) -> f64 {
    (v.map(|x| x * x).sum::<f64>() / n as f64).sqrt()
}

impl<C: Change> Going<C> {
    fn scale(&self, j: usize, other: f64) -> f64 {
        self.least + self.within * self.y[j].abs().max(other.abs())
    }

    fn way(&self) -> f64 {
        if self.to < self.t {
            -1.0
        } else {
            1.0
        }
    }

    /// The shortest step that still gets ahead.
    fn shortest(&self) -> f64 {
        10.0 * f64::EPSILON * self.t.abs().max(self.to.abs() * 1e-3).max(f64::MIN_POSITIVE * 1e20)
    }

    /// A first step, for an error of order `order` (Hairer's way).
    fn begin(&mut self, order: f64) {
        let n = self.y.len();
        let all = (self.to - self.t).abs().min(self.longest);
        let y = size((0..n).map(|j| self.y[j] / self.scale(j, 0.0)), n);
        let f = size((0..n).map(|j| self.change[j] / self.scale(j, 0.0)), n);
        let first = if y < 1e-5 || f < 1e-5 { 1e-6 * all.min(1.0) } else { 0.01 * y / f }.min(all);
        let by = first * self.way();
        let p: Vec<f64> = self.y.iter().zip(&self.change).map(|(y, f)| y + by * f).collect();
        let mut then = vec![0.0; n];
        self.f.at(self.t + by, &p, &mut then);
        let bend = size((0..n).map(|j| (then[j] - self.change[j]) / self.scale(j, 0.0)), n) / first;
        let most = f.max(bend);
        let second = if most <= 1e-15 { first.max(1e-3 * all) } else { math::pow(0.01 / most, 1.0 / (order + 1.0)) };
        // (if only the smallest values count, which are 0 yet, `second` says nothing)
        self.next = second.min(100.0 * first).max(1e-3 * first).min(all);
    }

    fn too_short(&self) -> NumError {
        gave_up(format!(
            "the steps became too short at {}, where the values are {:?}: they may grow without end there, or the function may have a jump",
            self.t, self.y
        ))
    }
}

fn gave_up(message: impl Into<String>) -> NumError {
    NumError::new(ErrorKind::Limit, message)
}

/// The event's numbers so far.
struct Watch {
    /// Where it last was not 0, and its sign.
    last: Option<(f64, f64)>,
}

fn follow(mut f: impl Change, from: f64, to: f64, start: &[f64], how: &Solving) -> Result<Solution, NumError> {
    let n = start.len();
    if n == 0
        || start.iter().any(|y| !y.is_finite())
        || !(from.is_finite() && to.is_finite() && (to - from).is_finite())
    {
        return Err(NumError::invalid(format!("a solution from {from} to {to} that begins with {start:?}")));
    }
    if !(1e-14..1.0).contains(&how.within)
        || !(how.least >= 0.0 && how.least.is_finite())
        || how.longest.is_nan()
        || how.longest < 0.0
    {
        return Err(NumError::invalid(format!(
            "a solution within {} (from 1e-14 to 1) and {}, with steps of at most {}",
            how.within, how.least, how.longest
        )));
    }
    let mut change = vec![0.0; n];
    f.at(from, start, &mut change);
    if change.iter().any(|c| !c.is_finite()) {
        return Err(NumError::invalid(format!("the values change by {change:?} at the start")));
    }
    let longest = if how.longest == 0.0 { f64::INFINITY } else { how.longest };
    let mut going = Going {
        f,
        t: from,
        y: start.to_vec(),
        change,
        next: 0.0,
        to,
        within: how.within,
        // (so that no value is ever to be exact without any play)
        least: how.least.max(f64::MIN_POSITIVE),
        longest,
    };
    let mut watches = Vec::new();
    for (i, e) in how.events.iter().enumerate() {
        let now = number(e, i, from, start)?;
        watches.push(Watch { last: (now != 0.0).then_some((from, now)) });
    }
    let mut out = Solution {
        times: vec![from],
        values: Array::from(Vec::<f64>::new()),
        events: Vec::new(),
        stopped: false,
        stiff: how.method == Method::Stiff,
        calls: 0,
        curves: Vec::new(),
    };
    let mut values = start.to_vec();
    let most = if how.most_steps == 0 { 100_000 } else { how.most_steps };
    let mut steps = steps::Steps::new(n);
    let mut stiff = None;
    if from != to {
        going.begin(if out.stiff { 3.0 } else { 7.0 });
    }
    while going.t != to {
        if out.curves.len() >= most {
            let more = if out.stiff || how.method == Method::Choose {
                ""
            } else {
                "; it may be stiff, which is for Method::Stiff"
            };
            return Err(gave_up(format!("{most} steps came only to {} of {to}{more}", going.t)));
        }
        let curve = if out.stiff {
            let stiff = match &mut stiff {
                Some(s) => s,
                None => stiff.insert(stiff::Stiff::new(n)?),
            };
            stiff.step(&mut going)?
        } else {
            steps.step(&mut going)?
        };
        if how.method == Method::Choose && !out.stiff && steps.is_stiff() {
            out.stiff = true;
            going.begin(3.0);
        }
        let hits = happened(&how.events, &mut watches, &curve, going.t, &going.y, going.t == to)?;
        for hit in hits {
            let stops = how.events[hit.event].stops;
            if stops {
                out.stopped = true;
                (going.t, going.y) = (hit.time, hit.values.clone());
            }
            out.events.push(hit);
            if stops {
                break;
            }
        }
        out.times
            .try_reserve(1)
            .and_then(|()| values.try_reserve(n))
            .and_then(|()| out.curves.try_reserve(1))
            .map_err(|_| gave_up(format!("there is no memory for more than {} steps", out.curves.len())))?;
        out.times.push(going.t);
        values.extend(&going.y);
        out.curves.push(curve);
        if out.stopped {
            break;
        }
    }
    out.calls = going.f.calls();
    out.values = Array::new(&[out.times.len(), n], values)?;
    Ok(out)
}

fn number(e: &Event, i: usize, t: f64, y: &[f64]) -> Result<f64, NumError> {
    let x = (e.of)(t, y);
    if x.is_nan() {
        return Err(NumError::invalid(format!("event {i} is NaN at {t}, where the values are {y:?}")));
    }
    Ok(x)
}

/// What happens in a step that ends at `t` with `y`, in order. `last` says that no step follows.
fn happened(
    events: &[Event],
    watches: &mut [Watch],
    curve: &Curve,
    t: f64,
    y: &[f64],
    last: bool,
) -> Result<Vec<Happened>, NumError> {
    let mut all = Vec::new();
    if events.is_empty() {
        return Ok(all);
    }
    // the values at ten places
    let places: Vec<(f64, Vec<f64>)> = (1..=10)
        .map(|k| match k {
            10 => (t, y.to_vec()),
            _ => {
                let at = curve.from + curve.long * (f64::from(k) / 10.0);
                (at, curve.at(at))
            }
        })
        .collect();
    for (i, (e, watch)) in events.iter().zip(watches).enumerate() {
        for (k, (at, values)) in places.iter().enumerate() {
            let now = number(e, i, *at, values)?;
            let end = last && k == 9 && now == 0.0;
            if now == 0.0 && !end {
                continue;
            }
            if let Some((before, was)) = watch.last {
                let up = was < 0.0;
                if (end || (now > 0.0) == up) && if up { e.rising } else { e.falling } {
                    let mut hit = Happened { event: i, time: *at, values: values.clone() };
                    if !end {
                        // (the last place that was not 0 can be in the step before, but then 0 is at this one's start)
                        let from = if curve.long > 0.0 { before.max(curve.from) } else { before.min(curve.from) };
                        let of = |t: f64| (e.of)(t, &curve.at(t));
                        hit.time = match of(from) {
                            x if x == 0.0 || (x > 0.0) != (was > 0.0) => from,
                            _ if (of(*at) > 0.0) == (was > 0.0) => *at,
                            _ => optimize::root(of, from, *at)?.x,
                        };
                        if hit.time != *at {
                            hit.values = curve.at(hit.time);
                        }
                    }
                    all.push(hit);
                }
            }
            if now != 0.0 {
                watch.last = Some((*at, now));
            }
        }
    }
    let up = curve.long > 0.0;
    all.sort_by(|a, b| if up { a.time.total_cmp(&b.time) } else { b.time.total_cmp(&a.time) });
    Ok(all)
}

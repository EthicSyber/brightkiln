//! The least value of a function within limits and where conditions hold: a bowl that fits the function and lines that fit the conditions, again and again (sequential quadratic programming).

use super::super::array::room;
use super::super::autodiff::{Dual, Scalar, Tape, Var};
use super::super::math::hypot;
use super::super::NumError;
use super::fit::{around, edges, nearest, slope, Sizes};
use super::gave_up;
use super::minimize::{simplex, How, Minimum, Search};
use super::quadratic::{self, Row, Solved};

/// Where [`minimize_within`] may look: how small and large each unknown may be, and conditions on several of them. Each condition is a range for a number; for one that is to be exactly something, both
/// ends are the same, and `f64::INFINITY` (or its negative) is no limit on that side.
///
/// ```
/// use brightkiln::num::optimize::{minimize_within, Limits};
/// // the largest box with a square bottom from 12 of sheet metal, no taller than 3 and with at least 1 to hold it by
/// let limits = Limits::new()
///     .between(&[1.0, 0.0], &[f64::INFINITY, 3.0])
///     .condition(|b| 2.0 * b[0] * b[0] + 4.0 * b[0] * b[1], f64::NEG_INFINITY, 12.0);
/// let best = minimize_within(|b| -b[0] * b[0] * b[1], &[1.0, 1.0], &limits, &Default::default())?;
/// assert!((best.x[0] - 2f64.sqrt()).abs() < 1e-6 && (best.x[1] - 2f64.sqrt()).abs() < 1e-6);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Default)]
pub struct Limits<'a> {
    low: Vec<f64>,
    high: Vec<f64>,
    linear: Vec<(Vec<f64>, f64, f64)>,
    conditions: Vec<(Condition<'a>, f64, f64)>,
}

type Ask<'a, T> = Box<dyn Fn(&[T]) -> T + 'a>;

enum Condition<'a> {
    Plain(Ask<'a, f64>),
    Exact(Ask<'a, Dual<8>>),
    Given(Box<Given<'a>>),
}

/// A function that writes its slope too, if it is given room for it.
type Given<'a> = dyn Fn(&[f64], Option<&mut [f64]>) -> f64 + 'a;

impl<'a> Limits<'a> {
    /// No limits yet.
    pub fn new() -> Limits<'a> {
        Limits::default()
    }

    /// The least and the most that each unknown may be. An empty list is no limits on that side. The function is never asked outside these.
    pub fn between(mut self, low: &[f64], high: &[f64]) -> Limits<'a> {
        (self.low, self.high) = (low.to_vec(), high.to_vec());
        self
    }

    /// One more linear condition: the sum of the unknowns, each times its number in `by`, is to be from `low` to `high`.
    ///
    /// ```
    /// use brightkiln::num::optimize::{minimize_within, Limits};
    /// // the place on the line x + y = 1 that is nearest to (2, 0)
    /// let limits = Limits::new().linear(&[1.0, 1.0], 1.0, 1.0);
    /// let m = minimize_within(|p| (p[0] - 2.0).powi(2) + p[1] * p[1], &[0.0, 0.0], &limits, &Default::default())?;
    /// assert!((m.x[0] - 1.5).abs() < 1e-7 && (m.x[1] + 0.5).abs() < 1e-7);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn linear(mut self, by: &[f64], low: f64, high: f64) -> Limits<'a> {
        self.linear.push((by.to_vec(), low, high));
        self
    }

    /// One more condition of any kind: what `f` gives is to be from `low` to `high`. It should be smooth, as the search goes by its slopes.
    pub fn condition(mut self, f: impl Fn(&[f64]) -> f64 + 'a, low: f64, high: f64) -> Limits<'a> {
        self.conditions.push((Condition::Plain(Box::new(f)), low, high));
        self
    }

    /// [`Limits::condition`] with exact slopes that work themselves out ([`autodiff`](super::super::autodiff)).
    pub fn condition_exact(mut self, f: impl Fn(&[Dual<8>]) -> Dual<8> + 'a, low: f64, high: f64) -> Limits<'a> {
        self.conditions.push((Condition::Exact(Box::new(f)), low, high));
        self
    }

    /// [`Limits::condition`] for a function that works out its slope itself, as C's do.
    pub(crate) fn condition_given(
        mut self,
        f: impl Fn(&[f64], Option<&mut [f64]>) -> f64 + 'a,
        low: f64,
        high: f64,
    ) -> Limits<'a> {
        self.conditions.push((Condition::Given(Box::new(f)), low, high));
        self
    }
}

impl std::fmt::Debug for Limits<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let ranges: Vec<_> = self.conditions.iter().map(|c| (c.1, c.2)).collect();
        f.debug_struct("Limits")
            .field("low", &self.low)
            .field("high", &self.high)
            .field("linear", &self.linear)
            .field("conditions", &ranges)
            .finish()
    }
}

/// Finds a place where a function of several numbers is less than around it, among those that [`Limits`] allow, starting at `start` (which may be outside). The result keeps the limits of each unknown
/// exactly, and the conditions to about eleven digits.
///
/// Limits that leave no place at all are an error that says which ones are against each other, if they are limits of unknowns and linear conditions; for others, the error says which one could not be
/// met, and where the search came nearest: a start elsewhere may still find a way.
///
/// It is for up to some hundred unknowns: the time for a step grows with the third power of their number. [`How::Simplex`] copes with the limits of [`Limits::between`] only. A function or condition that gives NaN or is infinite is taken as a step too far, but not at the start.
///
/// ```
/// use brightkiln::num::optimize::{minimize_within, Limits};
/// // Rosenbrock's valley, with its lowest place out of reach
/// let limits = Limits::new().between(&[], &[0.5, 2.0]);
/// let f = |p: &[f64]| (1.0 - p[0]).powi(2) + 100.0 * (p[1] - p[0] * p[0]).powi(2);
/// let m = minimize_within(f, &[-1.2, 1.0], &limits, &Default::default())?;
/// assert!(m.x[0] == 0.5 && (m.x[1] - 0.25).abs() < 1e-7);
/// // no number is both at least 3 and, with another that is at least 0, at most 2
/// let none = Limits::new().between(&[3.0, 0.0], &[]).linear(&[1.0, 1.0], 0.0, 2.0);
/// let e = minimize_within(f, &[0.0, 0.0], &none, &Default::default()).unwrap_err();
/// assert!(e.to_string().contains("the low limit of unknown 0"));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn minimize_within(
    mut f: impl FnMut(&[f64]) -> f64,
    start: &[f64],
    limits: &Limits,
    search: &Search,
) -> Result<Minimum, NumError> {
    let (low, high) = edges(start.len(), &limits.low, &limits.high)?;
    if search.how == How::Simplex {
        if !(limits.linear.is_empty() && limits.conditions.is_empty()) {
            return Err(NumError::invalid("How::Simplex copes with low and high limits, but not with conditions"));
        }
        let inside =
            |x: &[f64]| x.iter().zip(low.iter().zip(&high)).map(|(x, (l, h))| x.clamp(*l, *h)).collect::<Vec<f64>>();
        let mut found =
            simplex(|x| if x.iter().any(|x| x.is_nan()) { f64::NAN } else { f(&inside(x)) }, start, search)?;
        found.x = inside(&found.x);
        return Ok(found);
    }
    let mut calls = 0;
    let mut sizes = Sizes::new((0..start.len()).map(|j| start[j].clamp(low[j], high[j])));
    let both = |x: &[f64], y: f64, g: Option<&mut [f64]>| {
        let Some(g) = g else {
            calls += 1;
            return (f(x), calls);
        };
        let ask = |x: &[f64]| {
            calls += 1;
            f(x)
        };
        guess(ask, x, y, g, &mut sizes, (&low, &high));
        (y, calls)
    };
    look(both, start, limits, search, true)
}

/// [`minimize_within`] with exact slopes that work themselves out ([`autodiff`](super::super::autodiff)): fewer calls and more digits, for a function written for [`Var`]s or any
/// [`Scalar`](super::super::autodiff::Scalar). The conditions have them if they come from [`Limits::condition_exact`].
///
/// ```
/// use brightkiln::num::{autodiff::Scalar, optimize::{minimize_within_exact, Limits}};
/// // the lowest point of a tilted ring: on the circle, as low as it goes
/// let ring = Limits::new().condition_exact(|p| p[0] * p[0] + p[1] * p[1], 25.0, 25.0);
/// let m = minimize_within_exact(|p| p[0] * 3.0 + p[1] * 4.0, &[1.0, 1.0], &ring, &Default::default())?;
/// assert!((m.x[0] + 3.0).abs() < 1e-6 && (m.x[1] + 4.0).abs() < 1e-6 && (m.value + 25.0).abs() < 1e-9);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn minimize_within_exact(
    f: impl for<'t> Fn(&[Var<'t>]) -> Var<'t>,
    start: &[f64],
    limits: &Limits,
    search: &Search,
) -> Result<Minimum, NumError> {
    if search.how == How::Simplex {
        return Err(NumError::invalid("How::Simplex uses no slopes: it goes with minimize_within"));
    }
    let (mut tape, mut wrong) = (Tape::new(), None);
    let value = |x: &[f64], g: &mut [f64]| {
        tape.gradient(&f, x, g).unwrap_or_else(|e| {
            wrong = Some(e);
            f64::NAN
        })
    };
    let found = minimize_within_given(value, start, limits, search);
    match wrong {
        Some(e) => Err(e),
        None => found,
    }
}

/// [`minimize_within`] for a function that works out its slope itself, as C's do.
pub(crate) fn minimize_within_given(
    mut f: impl FnMut(&[f64], &mut [f64]) -> f64,
    start: &[f64],
    limits: &Limits,
    search: &Search,
) -> Result<Minimum, NumError> {
    let mut calls = 0;
    // (the slope comes with the value, and is mostly asked for right after it)
    let mut last = (Vec::new(), start.to_vec());
    let both = |x: &[f64], y: f64, g: Option<&mut [f64]>| {
        let mut value = y;
        if g.is_none() || last.0 != x {
            calls += 1;
            value = f(x, &mut last.1);
            last.0 = x.to_vec();
        }
        if let Some(g) = g {
            g.copy_from_slice(&last.1);
        }
        (value, calls)
    };
    look(both, start, limits, search, false)
}

/// The slope of a function at `x`, where it is `y`, from its values around there but within the limits.
fn guess(
    mut f: impl FnMut(&[f64]) -> f64,
    x: &[f64],
    y: f64,
    g: &mut [f64],
    sizes: &mut Sizes,
    (low, high): (&[f64], &[f64]),
) {
    let mut p = x.to_vec();
    sizes.see(x);
    let most = sizes.most();
    for (j, g) in g.iter_mut().enumerate() {
        *g = 0.0;
        let mut size = sizes.now[j];
        let mut by = 6e-6;
        while let Some(places) = around(x[j], size, by, low[j], high[j]) {
            p[j] = places.0;
            let a = f(&p);
            p[j] = places.1;
            let b = f(&p);
            *g = slope(x[j], y, places, (a, b));
            if !g.is_finite() && by == 6e-6 {
                by = 1e-8;
            } else if (a - y).abs() + (b - y).abs() <= 1e-13 * y.abs() && size < most {
                // (an unknown that is 0 but for rounding says nothing about its size: further out)
                size = (size * 1e4).clamp(1e-9 * most, most);
            } else {
                break;
            }
        }
        p[j] = x[j];
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn long(a: &[f64]) -> f64 {
    a.iter().fold(0.0, |s, a| hypot(s, *a))
}

/// What a row of the lines is from.
#[derive(Clone, Copy, PartialEq)]
enum From {
    Low(usize),
    High(usize),
    /// The low end of a condition (the linear ones are first).
    Least(usize),
    Most(usize),
}

/// The values of all conditions and their slopes, a row for each.
struct Known {
    values: Vec<f64>,
    slopes: Vec<Vec<f64>>,
}

/// The limits, checked, and how to ask for the conditions.
struct Bounds<'a, 'b> {
    limits: &'a Limits<'b>,
    low: Vec<f64>,
    high: Vec<f64>,
    /// The ends of all conditions, the linear ones first.
    ranges: Vec<(f64, f64)>,
    sizes: Sizes,
    /// How large the conditions were at the start.
    usual: Vec<f64>,
}

impl<'a, 'b> Bounds<'a, 'b> {
    fn new(limits: &'a Limits<'b>, n: usize) -> Result<Self, NumError> {
        let (low, high) = edges(n, &limits.low, &limits.high)?;
        let linear = limits.linear.iter().map(|l| (l.1, l.2));
        let ranges: Vec<_> = linear.chain(limits.conditions.iter().map(|c| (c.1, c.2))).collect();
        let bounds =
            Bounds { limits, low, high, ranges, sizes: Sizes::new(std::iter::repeat_n(0.0, n)), usual: Vec::new() };
        for (i, (by, ..)) in limits.linear.iter().enumerate() {
            if by.len() != n || by.iter().any(|b| !b.is_finite()) {
                return Err(NumError::invalid(format!("linear condition {i} is {by:?} for {n} unknowns")));
            }
        }
        for (i, &(l, h)) in bounds.ranges.iter().enumerate() {
            let name = bounds.name(From::Least(i));
            if l > h {
                return Err(NumError::invalid(format!("{name} is to be at least {l} and at most {h}")));
            }
            if l.is_nan() || h.is_nan() || l == f64::INFINITY || h == f64::NEG_INFINITY {
                return Err(NumError::invalid(format!("the ends of {name} are {l} and {h}")));
            }
        }
        Ok(bounds)
    }

    fn name(&self, from: From) -> String {
        match from {
            From::Low(j) => format!("the low limit of unknown {j} ({})", self.low[j]),
            From::High(j) => format!("the high limit of unknown {j} ({})", self.high[j]),
            From::Least(i) | From::Most(i) => match i.checked_sub(self.limits.linear.len()) {
                None => format!("linear condition {i}"),
                Some(i) => format!("condition {i}"),
            },
        }
    }

    fn values(&self, x: &[f64]) -> Vec<f64> {
        let linear = self.limits.linear.iter().map(|l| dot(&l.0, x));
        let others = self.limits.conditions.iter().map(|c| match &c.0 {
            Condition::Plain(f) => f(x),
            Condition::Given(f) => f(x, None),
            Condition::Exact(f) => f(&x.iter().map(|&x| Dual::constant(x)).collect::<Vec<_>>()).value,
        });
        linear.chain(others).collect()
    }

    fn known(&mut self, x: &[f64], values: Vec<f64>) -> Known {
        let mut slopes: Vec<Vec<f64>> = self.limits.linear.iter().map(|l| l.0.clone()).collect();
        for (c, y) in self.limits.conditions.iter().zip(&values[slopes.len()..]) {
            let mut g = vec![0.0; x.len()];
            match &c.0 {
                Condition::Plain(f) => guess(f, x, *y, &mut g, &mut self.sizes, (&self.low, &self.high)),
                Condition::Given(f) => {
                    f(x, Some(&mut g));
                }
                Condition::Exact(f) => {
                    for from in (0..x.len()).step_by(8) {
                        let p: Vec<_> =
                            x.iter().enumerate().map(|(i, &x)| Dual::variable(x, i.wrapping_sub(from))).collect();
                        g[from..].iter_mut().zip(&f(&p).slope).for_each(|(g, s)| *g = *s);
                    }
                }
            }
            slopes.push(g);
        }
        Known { values, slopes }
    }

    /// By how much each condition is broken.
    fn broken(&self, values: &[f64]) -> Vec<f64> {
        let off = |v: f64, l: f64, h: f64| if v.is_nan() { f64::INFINITY } else { (l - v).max(v - h).max(0.0) };
        values.iter().zip(&self.ranges).map(|(&v, &(l, h))| off(v, l, h)).collect()
    }

    /// How much is only rounding, for each condition.
    fn play(&self, x: &[f64], known: &Known) -> Vec<f64> {
        let all = known.values.iter().zip(&known.slopes).zip(&self.ranges);
        let usual = self.usual.iter().chain(std::iter::repeat(&0.0));
        all.zip(usual)
            .map(|(((v, s), &(l, h)), u)| {
                let end = v.abs().max(if *v < l {
                    l.abs()
                } else if *v > h {
                    h.abs()
                } else {
                    0.0
                });
                let sum: f64 = s.iter().zip(x).map(|(s, x)| (s * x).abs()).sum();
                // (an unknown that has come to 0 is that only to the rounding of what it was)
                let was: f64 = s.iter().zip(&self.sizes.now).map(|(s, x)| (s * x).abs()).sum();
                // (but next to a pole the slopes are so large that this would be anything)
                let was = (1e-14 * was).min(1e-8 * end.max(u.min(1.0)));
                let most = 1e-6 * end.max(u.max(1.0));
                (1e-11 * end.max(sum)).max(was).min(most).max(1e-16 * u.min(1.0)).max(1e-100)
            })
            .collect()
    }

    /// The limits and conditions as lines around `x`. `values` are what the conditions are taken to be there. Gives nothing for one whose slope is 0.
    fn rows(&self, x: &[f64], known: &Known, values: &[f64]) -> (Vec<Row>, Vec<From>) {
        let n = x.len();
        let far = long(x);
        let (mut rows, mut from) = (Vec::new(), Vec::new());
        for (j, &x) in x.iter().enumerate() {
            let mut push = |sign: f64, least: f64, same: bool, what: From| {
                if least.is_finite() {
                    let mut along = vec![0.0; n];
                    along[j] = sign;
                    rows.push(Row { along, least, same, play: 1e-14 * far });
                    from.push(what);
                }
            };
            let same = self.low[j] == self.high[j];
            push(1.0, self.low[j] - x, same, From::Low(j));
            if !same {
                push(-1.0, x - self.high[j], false, From::High(j));
            }
        }
        for (i, (s, v)) in known.slopes.iter().zip(values).enumerate() {
            let size = long(s);
            if size == 0.0 || !size.is_finite() {
                continue;
            }
            let (low, high) = self.ranges[i];
            let sum: f64 = s.iter().zip(x).map(|(s, x)| (s * x).abs()).sum();
            let mut push = |sign: f64, least: f64, end: f64, same: bool, what: From| {
                if least.is_finite() {
                    let along = s.iter().map(|s| sign * s / size).collect();
                    rows.push(Row { along, least: least / size, same, play: 1e-14 * (sum.max(end.abs()) / size) });
                    from.push(what);
                }
            };
            push(1.0, low - v, low, low == high, From::Least(i));
            if low != high {
                push(-1.0, v - high, high, false, From::Most(i));
            }
        }
        (rows, from)
    }

    fn inside(&self, x: &[f64], p: &[f64], t: f64) -> Vec<f64> {
        (0..x.len()).map(|j| (x[j] + t * p[j]).clamp(self.low[j], self.high[j])).collect()
    }

    /// The place nearest to `x` that keeps the limits of the unknowns and the linear conditions.
    fn enter(&self, mut x: Vec<f64>) -> Result<Vec<f64>, NumError> {
        let n = x.len();
        let count = self.limits.linear.len();
        if count == 0 {
            return Ok(x);
        }
        for _ in 0..3 {
            let values: Vec<f64> = self.limits.linear.iter().map(|l| dot(&l.0, &x)).collect();
            let known = Known { values, slopes: self.limits.linear.iter().map(|l| l.0.clone()).collect() };
            if self.broken(&known.values).iter().all(|&b| b == 0.0) {
                break;
            }
            let broken = self.broken(&known.values);
            for (i, s) in known.slopes.iter().enumerate() {
                if long(s) == 0.0 && broken[i] > 0.0 {
                    return Err(NumError::invalid(format!("{} can never hold", self.name(From::Least(i)))));
                }
            }
            let (rows, from) = self.rows(&x, &known, &known.values);
            // (distances in units of the unknowns' own sizes)
            let size = |j: usize| x[j].abs().max(1e-3 * long(&x)).max(1e-3);
            let mut b = diagonal(n, 1.0);
            (0..n).for_each(|j| b[j * n + j] = 1.0 / size(j) / size(j));
            match quadratic::solve(&b, &vec![0.0; n], &rows) {
                Solved::Yes(p, _) => x = self.inside(&x, &p, 1.0),
                Solved::Against(which) => {
                    let names: Vec<String> = which.iter().map(|&i| self.name(from[i])).collect();
                    return Err(NumError::invalid(format!(
                        "no place keeps these limits together: {}",
                        names.join(", ")
                    )));
                }
                Solved::Lost => {
                    return Err(gave_up("no place was found that keeps the limits and the linear conditions"))
                }
            }
        }
        Ok(x)
    }

    /// A place near `x` where all conditions hold, by the least squares of how much they are broken.
    fn meet(&mut self, x: Vec<f64>) -> Result<Vec<f64>, NumError> {
        let n = x.len();
        let known = self.known(&x, self.values(&x));
        // (in units of their own sizes)
        let scale: Vec<f64> = self.play(&x, &known).iter().map(|p| p * 1e11).collect();
        let (low, high) = (self.low.clone(), self.high.clone());
        let ranges = self.ranges.clone();
        let off = |v: f64, i: usize| if v < ranges[i].0 { v - ranges[i].0 } else { (v - ranges[i].1).max(0.0) };
        let mut calls = 0;
        let at = |x: &[f64], _: &[f64], slopes: Option<&mut [f64]>| {
            calls += 1;
            let values = self.values(x);
            let y = values.iter().enumerate().map(|(i, &v)| off(v, i) / scale[i]).collect();
            if let Some(slopes) = slopes {
                let known = self.known(x, values);
                for (i, row) in slopes.chunks_exact_mut(n).enumerate() {
                    let counts = if off(known.values[i], i) == 0.0 { 0.0 } else { 1.0 / scale[i] };
                    row.iter_mut().zip(&known.slopes[i]).for_each(|(to, s)| *to = s * counts);
                }
            }
            Ok((y, calls))
        };
        let x = nearest(at, &x, &low, &high)?;
        let known = self.known(&x, self.values(&x));
        let broken = self.broken(&known.values);
        let play = self.play(&x, &known);
        let worst = broken.iter().zip(&play).map(|(b, p)| b / p).enumerate();
        match worst.max_by(|a, b| a.1.total_cmp(&b.1)) {
            Some((i, off)) if off > 1.0 => Err(gave_up(format!(
                "no place was found where {} holds with the rest: nearest was {x:?}, where it is {:?} and should be from {} to {}",
                self.name(From::Least(i)),
                known.values[i],
                ranges[i].0,
                ranges[i].1
            ))),
            _ => Ok(x),
        }
    }
}

/// How hard each condition pushes, from how hard the rows do.
fn pushes(known: &Known, from: &[From], rows: &[f64]) -> Vec<f64> {
    let mut all = vec![0.0; known.values.len()];
    for (from, u) in from.iter().zip(rows) {
        match from {
            From::Least(i) => all[*i] += u / long(&known.slopes[*i]),
            From::Most(i) => all[*i] -= u / long(&known.slopes[*i]),
            _ => {}
        }
    }
    all
}

/// The step that the lines and the bowl lead to, and how hard the conditions push. If the lines leave no place, one that breaks the conditions as little as they can.
fn step(
    b: &[f64],
    g: &[f64],
    known: &Known,
    (rows, from): (Vec<Row>, Vec<From>),
) -> Option<(Vec<f64>, Vec<f64>, bool)> {
    let n = g.len();
    if let Solved::Yes(p, u) = quadratic::solve(b, g, &rows) {
        return Some((p, pushes(known, &from, &u), true));
    }
    // one more unknown for each condition: by how much it is broken, which costs a lot
    let many = known.values.len();
    let wide = n + many;
    let most = (0..n).map(|i| b[i * n + i]).fold(0.0, f64::max).max(long(g));
    let mut wider = vec![0.0; wide * wide];
    for i in 0..n {
        wider[i * wide..i * wide + n].copy_from_slice(&b[i * n..(i + 1) * n]);
    }
    (n..wide).for_each(|i| wider[i * wide + i] = 1e5 * most);
    let mut g = g.to_vec();
    g.resize(wide, 0.0);
    let rows: Vec<Row> = rows
        .into_iter()
        .zip(&from)
        .map(|(mut r, from)| {
            r.along.resize(wide, 0.0);
            match from {
                From::Least(i) => r.along[n + i] = 1.0,
                From::Most(i) => r.along[n + i] = -1.0,
                _ => {}
            }
            r
        })
        .collect();
    match quadratic::solve(&wider, &g, &rows) {
        Solved::Yes(mut p, u) => {
            p.truncate(n);
            Some((p, pushes(known, &from, &u), false))
        }
        _ => None,
    }
}

/// The search. `f` gives the value at a place and how many calls there were; or, if it is given room for it, writes the slope there, where the value is known.
fn look(
    mut f: impl FnMut(&[f64], f64, Option<&mut [f64]>) -> (f64, usize),
    start: &[f64],
    limits: &Limits,
    search: &Search,
    guessed: bool,
) -> Result<Minimum, NumError> {
    let most = super::minimize::begin(start, search)?;
    let n = start.len();
    let mut bounds = Bounds::new(limits, n)?;
    bounds.sizes = Sizes::new(bounds.inside(start, &vec![0.0; n], 0.0).into_iter());
    let many = bounds.ranges.len();
    // (the bowl, and the lines)
    let all = n.saturating_add(many);
    drop(room::<f64>(all.saturating_mul(all).saturating_mul(6))?);
    let mut x = bounds.enter(bounds.inside(start, &vec![0.0; n], 0.0))?;
    let (mut y, mut calls) = f(&x, 0.0, None);
    let mut g = vec![0.0; n];
    calls = f(&x, y, Some(&mut g)).1.max(calls);
    let values = bounds.values(&x);
    if !y.is_finite() || g.iter().any(|g| !g.is_finite()) {
        return Err(NumError::invalid(format!("the function is {y} at {x:?}, and its slope {g:?}")));
    }
    if let Some(i) = values.iter().position(|v| !v.is_finite()) {
        return Err(NumError::invalid(format!("{} is {} at {x:?}", bounds.name(From::Least(i)), values[i])));
    }
    bounds.usual = values.iter().map(|v| v.abs()).collect();
    let mut known = bounds.known(&x, values);
    let first = y.abs();
    // the bowl; `None` is one that has to be begun
    let mut bowl: Option<Vec<f64>> = None;
    // what a broken condition costs
    let mut cost = vec![0.0f64; many];
    let (mut level, mut entered) = (0, 0);
    loop {
        if known.slopes.iter().flatten().any(|s| !s.is_finite()) {
            return Err(gave_up(format!("the slopes of the conditions are not finite at {x:?}")));
        }
        let size = y.abs() + first * 1e-10;
        bounds.sizes.see(&x);
        let fresh = bowl.is_none();
        // a first step of a hundredth of the way from 0, but not far beyond where a line would be at 0
        let (steep, far) = (long(&g), 0.01 * long(&x).max(1.0));
        let round =
            if steep > 0.0 { 1.0 / (far / steep).min(1e3 * size / steep / steep + 1e-4 * far / steep) } else { 1.0 };
        let b = bowl.get_or_insert_with(|| diagonal(n, round));
        let broken = bounds.broken(&known.values);
        let play = bounds.play(&x, &known);
        let holds = broken.iter().zip(&play).all(|(b, p)| b <= p);
        let flat = known.slopes.iter().zip(&broken).zip(&play).any(|((s, b), p)| b > p && long(s) == 0.0);
        let total = |y: f64, cost: &[f64], broken: &[f64]| y + dot(cost, broken);
        let mut moved = None;
        let mut small = false;
        let found = if flat { None } else { step(b, &g, &known, bounds.rows(&x, &known, &known.values)) };
        if let Some((p, push, whole)) = found {
            for (c, u) in cost.iter_mut().zip(&push) {
                *c = u.abs().max(0.5 * (*c + u.abs()));
            }
            // by how much less each condition is broken after the step, as the lines have it
            let then: Vec<f64> = known.values.iter().zip(&known.slopes).map(|(v, s)| v + dot(s, &p)).collect();
            let less: Vec<f64> = broken.iter().zip(bounds.broken(&then)).map(|(b, a)| b - a).collect();
            let along = dot(&g, &p);
            let gain = along.abs() + dot(&cost, &broken);
            if holds && whole && gain <= search.tolerance * size {
                return Ok(Minimum { x, value: y, calls });
            }
            // (as near as rounding shows it, or if the slope itself is lost in the rounding of the values)
            let lost = (0..n).all(|j| (round * p[j]).abs() * 6e-6 * x[j].abs().max(1e-3) <= 1e-13 * size);
            let near: f64 = if guessed { 1e-9 } else { 1e-12 };
            small = holds && whole && (gain <= near.max(search.tolerance) * size || (fresh && lost));
            let bend: f64 = b.chunks_exact(n).zip(&p).map(|(row, q)| q * dot(row, &p)).sum();
            let met: f64 = less.iter().filter(|l| **l > 0.0).sum();
            let lacks = along + 0.5 * bend - dot(&cost, &less);
            if lacks > 0.0 && met > 0.0 {
                cost.iter_mut().zip(&less).filter(|(_, l)| **l > 0.0).for_each(|(c, _)| *c += lacks / met);
            }
            let down = along - dot(&cost, &less);
            if down < 0.0 && (whole || met > 1e-6 * broken.iter().sum::<f64>()) {
                let now = total(y, &cost, &broken);
                let mut t = 1.0;
                for again in 0..60 {
                    if calls >= most {
                        return Err(gave_up(format!(
                            "the least value was not found in {calls} calls; the last was {y:e}, at {x:?}"
                        )));
                    }
                    let mut next = bounds.inside(&x, &p, t);
                    if next == x {
                        break;
                    }
                    if next.iter().any(|x| !x.is_finite()) {
                        return Err(gave_up("the function goes down without end"));
                    }
                    let (mut v, c) = f(&next, 0.0, None);
                    calls = c;
                    let mut values = bounds.values(&next);
                    let enough = now + 1e-4 * t * down;
                    let mut with = total(v, &cost, &bounds.broken(&values));
                    if again == 0 && whole && (with > enough || with.is_nan()) && values.iter().all(|v| v.is_finite()) {
                        // the conditions bend away from their lines: the step again, by how far they were off there
                        let off: Vec<f64> = values.iter().zip(&known.slopes).map(|(v, s)| v - dot(s, &p)).collect();
                        if let Solved::Yes(p, _) = quadratic::solve(b, &g, &bounds.rows(&x, &known, &off).0) {
                            // (no further than numbers go)
                            let mut bent = bounds.inside(&x, &p, 1.0);
                            if bent.iter().any(|x| !x.is_finite()) {
                                bent.clone_from(&next);
                            }
                            let (w, c) = f(&bent, 0.0, None);
                            calls = c;
                            let others = bounds.values(&bent);
                            let it = total(w, &cost, &bounds.broken(&others));
                            if it <= enough {
                                (next, v, values, with) = (bent, w, others, it);
                            }
                        }
                    }
                    if v == f64::NEG_INFINITY {
                        return Err(gave_up("the function goes down without end"));
                    }
                    if with <= enough && with < now {
                        let mut s = vec![0.0; n];
                        calls = f(&next, v, Some(&mut s)).1;
                        if s.iter().all(|s| s.is_finite()) {
                            moved = Some((next, v, values, s, push));
                            break;
                        }
                    }
                    let bend = with - now - down * t;
                    t *= if bend.is_finite() && bend > 0.0 { (-down * t / (2.0 * bend)).clamp(0.1, 0.5) } else { 0.1 };
                }
            }
        }
        let Some((next, v, values, s, push)) = moved else {
            if small {
                return Ok(Minimum { x, value: y, calls });
            }
            if !fresh {
                bowl = None;
                continue;
            }
            if x.iter().any(|x| x.abs() > 1e290) {
                return Err(gave_up("the function goes down without end"));
            }
            if !holds && entered < 10 {
                // no way leads to less of both: first to where the conditions hold
                entered += 1;
                x = bounds.meet(x)?;
                y = f(&x, 0.0, None).0;
                calls = f(&x, y, Some(&mut g)).1;
                let values = bounds.values(&x);
                if !y.is_finite() || g.iter().any(|g| !g.is_finite()) {
                    return Err(gave_up(format!("the function is {y} at {x:?}, where the conditions hold")));
                }
                known = bounds.known(&x, values);
                bowl = None;
                continue;
            }
            return Err(gave_up(format!(
                "no way down was found from {x:?}, where the function is {y:e}; it or a condition may have edges or jumps there"
            )));
        };
        let after = bounds.known(&next, values);
        // how the slope changes, with the conditions' by how hard they push
        let p: Vec<f64> = next.iter().zip(&x).map(|(a, b)| a - b).collect();
        let mut q: Vec<f64> = s.iter().zip(&g).map(|(a, b)| a - b).collect();
        for ((a, b), u) in after.slopes.iter().zip(&known.slopes).zip(&push).filter(|(_, u)| **u != 0.0) {
            q.iter_mut().zip(a.iter().zip(b)).for_each(|(q, (a, b))| *q -= u * (a - b));
        }
        let bend = dot(&p, &q);
        if fresh && bend > 1e-14 * long(&p) * long(&q) {
            *b = diagonal(n, dot(&q, &q) / bend);
        }
        let bp: Vec<f64> = b.chunks_exact(n).map(|row| dot(row, &p)).collect();
        let was = dot(&p, &bp);
        // (Powell: never less than a fifth of the bend that it had, so that it stays a bowl)
        if bend < 0.2 * was {
            let part = 0.8 * was / (was - bend);
            q.iter_mut().zip(&bp).for_each(|(q, b)| *q = part * *q + (1.0 - part) * b);
        }
        let bend = dot(&p, &q);
        if bend > 0.0 && was > 0.0 {
            for i in 0..n {
                for j in 0..n {
                    b[i * n + j] += q[i] * q[j] / bend - bp[i] * bp[j] / was;
                }
            }
        }
        if b.iter().any(|b| !b.is_finite()) {
            bowl = None;
        }
        level = if holds && (y - v).abs() <= search.tolerance * size { level + 1 } else { 0 };
        (x, y, g, known) = (next, v, s, after);
        // three steps on level ground are enough
        if level >= 3 && bounds.broken(&known.values).iter().zip(&bounds.play(&x, &known)).all(|(b, p)| b <= p) {
            return Ok(Minimum { x, value: y, calls });
        }
    }
}

fn diagonal(n: usize, by: f64) -> Vec<f64> {
    (0..n * n).map(|i| if i % (n + 1) == 0 { by } else { 0.0 }).collect()
}

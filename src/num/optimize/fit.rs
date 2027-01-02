//! The parameters for which a model comes nearest to measured values: the least sum of squares, within limits, with outliers counted fully, less or not at all.

use super::super::array::room;
use super::super::autodiff::{self, Dual};
use super::super::{linalg, Array, NumError};
use super::gave_up;

/// What [`fit`] does with values that are far from the curve.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Outliers {
    /// All values count fully, by the square of how far they are off. The best there is for values with ordinary noise; a single wild one can bend the curve.
    #[default]
    Count,
    /// Values that are off by more than this size count by how far they are off, not by its square (Huber's way), so that wild ones pull much less.
    Soften(f64),
    /// Values that are off by more than this size do not count at all, and ones near it count little (Tukey's way). It begins with the curve that [`Outliers::Soften`] finds.
    Ignore(f64),
}

/// How [`fit`] looks. What is left empty or 0 does not matter.
#[derive(Clone, Debug, PartialEq)]
pub struct Fitting {
    /// The least that each parameter may be; `-f64::INFINITY` for one without a limit, and empty for no limits at all.
    pub low: Vec<f64>,
    /// The most that each may be.
    pub high: Vec<f64>,
    /// How uncertain each measured value is (its standard deviation): a value with half the noise counts four times as much. Empty if all are alike.
    pub noise: Vec<f64>,
    /// Whether `noise` is known in the units of the values. If not, as at first, only how the values compare matters, and the size of the noise is taken from how well the model fits.
    pub noise_is_known: bool,
    /// What happens with values far from the curve. The size is in the units of the values (if `noise` is given, in multiples of it). 0 works it out from the spread of most of the values:
    /// what is beyond it is then beyond 1.345 standard deviations for [`Outliers::Soften`], and beyond 4.685 for [`Outliers::Ignore`], with which ordinary noise loses next to nothing.
    pub outliers: Outliers,
    /// It ends when the next step would be smaller than this part of the parameters' uncertainty (1e-8 at first).
    pub tolerance: f64,
    /// After so many calls of the model it gives up, with an error. 0, as at first, is 1,000 for each parameter and one more. (For [`fit`], a call is the whole curve.)
    pub most_calls: usize,
}

impl Default for Fitting {
    fn default() -> Fitting {
        Fitting {
            low: Vec::new(),
            high: Vec::new(),
            noise: Vec::new(),
            noise_is_known: false,
            outliers: Outliers::Count,
            tolerance: 1e-8,
            most_calls: 0,
        }
    }
}

/// What [`fit`] found.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Fit {
    /// The parameters.
    pub x: Vec<f64>,
    /// How uncertain each of them is: its standard deviation, if the model is right and the values' noise is random. 0 for a parameter that ended at one of its limits, as that is then what holds it;
    /// infinite for one that the values do not settle.
    pub errors: Vec<f64>,
    /// The squares of `errors` on the diagonal, and beside it how the parameters' uncertainties go together (the covariance).
    pub covariance: Array<f64>,
    /// How far each value is off: the measured one less the model's, over its noise if that is given.
    pub residuals: Vec<f64>,
    /// How much each value counted, from 0 to 1: below 1 only for outliers.
    pub weights: Vec<f64>,
    /// The sum of the squares of `residuals`, each by its weight.
    pub squares: f64,
    /// The size of the noise that `residuals` show (their standard deviation, with as many values less as there are free parameters). NaN if there are no more values than those.
    pub deviation: f64,
    /// How often the model was asked for all the values.
    pub calls: usize,
}

/// Finds the parameters for which a curve (or any model) comes nearest to measured values: `model(x, parameters)` is to be `y[i]` at `x[i]`. An `x` can be a number, or a pair or an array of them
/// for a model that depends on several. The search begins at `start`, and for a bent model it can matter where that is: take a rough guess of the right size.
///
/// The model is asked for each parameter a little to both sides to see how it changes, and never outside the limits; [`fit_exact`] needs neither.
///
/// ```
/// use brightkiln::num::{math, optimize::{fit, Fitting, Outliers}};
/// // a part that cools down: the temperature above the room's, and how quickly it falls
/// let model = |t: f64, p: &[f64]| p[0] * math::exp(-p[1] * t);
/// let times = [0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0];
/// let mut heat = [902.0, 548.0, 331.0, 200.0, 123.0, 73.0, 46.0];
/// let limits = Fitting { low: vec![0.0, 0.0], high: vec![1500.0, 1.0], ..Fitting::default() };
/// let cooling = fit(model, &times, &heat, &[500.0, 0.05], &limits)?;
/// assert!((cooling.x[0] - 902.3).abs() < 0.1 && (cooling.x[1] - 0.1001).abs() < 1e-4);
/// // (and how sure they are: 902.3 ± 1.0, and 0.1001 ± 0.0002)
/// assert!((cooling.errors[0] - 1.03).abs() < 0.01 && (cooling.errors[1] - 0.00021).abs() < 1e-5);
/// // one reading goes wrong
/// heat[3] = 700.0;
/// let ignoring = Fitting { outliers: Outliers::Ignore(0.0), ..limits };
/// let again = fit(model, &times, &heat, &[500.0, 0.05], &ignoring)?;
/// assert!(again.weights[3] == 0.0 && (again.x[0] - 902.1).abs() < 0.1);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn fit<X: Copy>(
    mut model: impl FnMut(X, &[f64]) -> f64,
    x: &[X],
    y: &[f64],
    start: &[f64],
    how: &Fitting,
) -> Result<Fit, NumError> {
    measured(x.len(), y)?;
    let off = |p: &[f64], out: &mut [f64]| {
        for ((out, &x), y) in out.iter_mut().zip(x).zip(y) {
            *out = y - model(x, p);
        }
    };
    least_squares(off, y.len(), start, how)
}

/// [`fit`] with exact slopes that work themselves out ([`autodiff`]), for a model written for [`Dual`]s or any [`Scalar`](autodiff::Scalar): fewer calls, and more digits.
///
/// ```
/// use brightkiln::num::{autodiff::Scalar, optimize::fit_exact};
/// let (x, y) = ([1.0, 2.0, 3.0, 4.0], [2.9, 4.2, 5.1, 6.0]);
/// let power = fit_exact(|x, p| p[0] * (p[1] * f64::ln(x)).exp(), &x, &y, &[1.0, 1.0], &Default::default())?;
/// assert!((power.x[0] - 2.906).abs() < 0.001 && (power.x[1] - 0.5205).abs() < 0.001);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn fit_exact<X: Copy>(
    mut model: impl FnMut(X, &[Dual<8>]) -> Dual<8>,
    x: &[X],
    y: &[f64],
    start: &[f64],
    how: &Fitting,
) -> Result<Fit, NumError> {
    measured(x.len(), y)?;
    let off = |p: &[Dual<8>], out: &mut [Dual<8>]| {
        for ((out, &x), &y) in out.iter_mut().zip(x).zip(y) {
            *out = -(model(x, p) - y);
        }
    };
    least_squares_exact(off, y.len(), start, how)
}

fn measured(x: usize, y: &[f64]) -> Result<(), NumError> {
    if x != y.len() {
        return Err(NumError::invalid(format!("{x} places with {} values", y.len())));
    }
    match y.iter().position(|y| !y.is_finite()) {
        Some(i) => Err(NumError::invalid(format!("value {i} is {}", y[i]))),
        None => Ok(()),
    }
}

/// Finds where the squares of `many` numbers have the least sum: `f` writes the numbers, which say how far something is off, for the unknowns it is given. It is what [`fit`] does, for what is not
/// a curve: placing a camera so that points land where they were seen, or joints so that a hand is where it should be.
///
/// ```
/// use brightkiln::num::{math, optimize::least_squares};
/// // an arm of two bars, 3 and 2 long: the angles that bring its end to (1, 4)
/// let arm = least_squares(|a, off| {
///     off[0] = 3.0 * math::cos(a[0]) + 2.0 * math::cos(a[0] + a[1]) - 1.0;
///     off[1] = 3.0 * math::sin(a[0]) + 2.0 * math::sin(a[0] + a[1]) - 4.0;
/// }, 2, &[0.5, 0.5], &Default::default())?;
/// assert!(arm.squares < 1e-20);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn least_squares(
    mut f: impl FnMut(&[f64], &mut [f64]),
    many: usize,
    start: &[f64],
    how: &Fitting,
) -> Result<Fit, NumError> {
    let n = start.len();
    let (low, high) = edges(n, &how.low, &how.high)?;
    let mut calls = 0;
    let mut sizes = Sizes::new((0..n).map(|j| start[j].clamp(low[j], high[j])));
    let at = |x: &[f64], y: &[f64], slopes: Option<&mut [f64]>| {
        sizes.see(x);
        let mut at = |x: &[f64]| -> Result<Vec<f64>, NumError> {
            calls += 1;
            let mut y = room(many)?;
            y.resize(many, 0.0);
            f(x, &mut y);
            Ok(y)
        };
        let Some(slopes) = slopes else { return Ok((at(x)?, calls)) };
        let largest = sizes.most();
        for j in 0..n {
            let mut found = true;
            (0..many).for_each(|i| slopes[i * n + j] = 0.0);
            let (mut size, mut by) = (sizes.now[j], 6e-6);
            while let Some(places) = around(x[j], size, by, low[j], high[j]) {
                let mut p = x.to_vec();
                let mut ask = |to: f64| {
                    p[j] = to;
                    at(&p)
                };
                let (a, b) = (ask(places.0)?, ask(places.1)?);
                found = true;
                for i in 0..many {
                    let s = slope(x[j], y[i], places, (a[i], b[i]));
                    found &= s.is_finite();
                    slopes[i * n + j] = s;
                }
                if !found && by == 6e-6 {
                    by = 1e-8;
                } else if a == y && b == y && size < largest {
                    // (an unknown that is 0 but for rounding says nothing about its size: further out)
                    size = (size * 1e4).clamp(1e-9 * largest, largest);
                } else {
                    break;
                }
            }
            if !found {
                return Err(gave_up(format!("the numbers are not finite around {x:?}")));
            }
        }
        Ok((Vec::new(), calls))
    };
    fitted(at, many, start, (&low, &high), how)
}

/// [`least_squares`] with exact slopes that work themselves out ([`autodiff`]), for a function written for [`Dual`]s or any [`Scalar`](autodiff::Scalar).
///
/// ```
/// use brightkiln::num::{autodiff::Scalar, optimize::least_squares_exact};
/// // the place whose distances to three others are nearest to what was measured
/// let (from, far) = ([[0.0f64, 0.0], [10.0, 0.0], [0.0, 10.0]], [5.1f64, 8.0, 6.7]);
/// let place = least_squares_exact(|p, off| {
///     for i in 0..3 {
///         off[i] = ((p[0] - from[i][0]).powi(2) + (p[1] - from[i][1]).powi(2)).sqrt() - far[i];
///     }
/// }, 3, &[5.0, 5.0], &Default::default())?;
/// assert!((place.x[0] - 3.1).abs() < 0.05 && (place.x[1] - 4.05).abs() < 0.05);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn least_squares_exact(
    f: impl FnMut(&[Dual<8>], &mut [Dual<8>]),
    many: usize,
    start: &[f64],
    how: &Fitting,
) -> Result<Fit, NumError> {
    let limits = edges(start.len(), &how.low, &how.high)?;
    fitted(together(exactly(f, many)), many, start, (&limits.0, &limits.1), how)
}

/// [`least_squares`] for a function that works out its slopes itself, as C's do: it writes the numbers, and how much each changes with each unknown, a row for each number.
pub(crate) fn least_squares_given(
    f: impl FnMut(&[f64], &mut [f64], &mut [f64]),
    many: usize,
    start: &[f64],
    how: &Fitting,
) -> Result<Fit, NumError> {
    let limits = edges(start.len(), &how.low, &how.high)?;
    fitted(together(given(f, many)), many, start, (&limits.0, &limits.1), how)
}

/// The numbers at a place, all their slopes, and how many calls it took.
type Both = (Vec<f64>, Vec<f64>, usize);

/// Asks a function for [`Dual`]s for both.
pub(super) fn exactly(
    mut f: impl FnMut(&[Dual<8>], &mut [Dual<8>]),
    many: usize,
) -> impl FnMut(&[f64]) -> Result<Both, NumError> {
    move |x| {
        let mut calls = 0;
        let counted = |p: &[Dual<8>], out: &mut [Dual<8>]| {
            calls += 1;
            f(p, out);
        };
        let (y, slopes) = autodiff::jacobian(counted, x, many)?;
        Ok((y, slopes.to_vec(), calls))
    }
}

/// Asks a function that works out its slopes itself.
pub(super) fn given(
    mut f: impl FnMut(&[f64], &mut [f64], &mut [f64]),
    many: usize,
) -> impl FnMut(&[f64]) -> Result<Both, NumError> {
    move |x| {
        let all = many.saturating_mul(x.len());
        let (mut y, mut slopes) = (room(many)?, room(all)?);
        y.resize(many, 0.0);
        slopes.resize(all, 0.0);
        f(x, &mut y, &mut slopes);
        Ok((y, slopes, 1))
    }
}

/// The way to ask a function that gives both at once: the slopes are mostly asked for right after the numbers, so they are kept.
pub(super) fn together(mut ask: impl FnMut(&[f64]) -> Result<Both, NumError>) -> impl At {
    let mut calls = 0;
    let mut last: Option<(Vec<f64>, Vec<f64>)> = None;
    move |x: &[f64], _: &[f64], slopes: Option<&mut [f64]>| {
        let mut both = || {
            let (y, slopes, more) = ask(x)?;
            calls += more;
            Ok::<_, NumError>((y, slopes))
        };
        let Some(slopes) = slopes else {
            let (y, s) = both()?;
            last = Some((x.to_vec(), s));
            return Ok((y, calls));
        };
        let all = match last.take() {
            Some((p, s)) if p == x => s,
            _ => both()?.1,
        };
        slopes.copy_from_slice(&all);
        if slopes.iter().any(|s| !s.is_finite()) {
            return Err(gave_up(format!("the slopes are not finite at {x:?}")));
        }
        Ok((Vec::new(), calls))
    }
}

/// The limits of each of `n` unknowns, checked.
pub(super) fn edges(n: usize, low: &[f64], high: &[f64]) -> Result<(Vec<f64>, Vec<f64>), NumError> {
    let all = |given: &[f64], none: f64, which: &str| match given.len() {
        0 => Ok(vec![none; n]),
        many if many == n => Ok(given.to_vec()),
        many => Err(NumError::invalid(format!("{many} {which} limits for {n} unknowns"))),
    };
    let (low, high) = (all(low, f64::NEG_INFINITY, "low")?, all(high, f64::INFINITY, "high")?);
    for (i, (l, h)) in low.iter().zip(&high).enumerate() {
        if l > h {
            return Err(NumError::invalid(format!("unknown {i} is to be at least {l} and at most {h}")));
        }
        if l.is_nan() || h.is_nan() || *l == f64::INFINITY || *h == f64::NEG_INFINITY {
            return Err(NumError::invalid(format!("the limits of unknown {i} are {l} and {h}")));
        }
    }
    Ok((low, high))
}

/// How large each unknown is usually, for one that is near 0 at the moment: what it has been, but no more than 1 or what it was at the start, as a search can go far out on its way.
pub(super) struct Sizes {
    pub now: Vec<f64>,
    most: Vec<f64>,
}

impl Sizes {
    pub fn new(start: impl Iterator<Item = f64>) -> Sizes {
        let now: Vec<f64> = start.map(f64::abs).collect();
        Sizes { most: now.iter().map(|x| x.max(1.0)).collect(), now }
    }

    pub fn see(&mut self, x: &[f64]) {
        for ((now, most), x) in self.now.iter_mut().zip(&self.most).zip(x) {
            *now = x.abs().max(now.min(*most));
        }
    }

    pub fn most(&self) -> f64 {
        self.now.iter().fold(1e-3, |m, s| m.max(*s))
    }
}

/// Two places near `x` within its limits, to see how a function changes: one on each side, or both on one side at a limit. `None` if the limits leave no room.
/// `size` is from [`Sizes`].
pub(super) fn around(x: f64, size: f64, by: f64, low: f64, high: f64) -> Option<(f64, f64)> {
    let by = by * if size == 0.0 { 1e-3 } else { x.abs().max(1e-3 * size) };
    let (down, up) = (x - by, x + by);
    if down >= low && up <= high {
        return Some((down, up));
    }
    let places = if high - x >= x - low {
        let by = by.min((high - x) * 0.5);
        (x + by, (x + 2.0 * by).min(high))
    } else {
        let by = by.min((x - low) * 0.5);
        (x - by, (x - 2.0 * by).max(low))
    };
    (places.0 != x && places.1 != places.0).then_some(places)
}

/// The slope at `x`, of the parabola through the values there and at both places.
pub(super) fn slope(x: f64, y: f64, at: (f64, f64), values: (f64, f64)) -> f64 {
    let (a, b) = (at.0 - x, at.1 - x);
    if a == -b {
        return (values.1 - values.0) / (b - a);
    }
    let (s, t) = ((values.0 - y) / a, (values.1 - y) / b);
    s + (s - t) * (a / (b - a))
}

/// How much a number that is off by some size counts.
#[derive(Clone, Copy)]
enum Loss {
    Square,
    Huber(f64),
    Tukey(f64),
}

impl Loss {
    /// What it adds to the sum, and its weight beside a number that counts fully.
    fn of(self, r: f64) -> (f64, f64) {
        let far = r.abs();
        match self {
            Loss::Huber(size) if far > size => (size * (2.0 * far - size), size / far),
            Loss::Tukey(size) if far >= size => (size * size / 3.0, 0.0),
            Loss::Tukey(size) => {
                let u = (r / size) * (r / size);
                // 1 - (1 - u)³, without loss for a small u
                (size * size / 3.0 * (u * (3.0 - u * (3.0 - u))), (1.0 - u) * (1.0 - u))
            }
            _ => (r * r, 1.0),
        }
    }

    /// How much the pull of a number changes with it.
    fn bend(self, r: f64) -> f64 {
        match self {
            Loss::Huber(size) if r.abs() > size => 0.0,
            Loss::Tukey(size) if r.abs() >= size => 0.0,
            Loss::Tukey(size) => {
                let u = (r / size) * (r / size);
                (1.0 - u) * (1.0 - 5.0 * u)
            }
            _ => 1.0,
        }
    }
}

/// The numbers at a place and how many calls there were; or, if it is given room for them, the slopes there, where the numbers are known.
pub(super) trait At: FnMut(&[f64], &[f64], Option<&mut [f64]>) -> Result<(Vec<f64>, usize), NumError> {}
impl<F: FnMut(&[f64], &[f64], Option<&mut [f64]>) -> Result<(Vec<f64>, usize), NumError>> At for F {}

/// Where the search is.
#[derive(Clone)]
struct Place {
    x: Vec<f64>,
    /// The numbers, over their noise.
    r: Vec<f64>,
    calls: usize,
}

fn fitted(
    mut at: impl At,
    many: usize,
    start: &[f64],
    (low, high): (&[f64], &[f64]),
    how: &Fitting,
) -> Result<Fit, NumError> {
    let n = start.len();
    if n == 0 || start.iter().any(|x| !x.is_finite()) || !(0.0..1.0).contains(&how.tolerance) {
        return Err(NumError::invalid(format!("a search from {start:?} to within {}", how.tolerance)));
    }
    if many < n {
        return Err(NumError::invalid(format!("{many} values cannot settle {n} unknowns")));
    }
    if !(how.noise.is_empty() || how.noise.len() == many) {
        return Err(NumError::invalid(format!("the noise of {} values for {many}", how.noise.len())));
    }
    if let Some(i) = how.noise.iter().position(|s| !(s.is_normal() && *s > 0.0)) {
        return Err(NumError::invalid(format!("the noise of value {i} is {}", how.noise[i])));
    }
    // (the squares of the slopes, and what is worked out from them)
    drop(room::<f64>(n.saturating_mul(n).saturating_mul(4))?);
    let most = if how.most_calls == 0 { n.saturating_add(1).saturating_mul(1000) } else { how.most_calls };
    let mut at = |x: &[f64], y: &[f64], slopes: Option<&mut [f64]>| {
        let Some(slopes) = slopes else {
            let (mut y, calls) = at(x, y, None)?;
            y.iter_mut().zip(&how.noise).for_each(|(y, s)| *y /= s);
            return Ok((y, calls));
        };
        // (differences are of the numbers as they were)
        let was: Vec<f64> =
            if how.noise.is_empty() { Vec::new() } else { y.iter().zip(&how.noise).map(|(y, s)| y * s).collect() };
        let done = at(x, if was.is_empty() { y } else { &was }, Some(slopes))?;
        for (row, s) in slopes.chunks_exact_mut(n).zip(&how.noise) {
            row.iter_mut().for_each(|x| *x /= s);
        }
        Ok(done)
    };
    let x: Vec<f64> = (0..n).map(|j| start[j].clamp(low[j], high[j])).collect();
    let (r, calls) = at(&x, &[], None)?;
    if let Some(i) = r.iter().position(|r| !r.is_finite()) {
        return Err(NumError::invalid(format!("number {i} is {} at the start, {x:?}", r[i])));
    }
    let begin = Place { x, r, calls };
    let ends = Ends { low, high, tolerance: how.tolerance, most };
    // A long first step can land where a parameter has no effect at all, and no way leads back: then again with shorter ones.
    let size = |f: &Found| total(&f.0.r, Loss::Square);
    let whole = |f: &Found| !f.2.contains(&true);
    let mut first = lower(&mut at, begin.clone(), Loss::Square, &ends, 1e-3);
    for held in [1.0, 1e3] {
        if first.as_ref().is_ok_and(whole) {
            break;
        }
        let used = first.as_ref().map_or(begin.calls, |f| f.0.calls);
        let again = lower(&mut at, Place { calls: used, ..begin.clone() }, Loss::Square, &ends, held);
        if let Ok(found) = again {
            if first.as_ref().map_or(true, |f| whole(&found) || size(&found) < size(f)) {
                first = Ok(found);
            }
        }
    }
    let (mut place, slopes, lost) = first?;
    let loss = match how.outliers {
        Outliers::Count => return report((place, slopes, lost), Loss::Square, &ends, how),
        Outliers::Soften(size) | Outliers::Ignore(size) if !(size >= 0.0 && size.is_finite()) => {
            return Err(NumError::invalid(format!("outliers beyond a size of {size}")));
        }
        Outliers::Soften(size) if size > 0.0 => Loss::Huber(size),
        Outliers::Ignore(size) if size > 0.0 => {
            place = lower(&mut at, place, Loss::Huber(size), &ends, 1e-3)?.0;
            Loss::Tukey(size)
        }
        which => {
            // the size of ordinary noise, from the middle one of the numbers, and the curve with outliers softened by it, in turn
            let mut size = spread(&place.r, n);
            for _ in 0..50 {
                if size == 0.0 {
                    break;
                }
                place = lower(&mut at, place, Loss::Huber(1.345 * size), &ends, 1e-3)?.0;
                let next = spread(&place.r, n);
                let same = (next - size).abs() <= 1e-6 * size;
                size = next;
                if same {
                    break;
                }
            }
            match which {
                _ if size == 0.0 => Loss::Square,
                Outliers::Ignore(_) => Loss::Tukey(4.685 * size),
                _ => Loss::Huber(1.345 * size),
            }
        }
    };
    let (place, slopes, lost) = lower(&mut at, place, loss, &ends, 1e-3)?;
    report((place, slopes, lost), loss, &ends, how)
}

/// The standard deviation of ordinary noise, from the middle one of the numbers by size. (As many as there are unknowns can be 0 whatever the noise is, so those do not count.)
fn spread(r: &[f64], n: usize) -> f64 {
    let mut sizes: Vec<f64> = r.iter().map(|r| r.abs()).collect();
    sizes.sort_by(f64::total_cmp);
    let most = sizes[sizes.len() - 1];
    let rest = &sizes[n.min(sizes.len() - 1)..];
    // (if most fit exactly, all but rounding is beyond it)
    (1.4826 * rest[rest.len() / 2]).max(1e-9 * most)
}

struct Ends<'a> {
    low: &'a [f64],
    high: &'a [f64],
    tolerance: f64,
    most: usize,
}

impl Ends<'_> {
    /// Whether it is at none of its limits.
    fn is_free(&self, j: usize, x: f64) -> bool {
        x > self.low[j] && x < self.high[j]
    }
}

/// A place, the slopes there, and which unknowns have lost their effect.
type Found = (Place, Vec<f64>, Vec<bool>);

fn total(r: &[f64], loss: Loss) -> f64 {
    r.iter().map(|&r| loss.of(r).0).sum()
}

/// The search: Levenberg and Marquardt's, each step the best one within the limits. Gives the place and the slopes there.
/// `held` is how much steps are held back at first.
fn lower(at: &mut impl At, mut place: Place, loss: Loss, ends: &Ends, mut held: f64) -> Result<Found, NumError> {
    let (n, many) = (place.x.len(), place.r.len());
    let mut now = total(&place.r, loss);
    let mut longest = vec![0.0f64; n];
    let mut slopes = room(n * many)?;
    slopes.resize(n * many, 0.0);
    // the size of the last step that was too small for its effect to show
    let mut before = f64::INFINITY;
    // the sum when it ceased to show anything but rounding
    let mut blind: Option<f64> = None;
    // which unknowns have gone to where they have no effect any more
    let done = |place: Place, slopes: Vec<f64>, longest: &[f64]| {
        let most = |j: usize| slopes.iter().skip(j).step_by(n).fold(0.0f64, |m, s| m.max(s.abs()));
        let lost = (0..n).map(|j| most(j) <= 1e-8 * longest[j] / (many as f64).sqrt() && ends.is_free(j, place.x[j]));
        let lost = lost.collect();
        (place, slopes, lost)
    };
    let out = |place: &Place| {
        Err(gave_up(format!("the nearest fit was not found in {} calls; the last was {:?}", place.calls, place.x)))
    };
    loop {
        if place.calls >= ends.most {
            return out(&place);
        }
        place.calls = at(&place.x, &place.r, Some(&mut slopes))?.1;
        let (rest, scale) = triangle(&slopes, &place.r, loss)?;
        longest.iter_mut().zip(&scale).for_each(|(l, s)| *l = l.max(*s));
        let limits: Vec<(f64, f64)> =
            (0..n).map(|j| ((ends.low[j] - place.x[j]) * scale[j], (ends.high[j] - place.x[j]) * scale[j])).collect();
        let hold = |held: f64| (0..n).map(|j| held * longest[j].max(f64::MIN_POSITIVE) / scale[j]).collect::<Vec<_>>();
        let step = |held: f64| step(&rest, n, if held > 0.0 { Some(hold(held)) } else { None }, &limits);
        let to = |p: &[f64]| -> Vec<f64> {
            (0..n).map(|j| (place.x[j] + p[j] / scale[j]).clamp(ends.low[j], ends.high[j])).collect()
        };
        let small = |next: &[f64]| next.iter().zip(&place.x).all(|(a, b)| (a - b).abs() <= 1e-15 * b.abs());
        // the whole step, and what it would take off the sum
        let (whole, cut) = step(0.0)?;
        let next = to(&whole);
        let noise = now / many.saturating_sub(n).max(1) as f64;
        let out_of_reach = |x: &[f64]| x.iter().any(|x| !x.is_finite());
        if small(&next) {
            return Ok(done(place, slopes, &longest));
        }
        // (the sum itself shows a change only to about 8 digits of the parameters, so the last steps go by the slopes alone)
        if cut <= 1e-13 * now || blind.is_some() {
            let size = cut.sqrt();
            let last = size <= ends.tolerance * noise.sqrt();
            if size > 0.9 * before || out_of_reach(&next) {
                return Ok(done(place, slopes, &longest));
            }
            let (r, calls) = at(&next, &[], None)?;
            place.calls = calls;
            let then = total(&r, loss);
            let more = then > blind.map_or(now * (1.0 + 1e-12), |b| b * 1.003);
            if more || then.is_nan() {
                return Ok(done(place, slopes, &longest));
            }
            before = size;
            (place, now) = (Place { x: next, r, calls }, then);
            if last {
                place.calls = at(&place.x, &place.r, Some(&mut slopes))?.1;
                return Ok(done(place, slopes, &longest));
            }
            continue;
        }
        // (a fit that leaves next to nothing leaves only rounding, which the sum shows before the parameters are at their last digits)
        let near = to(&whole).iter().zip(&place.x).all(|(a, b)| (a - b).abs() <= 1e-7 * b.abs());
        let mut harder = 2.0;
        loop {
            if place.calls >= ends.most {
                return out(&place);
            }
            let (p, cut) = step(held)?;
            let next = to(&p);
            if next == place.x || held > 1e40 {
                // rounding is in the way of anything nearer
                if cut <= 1e-9 * now || near {
                    blind = Some(now);
                    break;
                }
                return Err(gave_up(format!("no nearer fit was found from {:?}, though the slopes lead on", place.x)));
            }
            if out_of_reach(&next) {
                held = (held * harder).max(1e-6);
                harder *= 2.0;
                continue;
            }
            let (r, calls) = at(&next, &[], None)?;
            place.calls = calls;
            let then = total(&r, loss);
            if then < now {
                let gain = (now - then) / cut;
                if gain > 0.75 {
                    held = if held < 1e-9 { 0.0 } else { held * 0.1 };
                } else if gain < 0.25 {
                    held = (held * 2.0).max(1e-6);
                }
                (place, now) = (Place { x: next, r, calls }, then);
                break;
            }
            held = (held * harder).max(1e-6);
            harder *= 2.0;
        }
        if now == 0.0 {
            place.calls = at(&place.x, &place.r, Some(&mut slopes))?.1;
            return Ok(done(place, slopes, &longest));
        }
    }
}

/// The place nearest to `start` where `at`'s numbers have the least sum of squares.
pub(super) fn nearest(mut at: impl At, start: &[f64], low: &[f64], high: &[f64]) -> Result<Vec<f64>, NumError> {
    let ends = Ends { low, high, tolerance: 1e-8, most: 1000 };
    let (r, calls) = at(start, &[], None)?;
    Ok(lower(&mut at, Place { x: start.to_vec(), r, calls }, Loss::Square, &ends, 1e-3)?.0.x)
}

/// Slopes and numbers, by their weights, turned (Householder) into as many rows as columns, which have the same sums of squares; each column of the slopes at length 1, and how long it was.
/// The last column is of the numbers.
fn triangle(slopes: &[f64], r: &[f64], loss: Loss) -> Result<(Vec<f64>, Vec<f64>), NumError> {
    let (m, n) = (r.len(), slopes.len() / r.len());
    let wide = n + 1;
    // by columns
    let mut a = room(m * wide)?;
    let weights: Vec<f64> = r.iter().map(|&r| loss.of(r).1.sqrt()).collect();
    let mut scale = Vec::with_capacity(n);
    for j in 0..n {
        let from = a.len();
        a.extend(weights.iter().zip(slopes[j..].iter().step_by(n)).map(|(w, s)| w * s));
        let long = long(&a[from..]);
        let long = if long > 0.0 && long.is_finite() { long } else { 1.0 };
        a[from..].iter_mut().for_each(|x| *x /= long);
        scale.push(long);
    }
    a.extend(weights.iter().zip(r).map(|(w, r)| w * r));
    let mut out = vec![0.0; wide * wide];
    for j in 0..wide.min(m) {
        let (done, rest) = a.split_at_mut((j + 1) * m);
        let v = &mut done[j * m + j..];
        let size = long(v);
        let size = if v[0] > 0.0 { -size } else { size };
        if size != 0.0 {
            let top = v[0] - size;
            v.iter_mut().skip(1).for_each(|x| *x /= top);
            v[0] = 1.0;
            let twice = -top / size;
            for c in rest.chunks_exact_mut(m) {
                let by = twice * v.iter().zip(&c[j..]).map(|(v, c)| v * c).sum::<f64>();
                c[j..].iter_mut().zip(&*v).for_each(|(c, v)| *c -= by * v);
            }
        }
        out[j * wide + j] = size;
        (j + 1..wide).for_each(|k| out[j * wide + k] = rest[(k - j - 1) * m + j]);
    }
    Ok((out, scale))
}

/// The length of a list of numbers of any size.
fn long(v: &[f64]) -> f64 {
    let most = v.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if most == 0.0 || !most.is_finite() {
        return most;
    }
    if (1e-140..1e140).contains(&most) {
        return v.iter().map(|x| x * x).sum::<f64>().sqrt();
    }
    most * v.iter().map(|x| (x / most) * (x / most)).sum::<f64>().sqrt()
}

/// The step within `limits` that leaves the least, and by how much less it is than now. `rest` is from [`triangle`]; `hold` adds its squares for each unknown.
///
/// Some unknowns are held at a limit, and the others are free: one that would go beyond a limit is stopped there, and one that is pulled back from its limit is let go, until neither happens.
fn step(rest: &[f64], n: usize, hold: Option<Vec<f64>>, limits: &[(f64, f64)]) -> Result<(Vec<f64>, f64), NumError> {
    let wide = n + 1;
    // what is left in each row with a step, and what each unknown would gain by going up
    let left = |p: &[f64]| -> Vec<f64> {
        rest.chunks_exact(wide).map(|row| row[n] + row[..n].iter().zip(p).map(|(a, p)| a * p).sum::<f64>()).collect()
    };
    let pull = |p: &[f64]| -> Vec<f64> {
        let left = left(p);
        (0..n)
            .map(|j| {
                let from_rest: f64 = (0..wide).map(|i| rest[i * wide + j] * left[i]).sum();
                -from_rest - hold.as_ref().map_or(0.0, |h| h[j] * h[j] * p[j])
            })
            .collect()
    };
    let mut p = vec![0.0; n];
    let first = pull(&p);
    let mut free: Vec<bool> =
        (0..n).map(|j| !(limits[j].0 >= 0.0 && first[j] <= 0.0 || limits[j].1 <= 0.0 && first[j] >= 0.0)).collect();
    let mut let_go = vec![0u8; n];
    for _ in 0..10 * n + 10 {
        let which: Vec<usize> = (0..n).filter(|&j| free[j]).collect();
        if !which.is_empty() {
            let more = if hold.is_some() { which.len() } else { 0 };
            let a = Array::from_fn(&[wide + more, which.len()], |at| match (at[0], which[at[1]]) {
                (i, j) if i < wide => rest[i * wide + j],
                (i, j) if which[i - wide] == j => hold.as_ref().map_or(0.0, |h| h[j]),
                _ => 0.0,
            })?;
            let fixed: Vec<f64> = (0..n).map(|j| if free[j] { 0.0 } else { p[j] }).collect();
            let b = left(&fixed);
            let b = Array::from_fn(&[wide + more], |at| if at[0] < wide { -b[at[0]] } else { 0.0 })?;
            let q = linalg::lstsq(&a, &b, None)?.x.to_vec();
            // as far towards it as the limits allow
            let (mut t, mut at_limit) = (1.0, None);
            for (&j, &q) in which.iter().zip(&q) {
                let end = if q < limits[j].0 { limits[j].0 } else { limits[j].1 };
                if q < limits[j].0 || q > limits[j].1 {
                    let far = ((end - p[j]) / (q - p[j])).max(0.0);
                    if far < t || at_limit.is_none() {
                        (t, at_limit) = (far.min(t), Some((j, end)));
                    }
                }
            }
            for (&j, &q) in which.iter().zip(&q) {
                p[j] = if t == 1.0 { q } else { p[j] + t * (q - p[j]) }.clamp(limits[j].0, limits[j].1);
            }
            if let Some((j, end)) = at_limit {
                (p[j], free[j]) = (end, false);
                continue;
            }
        }
        // the one that is pulled most from its limit
        let pulls = pull(&p);
        let off = long(&left(&p));
        let next = (0..n)
            .filter(|&j| !free[j] && let_go[j] < 3 && limits[j].0 < limits[j].1)
            .filter(|&j| {
                (p[j] <= limits[j].0 && pulls[j] > 1e-13 * off) || (p[j] >= limits[j].1 && pulls[j] < -1e-13 * off)
            })
            .max_by(|&a, &b| pulls[a].abs().total_cmp(&pulls[b].abs()));
        let Some(j) = next else { break };
        free[j] = true;
        let_go[j] += 1;
    }
    // what it takes off: -(2 b·Ap + |Ap|²), which loses nothing if it is small
    let all = left(&vec![0.0; n]);
    let cut: f64 = rest
        .chunks_exact(wide)
        .zip(&all)
        .map(|(row, b)| {
            let a: f64 = row[..n].iter().zip(&p).map(|(a, p)| a * p).sum();
            -a * (2.0 * b + a)
        })
        .sum();
    Ok((p, cut.max(0.0)))
}

/// What the numbers and the slopes at the place found tell.
fn report((place, slopes, lost): Found, loss: Loss, ends: &Ends, how: &Fitting) -> Result<Fit, NumError> {
    let Place { x, r, calls } = place;
    let (n, many) = (x.len(), r.len());
    let free: Vec<usize> = (0..n).filter(|&j| ends.is_free(j, x[j])).collect();
    let weights: Vec<f64> = r.iter().map(|&r| loss.of(r).1).collect();
    let squares: f64 = r.iter().zip(&weights).map(|(r, w)| r * r * w).sum();
    let more = (many - free.len()) as f64;
    let part = |f: &dyn Fn(f64) -> f64| r.iter().map(|&r| f(r)).sum::<f64>() / many as f64;
    // (Huber's estimate: with all weights 1 it is the plain one)
    let counted = part(&|r| loss.of(r).1);
    let bend = part(&|r| loss.bend(r));
    let pulls = part(&|r| (r * loss.of(r).1) * (r * loss.of(r).1)) * many as f64 / more;
    let deviation = if more > 0.0 && bend > 0.0 { (pulls / bend).sqrt() } else { f64::NAN };
    let noise = if bend > 0.0 && (how.noise_is_known || more > 0.0) {
        (if how.noise_is_known { 1.0 } else { deviation * deviation }) * (counted / bend)
    } else {
        f64::INFINITY
    };
    let mut covariance = vec![0.0; n * n];
    if !free.is_empty() {
        let (rest, scale) = triangle(&slopes, &r, loss)?;
        let wide = n + 1;
        let a = Array::from_fn(&[wide, free.len()], |at| rest[at[0] * wide + free[at[1]]])?;
        let svd = linalg::svd(&a, false)?;
        let (s, v) = (svd.s.to_vec(), svd.vt.to_vec());
        let k = free.len();
        let cut = s[0] * f64::EPSILON * many.max(n) as f64;
        // a direction that changes nothing: what has a part in it is not settled
        let loose =
            |a: usize| s.iter().enumerate().any(|(i, &s)| s <= cut && v[i * k + a].abs() > 1e-8) || lost[free[a]];
        for a in 0..k {
            for b in 0..k {
                let sum: f64 =
                    (0..k).filter(|&i| s[i] > cut).map(|i| (v[i * k + a] / s[i]) * (v[i * k + b] / s[i])).sum();
                covariance[free[a] * n + free[b]] = match (loose(a), loose(b)) {
                    (true, _) if a == b => f64::INFINITY,
                    (true, _) | (_, true) => f64::NAN,
                    _ if noise == f64::INFINITY => {
                        if a == b {
                            noise
                        } else {
                            f64::NAN
                        }
                    }
                    _ => sum * noise / scale[free[a]] / scale[free[b]],
                };
            }
        }
    }
    // (beyond what numbers hold)
    (0..n)
        .map(|j| j * n + j)
        .filter(|&d| covariance[d].is_nan())
        .collect::<Vec<_>>()
        .into_iter()
        .for_each(|d| covariance[d] = f64::INFINITY);
    let errors = (0..n).map(|j| covariance[j * n + j].sqrt()).collect();
    let covariance = Array::new(&[n, n], covariance)?;
    Ok(Fit { x, errors, covariance, residuals: r, weights, squares, deviation, calls })
}

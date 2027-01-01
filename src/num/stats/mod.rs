//! Statistics: what many numbers have in common, and what can be said from a sample (since 0.39).
//!
//! - [`Array::median`], [`Array::quantile`], [`describe`], [`histogram`]: summaries. (The mean, the variance and the like are with [`Array`].)
//! - [`pearson`], [`spearman`], [`covariance`], [`correlations`]: how numbers go together. [`linear_fit`], [`regression`]: a line, or a sum of several things, through them.
//! - [`Distribution`]: ten distributions, with their densities, chances and quantiles.
//! - [`t_test`] and the other tests: could a difference be chance alone?
//! - [`Running`], [`RunningQuantiles`]: numbers that come one at a time, and are not kept.
//!
//! ```
//! use brightkiln::num::{stats::{self, Side}, Array};
//!
//! let before = Array::from(vec![12.1, 11.4, 13.0, 12.7, 11.9, 12.4]);
//! let after = Array::from(vec![11.2, 11.0, 12.1, 11.9, 11.5, 11.3]);
//! let test = stats::t_test_pairs(&before, &after, Side::Both)?;
//! assert!(test.p < 0.01); // so large a difference is chance less than once in a hundred times
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! What a test or a correlation is given are arrays of any shape, whose elements are taken in order. NaN in them makes the results NaN.
//! Every function is checked against exact values or against SciPy and the datasets of the American standards institute (NIST).

mod compare;
mod distribution;
mod kolmogorov;
mod regression;
mod running;

pub use compare::{
    anova, chi_squared_table, chi_squared_test, mann_whitney, mean_interval, t_test, t_test_pairs, t_test_two,
    wilcoxon, Side, TableTest, Test,
};
pub use distribution::Distribution;
pub(crate) use distribution::Kind;
pub use kolmogorov::{ks_test, ks_test_two};
pub use regression::{
    correlations, covariance, linear_fit, pearson, regression, spearman, Correlation, LinearFit, Regression,
};
pub use running::{Running, RunningQuantiles};

use super::array::{axis_of, room};
use super::element::{pairwise, Real};
use super::math::{cbrt, log2};
use super::{Array, NumError};

/// The elements as `f64`, in order; an error if there are fewer than `least`.
fn values<T: Real>(a: &Array<T>, least: usize) -> Result<Vec<f64>, NumError> {
    if a.len() < least {
        return Err(NumError::invalid(format!("{} numbers, where {least} are needed", a.len())));
    }
    let mut v = room(a.len())?;
    v.extend(a.iter().map(T::to_f64));
    Ok(v)
}

fn mean(v: &[f64]) -> f64 {
    pairwise(v.len(), &|i| v[i]) / v.len() as f64
}

/// The mean, and the sum of the squared distances from it.
fn spread(v: &[f64]) -> (f64, f64) {
    let m = mean(v);
    let square = pairwise(v.len(), &|i| (v[i] - m) * (v[i] - m));
    let off = pairwise(v.len(), &|i| v[i] - m);
    // (what the mean lost to rounding goes back to it, so that numbers near one another keep their digits)
    let n = v.len() as f64;
    (m + off / n, square - off * off / n)
}

/// Sorts numbers, NaN last.
fn sort(v: &mut [f64]) {
    v.sort_unstable_by(|a, b| a.order(*b));
}

/// The quantile `q` of numbers in order: between two of them, in proportion.
fn between(sorted: &[f64], q: f64) -> f64 {
    if sorted.last().is_none_or(|x| x.is_nan()) {
        return f64::NAN;
    }
    let at = (sorted.len() - 1) as f64 * q;
    let i = (at as usize).min(sorted.len() - 1);
    let (a, b) = (sorted[i], sorted[(i + 1).min(sorted.len() - 1)]);
    let t = at - i as f64;
    if a == b || t == 0.0 {
        a
    } else if t < 0.5 {
        a + (b - a) * t
    } else {
        b - (b - a) * (1.0 - t)
    }
}

fn check_part(q: f64) -> Result<(), NumError> {
    if (0.0..=1.0).contains(&q) {
        Ok(())
    } else {
        Err(NumError::invalid(format!("a quantile is from 0 to 1, not {q}")))
    }
}

impl<T: Real> Array<T> {
    /// The number that the part `q` of the elements, from 0 to 1, is under: 0.5 is the median, 0.25 the first quartile. Between two elements it is taken in
    /// proportion, as NumPy does. NaN if an element is; an error for no elements.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec![4, 1, 3, 2]);
    /// assert_eq!((a.quantile(0.0)?, a.quantile(0.5)?, a.quantile(0.9)?), (1.0, 2.5, 3.7));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn quantile(&self, q: f64) -> Result<f64, NumError> {
        check_part(q)?;
        let mut v = values(self, 1)?;
        sort(&mut v);
        Ok(between(&v, q))
    }

    /// The [`quantile`](Array::quantile) of each line along an axis.
    pub fn quantile_axis(&self, q: f64, axis: isize) -> Result<Array<f64>, NumError> {
        check_part(q)?;
        if self.shape()[axis_of(axis, self.ndim())?] == 0 {
            return Err(NumError::invalid("a quantile of no elements"));
        }
        let mut v = Vec::new();
        Ok(self
            .each_line(axis, |l| {
                v.clear();
                v.extend(l.iter().map(T::to_f64));
                sort(&mut v);
                between(&v, q)
            })?
            .1)
    }

    /// The number in the middle: as many elements are under it as over it.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// assert_eq!(Array::from(vec![1.0, 100.0, 2.0]).median()?, 2.0);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn median(&self) -> Result<f64, NumError> {
        self.quantile(0.5)
    }

    /// The median of each line along an axis.
    pub fn median_axis(&self, axis: isize) -> Result<Array<f64>, NumError> {
        self.quantile_axis(0.5, axis)
    }
}

/// What [`describe`] tells.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Summary {
    /// How many numbers there are.
    pub count: usize,
    /// Their mean.
    pub mean: f64,
    /// The standard deviation of what they are a sample of (`count - 1` is divided by); NaN for one number.
    pub std: f64,
    /// The smallest.
    pub min: f64,
    /// A quarter of them is under this.
    pub quarter: f64,
    /// Half of them.
    pub median: f64,
    /// Three quarters.
    pub three_quarters: f64,
    /// The largest.
    pub max: f64,
    /// How much further they reach to the right of the mean than to the left: 0 for a normal distribution. NaN if they are all the same.
    pub skew: f64,
    /// How much of the spread comes from few numbers far out: 0 for a normal distribution, more for longer tails.
    pub kurtosis: f64,
}

/// A summary of an array's elements.
///
/// ```
/// use brightkiln::num::{stats, Array};
/// let s = stats::describe(&Array::from(vec![1, 2, 3, 4, 100]))?;
/// assert_eq!((s.count, s.mean, s.median, s.max), (5, 22.0, 3.0, 100.0));
/// assert!(s.skew > 1.0);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn describe<T: Real>(a: &Array<T>) -> Result<Summary, NumError> {
    let mut v = values(a, 1)?;
    let n = v.len() as f64;
    let (mean, square) = spread(&v);
    // (products and not `powi`, which is the system's `pow` on Windows, with other last digits)
    let off = |i: usize| (v[i] - mean, (v[i] - mean) * (v[i] - mean));
    let cubes = || pairwise(v.len(), &|i| off(i).0 * off(i).1) / n;
    let fourths = || pairwise(v.len(), &|i| off(i).1 * off(i).1) / n;
    let var = square / n;
    let same = square <= 0.0 || square.is_nan();
    let skew = if same { f64::NAN } else { cubes() / (var * var.sqrt()) };
    let kurtosis = if same { f64::NAN } else { fourths() / (var * var) - 3.0 };
    sort(&mut v);
    let at = |q| between(&v, q);
    Ok(Summary {
        count: v.len(),
        mean,
        std: if v.len() > 1 { (square.max(0.0) / (n - 1.0)).sqrt() } else { f64::NAN },
        min: at(0.0),
        quarter: at(0.25),
        median: at(0.5),
        three_quarters: at(0.75),
        max: at(1.0),
        skew,
        kurtosis,
    })
}

/// The bins of a [`histogram`].
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Bins {
    /// As many as suit the numbers: the narrower of what the rules of Freedman and Diaconis and of Sturges give, as with NumPy's `"auto"`; at most twice the root of how many numbers there are.
    #[default]
    Auto,
    /// So many, all as wide, from the smallest number to the largest.
    Count(usize),
    /// So many, from the second to the third number; what lies outside is not counted.
    Range(usize, f64, f64),
    /// With these edges, each at or over the one before; what lies outside is not counted.
    Edges(Vec<f64>),
}

/// How many numbers are in each bin.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Histogram {
    /// The numbers in each bin.
    pub counts: Array<i64>,
    /// The bins' edges: one more than there are bins. A number at an edge is in the bin that begins there; the last bin has its end too.
    pub edges: Array<f64>,
}

impl Histogram {
    /// The heights of bars whose areas add up to 1: to compare with a [`Distribution::pdf`].
    pub fn density(&self) -> Result<Array<f64>, NumError> {
        let all = self.counts.sum()? as f64;
        let edges = self.edges.to_vec();
        let mut i = 0;
        self.counts.map(|c| {
            i += 1;
            c as f64 / all / (edges[i] - edges[i - 1])
        })
    }
}

/// Counts how many elements fall into each of a row of bins.
///
/// ```
/// use brightkiln::num::{stats::{histogram, Bins}, Array};
/// let h = histogram(&Array::from(vec![1.0, 2.0, 2.5, 4.0]), &Bins::Count(3))?;
/// assert_eq!(h.edges.to_vec(), [1.0, 2.0, 3.0, 4.0]);
/// assert_eq!(h.counts.to_vec(), [1, 2, 1]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn histogram<T: Real>(a: &Array<T>, bins: &Bins) -> Result<Histogram, NumError> {
    let v = values(a, 0)?;
    let ends = || {
        let (low, high) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &x| (l.min(x), h.max(x)));
        if v.is_empty() {
            Ok((0.0, 1.0))
        } else if low.is_finite() && high.is_finite() && !v.iter().any(|x| x.is_nan()) {
            Ok((low, high))
        } else {
            Err(NumError::invalid("a histogram of numbers that are not finite needs a range or edges"))
        }
    };
    let (n, low, high) = match bins {
        Bins::Edges(edges) => {
            if edges.len() < 2 || edges.iter().any(|x| x.is_nan()) || edges.windows(2).any(|e| e[0] > e[1]) {
                return Err(NumError::invalid("a histogram's edges have to be two or more, in order"));
            }
            return count_in(&v, edges.clone(), |x| edges.partition_point(|&e| e <= x));
        }
        Bins::Range(n, low, high) => (*n, *low, *high),
        Bins::Count(n) => {
            let (low, high) = ends()?;
            (*n, low, high)
        }
        Bins::Auto => {
            let (low, high) = ends()?;
            (suited(&v, high - low, T::dtype().is_integer())?, low, high)
        }
    };
    if n == 0 || low > high || !(low.is_finite() && high.is_finite() && (high - low).is_finite()) {
        return Err(NumError::invalid(format!("a histogram of {n} bins from {low} to {high}")));
    }
    // (numbers that are all the same are in the middle of a range one wide)
    let (low, high) = if low == high { (low - 0.5, high + 0.5) } else { (low, high) };
    let edges =
        Array::linspace(low, high, n.checked_add(1).ok_or_else(|| NumError::invalid("too many bins"))?)?.to_vec();
    let scale = n as f64 / (high - low);
    let first = edges.clone();
    count_in(&v, edges, |x| {
        // where it should be, then compared with the edges themselves
        let mut i = (((x - low) * scale) as usize).min(n);
        while i > 0 && x < first[i] {
            i -= 1;
        }
        while i < n && x >= first[i + 1] {
            i += 1;
        }
        if x < first[0] {
            0
        } else {
            i + 1
        }
    })
}

/// `place` gives how many edges are at or under a number.
fn count_in(v: &[f64], edges: Vec<f64>, place: impl Fn(f64) -> usize) -> Result<Histogram, NumError> {
    let (n, last) = (edges.len() - 1, edges[edges.len() - 1]);
    let mut counts: Vec<i64> = room(n)?;
    counts.resize(n, 0);
    for &x in v.iter().filter(|x| !x.is_nan()) {
        match place(x) {
            0 => {}
            i if i <= n => counts[i - 1] += 1,
            _ if x == last => counts[n - 1] += 1,
            _ => {}
        }
    }
    Ok(Histogram { counts: counts.into(), edges: edges.into() })
}

fn suited(v: &[f64], width: f64, whole: bool) -> Result<usize, NumError> {
    if v.is_empty() || width == 0.0 {
        return Ok(1);
    }
    let n = v.len() as f64;
    let mut sorted = room(v.len())?;
    sorted.extend_from_slice(v);
    sort(&mut sorted);
    let quartiles = between(&sorted, 0.75) - between(&sorted, 0.25);
    let (spread, sturges) = (2.0 * quartiles / cbrt(n), width / (log2(n) + 1.0));
    // (a few numbers far out could ask for millions of bins: no more than twice the root of how many numbers there are)
    let mut bin = spread.max(width / n.sqrt() * 0.5).min(sturges);
    if whole {
        bin = bin.max(1.0);
    }
    Ok((width / bin).ceil().max(1.0) as usize)
}

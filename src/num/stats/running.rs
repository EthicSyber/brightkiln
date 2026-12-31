//! Statistics of numbers that come one at a time.

use super::super::NumError;

/// The count, mean, spread and shape of numbers that come one at a time; the numbers themselves are not kept.
///
/// ```
/// use brightkiln::num::stats::Running;
///
/// let mut times = Running::new();
/// for ms in [16.0, 17.0, 15.0, 40.0] {
///     times.push(ms);
/// }
/// assert_eq!((times.count(), times.mean(), times.max()), (4, 22.0, 40.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Running {
    n: u64,
    min: f64,
    max: f64,
    mean: f64,
    /// The sums of the squares, cubes and fourth powers of the distances from the mean.
    sums: [f64; 3],
}

impl Default for Running {
    fn default() -> Running {
        Running::new()
    }
}

impl Running {
    /// Of no numbers yet.
    pub const fn new() -> Running {
        Running { n: 0, min: f64::INFINITY, max: f64::NEG_INFINITY, mean: 0.0, sums: [0.0; 3] }
    }

    /// Takes one more number.
    pub fn push(&mut self, x: f64) {
        self.merge(&Running { n: 1, min: x, max: x, mean: x, sums: [0.0; 3] });
    }

    /// Takes all the numbers that `o` has had: as from another thread. (The last digits depend on the order.)
    ///
    /// ```
    /// use brightkiln::num::stats::Running;
    /// let mut a: Running = [1.0, 2.0].into_iter().collect();
    /// a.merge(&[3.0, 4.0].into_iter().collect());
    /// assert_eq!((a.mean(), a.var(1)), (2.5, 5.0 / 3.0));
    /// ```
    pub fn merge(&mut self, o: &Running) {
        if o.n == 0 {
            return;
        }
        if self.n == 0 {
            *self = *o;
            return;
        }
        let (a, b) = (self.n as f64, o.n as f64);
        let n = a + b;
        let d = o.mean - self.mean;
        let ([a2, a3, a4], [b2, b3, b4]) = (self.sums, o.sums);
        let part = d / n;
        let square = d * part * a * b;
        self.sums = [
            a2 + b2 + square,
            a3 + b3 + square * part * (a - b) + 3.0 * part * (a * b2 - b * a2),
            a4 + b4
                + square * part * part * (a * a - a * b + b * b)
                + 6.0 * part * part * (a * a * b2 + b * b * a2)
                + 4.0 * part * (a * b3 - b * a3),
        ];
        // (`min` would pass over NaN)
        let nan = self.min.is_nan() || o.min.is_nan();
        self.mean += part * b;
        self.min = if nan { f64::NAN } else { self.min.min(o.min) };
        self.max = if nan { f64::NAN } else { self.max.max(o.max) };
        self.n += o.n;
    }

    /// How many numbers there were.
    pub fn count(&self) -> u64 {
        self.n
    }

    /// Their mean; NaN for none.
    pub fn mean(&self) -> f64 {
        if self.n == 0 {
            f64::NAN
        } else {
            self.mean
        }
    }

    /// Their variance, with `ddof` as in [`Array::var`](crate::num::Array::var); NaN for as many numbers as that or fewer.
    pub fn var(&self, ddof: u64) -> f64 {
        if self.n <= ddof {
            f64::NAN
        } else {
            self.sums[0] / (self.n - ddof) as f64
        }
    }

    /// The standard deviation, the root of [`var`](Running::var).
    pub fn std(&self, ddof: u64) -> f64 {
        self.var(ddof).sqrt()
    }

    /// The smallest; infinite for none.
    pub fn min(&self) -> f64 {
        self.min
    }

    /// The largest; minus infinite for none.
    pub fn max(&self) -> f64 {
        self.max
    }

    /// As in a [`Summary`](super::Summary); NaN if all are the same.
    pub fn skew(&self) -> f64 {
        let var = self.var(0);
        self.sums[1] / self.n as f64 / (var * var.sqrt())
    }

    /// As in a [`Summary`](super::Summary); NaN if all are the same.
    pub fn kurtosis(&self) -> f64 {
        let var = self.var(0);
        self.sums[2] / self.n as f64 / (var * var) - 3.0
    }
}

impl Extend<f64> for Running {
    fn extend<I: IntoIterator<Item = f64>>(&mut self, numbers: I) {
        numbers.into_iter().for_each(|x| self.push(x));
    }
}

impl FromIterator<f64> for Running {
    fn from_iter<I: IntoIterator<Item = f64>>(numbers: I) -> Running {
        let mut r = Running::new();
        r.extend(numbers);
        r
    }
}

/// Approximate quantiles of numbers that come one at a time, in little memory: the median of a day's response times, say, or what 99 of 100 are under.
///
/// Neighbouring numbers are put together into groups, small ones at the ends (Dunning's t-digest), so that quantiles near 0 and 1 are the most exact; the
/// smallest and the largest number are exact. With the usual size of 200, some 5 KB, a median is typically off by less than a thousandth of the
/// numbers: what is given as the quantile 0.5 is one between 0.499 and 0.501.
///
/// ```
/// use brightkiln::num::stats::RunningQuantiles;
///
/// let mut q = RunningQuantiles::new();
/// for i in 0..100_000 {
///     q.push(f64::from(i * 7919 % 100_000)); // 0 to 99,999 in some order
/// }
/// assert!((q.quantile(0.5) - 50_000.0).abs() < 500.0);
/// assert!((q.quantile(0.999) - 99_900.0).abs() < 50.0);
/// assert_eq!(q.quantile(1.0), 99_999.0);
/// ```
#[derive(Clone, Debug)]
pub struct RunningQuantiles {
    size: usize,
    /// The groups, in order: their means and how many numbers each has.
    groups: Vec<(f64, u64)>,
    /// How many of them at the end are new, and not in order.
    new: usize,
    n: u64,
    min: f64,
    max: f64,
    nan: bool,
}

impl Default for RunningQuantiles {
    fn default() -> RunningQuantiles {
        RunningQuantiles::new()
    }
}

impl RunningQuantiles {
    /// Of no numbers yet, with a size of 200.
    pub fn new() -> RunningQuantiles {
        RunningQuantiles {
            size: 200,
            groups: vec![],
            new: 0,
            n: 0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            nan: false,
        }
    }

    /// Of a size from 20 to 10,000: twice as large is twice as exact or more, and takes twice the memory.
    pub fn with_size(size: usize) -> Result<RunningQuantiles, NumError> {
        if !(20..=10_000).contains(&size) {
            return Err(NumError::invalid(format!("a size of {size}, where 20 to 10,000 are possible")));
        }
        Ok(RunningQuantiles { size, ..RunningQuantiles::new() })
    }

    /// Takes one more number. After a NaN, all quantiles are NaN.
    pub fn push(&mut self, x: f64) {
        self.n += 1;
        if x.is_nan() {
            self.nan = true;
            return;
        }
        (self.min, self.max) = (self.min.min(x), self.max.max(x));
        self.groups.push((x, 1));
        self.new += 1;
        if self.new >= 4 * self.size {
            self.tidy();
        }
    }

    /// Takes all that `o` has had.
    pub fn merge(&mut self, o: &RunningQuantiles) {
        self.n += o.n;
        self.nan |= o.nan;
        (self.min, self.max) = (self.min.min(o.min), self.max.max(o.max));
        self.groups.extend_from_slice(&o.groups);
        self.new += o.groups.len();
        self.tidy();
    }

    /// Puts the groups in order, and neighbours together as far as the size of a group at their place allows.
    fn tidy(&mut self) {
        if self.new > 0 {
            RunningQuantiles::gather(&mut self.groups, self.size);
            self.new = 0;
        }
    }

    fn gather(groups: &mut Vec<(f64, u64)>, size: usize) {
        groups.sort_by(|a, b| a.0.total_cmp(&b.0));
        let all = groups.iter().map(|g| g.1).sum::<u64>() as f64;
        let (mut kept, mut before) = (0, 0u64);
        for i in 1..groups.len() {
            let (mean, n) = groups[i];
            let (to, m) = groups[kept];
            let both = m + n;
            // a group may have 4 q (1 - q) / size of all the numbers, where q is the part before its middle
            let q = (before as f64 + both as f64 * 0.5) / all;
            if both as f64 <= 4.0 * all * q * (1.0 - q) / size as f64 && to.is_finite() && mean.is_finite() {
                // (the difference of two finite numbers can be infinite, their halves' cannot)
                let by = n as f64 / both as f64;
                groups[kept] = ((to * (1.0 - by) + mean * by).clamp(to, mean), both);
            } else {
                before += m;
                kept += 1;
                groups[kept] = (mean, n);
            }
        }
        groups.truncate(kept + 1);
    }

    /// The groups in order.
    fn tidied(&self) -> std::borrow::Cow<'_, [(f64, u64)]> {
        if self.new == 0 {
            return (&self.groups[..]).into();
        }
        let mut g = self.groups.clone();
        RunningQuantiles::gather(&mut g, self.size);
        g.into()
    }

    /// How many numbers there were.
    pub fn count(&self) -> u64 {
        self.n
    }

    /// About the number that the part `q` of them, from 0 to 1, is under. NaN for no numbers, or another `q`.
    pub fn quantile(&self, q: f64) -> f64 {
        if self.n == 0 || self.nan || !(0.0..=1.0).contains(&q) {
            return f64::NAN;
        }
        let groups = self.tidied();
        // each group's mean stands in the middle of its numbers; the ends are at the smallest and the largest
        let at = q * (self.n - 1) as f64;
        let (mut place, mut value) = (0.0, self.min);
        let mut before = 0u64;
        for &(mean, n) in groups.iter() {
            let middle = before as f64 + (n - 1) as f64 * 0.5;
            if at < middle {
                return mix(value, mean, (at - place) / (middle - place));
            }
            (place, value) = (middle, mean);
            before += n;
        }
        let end = (self.n - 1) as f64;
        if at >= end || end <= place {
            return self.max;
        }
        mix(value, self.max, (at - place) / (end - place))
    }

    /// About which part of the numbers is at `x` or less. NaN for no numbers.
    ///
    /// ```
    /// use brightkiln::num::stats::RunningQuantiles;
    /// let mut q = RunningQuantiles::new();
    /// (1..=1000).for_each(|i| q.push(f64::from(i)));
    /// assert!((q.part_under(250.0) - 0.25).abs() < 0.01);
    /// ```
    pub fn part_under(&self, x: f64) -> f64 {
        if self.n == 0 || self.nan || x.is_nan() {
            return f64::NAN;
        }
        if x < self.min {
            return 0.0;
        }
        if x >= self.max {
            return 1.0;
        }
        // the largest q whose quantile is not over x
        let (mut low, mut high) = (0.0, 1.0);
        let groups = RunningQuantiles { groups: self.tidied().into_owned(), new: 0, ..*self };
        for _ in 0..52 {
            let q = (low + high) * 0.5;
            if groups.quantile(q) <= x {
                low = q;
            } else {
                high = q;
            }
        }
        // (places are counted from 0, and the number at a place belongs to the part)
        ((low * (self.n - 1) as f64 + 1.0) / self.n as f64).min(1.0)
    }
}

/// From `a` to `b`, both being infinite included.
fn mix(a: f64, b: f64, t: f64) -> f64 {
    if a == b || t <= 0.0 {
        a
    } else if a.is_infinite() || b.is_infinite() {
        if t < 0.5 {
            a
        } else {
            b
        }
    } else {
        (a * (1.0 - t) + b * t).clamp(a, b)
    }
}

impl Extend<f64> for RunningQuantiles {
    fn extend<I: IntoIterator<Item = f64>>(&mut self, numbers: I) {
        numbers.into_iter().for_each(|x| self.push(x));
    }
}

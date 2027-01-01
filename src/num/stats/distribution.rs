//! Ten distributions: density, chances, quantiles, mean and variance.

use super::super::dd::{two_prod, two_sum, Dd};
use super::super::math::{exp, ln, ln_1p, ln_1p_dd, ln_dd};
use super::super::special::{
    beta_inc_dd, exp_clamped, gamma_p, gamma_q, half_erfcx, ln_beta, ln_beta_dd, ln_beta_front, ln_gamma_front,
    times_exp,
};
use super::super::NumError;

/// The kinds, with numbers that have been checked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Normal(f64, f64),
    Uniform(f64, f64),
    Exponential(f64),
    Gamma(f64, f64),
    Beta(f64, f64),
    StudentT(f64),
    ChiSquared(f64),
    F(f64, f64),
    Binomial(u64, f64),
    Poisson(f64),
}

/// A distribution of numbers: how likely each is. [`Generator::draw`](crate::num::random::Generator::draw) makes numbers of it.
///
/// ```
/// use brightkiln::num::stats::Distribution;
///
/// let iq = Distribution::normal(100.0, 15.0)?;
/// assert!((iq.sf(130.0) - 0.02275).abs() < 1e-5); // the part of people over 130
/// assert!((iq.quantile(0.9) - 119.22).abs() < 0.01); // nine of ten are under this
///
/// let coins = Distribution::binomial(10, 0.5)?;
/// assert!((coins.pdf(5.0) - 252.0 / 1024.0).abs() < 1e-15); // five heads of ten
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Distribution(Kind);

fn above_0(what: &str, v: f64) -> Result<f64, NumError> {
    if v > 0.0 && (1e-100..=1e100).contains(&v) {
        Ok(v)
    } else {
        Err(NumError::invalid(format!("{what} has to be over 0 (and from 1e-100 to 1e100), not {v}")))
    }
}

/// The largest whole number up to which an `f64` has them all.
const WHOLE: f64 = 9_007_199_254_740_992.0;

impl Distribution {
    /// The normal distribution, with its mean and its standard deviation.
    pub fn normal(mean: f64, sd: f64) -> Result<Distribution, NumError> {
        if !mean.is_finite() {
            return Err(NumError::invalid(format!("a mean of {mean}")));
        }
        Ok(Distribution(Kind::Normal(mean, above_0("a standard deviation", sd)?)))
    }

    /// Every number from `low` to `high`, each as likely as the others.
    pub fn uniform(low: f64, high: f64) -> Result<Distribution, NumError> {
        if !(low < high && low.is_finite() && high.is_finite()) {
            return Err(NumError::invalid(format!("a range from {low} to {high}")));
        }
        Ok(Distribution(Kind::Uniform(low, high)))
    }

    /// The time until something happens that can happen at any moment, `mean` on average.
    pub fn exponential(mean: f64) -> Result<Distribution, NumError> {
        Ok(Distribution(Kind::Exponential(above_0("a mean", mean)?)))
    }

    /// The gamma distribution: for a whole `shape`, the sum of so many exponential ones, each with the mean `scale`.
    pub fn gamma(shape: f64, scale: f64) -> Result<Distribution, NumError> {
        Ok(Distribution(Kind::Gamma(above_0("a shape", shape)?, above_0("a scale", scale)?)))
    }

    /// The beta distribution, of numbers from 0 to 1.
    pub fn beta(a: f64, b: f64) -> Result<Distribution, NumError> {
        Ok(Distribution(Kind::Beta(above_0("a", a)?, above_0("b", b)?)))
    }

    /// Student's t distribution with `df` degrees of freedom.
    pub fn student_t(df: f64) -> Result<Distribution, NumError> {
        Ok(Distribution(Kind::StudentT(above_0("the degrees of freedom", df)?)))
    }

    /// The chi-squared distribution: the sum of the squares of `df` normal numbers.
    pub fn chi_squared(df: f64) -> Result<Distribution, NumError> {
        Ok(Distribution(Kind::ChiSquared(above_0("the degrees of freedom", df)?)))
    }

    /// The F distribution: the ratio of two chi-squared numbers, each divided by its degrees of freedom.
    pub fn f(df1: f64, df2: f64) -> Result<Distribution, NumError> {
        let what = "the degrees of freedom";
        Ok(Distribution(Kind::F(above_0(what, df1)?, above_0(what, df2)?)))
    }

    /// How many of `n` tries succeed if each does with the chance `p`. `n` is at most 2⁵³.
    pub fn binomial(n: u64, p: f64) -> Result<Distribution, NumError> {
        if !(0.0..=1.0).contains(&p) || n > WHOLE as u64 {
            return Err(NumError::invalid(format!("{n} tries with the chance {p}")));
        }
        Ok(Distribution(Kind::Binomial(n, p)))
    }

    /// How often something happens in a time in which it does so `mean` times on average. `mean` is at most 10¹⁵.
    pub fn poisson(mean: f64) -> Result<Distribution, NumError> {
        if !(0.0..=1e15).contains(&mean) {
            return Err(NumError::invalid(format!("a mean of {mean}")));
        }
        Ok(Distribution(Kind::Poisson(mean)))
    }

    pub(crate) fn kind(&self) -> Kind {
        self.0
    }

    /// Does it have whole numbers only?
    pub fn is_discrete(&self) -> bool {
        matches!(self.0, Kind::Binomial(..) | Kind::Poisson(_))
    }

    /// The smallest and the largest number it can have.
    pub fn support(&self) -> (f64, f64) {
        match self.0 {
            Kind::Normal(..) | Kind::StudentT(_) => (f64::NEG_INFINITY, f64::INFINITY),
            Kind::Uniform(low, high) => (low, high),
            Kind::Beta(..) => (0.0, 1.0),
            Kind::Binomial(n, _) => (0.0, n as f64),
            _ => (0.0, f64::INFINITY),
        }
    }

    /// The density at `x`, or for a discrete distribution the chance of `x` itself: 0 for a number it does not have.
    pub fn pdf(&self, x: f64) -> f64 {
        if x.is_nan() {
            return x;
        }
        let (low, high) = self.support();
        if x < low || x > high || x.is_infinite() {
            return 0.0;
        }
        // (so far out that the numbers on the way are too large for an f64)
        Some(self.density(x)).filter(|f| !f.is_nan()).unwrap_or(0.0)
    }

    fn density(&self, x: f64) -> f64 {
        match self.0 {
            Kind::Normal(mean, sd) => {
                let z = normal_place(x, mean, sd);
                if z.hi.abs() > 40.0 {
                    return 0.0;
                }
                exp_clamped(z.mul(z).scale(-0.5).sub(HALF_LN_2PI)) / sd
            }
            Kind::Uniform(low, high) => 0.5 / (high * 0.5 - low * 0.5),
            Kind::Exponential(mean) => exp(-x / mean) / mean,
            Kind::Gamma(shape, scale) => {
                let (x, rest) = over(x, scale);
                let f = gamma_pdf(shape, x);
                let more = if x > 0.0 { ((shape - 1.0) / x - 1.0) * rest } else { 0.0 };
                (if more.abs() < 1e-3 && more != 0.0 { f + f * more } else { f }) / scale
            }
            Kind::ChiSquared(df) => gamma_pdf(df * 0.5, x * 0.5) * 0.5,
            Kind::Beta(a, b) => {
                if x == 0.0 || x == 1.0 {
                    // (whose exponent counts at this end, and the other)
                    let (here, other) = if x == 0.0 { (a, b) } else { (b, a) };
                    return end(here, other);
                }
                let (dx, dy) = (Dd::new(x), two_sum(1.0, -x));
                let front = ln_beta_front(a, b, dx, dy);
                exp_clamped(front.sub(ln_dd(dx)).sub(ln_1p_dd(-dx)))
            }
            Kind::StudentT(df) => {
                let half = Dd::new(df).scale(0.5);
                let grown = if x.abs() < 1e150 {
                    ln_1p_dd(two_prod(x, x).div(Dd::new(df)))
                } else {
                    ln_dd(Dd::new(x.abs())).scale(2.0).sub(ln_dd(Dd::new(df)))
                };
                let (a, b) = ((df * 0.5).min(0.5), (df * 0.5).max(0.5));
                let l = ln_beta_dd(a, b).add(ln_dd(Dd::new(df)).scale(0.5));
                exp_clamped(-(l.add(grown.mul(half.add_f(0.5)))))
            }
            Kind::F(d1, d2) => {
                if x == 0.0 {
                    return if d1 == 2.0 { 1.0 } else { end(d1 * 0.5, 1.0) };
                }
                let (u, v) = f_parts(d1, d2, x);
                exp_clamped(ln_beta_front(d1 * 0.5, d2 * 0.5, u, v).sub(ln_dd(Dd::new(x))))
            }
            Kind::Binomial(n, p) => {
                if x.fract() != 0.0 {
                    return 0.0;
                }
                let n = n as f64;
                if p == 0.0 || p == 1.0 {
                    return f64::from(u8::from(x == n * p));
                }
                if x == 0.0 {
                    return exp_clamped(ln_1p_dd(Dd::new(-p)).mul_f(n));
                }
                if x == n {
                    return exp_clamped(ln_dd(Dd::new(p)).mul_f(n));
                }
                // C(n, k) = n / (k (n - k) beta(k, n - k))
                let rest = n - x;
                let front = ln_beta_front(x, rest, Dd::new(p), two_sum(1.0, -p));
                times_exp(Dd::new(n / rest / x), front)
            }
            Kind::Poisson(mean) => {
                if x.fract() != 0.0 {
                    0.0
                } else if mean == 0.0 {
                    f64::from(u8::from(x == 0.0))
                } else if x == 0.0 {
                    exp(-mean)
                } else {
                    exp_clamped(ln_gamma_front(x, mean))
                }
            }
        }
    }

    /// The chance of a number that is `x` or less.
    pub fn cdf(&self, x: f64) -> f64 {
        self.sides(x, false)
    }

    /// The chance of a number over `x`: `1 - cdf(x)`, with its digits when that is small.
    pub fn sf(&self, x: f64) -> f64 {
        self.sides(x, true)
    }

    fn sides(&self, x: f64, above: bool) -> f64 {
        if x.is_nan() {
            return x;
        }
        let (low, high) = self.support();
        if x < low || x == f64::NEG_INFINITY {
            return f64::from(u8::from(above));
        }
        if x >= high {
            return f64::from(u8::from(!above));
        }
        let gamma = |a: f64, x: f64, above: bool| if above { gamma_q(a, x) } else { gamma_p(a, x) };
        match self.0 {
            Kind::Normal(mean, sd) => {
                let z = normal_place(x, mean, sd);
                let z = if above { -z } else { z };
                let size = if z.hi < 0.0 { -z } else { z };
                if size.hi > 40.0 {
                    return if z.hi > 0.0 { 1.0 } else { 0.0 };
                }
                let tail = times_exp(half_erfcx(size.mul(HALF_ROOT)), size.mul(size).scale(-0.5));
                if z.hi > 0.0 {
                    1.0 - tail
                } else {
                    tail
                }
            }
            Kind::Uniform(low, high) => {
                let part = if above { high * 0.5 - x * 0.5 } else { x * 0.5 - low * 0.5 };
                part / (high * 0.5 - low * 0.5)
            }
            Kind::Exponential(mean) => {
                if above {
                    exp(-x / mean)
                } else {
                    -super::super::math::exp_m1(-x / mean)
                }
            }
            Kind::Gamma(shape, scale) => {
                let (x, rest) = over(x, scale);
                let v = gamma(shape, x, above);
                if v == 0.0 || v == 1.0 || rest == 0.0 {
                    return v;
                }
                let more = gamma_pdf(shape, x) * rest;
                (if above { v - more } else { v + more }).clamp(0.0, 1.0)
            }
            Kind::ChiSquared(df) => gamma(df * 0.5, x * 0.5, above),
            Kind::Beta(a, b) => {
                let (x, y) = (Dd::new(x), two_sum(1.0, -x));
                if above {
                    part(b, a, y, x)
                } else {
                    part(a, b, x, y)
                }
            }
            Kind::StudentT(df) => {
                let tail = t_tail(df, x.abs());
                if above == (x > 0.0) {
                    tail
                } else {
                    1.0 - tail
                }
            }
            Kind::F(d1, d2) => {
                let (u, v) = f_parts(d1, d2, x);
                if above {
                    part(d2 * 0.5, d1 * 0.5, v, u)
                } else {
                    part(d1 * 0.5, d2 * 0.5, u, v)
                }
            }
            Kind::Binomial(n, p) => {
                let (k, n) = (x.floor(), n as f64);
                let (p, q) = (Dd::new(p), two_sum(1.0, -p));
                if above {
                    part(k + 1.0, n - k, p, q)
                } else {
                    part(n - k, k + 1.0, q, p)
                }
            }
            Kind::Poisson(mean) => gamma(x.floor() + 1.0, mean, !above),
        }
    }

    /// The number that [`cdf`](Distribution::cdf) gives `p` for, or the smallest whole number that it gives `p` or more for. NaN for a `p` that is not from 0 to 1.
    /// (Chances 1e-14 of themselves apart count as the same there, so that 0.171875, the chance of 3 or fewer heads of 10, gives 3.)
    pub fn quantile(&self, p: f64) -> f64 {
        self.find(p, false)
    }

    /// The number that [`sf`](Distribution::sf) gives `p` for: the way to the far end of a distribution, where `1 - p` would have no digits left.
    ///
    /// ```
    /// use brightkiln::num::stats::Distribution;
    /// let z = Distribution::normal(0.0, 1.0)?;
    /// assert!((z.quantile_above(0.025) - 1.96).abs() < 1e-3);
    /// assert!((z.quantile_above(1e-20) - 9.2623).abs() < 1e-4);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn quantile_above(&self, p: f64) -> f64 {
        self.find(p, true)
    }

    fn find(&self, p: f64, above: bool) -> f64 {
        if !(0.0..=1.0).contains(&p) {
            return f64::NAN;
        }
        let (low, high) = self.support();
        if p == 0.0 || p == 1.0 {
            return if (p == 0.0) == above { high } else { low };
        }
        if self.is_discrete() {
            return self.find_whole(p, above);
        }
        // the smaller side is looked for, which has all its digits (`1 - p` is exact from a half on)
        let (p, above) = if p > 0.5 { (1.0 - p, !above) } else { (p, above) };
        match self.0 {
            Kind::Normal(mean, sd) => {
                let z = normal_below(p);
                mean + sd * if above { -z } else { z }
            }
            Kind::Uniform(low, high) => {
                if above {
                    high - (high * 0.5 - low * 0.5) * p * 2.0
                } else {
                    low + (high * 0.5 - low * 0.5) * p * 2.0
                }
            }
            Kind::Exponential(mean) => mean * if above { -ln(p) } else { -ln_1p(-p) },
            Kind::Gamma(shape, scale) => gamma_quantile(shape, p, above) * scale,
            Kind::ChiSquared(df) => gamma_quantile(df * 0.5, p, above) * 2.0,
            Kind::StudentT(df) => {
                if p == 0.5 {
                    return 0.0;
                }
                let start = -normal_below(p);
                let t = solve(p, start, (0.0, f64::MAX), true, |t| (t_tail(df, t), self.pdf(t)));
                if above {
                    t
                } else {
                    -t
                }
            }
            Kind::Beta(a, b) => {
                let start = a / (a + b);
                solve(p, start, (0.0, 1.0), above, |x| (self.sides(x, above), self.pdf(x)))
            }
            _ => solve(p, 1.0, (0.0, f64::MAX), above, |x| (self.sides(x, above), self.pdf(x))),
        }
    }

    fn find_whole(&self, p: f64, above: bool) -> f64 {
        // (the side that is given counts, and over a half the other too: `1 - p` is exact there, and what rounding there is does not go against the caller)
        let reached = |k: f64| {
            let (given, other) = (self.sides(k, above), self.sides(k, !above));
            if above {
                given <= p * (1.0 + SAME) || (p > 0.5 && other >= 1.0 - p)
            } else {
                given >= p * (1.0 - SAME) || (p > 0.5 && other <= 1.0 - p)
            }
        };
        let (_, high) = self.support();
        let high = high.min(WHOLE);
        if reached(0.0) {
            return 0.0;
        }
        // from where a normal distribution has it, outwards until it is between two
        let z = normal_below(p.min(1.0 - p).max(1e-300));
        let z = if (p < 0.5) == above { -z } else { z };
        let sd = self.var().sqrt();
        let start = (self.mean() + z * sd).round().clamp(0.0, high);
        let (mut under, mut over) = (0.0, high);
        let mut step = (sd * 0.1).ceil().max(1.0);
        let mut k = start;
        if reached(k) {
            while k > 0.0 && reached(k) {
                over = k;
                k = (k - step).max(0.0);
                step *= 2.0;
            }
            under = k;
        } else {
            while k < high && !reached(k) {
                under = k;
                k = (k + step).min(high);
                step *= 2.0;
            }
            over = k;
        }
        while over - under > 1.0 {
            let k = ((over + under) * 0.5).floor();
            if reached(k) {
                over = k;
            } else {
                under = k;
            }
        }
        over
    }

    /// The mean; NaN if it has none, as with Student's t up to 1 degree of freedom.
    pub fn mean(&self) -> f64 {
        match self.0 {
            Kind::Normal(mean, _) | Kind::Exponential(mean) | Kind::Poisson(mean) => mean,
            Kind::Uniform(low, high) => low * 0.5 + high * 0.5,
            Kind::Gamma(shape, scale) => shape * scale,
            Kind::Beta(a, b) => a / (a + b),
            Kind::StudentT(df) => {
                if df > 1.0 {
                    0.0
                } else {
                    f64::NAN
                }
            }
            Kind::ChiSquared(df) => df,
            Kind::F(_, d2) => {
                if d2 > 2.0 {
                    d2 / (d2 - 2.0)
                } else {
                    f64::INFINITY
                }
            }
            Kind::Binomial(n, p) => n as f64 * p,
        }
    }

    /// The variance; infinite or NaN if it has none.
    pub fn var(&self) -> f64 {
        match self.0 {
            Kind::Normal(_, sd) => sd * sd,
            Kind::Uniform(low, high) => {
                let half = high * 0.5 - low * 0.5;
                half * half / 3.0
            }
            Kind::Exponential(mean) => mean * mean,
            Kind::Gamma(shape, scale) => shape * scale * scale,
            Kind::Beta(a, b) => a / (a + b) * (b / (a + b)) / (a + b + 1.0),
            Kind::StudentT(df) => {
                if df > 2.0 {
                    df / (df - 2.0)
                } else if df > 1.0 {
                    f64::INFINITY
                } else {
                    f64::NAN
                }
            }
            Kind::ChiSquared(df) => 2.0 * df,
            Kind::F(d1, d2) => {
                if d2 > 4.0 {
                    let mean = d2 / (d2 - 2.0);
                    2.0 * mean * mean * ((d1 + d2 - 2.0) / d1) / (d2 - 4.0)
                } else if d2 > 2.0 {
                    f64::INFINITY
                } else {
                    f64::NAN
                }
            }
            Kind::Binomial(n, p) => n as f64 * p * (1.0 - p),
            Kind::Poisson(mean) => mean,
        }
    }

    /// The standard deviation: the square root of [`var`](Distribution::var).
    pub fn std(&self) -> f64 {
        self.var().sqrt()
    }
}

/// `ln(2 pi) / 2` and the square root of a half.
const HALF_LN_2PI: Dd = super::super::tables::HALF_LN_2PI;
const HALF_ROOT: Dd = Dd { hi: std::f64::consts::FRAC_1_SQRT_2, lo: -4.833646656726457e-17 };

/// The density at an end where it goes with `x^(a - 1)`.
fn end(a: f64, b: f64) -> f64 {
    if a > 1.0 {
        0.0
    } else if a < 1.0 {
        f64::INFINITY
    } else {
        b // (1 / beta(1, b))
    }
}

/// `(x - mean) / sd`
fn normal_place(x: f64, mean: f64, sd: f64) -> Dd {
    let z = two_sum(x, -mean).div(Dd::new(sd));
    if z.hi.is_finite() && z.lo.is_finite() {
        z
    } else {
        // (too large for an f64 on the way)
        Dd::new((x - mean) / sd)
    }
}

/// `x / y`, and what is missing to it: for many degrees of freedom, a chance is a thousand times as sensitive as its argument.
fn over(x: f64, y: f64) -> (f64, f64) {
    let q = Dd::new(x).div(Dd::new(y));
    if q.hi.is_finite() && q.lo.is_finite() && x > 1e-250 && x < 1e250 {
        (q.hi, q.lo)
    } else {
        (x / y, 0.0)
    }
}

fn gamma_pdf(a: f64, x: f64) -> f64 {
    if x == 0.0 {
        return end(a, 1.0);
    }
    // x^a e^-x / gamma(a + 1), times a / x
    exp_clamped(ln_gamma_front(a, x).add(ln_dd(Dd::new(a))).sub(ln_dd(Dd::new(x))))
}

/// The incomplete beta function at `x = 1 - y`, for any `x` over 0.
fn part(a: f64, b: f64, x: Dd, y: Dd) -> f64 {
    if x.hi <= 0.0 {
        return 0.0;
    }
    if y.hi <= 0.0 {
        return 1.0;
    }
    if x.hi < 1e-280 || y.hi < 1e-280 || a.max(b) > 1e90 || a.min(b) < 1e-90 {
        // (by the end that is not all but 1, whose digits an `f64` has)
        return if x.hi <= 0.5 {
            super::super::special::beta_inc(a, b, x.hi)
        } else {
            1.0 - super::super::special::beta_inc(b, a, y.hi)
        };
    }
    beta_inc_dd(a, b, x, y)
}

/// `d1 x / (d1 x + d2)` and `d2 / (d1 x + d2)`.
fn f_parts(d1: f64, d2: f64, x: f64) -> (Dd, Dd) {
    if x > 1e180 {
        let r = Dd::new(d2 / d1 / x);
        return (Dd::ONE.sub(r), r);
    }
    let up = two_prod(d1, x);
    let sum = up.add_f(d2);
    (up.div(sum), Dd::new(d2).div(sum))
}

/// The chance of a number over `t`, which is not negative, in Student's distribution.
fn t_tail(df: f64, t: f64) -> f64 {
    if t > 1e140 {
        // (df / t^2)^(df / 2) / (df beta(df / 2, 1/2))
        let l = ln(df) * 0.5 - ln(t);
        return if df > 1e6 { 0.0 } else { exp(df * l - ln_beta(df * 0.5, 0.5) - ln(df)) };
    }
    let square = two_prod(t, t);
    let sum = square.add_f(df);
    let (x, y) = (Dd::new(df).div(sum), square.div(sum));
    if t < 0.5 {
        0.5 - 0.5 * part(0.5, df * 0.5, y, x)
    } else {
        0.5 * part(df * 0.5, 0.5, x, y)
    }
}

/// The normal number (mean 0, standard deviation 1) that the part `p`, at most a half, is under.
fn normal_below(p: f64) -> f64 {
    if p == 0.5 {
        return 0.0;
    }
    let z = Distribution(Kind::Normal(0.0, 1.0));
    // a start with three right digits (Hastings), then Newton's method on the logarithm
    let w = (-2.0 * ln(p)).sqrt();
    let start = w - (2.515517 + w * (0.802853 + w * 0.010328)) / (1.0 + w * (1.432788 + w * (0.189269 + w * 0.001308)));
    -solve(p, start.max(1e-17), (0.0, 40.0), true, |x| (z.sf(x), z.pdf(x)))
}

/// The number of the gamma distribution with scale 1 that the part `p`, at most a half, is under, or over.
fn gamma_quantile(a: f64, p: f64, above: bool) -> f64 {
    let start = if a > 0.5 {
        // Wilson and Hilferty's: the cube root is about normal
        let z = normal_below(p) * if above { -1.0 } else { 1.0 };
        let c = 1.0 / (9.0 * a);
        let root = (1.0 - c + z * c.sqrt()).max(0.01);
        a * (root * root * root)
    } else {
        a
    };
    let f = |x: f64| (if above { gamma_q(a, x) } else { gamma_p(a, x) }, gamma_pdf(a, x));
    solve(p, start, (0.0, f64::MAX), above, f)
}

/// Where `f`'s first number, a chance, is `p`: Newton's method on the logarithm of the chance, kept within the two places between which it has to be.
/// `f` also gives the density; the chance falls as `x` grows if `falls`.
fn solve(p: f64, start: f64, (mut low, mut high): (f64, f64), falls: bool, f: impl Fn(f64) -> (f64, f64)) -> f64 {
    let mut x = start.clamp(low, high);
    if x == low || x == high {
        x = middle(low, high);
    }
    let mut last = f64::INFINITY;
    for _ in 0..200 {
        let (at, density) = f(x);
        if at == p {
            return x;
        }
        if (at > p) == falls {
            low = x;
        } else {
            high = x;
        }
        let step = if at > 0.0 && density > 0.0 && density.is_finite() {
            // (ln(at / p), with its digits when that is near 0)
            let far = (at - p) / p;
            let far = if far.abs() < 0.1 { ln_1p(far) } else { ln(at) - ln(p) };
            far * (at / density) * if falls { 1.0 } else { -1.0 }
        } else {
            f64::NAN
        };
        let next = x + step;
        if step.abs() <= 1e-16 * x.abs() {
            return if next > low && next < high { next } else { x };
        }
        // halfway if the step leads out, or the steps do not get shorter
        let good = next > low && next < high && step.abs() < 0.9 * last;
        last = if good { step.abs() } else { f64::INFINITY };
        let next = if good { next } else { middle(low, high) };
        if next == low || next == high || next == x {
            return next;
        }
        x = next;
    }
    x
}

/// How far apart, as a part of them, two chances may be and still count as the same: what rounding does to them.
const SAME: f64 = 1e-14;

/// Halfway between two numbers that are not negative, counted in the numbers that an `f64` has: that takes no more than 64 halvings from anywhere.
fn middle(low: f64, high: f64) -> f64 {
    f64::from_bits(low.to_bits() / 2 + high.to_bits() / 2 + (low.to_bits() & high.to_bits() & 1))
}

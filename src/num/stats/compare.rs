//! Tests: whether a difference could be chance.

use super::regression::{pairs, ranks};
use super::*;

/// Which differences count against chance.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Side {
    /// Those to either side.
    #[default]
    Both,
    /// Only that the first is less.
    Less,
    /// Only that the first is greater.
    Greater,
}

/// What a test finds.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Test {
    /// The number that the test is about: a t, F, chi-squared or the like.
    pub statistic: f64,
    /// The chance of such a statistic, or one further out, if there were no difference: small if there is one.
    pub p: f64,
    /// The degrees of freedom, where the test has them; the first of two.
    pub df: f64,
}

/// The chance of a number as far out as `x`, by a distribution that is the same on both sides of 0.
fn out(d: Result<Distribution, NumError>, x: f64, side: Side) -> f64 {
    let Ok(d) = d else {
        return f64::NAN;
    };
    match side {
        Side::Both => (2.0 * d.sf(x.abs())).min(1.0),
        Side::Less => d.cdf(x),
        Side::Greater => d.sf(x),
    }
}

fn by_t(difference: f64, error: f64, df: f64, side: Side) -> Test {
    let t = difference / error;
    Test { statistic: t, p: out(Distribution::student_t(df), t, side), df }
}

/// The mean, the variance of a sample, and the count.
fn sample(v: &[f64]) -> (f64, f64, f64) {
    let (m, s) = spread(v);
    let n = v.len() as f64;
    (m, s.max(0.0) / (n - 1.0), n)
}

/// Student's t test: could these numbers be a sample of something whose mean is `mean`?
///
/// ```
/// use brightkiln::num::{stats::{t_test, Side}, Array};
/// let weights = Array::from(vec![498.0, 501.0, 497.0, 499.0, 496.0, 498.0]); // of bags of 500 g
/// assert!(t_test(&weights, 500.0, Side::Less)?.p < 0.05);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn t_test<T: Real>(a: &Array<T>, mean: f64, side: Side) -> Result<Test, NumError> {
    let (m, var, n) = sample(&values(a, 2)?);
    Ok(by_t(m - mean, (var / n).sqrt(), n - 1.0, side))
}

/// The t test for two samples: could they have the same mean? With `same_variance` that is taken for granted of the variances (Student's); without, not (Welch's), which is the
/// safer choice.
pub fn t_test_two<T: Real>(a: &Array<T>, b: &Array<T>, same_variance: bool, side: Side) -> Result<Test, NumError> {
    let ((ma, va, na), (mb, vb, nb)) = (sample(&values(a, 2)?), sample(&values(b, 2)?));
    if same_variance {
        let df = na + nb - 2.0;
        let var = ((na - 1.0) * va + (nb - 1.0) * vb) / df;
        return Ok(by_t(ma - mb, (var * (1.0 / na + 1.0 / nb)).sqrt(), df, side));
    }
    let (a, b) = (va / na, vb / nb);
    // (as parts of the sum, which cannot go over or under)
    let (x, y) = (a / (a + b), b / (a + b));
    let df = 1.0 / (x * x / (na - 1.0) + y * y / (nb - 1.0));
    Ok(by_t(ma - mb, (a + b).sqrt(), df, side))
}

/// The t test for pairs, such as before and after: could the differences have a mean of 0?
pub fn t_test_pairs<T: Real>(a: &Array<T>, b: &Array<T>, side: Side) -> Result<Test, NumError> {
    let (a, b) = pairs(a, b, 2)?;
    t_test(&Array::from(a.iter().zip(&b).map(|(a, b)| a - b).collect::<Vec<_>>()), 0.0, side)
}

/// Where the mean of what these numbers are a sample of lies, with the certainty `confidence`, such as 0.95: from, to.
///
/// ```
/// use brightkiln::num::{stats::mean_interval, Array};
/// let (low, high) = mean_interval(&Array::from(vec![9.8, 10.2, 10.1, 9.9]), 0.95)?;
/// assert!(9.6 < low && low < 9.8 && 10.2 < high && high < 10.4);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn mean_interval<T: Real>(a: &Array<T>, confidence: f64) -> Result<(f64, f64), NumError> {
    if !(confidence > 0.0 && confidence < 1.0) {
        return Err(NumError::invalid(format!("a certainty of {confidence}")));
    }
    let (m, var, n) = sample(&values(a, 2)?);
    let t = Distribution::student_t(n - 1.0)?.quantile_above((1.0 - confidence) * 0.5);
    let far = t * (var / n).sqrt();
    Ok((m - far, m + far))
}

fn by_chi_squared(statistic: f64, df: f64) -> f64 {
    Distribution::chi_squared(df).map_or(f64::NAN, |d| d.sf(statistic))
}

/// The chi-squared test: could things be counted so often if each kind were expected so often (or as often as the others, for `None`)?
///
/// `expected` has to have the same sum as `observed`. The test is about right where about 5 or more are expected of each.
///
/// ```
/// use brightkiln::num::{stats::chi_squared_test, Array};
/// let rolls = Array::from(vec![8, 12, 9, 11, 6, 14]); // of a die
/// assert!(chi_squared_test(&rolls, None)?.p > 0.5); // nothing against it
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn chi_squared_test<T: Real>(observed: &Array<T>, expected: Option<&Array<f64>>) -> Result<Test, NumError> {
    let o = values(observed, 2)?;
    let sum = pairwise(o.len(), &|i| o[i]);
    let e = match expected {
        Some(e) if e.len() == o.len() => values(e, 2)?,
        Some(e) => return Err(NumError::invalid(format!("{} counts beside {} expected ones", o.len(), e.len()))),
        None => vec![sum / o.len() as f64; o.len()],
    };
    let all = pairwise(e.len(), &|i| e[i]);
    if o.iter().any(|&x| x < 0.0) || e.iter().any(|&x| x <= 0.0 || x.is_nan()) {
        return Err(NumError::invalid("counts cannot be negative, nor expected ones 0"));
    }
    let apart = (all - sum).abs();
    if apart > 1e-8 * all.min(sum) || apart.is_nan() {
        return Err(NumError::invalid(format!("{sum} counted, but {all} expected")));
    }
    let statistic = pairwise(o.len(), &|i| (o[i] - e[i]) * (o[i] - e[i]) / e[i]);
    let df = (o.len() - 1) as f64;
    Ok(Test { statistic, p: by_chi_squared(statistic, df), df })
}

/// What [`chi_squared_table`] finds.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TableTest {
    /// The statistic, its chance and the degrees of freedom.
    pub test: Test,
    /// How many would be expected in each place if rows and columns had nothing to do with each other.
    pub expected: Array<f64>,
}

/// The chi-squared test of a table of counts: do the rows (such as who was treated) have anything to do with the columns (such as who got well)?
///
/// `corrected` is Yates' correction for tables of 2 by 2, which makes the test more careful, and does nothing for others; SciPy has it on by default.
///
/// ```
/// use brightkiln::num::{stats::chi_squared_table, Array};
/// let table = Array::new(&[2, 2], vec![30, 10, 15, 25])?;
/// assert!(chi_squared_table(&table, true)?.test.p < 0.01);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn chi_squared_table<T: Real>(table: &Array<T>, corrected: bool) -> Result<TableTest, NumError> {
    let &[m, n] = table.shape() else {
        return Err(NumError::invalid(format!("a table has rows and columns, not the shape {:?}", table.shape())));
    };
    let o = table.map(T::to_f64)?;
    let (rows, columns) = (o.sum_axis(1)?, o.sum_axis(0)?);
    let all = rows.sum()?;
    if m < 2 || n < 2 || o.iter().any(|x| x < 0.0) || rows.iter().chain(columns.iter()).any(|x| x == 0.0) {
        return Err(NumError::invalid(
            "a table needs two or more rows and columns, none of them all 0, and no negative counts",
        ));
    }
    let expected = rows.insert_axis(1)?.mul(columns.div(all)?.insert_axis(0)?)?;
    let df = ((m - 1) * (n - 1)) as f64;
    let less = if corrected && df == 1.0 { 0.5 } else { 0.0 };
    let parts = o.zip_map(&expected, |o, e| {
        let d = ((o - e).abs() - less).max(0.0);
        // (`max` passes over NaN)
        if o.is_nan() {
            o
        } else {
            d * d / e
        }
    })?;
    let statistic = parts.sum()?;
    Ok(TableTest { test: Test { statistic, p: by_chi_squared(statistic, df), df }, expected })
}

/// The analysis of variance with one factor: could several samples have the same mean?
///
/// ```
/// use brightkiln::num::{stats::anova, Array};
/// let [a, b, c] = [[6.0, 8.0, 7.0], [9.0, 11.0, 10.0], [7.0, 6.0, 8.0]].map(|x| Array::from(x.to_vec()));
/// let test = anova(&[&a, &b, &c])?;
/// assert_eq!(test.df, 2.0);
/// assert!(test.p < 0.05);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn anova<T: Real>(samples: &[&Array<T>]) -> Result<Test, NumError> {
    let all: Vec<Vec<f64>> = samples.iter().map(|a| values(a, 1)).collect::<Result<_, _>>()?;
    let (k, n) = (all.len(), all.iter().map(Vec::len).sum::<usize>());
    if k < 2 || n <= k {
        return Err(NumError::invalid(format!("{n} numbers in {k} samples")));
    }
    // the first number is taken from all, so that digits which they all share do not matter
    let base = all[0][0];
    let all: Vec<Vec<f64>> = all.into_iter().map(|v| v.into_iter().map(|x| x - base).collect()).collect();
    let each: Vec<(f64, f64, f64)> = all.iter().map(|v| (v.len() as f64, spread(v).0, spread(v).1)).collect();
    let mean = pairwise(k, &|i| each[i].0 * each[i].1) / n as f64;
    let between = pairwise(k, &|i| each[i].0 * (each[i].1 - mean) * (each[i].1 - mean));
    let within = pairwise(k, &|i| each[i].2);
    let (df, rest) = ((k - 1) as f64, (n - k) as f64);
    let f = between / df / (within / rest);
    Ok(Test { statistic: f, p: Distribution::f(df, rest).map_or(f64::NAN, |d| d.sf(f)), df })
}

/// The part of all ways at or over `at`, by how many ways there are to each sum.
fn at_or_over(ways: &[f64], at: f64) -> f64 {
    let all: f64 = ways.iter().sum();
    ways.iter().enumerate().filter(|&(i, _)| i as f64 >= at).map(|(_, w)| w).sum::<f64>() / all
}

/// The Mann-Whitney test (Wilcoxon's rank-sum test): is a number of one sample as often larger as it is smaller than one of the other? It goes by the order of the numbers alone, so
/// they need not be normally distributed, and a few that are far out do no harm.
///
/// The statistic is how many pairs there are with the first's larger, equal ones counted half. The chance is exact if there are no equal numbers and one sample has 8 or fewer; else it is by
/// a normal distribution, corrected for equal numbers and for the steps.
///
/// ```
/// use brightkiln::num::{stats::{mann_whitney, Side}, Array};
/// let test = mann_whitney(&Array::from(vec![1.1, 2.2, 3.3]), &Array::from(vec![4.4, 5.5, 60.0]), Side::Less)?;
/// assert_eq!((test.statistic, test.p), (0.0, 0.05)); // one of the 20 orders there are
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn mann_whitney<T: Real>(a: &Array<T>, b: &Array<T>, side: Side) -> Result<Test, NumError> {
    let (mut all, more) = (values(a, 1)?, values(b, 1)?);
    let (m, n) = (all.len(), more.len());
    all.extend(more);
    let (ranks, ties) = ranks(&all)?;
    let (fm, fn_) = (m as f64, n as f64);
    // (sums of halves: exact)
    let u = ranks[..m].iter().sum::<f64>() - fm * (fm + 1.0) * 0.5;
    if u.is_nan() {
        return Ok(Test { statistic: u, p: u, df: f64::NAN });
    }
    let other = fm * fn_ - u;
    let far = match side {
        Side::Both => u.max(other),
        Side::Less => other,
        Side::Greater => u,
    };
    let twice = if side == Side::Both { 2.0 } else { 1.0 };
    let p = if ties == 0.0 && m.min(n) <= 8 && m.max(n) <= 10_000 {
        at_or_over(&orders(m.min(n), m.max(n)), far)
    } else {
        let all = fm + fn_;
        let sd = (fm * fn_ / 12.0 * ((all + 1.0) - ties / (all * (all - 1.0)))).sqrt();
        if sd > 0.0 {
            Distribution::normal(0.0, 1.0)?.sf((far - fm * fn_ * 0.5 - 0.5) / sd)
        } else {
            1.0
        }
    };
    Ok(Test { statistic: u, p: (twice * p).min(1.0), df: f64::NAN })
}

/// In how many orders of `m` and `n` things each number of pairs has the first kind later. For `m` up to 8 and `n` up to 10,000 all of them are under 2^127.
fn orders(m: usize, n: usize) -> Vec<f64> {
    // the product of (1 - x^(n + i)) / (1 - x^i): what goes over on the way comes back, as only the end counts
    let mut ways = vec![0i128; m * n + 1];
    ways[0] = 1;
    for i in 1..=m {
        for k in (n + i..ways.len()).rev() {
            ways[k] = ways[k].wrapping_sub(ways[k - n - i]);
        }
        for k in i..ways.len() {
            ways[k] = ways[k].wrapping_add(ways[k - i]);
        }
    }
    ways.into_iter().map(|w| w as f64).collect()
}

/// Wilcoxon's signed-rank test for differences between pairs: do they lie evenly on both sides of 0? Like [`t_test_pairs`], but by their order alone.
///
/// Differences of 0 are left out. The statistic is the sum of the ranks of those over 0, or for [`Side::Both`] the smaller of that and the other sum. The chance is exact for up to 50 differences without
/// equal sizes, and by a normal distribution for others.
pub fn wilcoxon<T: Real>(differences: &Array<T>, side: Side) -> Result<Test, NumError> {
    let d: Vec<f64> = values(differences, 1)?.into_iter().filter(|&d| d != 0.0).collect();
    if d.is_empty() {
        return Err(NumError::invalid("all the differences are 0"));
    }
    let (ranks, ties) = ranks(&d.iter().map(|d| d.abs()).collect::<Vec<_>>())?;
    let up: f64 = ranks.iter().zip(&d).filter(|(_, d)| **d > 0.0 || d.is_nan()).map(|(r, _)| r).sum();
    if up.is_nan() {
        return Ok(Test { statistic: up, p: up, df: f64::NAN });
    }
    let n = d.len() as f64;
    let down = n * (n + 1.0) * 0.5 - up;
    let (statistic, far, twice) = match side {
        Side::Both => (up.min(down), up.max(down), 2.0),
        Side::Less => (up, down, 1.0),
        Side::Greater => (up, up, 1.0),
    };
    let p = if ties == 0.0 && d.len() <= 50 {
        // in how many ways the ranks 1 to n, each taken or not, add up to each sum
        let mut ways = vec![0.0; d.len() * (d.len() + 1) / 2 + 1];
        ways[0] = 1.0;
        for r in 1..=d.len() {
            for k in (r..ways.len()).rev() {
                ways[k] += ways[k - r];
            }
        }
        at_or_over(&ways, far)
    } else {
        let sd = ((n * (n + 1.0) * (2.0 * n + 1.0) - ties * 0.5) / 24.0).sqrt();
        Distribution::normal(0.0, 1.0)?.sf((far - n * (n + 1.0) * 0.25) / sd)
    };
    Ok(Test { statistic, p: (twice * p).min(1.0), df: f64::NAN })
}

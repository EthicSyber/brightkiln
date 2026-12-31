//! How numbers go together: correlation, and lines and sums through them.

use super::super::linalg;
use super::*;
use crate::ErrorKind;

/// Two lists of the same length, at least `least` long.
pub(super) fn pairs<T: Real>(x: &Array<T>, y: &Array<T>, least: usize) -> Result<(Vec<f64>, Vec<f64>), NumError> {
    if x.len() != y.len() {
        return Err(NumError::invalid(format!("{} numbers beside {}", x.len(), y.len())));
    }
    Ok((values(x, least)?, values(y, least)?))
}

/// The chance of a `t` as far from 0 as this one or further.
pub(super) fn both_sides(t: f64, df: f64) -> f64 {
    if t.is_nan() || df.is_nan() || df <= 0.0 {
        return f64::NAN;
    }
    match Distribution::student_t(df) {
        Ok(d) => 2.0 * d.sf(t.abs()),
        Err(_) => f64::NAN,
    }
}

/// How closely two things go together.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Correlation {
    /// From -1, where one falls as the other grows, over 0 to 1. NaN if one of them is always the same.
    pub r: f64,
    /// The chance of an `r` as far from 0 or further if they had nothing to do with one another.
    pub p: f64,
}

fn correlation(x: &[f64], y: &[f64]) -> Correlation {
    let n = x.len();
    let ((mx, sx), (my, sy)) = (spread(x), spread(y));
    // (each side scaled by itself, so that products do not go over or under)
    let (sx, sy) = (sx.sqrt(), sy.sqrt());
    if !(sx > 0.0 && sy > 0.0) {
        return Correlation { r: f64::NAN, p: f64::NAN };
    }
    let r = pairwise(n, &|i| (x[i] - mx) / sx * ((y[i] - my) / sy)).clamp(-1.0, 1.0);
    if n == 2 {
        // (two points are always on a line)
        return Correlation { r: r.signum(), p: 1.0 };
    }
    // 1 - r^2, with its digits when the points are nearly on a line: from what is left beside it
    let s = r.signum();
    let rest = pairwise(n, &|i| {
        let d = (x[i] - mx) / sx - s * ((y[i] - my) / sy);
        d * d
    });
    let df = (n - 2) as f64;
    let left = if rest < 1e-3 { rest * 0.5 * (1.0 + r.abs()) } else { (1.0 - r) * (1.0 + r) };
    Correlation { r, p: both_sides(r * (df / left).sqrt(), df) }
}

/// Pearson's correlation: how close the points `(x, y)` are to a line.
///
/// ```
/// use brightkiln::num::{stats::pearson, Array};
/// let c = pearson(&Array::from(vec![1.0, 2.0, 3.0, 4.0]), &Array::from(vec![2.0, 4.0, 6.0, 8.5]))?;
/// assert!(c.r > 0.99 && c.p < 0.01);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn pearson<T: Real>(x: &Array<T>, y: &Array<T>) -> Result<Correlation, NumError> {
    let (x, y) = pairs(x, y, 2)?;
    Ok(correlation(&x, &y))
}

/// The ranks of numbers, from 1: equal ones share the mean of theirs. Also the sum of `t^3 - t` over the groups of `t` equal ones. All NaN if one is.
pub(super) fn ranks(v: &[f64]) -> Result<(Vec<f64>, f64), NumError> {
    let mut order: Vec<usize> = room(v.len())?;
    order.extend(0..v.len());
    order.sort_by(|&a, &b| v[a].order(v[b]));
    let mut ranks = room(v.len())?;
    ranks.resize(v.len(), f64::NAN);
    if v.iter().any(|x| x.is_nan()) {
        return Ok((ranks, f64::NAN));
    }
    let (mut from, mut ties) = (0, 0.0);
    while from < order.len() {
        let same = order[from..].iter().take_while(|&&i| v[i] == v[order[from]]).count();
        let t = same as f64;
        ties += t * (t * t - 1.0);
        for &i in &order[from..from + same] {
            ranks[i] = from as f64 + (t + 1.0) * 0.5;
        }
        from += same;
    }
    Ok((ranks, ties))
}

/// Spearman's correlation: whether one grows whenever the other does, along a line or not. It is Pearson's of the ranks.
///
/// ```
/// use brightkiln::num::{stats::spearman, Array};
/// let c = spearman(&Array::from(vec![1, 2, 3, 4]), &Array::from(vec![1, 10, 100, 1000]))?;
/// assert_eq!(c.r, 1.0);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn spearman<T: Real>(x: &Array<T>, y: &Array<T>) -> Result<Correlation, NumError> {
    let (x, y) = pairs(x, y, 2)?;
    Ok(correlation(&ranks(&x)?.0, &ranks(&y)?.0))
}

/// Each row less its mean.
fn centred<T: Real>(a: &Array<T>) -> Result<Array<f64>, NumError> {
    if a.ndim() != 2 || a.shape()[1] == 0 {
        return Err(NumError::invalid(format!(
            "a row for each thing measured is needed, not the shape {:?}",
            a.shape()
        )));
    }
    let a = a.map(T::to_f64)?;
    let a = a.sub(a.mean_axis(1)?.insert_axis(1)?)?;
    a.sub(a.mean_axis(1)?.insert_axis(1)?)
}

/// The covariances of the rows of a matrix with one another: a row for each thing measured, a column for each time, as in NumPy's `cov`. The sums are divided by the
/// number of columns less `ddof`.
pub fn covariance<T: Real>(a: &Array<T>, ddof: usize) -> Result<Array<f64>, NumError> {
    let c = centred(a)?;
    let left = a.shape()[1] as f64 - ddof as f64;
    c.matmul(&c.transpose())?.map(|x| if left > 0.0 { x / left } else { f64::NAN })
}

/// Pearson's correlations of the rows of a matrix with one another. NaN where a row has only one value.
///
/// ```
/// use brightkiln::num::{stats::correlations, Array};
/// let a = Array::new(&[2, 3], vec![1.0, 2.0, 3.0, 6.0, 4.0, 2.0])?;
/// assert!(correlations(&a)?.close(&Array::new(&[2, 2], vec![1.0, -1.0, -1.0, 1.0])?, 0.0, 1e-15)?.all());
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn correlations<T: Real>(a: &Array<T>) -> Result<Array<f64>, NumError> {
    let c = centred(a)?;
    let size = c.mul(&c)?.sum_axis(1)?.map(|x| if x > 0.0 { x.sqrt() } else { f64::NAN })?;
    let c = c.div(size.insert_axis(1)?)?;
    let m = c.shape()[0];
    let r = c.matmul(&c.transpose())?;
    // (1 along the diagonal, whatever the rounding)
    Array::from_fn(&[m, m], |i| {
        let v = r.get(i).unwrap_or(f64::NAN);
        if i[0] == i[1] && !v.is_nan() {
            1.0
        } else {
            v.clamp(-1.0, 1.0)
        }
    })
}

/// A line through points: what [`linear_fit`] finds.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LinearFit {
    /// How much `y` grows for each 1 of `x`.
    pub slope: f64,
    /// `y` where `x` is 0.
    pub intercept: f64,
    /// Pearson's correlation. Its square is the part of `y`'s variance that the line explains.
    pub r: f64,
    /// The chance of so steep a slope if `y` had nothing to do with `x`.
    pub p: f64,
    /// The standard error of the slope.
    pub slope_error: f64,
    /// The standard error of the intercept.
    pub intercept_error: f64,
}

impl LinearFit {
    /// The line at `x`.
    pub fn at(&self, x: f64) -> f64 {
        self.intercept + self.slope * x
    }
}

/// The line that is nearest to points, by the squares of the distances along `y` (SciPy's `linregress`). An error if every `x` is the same.
///
/// ```
/// use brightkiln::num::{stats::linear_fit, Array};
/// let fit = linear_fit(&Array::from(vec![0.0, 1.0, 2.0]), &Array::from(vec![1.0, 3.0, 5.0]))?;
/// assert_eq!((fit.slope, fit.intercept, fit.at(10.0)), (2.0, 1.0, 21.0));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn linear_fit<T: Real>(x: &Array<T>, y: &Array<T>) -> Result<LinearFit, NumError> {
    let (x, y) = pairs(x, y, 2)?;
    let n = x.len();
    let ((mx, sx), (my, _)) = (spread(&x), spread(&y));
    if sx == 0.0 {
        return Err(NumError::invalid("a line through points that are all at the same x"));
    }
    let slope = pairwise(n, &|i| (x[i] - mx) / sx * (y[i] - my));
    let intercept = my - slope * mx;
    let c = correlation(&x, &y);
    let (mut slope_error, mut intercept_error) = (0.0, 0.0);
    if n > 2 {
        // (from what is left of each point, not from 1 - r^2, which has few digits when the line is good)
        let rest = |i: usize| (y[i] - my) - slope * (x[i] - mx);
        let left = pairwise(n, &|i| rest(i) * rest(i));
        slope_error = (left / (n - 2) as f64 / sx).sqrt();
        intercept_error = slope_error * (sx / n as f64 + mx * mx).sqrt();
    }
    // (a level line through points that are all as high has no correlation, and nothing against chance)
    let (r, p) = if c.r.is_nan() && slope == 0.0 { (0.0, 1.0) } else { (c.r, c.p) };
    Ok(LinearFit { slope, intercept, r, p, slope_error, intercept_error })
}

/// What [`regression`] finds.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Regression {
    /// How much of each column makes up `y`: first the constant, if there is one, then one for each column.
    pub coefficients: Array<f64>,
    /// Their standard errors.
    pub errors: Array<f64>,
    /// Each over its standard error.
    pub t: Array<f64>,
    /// The chance of a coefficient so far from 0 if its column had nothing to do with `y`.
    pub p: Array<f64>,
    /// What is left of each `y`.
    pub residuals: Array<f64>,
    /// The standard deviation of the residuals.
    pub residual_std: f64,
    /// The part of `y`'s variance (of its squares, without a constant) that is explained.
    pub r_squared: f64,
    /// The same, corrected for the number of columns, each of which explains a little by chance.
    pub adjusted_r_squared: f64,
    /// How much more the columns explain than chance would.
    pub f: f64,
    /// The chance of so large an `f` if no column had anything to do with `y`.
    pub f_p: f64,
    /// The rows less the coefficients.
    pub df: usize,
}

/// Explains `y` by several things at once: finds the coefficients with which the columns of `x`, a row for each `y`, add up to it best, and how sure they are.
/// With `constant`, a number that is the same for every row is found too.
///
/// It is an error if there are not more rows than coefficients, or if columns make up another one, as then there is no one answer.
///
/// ```
/// use brightkiln::num::{stats::regression, Array};
/// // rent from size and distance
/// let x = Array::new(&[5, 2], vec![50.0, 1.0, 60.0, 5.0, 80.0, 3.0, 100.0, 8.0, 120.0, 2.0])?;
/// let y = Array::from(vec![948.0, 902.0, 1231.0, 1239.0, 1758.0]);
/// let fit = regression(&x, &y, true)?;
/// assert!((fit.coefficients.get(&[1]).unwrap() - 12.0).abs() < 0.5); // about 12 more for each square metre
/// assert!(fit.r_squared > 0.99);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn regression<T: Real>(x: &Array<T>, y: &Array<T>, constant: bool) -> Result<Regression, NumError> {
    if x.ndim() != 2 || x.shape()[0] != y.len() {
        return Err(NumError::invalid(format!(
            "a row for each of {} numbers is needed, not the shape {:?}",
            y.len(),
            x.shape()
        )));
    }
    let (rows, extra) = (x.shape()[0], usize::from(constant));
    let n = x.shape()[1].saturating_add(extra);
    if n == 0 || rows <= n {
        return Err(NumError::invalid(format!("{rows} rows for {n} coefficients")));
    }
    let y = values(y, 0)?;
    // Each column less its mean, if there is a constant, and divided by its size: that takes away most of what makes the equations badly conditioned.
    let mut columns = x.map(T::to_f64)?.transpose().compact()?;
    if columns.iter().chain(y.iter().copied()).any(|v| !v.is_finite()) {
        return Err(NumError::invalid("a regression of numbers that are not finite"));
    }
    let k = n - extra;
    let mut means = vec![0.0; k];
    let (y_mean, y_square) = if constant { spread(&y) } else { (0.0, pairwise(rows, &|i| y[i] * y[i])) };
    let mut sizes = vec![0.0; k];
    let mut v = columns.to_vec();
    for (j, c) in v.chunks_exact_mut(rows).enumerate() {
        let (mean, square) = if constant { spread(c) } else { (0.0, pairwise(rows, &|i| c[i] * c[i])) };
        let before = pairwise(rows, &|i| c[i] * c[i]);
        // (all the same, but for rounding)
        if square <= before * 1e-28 {
            return Err(dependent());
        }
        (means[j], sizes[j]) = (mean, square.sqrt());
        c.iter_mut().for_each(|x| *x = (*x - mean) / sizes[j]);
    }
    columns = Array::new(&[k, rows], v)?;
    let target = Array::from(y.iter().map(|y| y - y_mean).collect::<Vec<_>>());
    let (mut b, mut inverse) = (Array::zeros(&[0])?, Array::zeros(&[0, 0])?);
    if k > 0 {
        let (q, r) = linalg::qr(&columns.transpose(), false)?;
        for j in 0..k {
            // (what a column has beside those before it, against what rounding left when its mean was taken away)
            let own = r.get(&[j, j]).unwrap_or(0.0).abs();
            if own <= 1e-14 * (1.0 + means[j].abs() * (rows as f64).sqrt() / sizes[j]) {
                return Err(dependent());
            }
        }
        inverse = linalg::inv(&r).map_err(|_| dependent())?;
        let solve = |t: &Array<f64>| inverse.matmul(&q.transpose().matmul(t)?);
        b = solve(&target)?;
        // once more, for what rounding left
        let rest = target.sub(columns.transpose().matmul(&b)?)?;
        b = b.add(solve(&rest)?)?;
    }
    let residuals = target.sub(columns.transpose().matmul(&b)?)?;
    let left = residuals.mul(&residuals)?.sum()?;
    let df = rows - n;
    let scale = left / df as f64;
    // the variances are the diagonal of the inverse of (columns times columns), which is `inverse` times itself turned round
    let mut coefficients = vec![];
    let mut errors = vec![];
    let b: Vec<f64> = b.iter().zip(&sizes).map(|(b, s)| b / s).collect();
    if constant {
        coefficients.push(y_mean - pairwise(k, &|j| b[j] * means[j]));
        let along = Array::from(means.iter().zip(&sizes).map(|(m, s)| m / s).collect::<Vec<_>>());
        let part = if k > 0 { along.matmul(&inverse)? } else { Array::zeros(&[0])? };
        errors.push((scale * (1.0 / rows as f64 + part.mul(&part)?.sum()?)).sqrt());
    }
    let own = if k > 0 { inverse.mul(&inverse)?.sum_axis(1)?.to_vec() } else { vec![] };
    coefficients.extend(&b);
    errors.extend(own.iter().zip(&sizes).map(|(v, s)| (scale * v).sqrt() / s));
    let t: Vec<f64> = coefficients.iter().zip(&errors).map(|(b, e)| b / e).collect();
    let p: Vec<f64> = t.iter().map(|&t| both_sides(t, df as f64)).collect();
    let r_squared = 1.0 - left / y_square;
    let (k, free) = (k as f64, df as f64);
    let f = (y_square - left).max(0.0) / k / scale;
    let f_p = Distribution::f(k, free).map_or(f64::NAN, |d| d.sf(f));
    Ok(Regression {
        coefficients: coefficients.into(),
        errors: errors.into(),
        t: t.into(),
        p: p.into(),
        residuals,
        residual_std: scale.sqrt(),
        r_squared,
        adjusted_r_squared: 1.0 - left / free / (y_square / (rows - extra) as f64),
        f,
        f_p,
        df,
    })
}

fn dependent() -> NumError {
    NumError::new(ErrorKind::Invalid, "a column of the regression is made up by the others, or is always the same")
}

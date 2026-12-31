//! The Kolmogorov-Smirnov tests: whether numbers follow a distribution, or two samples the same one.

use super::super::dd::{pow2, scalb};
use super::super::math::exp;
use super::*;
use std::f64::consts::PI;

/// The Kolmogorov-Smirnov test: could these numbers be a sample of this distribution? The statistic is the largest distance between the part of the numbers and the part of the distribution that is under
/// some value.
///
/// The distribution has to be a continuous one, and to be known beforehand: with a mean or a spread taken from the same numbers, the chance comes out too large.
///
/// ```
/// use brightkiln::num::{random::Generator, stats::{ks_test, Distribution}, Array};
/// let bell = Distribution::normal(0.0, 1.0)?;
/// let drawn = Generator::new(1).array(&[1000], &bell)?;
/// assert!(ks_test(&drawn, &bell)?.p > 0.01);
/// assert!(ks_test(&drawn, &Distribution::uniform(-3.0, 3.0)?)?.p < 1e-6);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn ks_test<T: Real>(a: &Array<T>, distribution: &Distribution) -> Result<Test, NumError> {
    if distribution.is_discrete() {
        return Err(NumError::invalid("the Kolmogorov-Smirnov test is for continuous distributions"));
    }
    let mut v = values(a, 1)?;
    sort(&mut v);
    let n = v.len() as f64;
    let mut d = 0.0f64;
    for (i, &x) in v.iter().enumerate() {
        if x.is_nan() {
            return Ok(Test { statistic: x, p: x, df: f64::NAN });
        }
        let part = distribution.cdf(x);
        d = d.max((i + 1) as f64 / n - part).max(part - i as f64 / n);
    }
    Ok(Test { statistic: d, p: beyond(v.len(), d), df: f64::NAN })
}

/// The Kolmogorov-Smirnov test for two samples: could they come from the same distribution, whatever it is? It sees differences in the spread and the shape too, not only in where they lie.
///
/// The chance is exact while the product of the two counts is at most 25 million, and a good approximation for more. Equal numbers in both make it a little too large, on the safe side.
pub fn ks_test_two<T: Real>(a: &Array<T>, b: &Array<T>) -> Result<Test, NumError> {
    let (mut a, mut b) = (values(a, 1)?, values(b, 1)?);
    sort(&mut a);
    sort(&mut b);
    let (m, n) = (a.len(), b.len());
    if a[m - 1].is_nan() || b[n - 1].is_nan() {
        return Ok(Test { statistic: f64::NAN, p: f64::NAN, df: f64::NAN });
    }
    // the distance times m n, a whole number
    let (mut i, mut j, mut most) = (0, 0, 0u128);
    while i < m && j < n {
        let x = a[i].min(b[j]);
        i += a[i..].iter().take_while(|&&v| v <= x).count();
        j += b[j..].iter().take_while(|&&v| v <= x).count();
        most = most.max((i as u128 * n as u128).abs_diff(j as u128 * m as u128));
    }
    let d = most as f64 / (m as f64 * n as f64);
    let p = if m as u128 * n as u128 <= 25_000_000 {
        lattice(m.min(n) as u64, m.max(n) as u64, most as u64)
    } else {
        let (m, n) = (m as f64, n as f64);
        beyond((m / (m + n) * n).round() as usize, d)
    };
    Ok(Test { statistic: d, p, df: f64::NAN })
}

/// Of all ways from (0, 0) to (m, n) by steps of one, the part that somewhere has |i n - j m| at `far` or more.
fn lattice(m: u64, n: u64, far: u64) -> f64 {
    if far == 0 {
        return 1.0;
    }
    let mut row = vec![0.0f64; m as usize + 1];
    for j in 0..=n {
        for i in 0..=m {
            let k = i as usize;
            row[k] = if (i * n).abs_diff(j * m) >= far {
                1.0
            } else if i + j == 0 {
                0.0
            } else {
                // the last step to here came from the left or from below, as often as there are ways to each
                let left = if i > 0 { row[k - 1] * i as f64 } else { 0.0 };
                (left + row[k] * j as f64) / (i + j) as f64
            };
        }
    }
    row[m as usize]
}

/// The chance that the statistic of `n` numbers is `d` or more. (The choice of ways to it is Simard and L'Ecuyer's, "Computing the two-sided Kolmogorov-Smirnov distribution", with wider bounds for the
/// exact ones.)
pub(super) fn beyond(n: usize, d: f64) -> f64 {
    let count = n as f64;
    let t = count * d;
    if t <= 0.5 {
        return 1.0;
    }
    if d >= 1.0 {
        return 0.0;
    }
    if t <= 1.0 {
        // every number has to be near its own place
        let mut inside = 1.0;
        for i in 1..=n {
            inside *= i as f64 / count * (2.0 * t - 1.0);
            if inside < 1e-20 {
                break;
            }
        }
        return 1.0 - inside;
    }
    let size = t * d;
    // far out, the distance is too large on one side only
    if d >= 0.5 || size >= 4.0 || (t > 100.0 && size >= 2.6) {
        return (2.0 * one_side(n, d)).min(1.0);
    }
    let inside = if t <= 100.0 { durbin(n, t) } else { pelz_good(count, d) };
    (1.0 - inside).clamp(0.0, 1.0)
}

/// The chance that the numbers' part is somewhere `d` or more over the distribution's (Smirnov's).
fn one_side(n: usize, d: f64) -> f64 {
    let count = n as f64;
    if n > 200_000 {
        // the limit and its first two corrections: the next would be 1 / n^1.5
        let z = count.sqrt() * d;
        let z2 = z * z;
        return exp(-2.0 * z2 - 2.0 / 3.0 * d + 4.0 / 9.0 * z2 * (1.0 - z2) / count);
    }
    let last = (count * (1.0 - d)).floor() as usize;
    pairwise(last + 1, &|j| {
        let x = d + j as f64 / count;
        if x >= 1.0 {
            return 0.0;
        }
        Distribution::binomial(n as u64, x).map_or(0.0, |b| b.pdf(j as f64)) / x
    }) * d
}

/// The chance of less than `t / n`: Durbin's matrix, by Marsaglia, Tsang and Wang.
fn durbin(n: usize, t: f64) -> f64 {
    let k = t.ceil() as usize;
    let h = k as f64 - t;
    let m = 2 * k - 1;
    let mut fractions = vec![1.0; m + 1]; // 1 / i!
    let mut powers = vec![1.0; m + 1]; // h^i
    for i in 1..=m {
        fractions[i] = fractions[i - 1] / i as f64;
        powers[i] = powers[i - 1] * h;
    }
    let edge = |i: usize| (1.0 - powers[i]) * fractions[i];
    let mut corner = 1.0;
    for _ in 0..m {
        corner *= (2.0 * h - 1.0).max(0.0);
    }
    let step = Array::from_fn(&[m, m], |at| match (at[0], at[1]) {
        (i, 0) if i == m - 1 => (1.0 - 2.0 * powers[m] + corner) * fractions[m],
        (i, 0) => edge(i + 1),
        (i, j) if i == m - 1 => edge(m - j),
        (i, j) if i + 1 >= j => fractions[i + 1 - j],
        _ => 0.0,
    });
    let work = || -> Result<f64, NumError> {
        let (mut step, mut step_scale) = (step?, 0i64);
        let (mut all, mut scale) = (Array::<f64>::eye(m)?, 0i64);
        let level = |a: Array<f64>, scale: &mut i64| {
            let most = a.iter().fold(0.0, f64::max);
            if most < 1e30 {
                return Ok(a);
            }
            let e = (most.to_bits() >> 52) as i32 - 1023;
            *scale += i64::from(e);
            a.map(|x| x * pow2(-e))
        };
        let mut left = n;
        loop {
            if left % 2 == 1 {
                scale += step_scale;
                all = level(all.matmul(&step)?, &mut scale)?;
            }
            left /= 2;
            if left == 0 {
                break;
            }
            step_scale *= 2;
            step = level(step.matmul(&step)?, &mut step_scale)?;
        }
        let mut p = all.get(&[k - 1, k - 1]).unwrap_or(f64::NAN);
        for i in 1..=n {
            p *= i as f64 / n as f64;
            if p < 1e-200 {
                p *= pow2(600);
                scale -= 600;
            }
        }
        Ok(scalb(p, scale.clamp(-4000, 4000) as i32))
    };
    work().unwrap_or(f64::NAN)
}

/// The chance of less than `d` for many numbers: the limit for ever more of them, with three corrections (Pelz and Good), off by about 1 / n^2.
fn pelz_good(n: f64, d: f64) -> f64 {
    let z = n.sqrt() * d;
    let (z2, pi2) = (z * z, PI * PI);
    let (z4, z6) = (z2 * z2, z2 * z2 * z2);
    let mut k = [0.0f64; 4];
    let most = (16.0 * z / PI).ceil() as u32;
    for i in (1..=most).rev() {
        let odd = f64::from(2 * i - 1);
        let (m2, m4) = (odd * odd * pi2 / 4.0, odd * odd * odd * odd * pi2 * pi2 / 16.0);
        let m6 = m2 * m4;
        let e = exp(-m2 / (2.0 * z2));
        k[0] += e;
        k[1] += (m2 - z2) * e;
        k[2] += (6.0 * z6 + 2.0 * z4 + (2.0 * z4 - 5.0 * z2) * m2 + (1.0 - 2.0 * z2) * m4) * e;
        k[3] += (-30.0 * z6 - 90.0 * z4 * z4
            + (135.0 * z4 - 96.0 * z6) * m2
            + (212.0 * z4 - 60.0 * z2) * m4
            + (5.0 - 30.0 * z2) * m6)
            * e;
    }
    let root = (2.0 * PI).sqrt();
    k[0] *= root / z;
    k[1] *= root / (6.0 * z4);
    k[2] *= root / (72.0 * z6 * z);
    k[3] *= root / (6480.0 * z6 * z4);
    for i in (1..=most).rev() {
        let m2 = f64::from(i) * f64::from(i) * pi2;
        let e = exp(-m2 / (2.0 * z2)) * m2 * root;
        k[2] -= e / (36.0 * z2 * z);
        k[3] += (3.0 * z2 - m2) * e / (216.0 * z6);
    }
    k[0] + (k[1] + (k[2] + k[3] / n.sqrt()) / n.sqrt()) / n.sqrt()
}

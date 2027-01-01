//! `P A = L U`, and what comes of it: solving, inverses, determinants. And Cholesky's `L Lᴴ`.

use super::super::math;
use super::super::NumError;
use super::mat::{add, dot, exponent, multiply, reflect_rows, shift, Mat, Work, EPS};
use super::product::fast;

/// The columns that are eliminated before the rest of the matrix hears of it.
const PANEL: usize = 48;

/// `a` becomes `U` with `L` (less its ones) below. Gives which row of the old matrix each row was.
pub(super) fn factor<W: Work>(a: &mut Mat<W>) -> Result<Vec<usize>, NumError> {
    let (m, n) = (a.m, a.n);
    let mut order: Vec<usize> = (0..m).collect();
    let steps = m.min(n);
    for left in (0..steps).step_by(PANEL) {
        let right = (left + PANEL).min(steps);
        fast(false, || {
            for k in left..right {
                let mut best = (k, 0.0);
                for i in k..m {
                    let x = a.at(i, k);
                    let size = x.re().abs() + x.im().abs();
                    if size > best.1 {
                        best = (i, size);
                    }
                }
                if best.1 == 0.0 {
                    continue;
                }
                if best.0 != k {
                    let (x, y) = a.two(k, best.0);
                    x.swap_with_slice(y);
                    order.swap(k, best.0);
                }
                let pivot = a.at(k, k);
                for i in k + 1..m {
                    let (y, x) = a.two(i, k);
                    let l = y[k] / pivot;
                    y[k] = l;
                    add(&mut y[k + 1..right], -l, &x[k + 1..right]);
                }
            }
            // the panel's rows of U, to the right of it
            for k in left..right {
                for i in k + 1..right {
                    let (y, x) = a.two(i, k);
                    let l = y[k];
                    add(&mut y[right..], -l, &x[right..]);
                }
            }
        });
        if right < m && right < n {
            let low = part(a, right..m, left..right)?;
            let up = part(a, left..right, right..n)?;
            let (rows, width, columns) = (m - right, right - left, n - right);
            multiply(
                (rows, width, columns),
                (&low.v, width),
                (&up.v, columns),
                (&mut a.v[right * n + right..], n),
                true,
            )?;
        }
    }
    Ok(order)
}

/// A copy of some rows and columns.
fn part<W: Work>(
    a: &Mat<W>,
    rows: std::ops::Range<usize>,
    columns: std::ops::Range<usize>,
) -> Result<Mat<W>, NumError> {
    let mut out = Mat::zeros(rows.len(), columns.len())?;
    for (k, i) in rows.enumerate() {
        out.row_mut(k).copy_from_slice(&a.row(i)[columns.clone()]);
    }
    Ok(out)
}

/// Triangles of fewer rows than this are solved a row at a time.
const SMALL: usize = 32;

/// `x` becomes the solution of `T X = x`, for the lower triangle of `t` or the upper one; with `unit` its diagonal counts as ones. `x` has `n` columns.
pub(super) fn triangle<W: Work>(t: &Mat<W>, lower: bool, unit: bool, x: &mut [W], n: usize) -> Result<(), NumError> {
    if n == 0 {
        return Ok(());
    }
    half(t, (0, t.m.min(t.n)), lower, unit, x, n)
}

fn half<W: Work>(
    t: &Mat<W>,
    (from, to): (usize, usize),
    lower: bool,
    unit: bool,
    x: &mut [W],
    n: usize,
) -> Result<(), NumError> {
    let k = to - from;
    if k <= SMALL {
        fast(false, || {
            let mut one = |i: usize, done: std::ops::Range<usize>| {
                for j in done {
                    let (y, x) = pair(x, i - from, j - from, n);
                    add(y, -t.at(i, j), x);
                }
                if !unit {
                    let d = t.at(i, i);
                    x[(i - from) * n..][..n].iter_mut().for_each(|x| *x = *x / d);
                }
            };
            if lower {
                (from..to).for_each(|i| one(i, from..i));
            } else {
                (from..to).rev().for_each(|i| one(i, i + 1..to));
            }
        });
        return Ok(());
    }
    // the half that stands alone, what it takes from the other, and that one
    let mid = from + k / 2;
    let (top, bottom) = x.split_at_mut((mid - from) * n);
    let (above, below) = (mid - from, to - mid);
    if lower {
        half(t, (from, mid), lower, unit, top, n)?;
        multiply((below, above, n), (&t.v[mid * t.n + from..], t.n), (top, n), (bottom, n), true)?;
        half(t, (mid, to), lower, unit, bottom, n)
    } else {
        half(t, (mid, to), lower, unit, bottom, n)?;
        multiply((above, below, n), (&t.v[from * t.n + mid..], t.n), (bottom, n), (top, n), true)?;
        half(t, (from, mid), lower, unit, top, n)
    }
}

/// Row `i`, to change, and row `j`.
#[inline(always)]
fn pair<W>(x: &mut [W], i: usize, j: usize, n: usize) -> (&mut [W], &[W]) {
    if i < j {
        let (a, b) = x.split_at_mut(j * n);
        (&mut a[i * n..][..n], &b[..n])
    } else {
        let (a, b) = x.split_at_mut(i * n);
        (&mut b[..n], &a[j * n..][..n])
    }
}

/// Is the matrix, whose factors these are, singular as far as `f64` can tell? That is so if a change of each number in its last digits
/// could make any solution something else altogether: if the largest row of `|A⁻¹| |A|` is more than `1 / eps`. Rows and columns of quite different
/// sizes alone do not make it so. The size of the inverse is estimated by Hager's method, as LAPACK does.
pub(super) fn singular<W: Work>(a: &Mat<W>, lu: &Mat<W>, order: &[usize]) -> Result<bool, NumError> {
    let n = a.n;
    if (0..n).any(|i| lu.at(i, i).abs() == 0.0) {
        return Ok(true);
    }
    if n < 2 {
        return Ok(false);
    }
    // each column's largest number as 1
    let columns: Vec<f64> = (0..n)
        .map(|j| {
            let top = (0..n).fold(0.0f64, |t, i| t.max(a.at(i, j).re().abs()).max(a.at(i, j).im().abs()));
            shift(1.0, -exponent(top))
        })
        .collect();
    let rows: Vec<f64> = (0..n).map(|i| a.row(i).iter().zip(&columns).fold(0.0, |s, (x, c)| s + x.abs() * c)).collect();
    // The largest row of `B = C⁻¹ A⁻¹ R` is the largest column of its adjoint `Bᴴ = R A⁻ᴴ C⁻¹`.
    let adjoint = lu.adjoint()?;
    let there = |x: &mut Vec<W>| -> Result<(), NumError> {
        // Bᴴ x
        x.iter_mut().zip(&columns).for_each(|(x, c)| *x = x.times(1.0 / c));
        triangle(&adjoint, true, false, x, 1)?;
        triangle(&adjoint, false, true, x, 1)?;
        let y = x.clone();
        order.iter().zip(&y).for_each(|(&i, &y)| x[i] = y);
        x.iter_mut().zip(&rows).for_each(|(x, r)| *x = x.times(*r));
        Ok(())
    };
    let back = |x: &mut Vec<W>| -> Result<(), NumError> {
        // B x
        x.iter_mut().zip(&rows).for_each(|(x, r)| *x = x.times(*r));
        *x = order.iter().map(|&i| x[i]).collect();
        triangle(lu, true, true, x, 1)?;
        triangle(lu, false, false, x, 1)?;
        x.iter_mut().zip(&columns).for_each(|(x, c)| *x = x.times(1.0 / c));
        Ok(())
    };
    unsure(n, there, back)
}

/// Is the largest column of a matrix, of which only products with it (`there`) and with its conjugate transpose (`back`) are at hand, more than `1 / eps`, as far as Hager's
/// method can tell?
pub(in super::super) fn unsure<W: Work>(
    n: usize,
    mut there: impl FnMut(&mut Vec<W>) -> Result<(), NumError>,
    mut back: impl FnMut(&mut Vec<W>) -> Result<(), NumError>,
) -> Result<bool, NumError> {
    if n < 2 {
        return Ok(false);
    }
    let size = |x: &[W]| x.iter().fold(0.0, |s, x| s + x.abs());
    let mut x = vec![W::of(1.0 / n as f64); n];
    let mut most = 0.0f64;
    let mut last = n;
    for _ in 0..5 {
        there(&mut x)?;
        let s = size(&x);
        // (infinite or NaN: beyond all numbers)
        if !(s.is_finite()) {
            return Ok(true);
        }
        if s <= most {
            break;
        }
        most = s;
        x.iter_mut().for_each(|x| {
            let r = x.abs();
            *x = if r > 0.0 { x.times(1.0 / r) } else { W::one() };
        });
        back(&mut x)?;
        let Some((j, _)) = x.iter().map(|x| x.abs()).enumerate().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        else {
            break;
        };
        if j == last {
            break;
        }
        last = j;
        x.iter_mut().for_each(|x| *x = W::default());
        x[j] = W::one();
    }
    // and once more from numbers that no estimate as above falls for
    let mut x: Vec<W> =
        (0..n).map(|i| W::of((1.0 + i as f64 / (n - 1) as f64) * if i % 2 == 0 { 1.0 } else { -1.0 })).collect();
    there(&mut x)?;
    let most = most.max(size(&x) * 2.0 / (3.0 * n as f64));
    Ok(!(most.is_finite() && most * EPS < 1.0))
}

/// The product of the numbers on the diagonal of a triangle as a number near 1 and the power of 2 it is to be taken times.
pub(in super::super) fn determinant<W: Work>(diagonal: impl Iterator<Item = W>) -> (W, i64) {
    let (mut det, mut power) = (W::one(), 0i64);
    for x in diagonal {
        det = det * x;
        let top = det.re().abs().max(det.im().abs());
        if top == 0.0 {
            return (W::default(), 0);
        }
        let e = exponent(top);
        det = det.times(shift(1.0, -e));
        power += i64::from(e);
    }
    (det, power)
}

/// Does an order come from an odd number of swaps?
pub(in super::super) fn swaps(order: &[usize]) -> bool {
    // each cycle of even length is an odd number of them
    let (mut seen, mut odd) = (vec![false; order.len()], false);
    for i in 0..order.len() {
        let (mut k, mut length) = (i, 0);
        while !seen[k] {
            seen[k] = true;
            k = order[k];
            length += 1;
        }
        odd ^= length > 0 && length % 2 == 0;
    }
    odd
}

/// The natural logarithm of `x * 2^e`.
pub(in super::super) fn log(x: f64, e: i64) -> f64 {
    math::ln(x) + e as f64 * std::f64::consts::LN_2
}

/// `L` with `L Lᴴ = A`, from the lower triangle of `a`; `None` if there is none.
pub(super) fn cholesky<W: Work>(a: &Mat<W>) -> Result<Option<Mat<W>>, NumError> {
    let n = a.n;
    let mut l = Mat::zeros(n, n)?;
    // (its conjugate, so that a dot product is one of two rows)
    let mut c = Mat::<W>::zeros(n, n)?;
    let mut fine = true;
    for left in (0..n).step_by(PANEL) {
        let right = (left + PANEL).min(n);
        // what the columns to the left take from this panel
        let mut p = part(a, left..n, left..right)?;
        let (rows, width) = (n - left, right - left);
        let turned = part(&c, left..right, 0..left)?.transposed()?;
        multiply((rows, left, width), (&l.v[left * n..], n), (&turned.v, width), (&mut p.v, width), true)?;
        fast(false, || {
            for i in left..n {
                for j in left..right.min(i + 1) {
                    let s = p.at(i - left, j - left) - dot(&l.row(i)[left..j], &c.row(j)[left..j]);
                    let x = if i > j {
                        s.times(1.0 / l.at(j, j).re())
                    } else if s.re() > 0.0 {
                        W::of(s.re().sqrt())
                    } else {
                        fine = false;
                        return;
                    };
                    l.put(i, j, x);
                    c.put(i, j, x.conj());
                }
            }
        });
        if !fine {
            return Ok(None);
        }
    }
    Ok(Some(l))
}

/// The reflections of `A = Q R`, the triangle left in `a`.
pub(super) fn qr<W: Work>(a: &mut Mat<W>) -> Result<super::mat::Reflections<W>, NumError> {
    use super::mat::{reflect, Reflections, PANEL};
    let (m, n) = (a.m, a.n);
    let steps = m.min(n);
    let mut q = Reflections::new(m, 0, steps)?;
    let (mut v, mut w) = (Vec::new(), Vec::new());
    for left in (0..steps).step_by(PANEL) {
        let right = (left + PANEL).min(steps);
        let mut these = Reflections::new(m, left, right - left)?;
        for k in left..right {
            v.clear();
            v.extend((k..m).map(|i| a.at(i, k)));
            let (tau, beta) = reflect(&mut v);
            a.put(k, k, W::of(beta));
            (k + 1..m).for_each(|i| a.put(i, k, W::default()));
            if k + 1 < right {
                let rest = &mut a.v[k * n + k + 1..];
                fast(false, || reflect_rows(&v, tau.conj(), rest, n, right - k - 1, &mut w));
            }
            these.push(&v, tau);
            q.push(&v, tau);
        }
        if right < n {
            these.apply(&mut a.v[right..], n, n - right, true)?;
        }
    }
    Ok(q)
}

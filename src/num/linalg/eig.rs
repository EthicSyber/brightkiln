//! Eigenvalues of any square matrix: to one with a single diagonal below the main one by reflections, and from there to a triangle by the QR
//! method (for real matrices with Francis's double steps, which keep to real numbers).

use super::super::element::Complex;
use super::super::math::hypot;
use super::super::NumError;
use super::eigh::no_end;
use super::mat::{add, dot, length, multiply, reflect, shift, Mat, Reflections, Work, EPS};
use super::product::fast;

type C = Complex<f64>;

/// Steps for one value before giving up.
const MOST: usize = 90;

/// The eigenvalues, and with `vectors` a column of length 1 for each.
pub(super) fn eig<W: Triangular>(mut a: Mat<W>, vectors: bool) -> Result<(Vec<C>, Option<Mat<C>>), NumError> {
    let old = if vectors { Some(a.clone()) } else { None };
    let sizes = balance(&mut a)?;
    let out = balanced(a, &sizes, vectors)?;
    let (Some(old), Some(v)) = (old, &out.1) else { return Ok(out) };
    if sizes.iter().all(|&e| e == 0) {
        return Ok(out);
    }
    // Balancing makes most values more exact. But going back, small errors become large ones where rows and columns were scaled very differently:
    // if so, the matrix as it was does better.
    let n = old.n;
    let mut left = W::mixed(&old, v)?;
    for i in 0..n {
        left.row_mut(i).iter_mut().zip(v.row(i)).zip(&out.0).for_each(|((x, &v), &w)| *x = *x - v * w);
    }
    if length(&left.v) <= 4.0 * EPS * (n as f64) * length(&old.v) {
        return Ok(out);
    }
    balanced(old, &vec![0; n], true)
}

/// The same for a matrix that was scaled by powers of 2.
fn balanced<W: Triangular>(mut a: Mat<W>, sizes: &[i32], vectors: bool) -> Result<(Vec<C>, Option<Mat<C>>), NumError> {
    let n = a.n;
    let q = hessenberg(&mut a, vectors)?;
    // (its rows and columns changed over, so that columns are turned as rows)
    let mut z = if vectors { Some(q.columns(n)?.transposed()?) } else { None };
    let values = W::triangle(&mut a, z.as_mut())?;
    let Some(z) = z else { return Ok((values, None)) };
    let x = back(&a, &values)?;
    let z = z.transposed()?;
    let mut v = W::mixed(&z, &x)?;
    drop((a, z, x));
    let mut column = Vec::new();
    for (j, value) in values.iter().enumerate() {
        column.clear();
        column.extend((0..n).map(|i| v.at(i, j).times(shift(1.0, sizes[i]))));
        let size = length(&column);
        let mut k = C::of(1.0 / size);
        if value.im != 0.0 || column.iter().any(|x| x.im != 0.0) {
            // the largest number is made real
            let top = column.iter().fold(C::default(), |t, &x| if x.square() > t.square() { x } else { t });
            k = top.conj().times(1.0 / top.abs()).times(1.0 / size);
        }
        for (i, &x) in column.iter().enumerate() {
            v.put(i, j, x * k);
        }
    }
    Ok((values, Some(v)))
}

/// Multiplies rows and divides columns by powers of 2 until each row is about as large as its column, which makes the eigenvalues more exact.
/// Gives the powers.
fn balance<W: Work>(a: &mut Mat<W>) -> Result<Vec<i32>, NumError> {
    let n = a.n;
    let mut sizes = vec![0; n];
    for _ in 0..100 {
        let mut changed = false;
        for (i, size) in sizes.iter_mut().enumerate() {
            let mut c = 0.0;
            for k in 0..n {
                c += if k == i { 0.0 } else { a.at(k, i).square() };
            }
            let r = a.row(i).iter().enumerate().fold(0.0, |s, (k, x)| if k == i { s } else { s + x.square() });
            let (c, r) = (c.sqrt(), r.sqrt());
            if c < 1e-140 || r < 1e-140 {
                continue;
            }
            // by 2^e: the column larger, the row smaller
            let e = (super::mat::exponent(r / c) as f64 / 2.0).round() as i32;
            let f = shift(1.0, e);
            if e == 0 || *size + e > 300 || *size + e < -300 || (c * f + r / f) >= 0.95 * (c + r) {
                continue;
            }
            changed = true;
            *size += e;
            a.row_mut(i).iter_mut().for_each(|x| *x = x.times(1.0 / f));
            for k in 0..n {
                a.put(k, i, a.at(k, i).times(f));
            }
        }
        if !changed {
            break;
        }
    }
    Ok(sizes)
}

/// `Qᴴ A Q` with zeros from the second diagonal below the main one on.
fn hessenberg<W: Work>(a: &mut Mat<W>, vectors: bool) -> Result<Reflections<W>, NumError> {
    let n = a.n;
    let mut q = Reflections::new(n, 1, if vectors { n.saturating_sub(1) } else { 0 })?;
    let (mut v, mut vc, mut w) = (Vec::new(), Vec::new(), Vec::new());
    for k in 0..n.saturating_sub(1) {
        v.clear();
        v.extend((k + 1..n).map(|i| a.at(i, k)));
        let (tau, beta) = reflect(&mut v);
        a.put(k + 1, k, W::of(beta));
        (k + 2..n).for_each(|i| a.put(i, k, W::default()));
        fast(false, || {
            vc.clear();
            vc.extend(v.iter().map(|x| x.conj()));
            super::mat::reflect_rows(&v, tau.conj(), &mut a.v[(k + 1) * n + k + 1..], n, n - k - 1, &mut w);
            for i in 0..n {
                let row = &mut a.v[i * n + k + 1..][..n - k - 1];
                let y = dot(row, &v);
                add(row, -(tau * y), &vc);
            }
        });
        if vectors {
            q.push(&v, tau);
        }
    }
    Ok(q)
}

/// The two kinds of matrices, each with its own way to a triangle.
pub trait Triangular: Work {
    /// `h` becomes a triangle (a real one with blocks of 2 by 2 on its diagonal for pairs of complex values), and the rows of `z` are turned along.
    #[doc(hidden)]
    #[allow(private_interfaces)]
    fn triangle(h: &mut Mat<Self>, z: Option<&mut Mat<Self>>) -> Result<Vec<C>, NumError>;
    /// `z x`
    #[doc(hidden)]
    #[allow(private_interfaces)]
    fn mixed(z: &Mat<Self>, x: &Mat<C>) -> Result<Mat<C>, NumError>;
}

impl Triangular for C {
    #[allow(private_interfaces)]
    fn triangle(h: &mut Mat<C>, mut z: Option<&mut Mat<C>>) -> Result<Vec<C>, NumError> {
        let n = h.n;
        let whole = z.is_some();
        let mut end = n.saturating_sub(1);
        let mut steps = 0;
        while end > 0 {
            let l = start(h, end);
            if l == end {
                end -= 1;
                steps = 0;
                continue;
            }
            steps += 1;
            if steps > MOST {
                return Err(no_end("eigenvalues"));
            }
            let corner = h.at(end, end);
            let by = if steps % 10 == 0 {
                corner + C::of(0.75 * h.at(end, end - 1).abs())
            } else {
                // the eigenvalue of the last 2 by 2 that is nearer to its last number
                let (a, b, c) = (h.at(end - 1, end - 1), h.at(end - 1, end), h.at(end, end - 1));
                let half = (a - corner).times(0.5);
                let root = (half * half + b * c).sqrt();
                let below = if half.re * root.re + half.im * root.im >= 0.0 { half + root } else { half - root };
                if below == C::default() {
                    corner
                } else {
                    corner - b * c / below
                }
            };
            let (top, last) = if whole { (0, n) } else { (l, end + 1) };
            for k in l..end {
                let (f, g) =
                    if k == l { (h.at(l, l) - by, h.at(l + 1, l)) } else { (h.at(k, k - 1), h.at(k + 1, k - 1)) };
                // [c s; -s̄ c] turns (f, g) into (r, 0)
                let (size, under) = (f.abs(), g.abs());
                let r = hypot(size, under);
                let (c, s) = if under == 0.0 {
                    (1.0, C::default())
                } else if size == 0.0 {
                    (0.0, g.conj().times(1.0 / under))
                } else {
                    (size / r, f.times(1.0 / size) * g.conj().times(1.0 / r))
                };
                fast(false, || {
                    let from = k.max(l + 1) - 1;
                    let (x, y) = h.two(k, k + 1);
                    turn(&mut x[from..last], &mut y[from..last], c, s);
                    if k > l {
                        y[k - 1] = C::default();
                    }
                    for i in top..(k + 3).min(end + 1) {
                        let row = &mut h.v[i * n + k..][..2];
                        let (x, y) = (row[0], row[1]);
                        row[0] = x.times(c) + y * s.conj();
                        row[1] = y.times(c) - x * s;
                    }
                    if let Some(z) = z.as_deref_mut() {
                        let (x, y) = z.two(k, k + 1);
                        turn(x, y, c, s.conj());
                    }
                });
            }
        }
        Ok((0..n).map(|i| h.at(i, i)).collect())
    }

    #[allow(private_interfaces)]
    fn mixed(z: &Mat<C>, x: &Mat<C>) -> Result<Mat<C>, NumError> {
        z.times(x)
    }
}

/// `(x, y)` becomes `(c x + s y, c y - s̄ x)`.
#[inline(always)]
fn turn(x: &mut [C], y: &mut [C], c: f64, s: C) {
    for (x, y) in x.iter_mut().zip(y) {
        (*x, *y) = (x.times(c) + *y * s, y.times(c) - *x * s.conj());
    }
}

/// Where the last block that hangs together begins, up to row `end`; the number before it becomes 0.
fn start<W: Work>(h: &mut Mat<W>, end: usize) -> usize {
    let size = |x: W| x.re().abs() + x.im().abs();
    for l in (1..=end).rev() {
        let below = size(h.at(l, l - 1));
        if below == 0.0 {
            return l;
        }
        let (a, b) = (h.at(l - 1, l - 1), h.at(l, l));
        let mut near = size(a) + size(b);
        if near == 0.0 {
            near += if l >= 2 { size(h.at(l - 1, l - 2)) } else { 0.0 };
            near += if l < end { size(h.at(l + 1, l)) } else { 0.0 };
        }
        // Ahues and Tisseur's rule: small beside its neighbours, and beside what it would do to the values
        let across = size(h.at(l - 1, l));
        let (high, low) = (below.max(across), below.min(across));
        let (p, q) = (size(b).max(size(a - b)), size(b).min(size(a - b)));
        let s = p + high;
        if below <= f64::MIN_POSITIVE
            || below <= EPS * near && low * (high / s) <= (EPS * (q * (p / s))).max(f64::MIN_POSITIVE)
        {
            h.put(l, l - 1, W::default());
            return l;
        }
    }
    0
}

impl Triangular for f64 {
    #[allow(private_interfaces)]
    fn triangle(h: &mut Mat<f64>, mut z: Option<&mut Mat<f64>>) -> Result<Vec<C>, NumError> {
        let n = h.n;
        let whole = z.is_some();
        let mut values = vec![C::default(); n];
        let mut left = n;
        let mut steps = 0;
        while left > 0 {
            let end = left - 1;
            let l = start(h, end);
            if l == end {
                values[end] = C::of(h.at(end, end));
                left -= 1;
                steps = 0;
                continue;
            }
            let (top, last) = if whole { (0, n) } else { (l, end + 1) };
            if l + 1 == end {
                pair(h, z.as_deref_mut(), l, (top, last), &mut values);
                left -= 2;
                steps = 0;
                continue;
            }
            steps += 1;
            if steps > MOST {
                return Err(no_end("eigenvalues"));
            }
            // the shifts: the values of the last 2 by 2 (or, if that leads nowhere, some others)
            let (a, b, c, d) = if steps % 20 == 10 {
                let s = h.at(l + 1, l).abs() + h.at(l + 2, l + 1).abs();
                (0.75 * s + h.at(l, l), -0.4375 * s, s, 0.75 * s + h.at(l, l))
            } else if steps % 20 == 0 {
                let s = h.at(end, end - 1).abs() + h.at(end - 1, end - 2).abs();
                (0.75 * s + h.at(end, end), -0.4375 * s, s, 0.75 * s + h.at(end, end))
            } else {
                (h.at(end - 1, end - 1), h.at(end - 1, end), h.at(end, end - 1), h.at(end, end))
            };
            let ([r1, r2], im) = shifts(a, b, c, d);
            // where to begin: from the first row, or later if two numbers in a row are small
            let mut m = end - 2;
            let mut v;
            loop {
                let (hm, below) = (h.at(m, m), h.at(m + 1, m));
                let s = (hm - r2).abs() + im.abs() + below.abs();
                let g = below / s;
                v = [
                    g * h.at(m, m + 1) + (hm - r1) * ((hm - r2) / s) + im * (im / s),
                    g * (hm + h.at(m + 1, m + 1) - r1 - r2),
                    g * h.at(m + 2, m + 1),
                ];
                let s = v[0].abs() + v[1].abs() + v[2].abs();
                if s > 0.0 {
                    v.iter_mut().for_each(|v| *v /= s);
                }
                if m == l {
                    break;
                }
                let near = h.at(m - 1, m - 1).abs() + hm.abs() + h.at(m + 1, m + 1).abs();
                if h.at(m, m - 1).abs() * (v[1].abs() + v[2].abs()) <= EPS * v[0].abs() * near {
                    break;
                }
                m -= 1;
            }
            for k in m..end {
                let r = 3.min(end - k + 1);
                if k > m {
                    v = [h.at(k, k - 1), h.at(k + 1, k - 1), if r == 3 { h.at(k + 2, k - 1) } else { 0.0 }];
                }
                let (tau, beta) = reflect(&mut v[..r]);
                if k > m {
                    h.put(k, k - 1, beta);
                    (1..r).for_each(|i| h.put(k + i, k - 1, 0.0));
                } else if m > l {
                    h.put(k, k - 1, h.at(k, k - 1) * (1.0 - tau));
                }
                let v = &v[..r];
                fast(false, || {
                    mix(&mut h.v[k * n..][..r * n], n, (k, last), v, tau);
                    for i in top..(k + 4).min(end + 1) {
                        let row = &mut h.v[i * n + k..][..r];
                        let s = tau * row.iter().zip(v).fold(0.0, |s, (x, v)| s + x * v);
                        row.iter_mut().zip(v).for_each(|(x, v)| *x -= s * v);
                    }
                    if let Some(z) = z.as_deref_mut() {
                        mix(&mut z.v[k * n..][..r * n], n, (0, n), v, tau);
                    }
                });
            }
        }
        Ok(values)
    }

    #[allow(private_interfaces)]
    fn mixed(z: &Mat<f64>, x: &Mat<C>) -> Result<Mat<C>, NumError> {
        let n = z.n;
        let mut parts = [Mat::<f64>::zeros(n, n)?, Mat::<f64>::zeros(n, n)?];
        for (k, out) in parts.iter_mut().enumerate() {
            let mut part = Mat::<f64>::zeros(n, n)?;
            part.v.iter_mut().zip(&x.v).for_each(|(p, x)| *p = if k == 0 { x.re } else { x.im });
            multiply((n, n, n), (&z.v, n), (&part.v, n), (&mut out.v, n), false)?;
        }
        let mut out = Mat::zeros(n, n)?;
        out.v.iter_mut().zip(parts[0].v.iter().zip(&parts[1].v)).for_each(|(o, (&re, &im))| *o = C::new(re, im));
        Ok(out)
    }
}

/// Reflects 2 or 3 neighbouring rows of length `n`, from one column to another.
#[inline(always)]
fn mix(rows: &mut [f64], n: usize, (from, to): (usize, usize), v: &[f64], tau: f64) {
    let (a, rest) = rows.split_at_mut(n);
    if let [_, v1, v2] = *v {
        let (b, c) = rest.split_at_mut(n);
        for ((a, b), c) in a[from..to].iter_mut().zip(&mut b[from..to]).zip(&mut c[from..to]) {
            let s = tau * (*a + v1 * *b + v2 * *c);
            *a -= s;
            *b -= s * v1;
            *c -= s * v2;
        }
    } else if let [_, v1] = *v {
        for (a, b) in a[from..to].iter_mut().zip(&mut rest[from..to]) {
            let s = tau * (*a + v1 * *b);
            *a -= s;
            *b -= s * v1;
        }
    }
}

/// The two values of `[a b; c d]`: their real parts, and the imaginary part of the first. Two real ones are both taken as the one nearer to `d`.
fn shifts(a: f64, b: f64, c: f64, d: f64) -> ([f64; 2], f64) {
    let s = a.abs() + b.abs() + c.abs() + d.abs();
    if s == 0.0 {
        return ([0.0; 2], 0.0);
    }
    let (a, b, c, d) = (a / s, b / s, c / s, d / s);
    let half = (a + d) / 2.0;
    let det = (a - half) * (d - half) - b * c;
    let root = det.abs().sqrt();
    if det >= 0.0 {
        return ([half * s; 2], root * s);
    }
    let (x, y) = (half + root, half - root);
    let near = if (x - d).abs() <= (y - d).abs() { x } else { y };
    ([near * s; 2], 0.0)
}

/// A block of 2 by 2 left on its own, from row `k`: two real values, for which it is made a triangle, or a pair of complex ones.
fn pair(h: &mut Mat<f64>, z: Option<&mut Mat<f64>>, k: usize, (top, last): (usize, usize), values: &mut [C]) {
    let (a, b, c, d) = (h.at(k, k), h.at(k, k + 1), h.at(k + 1, k), h.at(k + 1, k + 1));
    let p = 0.5 * (a - d);
    let inner = p * p + b * c;
    if inner < 0.0 {
        let (re, im) = (d + p, (-inner).sqrt());
        values[k] = C::new(re, im);
        values[k + 1] = C::new(re, -im);
        return;
    }
    let x = p + inner.sqrt().copysign(p);
    let r = hypot(x, c);
    let (cos, sin) = (x / r, c / r);
    let turn = |x: &mut [f64], y: &mut [f64]| {
        for (x, y) in x.iter_mut().zip(y) {
            (*x, *y) = (cos * *x + sin * *y, cos * *y - sin * *x);
        }
    };
    let (up, down) = h.two(k, k + 1);
    turn(&mut up[k..last], &mut down[k..last]);
    for i in top..k + 2 {
        let (x, y) = (h.at(i, k), h.at(i, k + 1));
        h.put(i, k, cos * x + sin * y);
        h.put(i, k + 1, cos * y - sin * x);
    }
    h.put(k + 1, k, 0.0);
    if let Some(z) = z {
        let (x, y) = z.two(k, k + 1);
        turn(x, y);
    }
    values[k] = C::of(h.at(k, k));
    values[k + 1] = C::of(h.at(k + 1, k + 1));
}

/// The eigenvectors of a triangle (with blocks of 2 by 2 for pairs of complex values), a column for each.
fn back<W: Work>(t: &Mat<W>, values: &[C]) -> Result<Mat<C>, NumError> {
    let n = t.n;
    let up = |x: W| C::new(x.re(), x.im());
    let top = t.v.iter().fold(0.0f64, |m, x| m.max(x.re().abs()).max(x.im().abs()));
    let least = (EPS * top).max(f64::MIN_POSITIVE / EPS);
    // (columns as rows)
    let columns = t.transposed()?;
    let block = |i: usize| i > 0 && t.at(i, i - 1).abs() != 0.0;
    let mut out = Mat::<C>::zeros(n, n)?;
    let mut x = vec![C::default(); n];
    for (j, &value) in values.iter().enumerate() {
        if block(j) {
            // the other of its pair, with the conjugate vector
            for i in 0..n {
                out.put(i, j, out.at(i, j - 1).conj());
            }
            continue;
        }
        x.iter_mut().for_each(|x| *x = C::default());
        let two = j + 1 < n && block(j + 1);
        let take = |x: &mut [C], from: usize, k: C, rows: usize| {
            for (x, &t) in x[..rows].iter_mut().zip(columns.row(from)) {
                *x = *x - k * up(t);
            }
        };
        if two {
            let (a, b, c, d) = (up(t.at(j, j)), up(t.at(j, j + 1)), up(t.at(j + 1, j)), up(t.at(j + 1, j + 1)));
            let (p, q) = if b.abs() >= c.abs() { (C::of(1.0), (value - a) / b) } else { ((value - d) / c, C::of(1.0)) };
            take(&mut x, j, p, j);
            take(&mut x, j + 1, q, j);
            (x[j], x[j + 1]) = (p, q);
        } else {
            take(&mut x, j, C::of(1.0), j);
            x[j] = C::of(1.0);
        }
        let mut i = j;
        while i > 0 {
            i -= 1;
            if block(i) {
                // two at once
                i -= 1;
                let (a, b) = (up(t.at(i, i)) - value, up(t.at(i, i + 1)));
                let (c, d) = (up(t.at(i + 1, i)), up(t.at(i + 1, i + 1)) - value);
                let (p, q) = two_by_two([a, b, c, d], x[i], x[i + 1], least);
                (x[i], x[i + 1]) = (p, q);
            } else {
                let mut d = up(t.at(i, i)) - value;
                if d.abs() < least {
                    d = C::of(least);
                }
                x[i] = x[i] / d;
            }
            // before the numbers grow out of range
            let size = x[i].abs().max(if i + 1 < j && block(i + 1) { x[i + 1].abs() } else { 0.0 });
            if size > 1e100 {
                x.iter_mut().for_each(|x| *x = x.times(1.0 / size));
            }
            if block(i + 1) && i + 1 < j {
                let k = x[i + 1];
                take(&mut x, i + 1, k, i);
            }
            let k = x[i];
            take(&mut x, i, k, i);
        }
        // (so that the products to come stay in range)
        let size = length(&x);
        x.iter().enumerate().for_each(|(i, x)| out.put(i, j, x.times(1.0 / size)));
    }
    Ok(out)
}

/// Solves `[a b; c d] (x, y) = (p, q)`, with numbers no smaller than `least` divided by.
fn two_by_two([a, b, c, d]: [C; 4], p: C, q: C, least: f64) -> (C, C) {
    let guard = |x: C| if x.abs() < least { C::of(least) } else { x };
    if a.abs() >= c.abs() {
        let a = guard(a);
        let l = c / a;
        let y = (q - l * p) / guard(d - l * b);
        ((p - b * y) / a, y)
    } else {
        let c = guard(c);
        let l = a / c;
        let y = (p - l * q) / guard(b - l * d);
        ((q - d * y) / c, y)
    }
}

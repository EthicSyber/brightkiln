//! Singular values: to a matrix of two diagonals by reflections, and from there to one by rotations (Golub, Kahan and Reinsch).

use super::super::math::hypot;
use super::super::NumError;
use super::eigh::{no_end, MOST};
use super::mat::{dot, reflect, rotate_rows, Mat, Reflections, Work, EPS};
use super::product::fast;

/// The singular values, and `U` and `Vᴴ` if they were asked for.
pub(super) type Parts<W> = (Vec<f64>, Option<(Mat<W>, Mat<W>)>);

/// `A = U S Vᴴ`: the singular values, largest first, `U` (with `full` a square matrix, else a column for each value) and `Vᴴ`, for a matrix
/// with no fewer rows than columns.
pub(super) fn tall<W: Work>(mut a: Mat<W>, vectors: bool, full: bool) -> Result<Parts<W>, NumError> {
    let (m, n) = (a.m, a.n);
    let most = if vectors { n } else { 0 };
    let (mut left, mut right) = (Reflections::new(m, 0, most)?, Reflections::new(n, 1, most)?);
    let (mut d, mut e) = (vec![0.0; n], vec![0.0; n]);
    let (mut v, mut u, mut uc, mut w) = (Vec::new(), Vec::<W>::new(), Vec::<W>::new(), Vec::<W>::new());
    for k in 0..n {
        // the column below the diagonal, and then the row beyond the one beside it
        v.clear();
        v.extend((k..m).map(|i| a.at(i, k)));
        let (tau, beta) = reflect(&mut v);
        d[k] = beta;
        let wide = n - k - 1;
        if wide > 0 {
            fast(false, || {
                w.clear();
                w.resize(wide, W::default());
                for (i, v) in v.iter().enumerate() {
                    super::mat::add(&mut w, v.conj(), &a.v[(k + i) * n + k + 1..][..wide]);
                }
                let first = &mut a.v[k * n + k + 1..][..wide];
                super::mat::add(first, -tau.conj(), &w);
                u.clear();
                u.extend(first.iter().map(|x| x.conj()));
                let (turn, beta) = reflect(&mut u);
                e[k] = beta;
                uc.clear();
                uc.extend(u.iter().map(|x| x.conj()));
                for (i, &v) in v.iter().enumerate().skip(1) {
                    let row = &mut a.v[(k + i) * n + k + 1..][..wide];
                    super::mat::add(row, -(tau.conj() * v), &w);
                    let y = dot(row, &u);
                    super::mat::add(row, -(turn * y), &uc);
                }
                if vectors {
                    right.push(&u, turn);
                }
            });
        }
        if vectors {
            left.push(&v, tau);
        }
    }
    drop(a);
    let mut turned = if vectors { Some((Mat::eye(n, n)?, Mat::eye(n, n)?)) } else { None };
    diagonal(&mut d, &mut e, turned.as_mut())?;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| d[j].abs().total_cmp(&d[i].abs()));
    let values = order.iter().map(|&i| d[i].abs()).collect();
    let Some((ut, vt)) = turned else { return Ok((values, None)) };
    let columns = if full { m } else { n };
    let (mut u, mut v) = (Mat::<W>::eye(m, columns)?, Mat::<W>::zeros(n, n)?);
    for (j, &from) in order.iter().enumerate() {
        let sign = if d[from] < 0.0 { -1.0 } else { 1.0 };
        for (i, (&x, &y)) in ut.row(from).iter().zip(vt.row(from)).enumerate() {
            u.put(i, j, W::of(x));
            v.put(i, j, W::of(y * sign));
        }
    }
    left.apply(&mut u.v, columns, columns, false)?;
    right.apply(&mut v.v, n, n, false)?;
    Ok((values, Some((u, v.adjoint()?))))
}

/// Turns the matrix with `d` on its diagonal and `e` above it into a diagonal one. The rows of the two matrices are turned along: those of `Uᵀ`
/// and of `Vᵀ`.
fn diagonal(d: &mut [f64], e: &mut [f64], mut with: Option<&mut (Mat<f64>, Mat<f64>)>) -> Result<(), NumError> {
    let n = d.len();
    let norm = (0..n).fold(0.0f64, |t, i| t.max(d[i].abs() + e[i].abs()));
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let mut end = n.saturating_sub(1);
    let mut steps = 0;
    while end > 0 {
        // the last block that hangs together: from `l` to `end`
        let apart =
            |i: &usize| e[*i].abs() <= EPS * (d[*i].abs() + d[*i + 1].abs()) || e[*i].abs() <= f64::MIN_POSITIVE;
        let cut = (0..end).rev().find(apart);
        let l = cut.map_or(0, |i| i + 1);
        if let Some(i) = cut {
            e[i] = 0.0;
        }
        if l == end {
            end -= 1;
            steps = 0;
            continue;
        }
        steps += 1;
        if steps > MOST {
            return Err(no_end("singular values"));
        }
        let tiny = EPS * norm;
        if d[end].abs() <= tiny * 0.01 {
            // a 0 at the end: the number above it goes away along its column
            let mut f = e[end - 1];
            d[end] = 0.0;
            e[end - 1] = 0.0;
            for j in (l..end).rev() {
                let r = hypot(d[j], f);
                if r == 0.0 {
                    break;
                }
                let (c, s) = (d[j] / r, f / r);
                d[j] = r;
                if j > l {
                    f = -s * e[j - 1];
                    e[j - 1] *= c;
                }
                if let Some((_, v)) = with.as_deref_mut() {
                    turn(v, j, end, c, s);
                }
            }
            continue;
        }
        if let Some(k) = (l..end).rev().find(|&k| d[k].abs() <= tiny * 0.01) {
            // a 0 before it: the number beside it goes away along its row
            let mut f = e[k];
            d[k] = 0.0;
            e[k] = 0.0;
            for j in k + 1..=end {
                let r = hypot(d[j], f);
                if r == 0.0 {
                    break;
                }
                let (c, s) = (d[j] / r, f / r);
                d[j] = r;
                if j < end {
                    f = -s * e[j];
                    e[j] *= c;
                }
                if let Some((u, _)) = with.as_deref_mut() {
                    turn(u, j, k, c, s);
                }
            }
            continue;
        }
        // the shift: the eigenvalue of the last 2 by 2 of BᵀB that is nearer to its last number, and the first column with it
        let (y, z) = (d[end - 1], d[end]);
        let (g, h) = (if end - 1 > l { e[end - 2] } else { 0.0 }, e[end - 1]);
        let half = ((y - z) * (y + z) + (g - h) * (g + h)) * 0.5;
        let across = y * h;
        let mut f = d[l];
        let mut x = e[l];
        let below = half.abs() + hypot(half, across);
        let less = if below > 0.0 { (across / below * across).copysign(half) } else { 0.0 };
        let shift = z * z + h * h - less;
        let root = shift.max(0.0).sqrt();
        // (d² - shift) / d, without squares that cancel
        f = (f.abs() - root) * (1.0f64.copysign(f) + root / f);
        left.clear();
        right.clear();
        for i in l..end {
            // from the right, then from the left
            let r = hypot(f, x);
            let (c, s) = if r == 0.0 { (1.0, 0.0) } else { (f / r, x / r) };
            if i > l {
                e[i - 1] = r;
            }
            f = c * d[i] + s * e[i];
            e[i] = c * e[i] - s * d[i];
            x = s * d[i + 1];
            d[i + 1] *= c;
            right.push((i, c, s));
            let r = hypot(f, x);
            let (c, s) = if r == 0.0 { (1.0, 0.0) } else { (f / r, x / r) };
            d[i] = r;
            f = c * e[i] + s * d[i + 1];
            d[i + 1] = c * d[i + 1] - s * e[i];
            if i + 1 < end {
                x = s * e[i + 1];
                e[i + 1] *= c;
            }
            left.push((i, c, s));
        }
        e[end - 1] = f;
        if let Some((u, v)) = with.as_deref_mut() {
            rotate_rows(u, &left);
            rotate_rows(v, &right);
        }
    }
    Ok(())
}

/// Turns row `i` and row `j`: `c a + s b` and `c b - s a`.
fn turn(a: &mut Mat<f64>, i: usize, j: usize, c: f64, s: f64) {
    let (x, y) = a.two(i, j);
    for (x, y) in x.iter_mut().zip(y) {
        (*x, *y) = (c * *x + s * *y, c * *y - s * *x);
    }
}

//! Eigenvalues of symmetric (and Hermitian) matrices: to a tridiagonal matrix by reflections, and from there to a diagonal one by rotations,
//! the QL method with implicit shifts.

use super::super::math::hypot;
use super::super::NumError;
use super::mat::{add, dot, reflect, rotate_rows, Mat, Reflections, Work, EPS};
use super::product::fast;
use crate::ErrorKind;

/// More steps than this for one value never come up.
pub(super) const MOST: usize = 60;

pub(super) fn no_end(what: &str) -> NumError {
    NumError::new(ErrorKind::Limit, format!("the {what} did not settle"))
}

/// The eigenvalues in order, and with `vectors` a column for each. Reads the lower triangle of `a`.
pub(super) fn eigh<W: Work>(mut a: Mat<W>, vectors: bool) -> Result<(Vec<f64>, Option<Mat<W>>), NumError> {
    let n = a.n;
    let mut q = Reflections::new(n, 1, if vectors { n.saturating_sub(1) } else { 0 })?;
    let (mut d, mut e) = (vec![0.0; n], vec![0.0; n]);
    let (mut v, mut p, mut vc, mut wc) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for k in 0..n.saturating_sub(1) {
        d[k] = a.at(k, k).re();
        v.clear();
        v.extend((k + 1..n).map(|i| a.at(i, k)));
        let (tau, beta) = reflect(&mut v);
        e[k] = beta;
        // A' = A - v wᴴ - w vᴴ, with w = p - tau (pᴴ v) v / 2 and p = tau A v
        fast(false, || {
            let row = |i: usize| &a.v[(k + 1 + i) * n + k + 1..][..i + 1];
            p.clear();
            p.resize(v.len(), W::default());
            for i in 0..v.len() {
                let row = row(i);
                let (left, own) = (&row[..i], row[i].re());
                let s = dot(left, &v[..i]) + v[i].times(own);
                let x = v[i];
                p[..i].iter_mut().zip(left).for_each(|(p, &a)| *p = *p + a.conj() * x);
                p[i] = p[i] + s;
            }
            p.iter_mut().for_each(|p| *p = tau * *p);
            let inner = p.iter().zip(&v).fold(W::default(), |s, (p, &v)| s + p.conj() * v);
            add(&mut p, -(tau * inner).times(0.5), &v);
            vc.clear();
            vc.extend(v.iter().map(|x| x.conj()));
            wc.clear();
            wc.extend(p.iter().map(|x| x.conj()));
            for i in 0..v.len() {
                let row = &mut a.v[(k + 1 + i) * n + k + 1..][..i + 1];
                let (x, y) = (-v[i], -p[i]);
                row.iter_mut().zip(&wc).zip(&vc).for_each(|((a, &w), &v)| *a = *a + (x * w + y * v));
            }
        });
        if vectors {
            q.push(&v, tau);
        }
    }
    if n > 0 {
        d[n - 1] = a.at(n - 1, n - 1).re();
    }
    drop(a);
    let mut z = if vectors { Some(Mat::<f64>::eye(n, n)?) } else { None };
    ql(&mut d, &mut e, z.as_mut())?;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| d[i].total_cmp(&d[j]));
    let values = order.iter().map(|&i| d[i]).collect();
    let Some(z) = z else { return Ok((values, None)) };
    let mut out = Mat::zeros(n, n)?;
    for (j, &from) in order.iter().enumerate() {
        z.row(from).iter().enumerate().for_each(|(i, &x)| out.put(i, j, W::of(x)));
    }
    q.apply(&mut out.v, n, n, false)?;
    Ok((values, Some(out)))
}

/// The eigenvalues of the matrix with `d` on its diagonal and `e` beside it; `z`'s rows are turned along.
fn ql(d: &mut [f64], e: &mut [f64], mut z: Option<&mut Mat<f64>>) -> Result<(), NumError> {
    let n = d.len();
    let mut turns = Vec::new();
    for l in 0..n {
        let mut steps = 0;
        loop {
            // the first `m` from which nothing leads on
            let m = (l..n - 1).find(|&m| e[m].abs() <= EPS * (d[m].abs() + d[m + 1].abs())).unwrap_or(n - 1);
            if m == l {
                break;
            }
            steps += 1;
            if steps > MOST {
                return Err(no_end("eigenvalues"));
            }
            let g = (d[l + 1] - d[l]) / (2.0 * e[l]);
            // (`e` can be so small beside `d` that this is infinite: then the shift is `d[l]`)
            let mut g = d[m] - d[l] + e[l] / (g + hypot(g, 1.0).copysign(g));
            let (mut s, mut c, mut p) = (1.0, 1.0, 0.0);
            turns.clear();
            let mut whole = true;
            for i in (l..m).rev() {
                let (f, b) = (s * e[i], c * e[i]);
                let r = hypot(f, g);
                e[i + 1] = r;
                if r == 0.0 {
                    d[i + 1] -= p;
                    e[m] = 0.0;
                    whole = false;
                    break;
                }
                s = f / r;
                c = g / r;
                g = d[i + 1] - p;
                let r = (d[i] - g) * s + 2.0 * c * b;
                p = s * r;
                d[i + 1] = g + p;
                g = c * r - b;
                turns.push((i, c, -s));
            }
            if whole {
                d[l] -= p;
                e[l] = g;
                e[m] = 0.0;
            }
            if let Some(z) = z.as_deref_mut() {
                rotate_rows(z, &turns);
            }
        }
    }
    Ok(())
}

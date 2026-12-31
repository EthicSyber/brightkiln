//! Checks of `num::linalg` on any matrix: factors multiplied back, right angles, solutions put in. `tests/num_linalg.rs` and the fuzz target
//! `num_linalg` share it.

use brightkiln::num::linalg::{self, Linear, Norm};
use brightkiln::num::{Array, Complex, Float, Real};

type M = Array<Complex<f64>>;

/// In `f64`, times a power of 2: exactly.
fn wide<T: Linear>(a: &Array<T>, k: f64) -> M {
    a.cast::<Complex<f64>>().unwrap().map(|x| Complex::new(x.re * k, x.im * k)).unwrap()
}

fn adjoint(a: &M) -> M {
    a.conj().unwrap().transpose()
}

fn size(a: &M) -> f64 {
    linalg::norm(a, Norm::Length).unwrap()
}

/// How far the two are apart.
fn apart(a: &M, b: &M) -> f64 {
    size(&a.sub(b).unwrap())
}

fn times(a: &M, b: &M) -> M {
    a.matmul(b).unwrap()
}

/// Each column times a number.
fn columns<R: Float>(a: &M, by: &Array<R>, k: f64) -> M {
    a.mul(by.map(|x| Complex::new(x.to_f64() * k, 0.0)).unwrap()).unwrap()
}

/// Checks everything there is on one matrix. `eps` is the precision of its type.
pub fn check<T: Linear>(a: &Array<T>, eps: f64) {
    let (m, n) = (a.shape()[0], a.shape()[1]);
    let top = wide(a, 1.0).iter().fold(0.0f64, |t, x| t.max(x.re.abs()).max(x.im.abs()));
    // (`max` passes over NaN)
    if !top.is_finite() || wide(a, 1.0).iter().any(|x| x.re.is_nan() || x.im.is_nan()) {
        assert!(linalg::svd(a, false).is_err() && linalg::qr(a, false).is_err() && linalg::lstsq(a, a, None).is_err());
        assert!(linalg::eig(a).is_err() && linalg::eigh(a).is_err() && linalg::lu(a).is_err());
        assert!(linalg::cholesky(a).is_err() && linalg::pinv(a, None).is_err());
        return;
    }
    // everything scaled so that the largest number is near 1 (the matrices given do not come near the ends of their types' ranges)
    let k = if top > 0.0 { 2f64.powi(-top.log2().floor() as i32) } else { 1.0 };
    let w = wide(a, k);
    let long = m.max(n).max(1) as f64;
    let norm = size(&w).max(1.0);
    let near = 40.0 * eps * long * norm;
    let square = |q: &M| {
        let one = M::eye(q.shape()[1]).unwrap();
        let d = apart(&times(&adjoint(q), q), &one);
        assert!(d <= 60.0 * eps * long, "not at right angles: {d:e} for\n{a}");
    };
    let same = |what: &str, x: &M, y: &M| {
        let d = apart(x, y);
        assert!(d <= near, "{what}: {d:e} apart, not {near:e}, for\n{a}");
    };

    for full in [false, true] {
        let (q, r) = linalg::qr(a, full).unwrap();
        let q = wide(&q, 1.0);
        square(&q);
        same("QR", &times(&q, &wide(&r, k)), &w);
        assert!((0..r.shape()[0]).all(|i| (0..i.min(n)).all(|j| r.get(&[i, j]) == Some(T::default()))));
    }
    let svd = linalg::svd(a, false).unwrap();
    let (u, vt) = (wide(&svd.u, 1.0), wide(&svd.vt, 1.0));
    square(&u);
    square(&adjoint(&vt));
    same("SVD", &times(&columns(&u, &svd.s, k), &vt), &w);
    let s: Vec<f64> = svd.s.iter().map(|s| s.to_f64() * k).collect();
    assert!(s.windows(2).all(|p| p[0] >= p[1]) && s.iter().all(|&s| s >= 0.0), "{s:?}");
    let alone = linalg::svdvals(a).unwrap();
    assert!(alone.iter().zip(&s).all(|(x, y)| (x.to_f64() * k - y).abs() <= near));
    let whole = linalg::svd(a, true).unwrap();
    assert_eq!((whole.u.shape(), whole.vt.shape()), (&[m, m][..], &[n, n][..]));
    square(&wide(&whole.u, 1.0));
    square(&adjoint(&wide(&whole.vt, 1.0)));

    // the four equations of the pseudo-inverse, where rounding leaves them their meaning
    let rank = linalg::rank(a, None).unwrap();
    if rank > 0 && s[0] / s[rank - 1] < 0.01 / eps.sqrt() && linalg::norm(a, Norm::Stretch).unwrap() > 0.0 {
        let p = wide(&linalg::pinv(a, None).unwrap(), 1.0 / k);
        let (wp, pw) = (times(&w, &p), times(&p, &w));
        let loose = near * (s[0] / s[rank - 1]) * 20.0;
        assert!(apart(&times(&wp, &w), &w) <= loose * norm, "A P A for\n{a}");
        assert!(apart(&adjoint(&wp), &wp) <= loose && apart(&adjoint(&pw), &pw) <= loose, "symmetric, for\n{a}");
    }
    if m != n {
        assert!(linalg::lu(a).is_err() && linalg::eig(a).is_err() && linalg::cholesky(a).is_err());
        return;
    }

    let lu = linalg::lu(a).unwrap();
    let lower = wide(&lu.lower().unwrap(), 1.0);
    same("LU", &times(&lower, &wide(&lu.upper().unwrap(), k)), &w.take(&lu.order(), 0).unwrap());
    assert!(lower.iter().all(|x| x.re.abs() + x.im.abs() <= 2.1));
    if !lu.is_singular() {
        let ones = Array::<T>::ones(&[n]).unwrap();
        let x = wide(&lu.solve(&ones).unwrap(), 1.0 / k);
        if x.iter().all(|x| x.re.is_finite() && x.im.is_finite()) {
            let left = apart(&times(&w, &x), &wide(&ones, 1.0));
            assert!(left <= near * size(&x) + eps * long, "A x is {left:e} from b, for\n{a}");
        }
        let (sign, _) = lu.ln_det();
        assert!((wide(&Array::scalar(sign), 1.0).item().unwrap().abs() - 1.0).abs() < 4.0 * eps);
    } else {
        assert!(linalg::inv(a).is_err());
    }

    let (values, vectors) = linalg::eig(a).unwrap();
    let v = wide(&vectors, 1.0);
    let by = wide(&values, k);
    let left = apart(&times(&w, &v), &v.mul(&by).unwrap());
    assert!(left <= near * long.sqrt(), "A V is {left:e} from V W, for\n{a}");
    let lengths = v.map(|x| x.re * x.re + x.im * x.im).unwrap().sum_axis(0).unwrap();
    assert!(lengths.iter().all(|x| (x - 1.0).abs() < 60.0 * eps));
    let traces = [by.sum().unwrap(), w.trace().unwrap()];
    assert!((traces[0] - traces[1]).abs() <= near * long, "{traces:?} for\n{a}");
    assert_eq!(linalg::eigvals(a).unwrap().len(), n);

    // what `eigh` and `cholesky` read is the lower triangle
    let half = M::from_fn(&[n, n], |i| {
        let x = w.get(&[i[0].max(i[1]), i[0].min(i[1])]).unwrap();
        if i[0] == i[1] {
            Complex::new(x.re, 0.0)
        } else if i[0] > i[1] {
            x
        } else {
            x.conj()
        }
    })
    .unwrap();
    let (values, vectors) = linalg::eigh(a).unwrap();
    let v = wide(&vectors, 1.0);
    square(&v);
    same("eigh", &times(&columns(&v, &values, k), &adjoint(&v)), &half);
    let values: Vec<f64> = values.iter().map(|x| x.to_f64() * k).collect();
    assert!(values.windows(2).all(|p| p[0] <= p[1]));
    let alone = linalg::eigvalsh(a).unwrap();
    assert!(alone.iter().zip(&values).all(|(x, y)| (x.to_f64() * k - y).abs() <= near));
    match linalg::cholesky(a) {
        Ok(l) => {
            let l = wide(&l, k.sqrt());
            same("Cholesky", &times(&l, &adjoint(&l)), &half);
        }
        Err(_) => assert!(n > 0 && values[0] <= near, "no L for\n{a}"),
    }
}

/// A matrix from bytes: its shape, how large its numbers are, and those, with many zeros and repeats among them.
#[allow(dead_code)]
pub fn run(bytes: &[u8]) {
    let mut bytes = bytes.iter().copied();
    let mut get = || bytes.next().unwrap_or(0);
    let (kind, m, n, sizes) = (get(), usize::from(get() % 9), usize::from(get() % 9), get());
    let n = if kind & 8 == 0 { m } else { n };
    let mut number = || {
        let b = get();
        let x = match b % 8 {
            0 | 1 => 0.0,
            2 => 1.0,
            3 => -1.0,
            4 => f64::from(b / 8) - 16.0,
            5 => 2f64.powi(-i32::from(b / 8) * 2),
            6 => f64::from(i16::from_le_bytes([get(), get()])) / 1000.0,
            _ if b == 255 && kind & 0xF0 == 0xF0 => f64::NAN,
            _ => 1.0 + 2f64.powi(-20 - i32::from(b / 8)),
        };
        x * 2f64.powi(if sizes & 1 == 0 { 0 } else { i32::from(sizes) - 128 } / 2)
    };
    let shape = [m, n];
    match kind % 4 {
        0 | 1 => check(&Array::from_fn(&shape, |_| number()).unwrap(), f64::EPSILON),
        2 => check(&Array::from_fn(&shape, |_| Complex::new(number(), number())).unwrap(), f64::EPSILON),
        _ => check(&Array::from_fn(&shape, |_| number() as f32).unwrap(), f32::EPSILON.into()),
    }
}

//! Checks of `num::sparse` beside full matrices, on matrices made from bytes. `tests/num_sparse.rs` and the fuzz target `num_sparse` share it.

use brightkiln::compress::zip::ZipLimits;
use brightkiln::num::linalg::{self, Linear};
use brightkiln::num::sparse::{self, Help, Solved, Sparse, Steps};
use brightkiln::num::{Array, Number};
use brightkiln::ErrorKind;

/// That the parts are as the documentation has them.
pub fn tidy<T: Number>(a: &Sparse<T>) {
    let (s, [m, n]) = (a.starts(), a.shape());
    assert_eq!((s.len(), s[0], s[m]), (m + 1, 0, a.stored()));
    assert_eq!(a.columns().len(), a.values().len());
    for i in 0..m {
        assert!(s[i] <= s[i + 1]);
        let (c, _) = a.row(i);
        assert!(c.windows(2).all(|w| w[0] < w[1]) && c.iter().all(|&j| (j as usize) < n), "row {i} of {a:?}");
    }
    assert_eq!(a.transpose().unwrap().transpose().unwrap(), *a);
    let parts = Sparse::from_parts([m, n], s.to_vec(), a.columns().to_vec(), a.values().to_vec()).unwrap();
    assert_eq!(parts, *a);
}

fn full<T: Number>(a: &Sparse<T>) -> Array<T> {
    tidy(a);
    a.to_array().unwrap()
}

/// What both give, or that neither gives anything.
fn same<T: Number>(a: Result<Sparse<T>, brightkiln::num::NumError>, want: Result<Array<T>, brightkiln::num::NumError>) {
    match (a, want) {
        (Ok(a), Ok(w)) => assert_eq!(full(&a), w),
        (Err(a), Err(w)) => assert_eq!(a.kind, w.kind, "{a} {w}"),
        (a, w) => panic!("{a:?} {w:?}"),
    }
}

/// Numbers from bytes, 0 after the last.
pub struct Bytes<'a>(pub &'a [u8]);

impl Bytes<'_> {
    fn next(&mut self) -> usize {
        let Some((&b, rest)) = self.0.split_first() else { return 0 };
        self.0 = rest;
        b.into()
    }

    /// (23 numbers from -4 to 4 in one place still fit)
    fn matrix(&mut self, shape: [usize; 2]) -> Sparse<i8> {
        let n = if shape.contains(&0) { 0 } else { self.next() % 24 };
        let all: Vec<_> =
            (0..n).map(|_| (self.next() % shape[0], self.next() % shape[1], self.next() as i8 / 26)).collect();
        let a = Sparse::from_triplets(shape, all.iter().copied()).unwrap();
        // the same, added up by hand
        let mut w = Array::<i8>::zeros(&shape).unwrap();
        for (i, j, x) in all {
            w.set(&[i, j], w.get(&[i, j]).unwrap() + x).unwrap();
        }
        assert_eq!(full(&a), w);
        a
    }
}

/// How far `x` is from solving the equations, as a part of `b`, worked out with full matrices.
pub fn off<T: Linear>(a: &Sparse<T>, b: &Array<T>, x: &Array<T>) -> f64 {
    let left = a.to_array().unwrap().matmul(x).unwrap().sub(b).unwrap();
    let long = |v: &Array<T>| {
        v.iter()
            .map(|x| {
                let p = x.parts();
                p.re * p.re + p.im * p.im
            })
            .sum::<f64>()
            .sqrt()
    };
    long(&left) / long(b)
}

fn solvers(a: &Sparse<f64>, b: &Array<f64>) {
    let good = |s: &Solved<f64>| {
        let off = if b.iter().all(|b| b == 0.0) { 0.0 } else { off(a, b, &s.x) };
        assert!(off <= 1.0001e-8 && (off - s.residual).abs() < 1e-12, "{off:e} {:e}", s.residual);
    };
    let fine = |r: Result<Solved<f64>, brightkiln::num::NumError>| match r {
        Ok(s) => good(&s),
        Err(e) => assert!(matches!(e.kind, ErrorKind::Invalid | ErrorKind::Limit), "{e}"),
    };
    for help in [Help::Nothing, Help::Diagonal, Help::Incomplete] {
        let steps = Steps { tolerance: 1e-8, help, most: 200, restart: 9 };
        fine(sparse::conjugate_gradients(a, b, None, &steps));
        fine(sparse::gmres(a, b, Some(b), &steps));
        fine(sparse::bicgstab(a, b, None, &steps));
        // with A^T A + 1 they all have to get there
        let n = a.shape()[0];
        let s = a.transpose().unwrap().matmul_sparse(a).unwrap().add(&Sparse::eye(n).unwrap()).unwrap();
        let steps = Steps { most: 2000, restart: 50, ..steps };
        let x = sparse::conjugate_gradients(&s, b, None, &steps).unwrap().x;
        for other in [sparse::gmres(&s, b, None, &steps), sparse::conjugate_gradients(&s, b, Some(&x), &steps)] {
            let gap = other.unwrap().x.sub(&x).unwrap().iter().fold(0.0f64, |t, d| t.max(d.abs()));
            assert!(gap <= 1e-7 * b.iter().map(|b| b * b).sum::<f64>().sqrt(), "{gap:e}");
        }
    }
}

/// Everything there is, on matrices made from the bytes.
pub fn run(bytes: &[u8]) {
    let mut r = Bytes(bytes);
    let [m, n, k] = [0; 3].map(|_| r.next() % 7);
    let (a, b, c) = (r.matrix([m, n]), r.matrix([m, n]), r.matrix([n, k]));
    let (fa, fb) = (full(&a), full(&b));
    same(a.add(&b), fa.add(&fb));
    same(a.sub(&b), fa.sub(&fb));
    same(a.mul(&b), fa.mul(&fb));
    let by = r.next() as i8 / 4;
    same(a.scale(by), fa.mul(by));
    same(a.transpose(), Ok(fa.transpose()));
    same(a.prune(), Ok(fa.clone()));
    assert!(a.prune().unwrap().values().iter().all(|&x| x != 0));
    assert_eq!(Sparse::from_array(&fa).unwrap(), a);
    assert_eq!(a == b, fa == fb);
    // (products of whole numbers can overflow in one order of adding up and not in another, so wider ones)
    let (wa, wc) = (a.cast::<i64>().unwrap(), c.cast::<i64>().unwrap());
    let (ia, ic) = (full(&wa), full(&wc));
    same(wa.matmul_sparse(&wc), ia.matmul(&ic));
    assert_eq!(wa.matmul(&ic).unwrap(), ia.matmul(&ic).unwrap());
    if m > 0 && n > 0 {
        let rows: Vec<usize> = (0..r.next() % 5).map(|_| r.next() % m).collect();
        let columns: Vec<usize> = (0..r.next() % 5).map(|_| r.next() % n).collect();
        let at = |v: &[usize]| v.iter().map(|&i| i as i64).collect::<Vec<_>>();
        same(a.select_rows(&rows), fa.take(&at(&rows), 0));
        same(a.select_columns(&columns), fa.take(&at(&columns), 1));
        let all = Sparse::from_blocks(&[&[Some(&a), Some(&b)], &[None, Some(&a)]]).unwrap();
        let zero = Array::zeros(&[m, n]).unwrap();
        let rows = [Array::concat(&[&fa, &fb], 1).unwrap(), Array::concat(&[&zero, &fa], 1).unwrap()];
        same(Ok(all), Array::concat(&[&rows[0], &rows[1]], 0));
        let big = full(&wa.kronecker(&wc).unwrap());
        for (i, x) in big.iter().enumerate() {
            let (p, q) = (i / (n * k), i % (n * k));
            assert_eq!(x, ia.get(&[p / n, q / k]).unwrap() * ic.get(&[p % n, q % k]).unwrap());
        }
    }
    let file = sparse::write(&a, r.next() % 2 == 0).unwrap();
    assert_eq!(sparse::read::<i8>(file, &ZipLimits::default()).unwrap(), a);
    let of = |v: &Sparse<i8>| v.map(f64::from).unwrap();
    let right = Array::from((0..m).map(|_| f64::from(r.next() as i8)).collect::<Vec<_>>());
    if m == n {
        solvers(&of(&a), &right);
        triangles(&of(&a), &right);
    }
    least(&of(&a), &right);
}

/// Least squares beside those of full matrices.
fn least(a: &Sparse<f64>, b: &Array<f64>) {
    let [m, n] = a.shape();
    if m == 0 || n == 0 {
        return;
    }
    let long = b.iter().map(|b| b * b).sum::<f64>().sqrt();
    for help in [Help::Nothing, Help::Diagonal] {
        let s = sparse::least_squares(a, b, 0.0, None, &Steps { help, ..Steps::default() }).unwrap();
        let want = linalg::lstsq(&a.to_array().unwrap(), b, None).unwrap().x;
        let left = |x: &Array<f64>| {
            let d = a.matmul(x).unwrap().sub(b).unwrap();
            d.iter().map(|d| d * d).sum::<f64>().sqrt()
        };
        assert!(left(&s.x) <= left(&want) + 1e-7 * long, "{} {}", left(&s.x), left(&want));
        assert!((s.residual * long - left(&s.x)).abs() <= 1e-9 * long);
    }
}

/// Cholesky and LU beside full matrices.
pub fn triangles(a: &Sparse<f64>, b: &Array<f64>) {
    let n = a.shape()[0];
    let close = |x: &Sparse<f64>, y: &Sparse<f64>| {
        assert_eq!(x.shape(), y.shape());
        let (x, y) = (full(x), full(y));
        let top = y.iter().fold(0.0f64, |t, y| t.max(y.abs()));
        assert!(x.iter().zip(y.iter()).all(|(x, y)| (x - y).abs() <= 1e-12 * top), "{x:?} {y:?}");
    };
    let all = |v: &[usize]| {
        let mut v = v.to_vec();
        v.sort_unstable();
        assert!(v.iter().copied().eq(0..n), "{v:?}");
    };
    let want = linalg::lu(&a.to_array().unwrap()).unwrap();
    match sparse::lu(a) {
        Ok(lu) => {
            all(lu.rows());
            all(lu.columns());
            let (l, u) = (lu.lower().unwrap(), lu.upper().unwrap());
            assert!(l.iter().all(|(i, j, x)| j < i || i == j && x == 1.0) && u.iter().all(|(i, j, _)| i <= j));
            close(
                &l.matmul_sparse(&u).unwrap(),
                &a.select_rows(lu.rows()).unwrap().select_columns(lu.columns()).unwrap(),
            );
            let size = a.values().iter().fold(1.0f64, |t, x| t.max(x.abs()));
            let (x, left) = (lu.solve(b).unwrap(), |x: &Array<f64>| a.matmul(x).unwrap().sub(b).unwrap());
            let top = x.iter().fold(0.0f64, |t, x| t.max(x.abs())) * size * n as f64 + 1e-300;
            assert!(left(&x).iter().all(|d| d.abs() <= 1e-14 * top), "{x:?}");
            assert_eq!(sparse::solve(a, b).unwrap().shape(), x.shape());
            assert!(left(&sparse::solve(a, b).unwrap()).iter().all(|d| d.abs() <= 1e-13 * top));
            let (d, w) = (lu.det(), want.det());
            assert!((d - w).abs() <= 1e-9 * w.abs().max(1e-6), "{d} {w}");
            let (s, e) = lu.ln_det();
            assert!(n == 0 || (s * brightkiln::num::math::exp(e) - d).abs() <= 1e-12 * d.abs());
        }
        // (whole numbers this small: nearly singular ones are singular)
        Err(e) => assert!(e.kind == ErrorKind::Invalid && want.is_singular(), "{e} {a:?}"),
    }
    let t = a.transpose().unwrap();
    let s = a.matmul_sparse(&t).unwrap().add(&Sparse::eye(n).unwrap()).unwrap();
    for (m, positive) in [(s, true), (a.add(&t).unwrap(), false)] {
        match sparse::cholesky(&m) {
            Ok(c) => {
                all(c.order());
                let l = c.lower().unwrap();
                assert!(l.iter().all(|(i, j, x)| j < i || i == j && x > 0.0));
                assert_eq!(l.stored(), c.stored());
                close(
                    &l.matmul_sparse(&l.transpose().unwrap()).unwrap(),
                    &m.select_rows(c.order()).unwrap().select_columns(c.order()).unwrap(),
                );
                let x = c.solve(b).unwrap();
                let size = m.values().iter().fold(1.0f64, |t, x| t.max(x.abs()));
                let top = x.iter().fold(0.0f64, |t, x| t.max(x.abs())) * size * n as f64 + 1e-300;
                assert!(m.matmul(&x).unwrap().sub(b).unwrap().iter().all(|d| d.abs() <= 1e-14 * top));
                let d = linalg::lu(&m.to_array().unwrap()).unwrap().ln_det().1;
                assert!((c.ln_det() - d).abs() <= 1e-9 * d.abs().max(1.0));
            }
            Err(e) => {
                assert!(!positive && e.kind == ErrorKind::Invalid, "{e}");
                let least = linalg::eigvalsh(&m.to_array().unwrap()).unwrap().min().unwrap();
                assert!(least < 1e-9, "{least} {m:?}");
            }
        }
    }
}

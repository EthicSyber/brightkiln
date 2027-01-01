//! `num::sparse`'s elimination: Cholesky and LU beside full matrices and equations with known answers, how many numbers the triangles get, and the same bits on every system.

use brightkiln::num::sparse::{self, Sparse};
use brightkiln::num::{linalg, Array, Complex, NumError};
use brightkiln::rng::Rng;
use brightkiln::ErrorKind;
use proptest::prelude::*;

#[path = "support/sparse_checks.rs"]
#[allow(dead_code)]
mod checks;
use checks::{off, triangles};

type S = Sparse<f64>;
type C = Complex<f64>;

/// Heat on a grid of `m` x `m` points, held at 0 around it, with a wind across it.
fn grid(m: usize, wind: f64) -> S {
    let one = |x| Array::scalar(x);
    let line =
        |w: f64| S::from_diagonals([m, m], &[(-1, &one(-1.0 - w)), (0, &one(2.0)), (1, &one(-1.0 + w))]).unwrap();
    let eye = S::eye(m).unwrap();
    line(wind).kronecker(&eye).unwrap().add(&eye.kronecker(&line(0.0)).unwrap()).unwrap()
}

/// `n` x `n` with about `each` numbers in a row, wherever they fall.
fn random(r: &mut Rng, n: usize, each: usize) -> S {
    let all: Vec<_> =
        (0..n * each).map(|k| (k / each, r.next_u32() as usize % n, f64::from(r.range(-1.0, 1.0)))).collect();
    S::from_triplets([n, n], all).unwrap()
}

/// How far `x` is from solving the equations beside the numbers they are made of.
fn left(a: &S, b: &Array<f64>, x: &Array<f64>) -> f64 {
    let size = a.map(f64::abs).unwrap().matmul(&x.abs().unwrap()).unwrap();
    let off = a.matmul(x).unwrap().sub(b).unwrap();
    off.iter().zip(size.iter().zip(b.iter())).fold(0.0, |t, (d, (s, b))| t.max(d.abs() / (s + b.abs())))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]
    #[test]
    fn any_equations(n in 1usize..40, each in 1usize..6, seed in any::<u32>(), heavy in any::<bool>()) {
        let mut r = Rng::new(seed);
        // (to 1/8, so that what is nearly singular is singular)
        let mut a = random(&mut r, n, each).map(|x| (x * 8.0).round()).unwrap();
        if heavy {
            a = a.add(&S::eye(n).unwrap().scale(3.0).unwrap()).unwrap();
        }
        let b = Array::from_fn(&[n], |_| f64::from(r.range(-1.0, 1.0))).unwrap();
        triangles(&a, &b);
    }
}

#[test]
fn large_grids_stay_sparse() -> Result<(), NumError> {
    let m = 120;
    let b = Array::from_fn(&[m * m], |i| ((i[0] * 7919) % 101) as f64 - 50.0)?;
    let (heat, wind) = (grid(m, 0.0), grid(m, 0.7));
    let c = sparse::cholesky(&heat)?;
    // (in the order they come in there would be 1.7 million)
    assert!(c.stored() < 330_000, "{}", c.stored());
    assert!(left(&heat, &b, &c.solve(&b)?) < 1e-14);
    let lu = sparse::lu(&wind)?;
    assert!(lu.stored() < 660_000, "{}", lu.stored());
    assert!(left(&wind, &b, &lu.solve(&b)?) < 1e-15);
    Ok(())
}

#[test]
fn rows_in_any_order_and_rows_that_are_full() -> Result<(), NumError> {
    let mut r = Rng::new(11);
    // nothing on the diagonal to lean on
    let n = 2000;
    let mut rows: Vec<usize> = (0..n).collect();
    (1..n).rev().for_each(|i| rows.swap(i, r.next_u32() as usize % (i + 1)));
    let band =
        S::from_diagonals([n, n], &[(0, &Array::scalar(3.0)), (1, &Array::scalar(1.0)), (-2, &Array::scalar(-1.5))])?;
    let a = band.select_rows(&rows)?;
    let b = Array::from_fn(&[n], |i| i[0] as f64)?;
    let lu = sparse::lu(&a)?;
    assert!(lu.stored() < 20_000, "{}", lu.stored());
    assert!(left(&a, &b, &lu.solve(&b)?) < 1e-15);
    // one unknown that is in every equation, and one equation with every unknown
    let arrow = (1..n).flat_map(|i| [(0, i, 1.0), (i, 0, 1.0), (i, i, 4.0)]).chain([(0, 0, 1e4)]);
    let a = S::from_triplets([n, n], arrow)?;
    assert_eq!(sparse::cholesky(&a)?.stored(), 2 * n - 1);
    assert_eq!(sparse::lu(&a)?.stored(), 3 * n - 2);
    let off = left(&a, &b, &sparse::solve(&a, &b)?);
    assert!(off < 1e-13, "{off:e}");
    // wherever numbers fall, the triangles are soon full; the answer is still right
    let a = random(&mut r, 500, 4).add(&S::eye(500)?.scale(0.01)?)?;
    let b = Array::ones(&[500])?;
    assert!(left(&a, &b, &sparse::lu(&a)?.solve(&b)?) < 1e-14);
    Ok(())
}

#[test]
fn a_diagonal_that_cannot_be_leaned_on() -> Result<(), NumError> {
    // mirrored places, but a diagonal of tiny numbers; and the matrix whose rounding grows with every pivot
    let n = 60;
    let b = Array::from_fn(&[n], |i| 1.0 + i[0] as f64)?;
    let tiny =
        S::from_diagonals([n, n], &[(0, &Array::scalar(1e-18)), (1, &Array::scalar(1.0)), (-1, &Array::scalar(2.0))])?;
    assert!(left(&tiny, &b, &sparse::solve(&tiny, &b)?) < 1e-14);
    let grows = Array::from_fn(&[n, n], |i| {
        if i[0] == i[1] || i[1] == n - 1 {
            1.0
        } else if i[0] > i[1] {
            -1.0
        } else {
            0.0
        }
    })?;
    let a = S::from_array(&grows)?;
    match sparse::solve(&a, &b) {
        Ok(x) => assert!(left(&a, &b, &x) < 1e-12),
        Err(e) => assert_eq!(e.kind, ErrorKind::Invalid),
    }
    Ok(())
}

#[test]
fn numbers_of_every_size_and_kind() -> Result<(), NumError> {
    let heat = grid(9, 0.0);
    let wind = grid(9, 0.3);
    let n = 81;
    let b = Array::from_fn(&[n], |i| i[0] as f64 - 20.0)?;
    let want = [&heat, &wind].map(|a| linalg::solve(&a.to_array().unwrap(), &b).unwrap());
    // each row and column in units of its own
    let units = Array::from_fn(&[n], |i| [1e-120, 1.0, 1e90, 3.0][i[0] % 4])?;
    for (a, want) in [&heat, &wind].into_iter().zip(&want) {
        let own = a.scale_rows(&units)?.scale_columns(&units)?;
        let x = sparse::solve(&own, &b.mul(&units)?)?;
        assert!(x.mul(&units)?.close(want, 1e-10, 0.0)?.all());
        for (ka, kb) in [(1e300, 1.0), (1e-300, 1e-300), (1e-170, 1e130), (1e200, 1e-100)] {
            let x = sparse::solve(&a.scale(ka)?, &b.mul(kb)?)?;
            assert!(x.div(kb / ka)?.close(want, 1e-11, 0.0)?.all(), "{ka:e} {kb:e}");
        }
        // too large for its type
        assert_eq!(sparse::solve(&a.scale(1e-300)?, &b.mul(1e100)?).unwrap_err().kind, ErrorKind::Limit);
        // in `f32`, and several right sides at once
        let x = sparse::solve(&a.cast::<f32>()?, &b.cast()?)?;
        assert!(x.cast::<f64>()?.close(want, 1e-5, 1e-5)?.all());
        let two = Array::stack(&[&b, &Array::zeros(&[n])?, &b.mul(-2.0)?], 1)?;
        let x = sparse::solve(a, &two)?;
        assert_eq!(x.shape(), [n, 3]);
        for (k, by) in [1.0, 0.0, -2.0].into_iter().enumerate() {
            assert!((0..n).all(|i| (x.get(&[i, k]).unwrap() - by * want.get(&[i]).unwrap()).abs() < 1e-10));
        }
    }
    // complex: Hermitian, and not
    let i = |x: f64| Complex::new(0.0, x);
    let turn = Sparse::from_triplets([n, n], (0..n - 1).flat_map(|k| [(k, k + 1, i(0.5)), (k + 1, k, i(-0.5))]))?;
    let h = heat.cast::<C>()?.add(&turn)?.add(&Sparse::eye(n)?)?;
    let cb = Array::complex(&b, 3.0)?;
    let c = sparse::cholesky(&h)?;
    assert!(off(&h, &cb, &c.solve(&cb)?) < 1e-14);
    let l = c.lower()?;
    let back = l.matmul_sparse(&l.transpose()?.map(|x| Complex::new(x.re, -x.im))?)?;
    let gap = back.sub(&h.select_rows(c.order())?.select_columns(c.order())?)?;
    assert!(gap.values().iter().all(|x| x.re.abs() + x.im.abs() < 1e-13));
    let other = h.add(&turn.scale(i(2.0))?)?;
    let lu = sparse::lu(&other)?;
    assert!(off(&other, &cb, &lu.solve(&cb)?) < 1e-14);
    let ((s, e), (ws, we)) = (lu.ln_det(), linalg::lu(&other.to_array()?)?.ln_det());
    assert!((s.re - ws.re).abs() + (s.im - ws.im).abs() + (e - we).abs() < 1e-11, "{s:?} {ws:?} {e} {we}");
    Ok(())
}

#[test]
fn determinants() -> Result<(), NumError> {
    // that of a path of n steps is n + 1, however it is scaled
    for k in [1e-5, 1.0, 1e5] {
        let n = 50_000;
        let a = S::from_diagonals(
            [n, n],
            &[(0, &Array::scalar(2.0 * k)), (1, &Array::scalar(-k)), (-1, &Array::scalar(-k))],
        )?;
        let want = brightkiln::num::math::ln(n as f64 + 1.0) + n as f64 * brightkiln::num::math::ln(k);
        let (s, e) = sparse::lu(&a)?.ln_det();
        assert!(s == 1.0 && (e - want).abs() < 1e-7, "{e} {want}");
        assert!((sparse::cholesky(&a)?.ln_det() - want).abs() < 1e-7);
    }
    let a = S::from_diagonals([300, 300], &[(0, &Array::scalar(1e3))])?;
    assert_eq!((sparse::lu(&a)?.det(), sparse::lu(&a.scale(1e-9)?)?.det()), (f64::INFINITY, 0.0));
    assert_eq!(sparse::lu(&S::zeros([0, 0])?)?.det(), 1.0);
    Ok(())
}

#[test]
fn what_cannot_be_solved() -> Result<(), NumError> {
    let kind = |r: Result<Array<f64>, NumError>| r.unwrap_err().kind;
    let b = Array::from(vec![1.0, 2.0, 4.0]);
    let of = |v: [f64; 9]| S::from_array(&Array::new(&[3, 3], v.to_vec()).unwrap()).unwrap();
    for a in [
        of([1.0, 2.0, 3.0, 2.0, 4.0, 6.0, 0.0, 0.0, 1.0]),
        of([0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9]),
        of([1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0]),
        of([0.0, 1.0, 1.0, 0.0, 1.0, 2.0, 0.0, 5.0, 1.0]),
        // stored, and 0
        of([1.0; 9]).sub(&of([1.0; 9]))?,
        S::zeros([3, 3])?,
    ] {
        assert_eq!(kind(sparse::solve(&a, &b)), ErrorKind::Invalid);
        assert_eq!(sparse::lu(&a).unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(sparse::cholesky(&a).unwrap_err().kind, ErrorKind::Invalid);
    }
    // symmetric, and not with positive eigenvalues only: LU takes it
    let a = of([1.0, 2.0, 0.0, 2.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    assert!(sparse::cholesky(&a).unwrap_err().message.contains("positive"));
    assert!(off(&a, &b, &sparse::solve(&a, &b)?) < 1e-15);
    let nan = a.map(|x| if x == 2.0 { f64::NAN } else { x })?;
    assert_eq!(kind(sparse::solve(&nan, &b)), ErrorKind::Invalid);
    let lu = sparse::lu(&a)?;
    assert_eq!(kind(lu.solve(&Array::from(vec![1.0, f64::INFINITY, 0.0]))), ErrorKind::Invalid);
    assert_eq!(kind(lu.solve(&Array::ones(&[4])?)), ErrorKind::Invalid);
    assert_eq!(kind(lu.solve(&Array::ones(&[3, 1, 1])?)), ErrorKind::Invalid);
    assert_eq!(kind(lu.solve(&Array::scalar(1.0))), ErrorKind::Invalid);
    assert_eq!(lu.solve(&Array::ones(&[3, 0])?)?.shape(), [3, 0]);
    assert_eq!(sparse::lu(&S::zeros([2, 3])?).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(sparse::solve(&S::zeros([0, 0])?, &Array::zeros(&[0])?)?.shape(), [0]);
    Ok(())
}

#[test]
fn the_same_bits_on_every_system() -> Result<(), NumError> {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut put = |v: &Array<f64>| v.iter().for_each(|x| h = (h ^ x.to_bits()).wrapping_mul(0x100_0000_01b3));
    let b = Array::from_fn(&[625], |i| 1.0 / (1.0 + i[0] as f64))?;
    let other = random(&mut Rng::new(4), 625, 3).add(&S::eye(625)?)?;
    for a in [grid(25, 0.0), grid(25, 0.7), other] {
        put(&sparse::solve(&a, &b)?);
        let lu = sparse::lu(&a)?;
        put(&Array::from(lu.upper()?.values()));
        put(&Array::scalar(lu.ln_det().1));
    }
    assert_eq!(h, 0x1c95_9e50_6f97_dbf8, "{h:#x}");
    Ok(())
}

#[test]
#[ignore = "a bench"]
fn speed() -> Result<(), NumError> {
    let clock = std::time::Instant::now;
    for m in [100, 300, 600] {
        let (heat, wind, b) = (grid(m, 0.0), grid(m, 0.3), Array::ones(&[m * m])?);
        let t = clock();
        let c = sparse::cholesky(&heat)?;
        let made = t.elapsed();
        let t = clock();
        c.solve(&b)?;
        println!("{m}: cholesky {made:?}, solve {:?}, {} numbers", t.elapsed(), c.stored());
        let t = clock();
        let lu = sparse::lu(&wind)?;
        let made = t.elapsed();
        let t = clock();
        lu.solve(&b)?;
        println!("{m}: lu {made:?}, solve {:?}, {} numbers", t.elapsed(), lu.stored());
    }
    Ok(())
}

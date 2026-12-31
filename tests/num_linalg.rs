//! `num::linalg` and `Array::matmul`: matrices of many kinds through the checks of `support/linalg_checks.rs`, known answers, shapes that are wrong,
//! and the same bits on every system.

use brightkiln::num::linalg::{self, Norm};
use brightkiln::num::{Array, Complex, NumError};
use brightkiln::rng::Rng;
use brightkiln::ErrorKind;
use proptest::prelude::*;

#[path = "support/linalg_checks.rs"]
mod checks;
use checks::check;

type A = Array<f64>;

fn random(r: &mut Rng, m: usize, n: usize) -> A {
    Array::from_fn(&[m, n], |_| f64::from(r.range(-1.0, 1.0)) + f64::from(r.next_f32()) * 1e-8).unwrap()
}

/// Matrices of all the kinds that are known to be hard for one method or another.
fn gallery(r: &mut Rng, n: usize) -> Vec<A> {
    let a = random(r, n, n);
    let f = |f: &dyn Fn(usize, usize) -> f64| Array::from_fn(&[n, n], |i| f(i[0], i[1])).unwrap();
    let on = |i: usize, j: usize| f64::from(u8::from(i == j));
    vec![
        a.matmul(&a.transpose()).unwrap(),
        a.sub(a.transpose()).unwrap(),
        f(&|_, _| 0.0),
        f(&|_, _| 1.0),
        f(&on),
        f(&|i, j| 1.0 / (i + j + 1) as f64),                             // Hilbert's
        f(&|i, j| 2.0 * on(i, j) + on(i + 1, j)),                        // one block of Jordan's
        f(&|i, j| 2.0 * on(i, j) + on(i, j + 1)),                        // and the other way round
        f(&|i, j| on(i + 1, j)),                                         // zero after n steps
        f(&|i, j| on((i + 1) % n, j)),                                   // goes round
        f(&|i, j| if j + 1 >= i { (n - i.max(j)) as f64 } else { 0.0 }), // Frank's
        f(&|i, j| (i as f64 - (n / 2) as f64).abs() * on(i, j) + on(i + 1, j) + on(i, j + 1)), // Wilkinson's
        f(&|i, j| 0.6f64.powi(i as i32) * (on(i, j) - if j > i { 0.8 } else { 0.0 })), // Kahan's
        f(&|i, j| on(i, j) * f64::from(i % 3 != 1) + on(i + 1, j)),      // zeros on the diagonal
        f(&|i, j| on(i, j) + 1e-10 * a.get(&[i, j]).unwrap()),
        f(&|i, j| a.get(&[i, j]).unwrap() * 10f64.powi(-(i as i32) / 2)),
        f(&|i, j| a.get(&[i, j]).unwrap() * 10f64.powi(j as i32 / 3)),
        f(&|i, j| if i <= j { a.get(&[i, j]).unwrap() } else { 0.0 }),
        f(&|i, j| if i / 2 == j / 2 { [1.0, 2.0, -2.0, 1.0][i % 2 * 2 + j % 2] } else { 0.0 }),
        a.mul(1e300).unwrap(),
        a.mul(1e-290).unwrap(),
        a,
    ]
}

#[test]
fn matrices_of_every_kind() {
    let mut r = Rng::new(7);
    for n in [1, 2, 3, 5, 8, 33, 50] {
        for a in gallery(&mut r, n) {
            check(&a, f64::EPSILON);
            let b = random(&mut r, n, n);
            check(&Array::complex(&a, b.mul(&a).unwrap()).unwrap(), f64::EPSILON);
            if a.iter().all(|x| x.abs() < 1e30) {
                check(&a.cast::<f32>().unwrap(), f32::EPSILON.into());
            }
        }
    }
    for (m, n) in [(1, 7), (7, 1), (5, 3), (3, 5), (40, 13), (13, 40), (90, 70), (0, 3), (3, 0), (0, 0)] {
        let a = random(&mut r, m, n);
        check(&a, f64::EPSILON);
        check(&Array::complex(&a, random(&mut r, m, n)).unwrap(), f64::EPSILON);
        check(&a.cast::<f32>().unwrap(), f32::EPSILON.into());
    }
}

#[test]
fn known_answers() -> Result<(), NumError> {
    // the polynomial whose roots are 1 to 6, as a matrix
    let mut a = A::zeros(&[6, 6])?;
    for (j, c) in [21.0, -175.0, 735.0, -1624.0, 1764.0, -720.0].into_iter().enumerate() {
        a.set(&[0, j], c)?;
        if j < 5 {
            a.set(&[j + 1, j], 1.0)?;
        }
    }
    let mut roots: Vec<f64> = linalg::eigvals(&a)?.iter().map(|x| x.re).collect();
    roots.sort_by(f64::total_cmp);
    assert!(roots.iter().zip(1..).all(|(x, k)| (x - f64::from(k)).abs() < 1e-9), "{roots:?}");
    // Wilkinson's of 21: two values that differ by 7e-14
    let w = A::from_fn(&[21, 21], |i| match i[0].abs_diff(i[1]) {
        0 => (i[0] as f64 - 10.0).abs(),
        1 => 1.0,
        _ => 0.0,
    })?;
    let v = linalg::eigvalsh(&w)?.to_vec();
    assert!((v[20] - 10.746194182903393).abs() < 2e-14 && (v[19] - 10.746194182903322).abs() < 2e-14);
    // Hilbert's of 5: its inverse is of whole numbers, and 1 / det too
    let h = A::from_fn(&[5, 5], |i| 1.0 / (i[0] + i[1] + 1) as f64)?;
    assert!((linalg::inv(&h)?.get(&[3, 3]).unwrap() / 179_200.0 - 1.0).abs() < 1e-10);
    assert!((linalg::det(&h)? * 266_716_800_000.0 - 1.0).abs() < 1e-10);
    assert!((linalg::cond(&h)? / 476_607.250_242_7 - 1.0).abs() < 1e-9);
    // of 14, no digit of a solution would be right
    let h = A::from_fn(&[14, 14], |i| 1.0 / (i[0] + i[1] + 1) as f64)?;
    let e = linalg::solve(&h, &A::ones(&[14])?).unwrap_err();
    assert!(e.kind == ErrorKind::Invalid && e.to_string().contains("singular"));
    // but rows and columns of quite different sizes are no reason to refuse
    let d = Array::new(&[2, 2], vec![1e-200, 0.0, 0.0, 1e200])?;
    assert_eq!(linalg::solve(&d, &A::ones(&[2])?)?.to_vec(), [1e200, 1e-200]);
    assert_eq!(linalg::cond(&A::zeros(&[2, 2])?)?, f64::INFINITY);
    // a determinant too large for an f64
    let big = A::eye(400)?.mul(1e10)?;
    assert_eq!(linalg::det(&big)?, f64::INFINITY);
    let (sign, ln) = linalg::lu(&big)?.ln_det();
    assert!(sign == 1.0 && (ln - 4000.0 * std::f64::consts::LN_10).abs() < 1e-8);
    assert_eq!(linalg::det(&A::eye(400)?.mul(1e-10)?)?, 0.0);
    assert_eq!(linalg::det(&A::eye(0)?)?, 1.0);
    let i = Complex::new(0.0, 1.0);
    let hermitian = Array::new(&[2, 2], vec![Complex::new(2.0, 0.0), -i, i, Complex::new(2.0, 0.0)])?;
    assert!(linalg::eigvalsh(&hermitian)?.close(Array::from(vec![1.0, 3.0]), 0.0, 1e-15)?.all());
    let v = Array::new(&[2, 2], vec![1.0, -2.0, -3.0, 4.0])?;
    let of = |n| linalg::norm(&v, n);
    assert_eq!((of(Norm::Columns)?, of(Norm::Rows)?, of(Norm::Length)?), (6.0, 7.0, 30f64.sqrt()));
    assert!((of(Norm::Stretch)? - 5.464985704219043).abs() < 1e-14);
    assert!((linalg::norm(&Array::from(vec![3e200, 4e200]), Norm::Length)? / 5e200 - 1.0).abs() < 1e-15);
    assert!(linalg::norm(&Array::from(vec![f64::NAN, f64::INFINITY]), Norm::Length)?.is_nan());
    Ok(())
}

#[test]
fn products() -> Result<(), NumError> {
    let mut r = Rng::new(5);
    // every size around the tiles' edges, against sums that `f64` holds exactly
    for (m, k, n) in
        [(1, 1, 1), (2, 3, 4), (6, 40, 8), (7, 41, 9), (13, 1, 700), (97, 257, 17), (100, 300, 31), (5, 0, 4)]
    {
        let mut whole = |m, n| Array::from_fn(&[m, n], |_| i64::from(r.below(2001)) - 1000);
        let (a, b) = (whole(m, k)?, whole(k, n)?);
        let want = a.matmul(&b)?;
        let plain = Array::from_fn(&[m, n], |i| {
            (0..k).map(|p| a.get(&[i[0], p]).unwrap() * b.get(&[p, i[1]]).unwrap()).sum::<i64>()
        })?;
        assert_eq!(want, plain);
        assert_eq!(a.cast::<f64>()?.matmul(&b.cast()?)?, want.cast()?);
        assert_eq!(a.cast::<f32>()?.div(1000.0f32)?.matmul(&b.cast()?)?.shape(), [m, n]);
        // (laid out by columns, and back to front)
        let (ta, tb) = (a.transpose().flip(0)?, b.transpose().flip(1)?);
        assert_eq!(tb.cast::<f64>()?.matmul(&ta.cast()?)?, want.transpose().cast()?);
        let (ca, cb) = (Array::complex(&a.cast::<f64>()?, &a.cast()?)?, Array::complex(&b.cast::<f64>()?, 1.0)?);
        let ones = a.matmul(&Array::ones(&[k, n])?)?;
        let c = Array::complex(&want.sub(&ones)?.cast::<f64>()?, &want.add(&ones)?.cast()?)?;
        assert_eq!(ca.matmul(&cb)?, c);
    }
    // lists, and stacks of matrices
    let (list, table) = (Array::arange(0, 3, 1)?, Array::arange(0, 6, 1)?.reshape(&[2, 3])?);
    assert_eq!(table.matmul(&list)?.to_vec(), [5, 14]);
    assert_eq!(list.matmul(&table.transpose())?.to_vec(), [5, 14]);
    assert_eq!(list.matmul(&list)?, Array::scalar(5));
    let stack = Array::arange(0, 24, 1)?.reshape(&[2, 2, 2, 3])?;
    let out = stack.matmul(&table.transpose())?;
    assert_eq!(out.shape(), [2, 2, 2, 2]);
    assert_eq!(out.get(&[1, 1, 1, 1]), Some(21 * 3 + 22 * 4 + 23 * 5));
    let e = Array::from(vec![100i8]).matmul(&Array::from(vec![2i8])).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    for (a, b) in [(&[2, 3][..], &[2, 3][..]), (&[], &[2]), (&[3], &[]), (&[2, 2, 2], &[3, 2, 2]), (&[3], &[2, 3])] {
        assert_eq!(A::zeros(a)?.matmul(&A::zeros(b)?).unwrap_err().kind, ErrorKind::Invalid);
    }
    assert!(A::from(vec![f64::INFINITY, 1.0]).matmul(&Array::from(vec![0.0, 1.0]))?.item().unwrap().is_nan());
    assert_eq!(A::zeros(&[1 << 40, 0])?.matmul(&A::zeros(&[0, 1 << 40])?).unwrap_err().kind, ErrorKind::Limit);
    assert_eq!(table.matrix_power(2).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(Array::new(&[1, 1], vec![3u8])?.matrix_power(0)?.to_vec(), [1]);
    assert_eq!(Array::new(&[1, 1], vec![3u8])?.matrix_power(5)?.to_vec(), [243]);
    assert_eq!(Array::new(&[1, 1], vec![3u8])?.matrix_power(6).unwrap_err().kind, ErrorKind::Limit);
    Ok(())
}

#[test]
fn least_squares() -> Result<(), NumError> {
    let mut r = Rng::new(9);
    for (m, n) in [(20, 4), (4, 20), (6, 6)] {
        let (a, b) = (random(&mut r, m, n), random(&mut r, m, 3));
        let fit = linalg::lstsq(&a, &b, None)?;
        assert_eq!((fit.x.shape(), fit.rank), (&[n, 3][..], m.min(n)));
        // what is left is at right angles to the columns
        let left = b.sub(&a.matmul(&fit.x)?)?;
        assert!(linalg::norm(&a.transpose().matmul(&left)?, Norm::Length)? < 1e-12);
        let squares = left.mul(&left)?.sum_axis(0)?;
        assert!(fit.residuals.close(&squares, 1e-10, 1e-20)?.all());
    }
    // the shortest of all solutions, and of sizes far from 1
    let a = Array::new(&[2, 2], vec![1e200, 1e200, 1e200, 1e200])?;
    let fit = linalg::lstsq(&a, &Array::from(vec![2.0, 2.0]), None)?;
    assert_eq!(fit.rank, 1);
    assert!(fit.x.close(Array::from(vec![1e-200, 1e-200]), 1e-14, 0.0)?.all());
    assert_eq!(linalg::rank(&a, None)?, 1);
    assert!(linalg::lstsq(&a, &Array::from(vec![1.0]), None).is_err());
    // no unknowns, and no equations
    let none = linalg::lstsq(&A::zeros(&[3, 0])?, &Array::from(vec![1.0, 2.0, 2.0]), None)?;
    assert_eq!((none.x.shape(), none.residuals.to_vec()), (&[0][..], vec![9.0]));
    assert_eq!(linalg::lstsq(&A::zeros(&[0, 2])?, &A::zeros(&[0])?, None)?.x.to_vec(), [0.0, 0.0]);
    Ok(())
}

#[test]
fn shapes_that_are_wrong() -> Result<(), NumError> {
    for shape in [&[][..], &[3], &[2, 2, 2]] {
        let a = A::zeros(shape)?;
        let kinds = [
            linalg::svd(&a, false).map(|_| ()),
            linalg::qr(&a, true).map(|_| ()),
            linalg::eig(&a).map(|_| ()),
            linalg::eigvalsh(&a).map(|_| ()),
            linalg::lu(&a).map(|_| ()),
            linalg::cholesky(&a).map(|_| ()),
            linalg::rank(&a, None).map(|_| ()),
            linalg::cond(&a).map(|_| ()),
            linalg::pinv(&a, None).map(|_| ()),
            linalg::norm(&a, Norm::Rows).map(|_| ()),
            a.matrix_power(1).map(|_| ()),
        ]
        .map(|r| r.unwrap_err().kind);
        assert!(kinds.iter().all(|&k| k == ErrorKind::Invalid), "{shape:?}: {kinds:?}");
    }
    // one side longer than any memory, the other 0
    for shape in [[1 << 40, 0], [0, 1 << 40]] {
        let a = A::zeros(&shape)?;
        assert_eq!(linalg::svdvals(&a)?.len(), 0);
        assert_eq!(linalg::svd(&a, true).unwrap_err().kind, ErrorKind::Limit);
        assert_eq!(linalg::norm(&a, Norm::Rows)?, 0.0);
        assert_eq!(linalg::norm(&a, Norm::Columns)?, 0.0);
        assert_eq!(linalg::pinv(&a, None).is_err(), shape[0] > 0);
        assert!(linalg::cond(&a).is_err() && linalg::lu(&a).is_err());
        assert_eq!(linalg::qr(&a, false)?.0.shape(), [shape[0], 0]);
    }
    let lu = linalg::lu(&A::eye(3)?)?;
    assert!(lu.solve(&A::zeros(&[2])?).is_err() && lu.solve(&A::zeros(&[3, 1, 1])?).is_err());
    assert_eq!(lu.solve(&A::zeros(&[3, 0])?)?.shape(), [3, 0]);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]

    #[test]
    fn any_small_matrix(bytes in prop::collection::vec(any::<u8>(), 4..220)) {
        checks::run(&bytes);
    }
}

/// One checksum for each part: whatever the processor, its AVX2 or not, and the number of cores. If one differs on another system, a fused
/// multiplication, a system function or an order of summation that depends on something got in.
#[test]
fn the_same_bits_on_every_system() -> Result<(), NumError> {
    fn mix(sum: &mut u64, v: impl IntoIterator<Item = f64>) {
        // (0.0 and -0.0 as one)
        v.into_iter().for_each(|x| *sum = (*sum ^ (x + 0.0).to_bits()).wrapping_mul(0x0100_0000_01B3).rotate_left(23));
    }
    let parts = |a: &Array<Complex<f64>>| a.iter().flat_map(|x| [x.re, x.im]).collect::<Vec<_>>();
    let mut r = Rng::new(39);
    let mut sums = [0u64; 7];
    for n in [3, 10, 60, 150] {
        let (a, b) = (random(&mut r, n, n), random(&mut r, n, n));
        let c = Array::complex(&a, &b)?;
        let [product, solve, qr, svd, eigh, eig, small] = &mut sums;
        mix(product, a.matmul(&b)?.iter());
        mix(product, parts(&c.matmul(&c)?));
        mix(product, a.cast::<f32>()?.matmul(&b.cast()?)?.iter().map(f64::from));
        mix(solve, linalg::solve(&a, &b)?.iter());
        mix(solve, parts(&linalg::inv(&c)?));
        mix(solve, linalg::cholesky(&a.matmul(&a.transpose())?.add(&A::eye(n)?)?)?.iter());
        let (q, t) = linalg::qr(&a, true)?;
        mix(qr, q.iter().chain(t.iter()));
        mix(qr, parts(&linalg::qr(&c, false)?.1));
        let s = linalg::svd(&a, false)?;
        mix(svd, s.u.iter().chain(s.s.iter()).chain(s.vt.iter()));
        mix(svd, linalg::svdvals(&c)?.iter());
        let (w, v) = linalg::eigh(&a)?;
        mix(eigh, w.iter().chain(v.iter()));
        mix(eigh, parts(&linalg::eigh(&c)?.1));
        for (w, v) in [linalg::eig(&a)?, linalg::eig(&c)?] {
            mix(eig, parts(&w));
            mix(eig, parts(&v));
        }
        let m = brightkiln::num::Mat4::rotation([r.next_f32(), 1.0, 0.3].into(), 0.1 * n as f32);
        mix(small, (m * m).inverse().unwrap().rows().into_iter().flatten().map(f64::from));
    }
    // products, solving, QR, singular values, symmetric eigenvalues, others, small matrices
    let want = [
        0xA0F3_E898_A142_FFE7,
        0xB0CE_8811_29E7_EF50,
        0xE39A_214A_99F2_F5FD,
        0xBADF_7E22_D2E5_1196,
        0xE5DB_8687_3B2C_31F1,
        0x6CFF_A392_63D0_9E2B,
        0xF875_DDB5_1A71_F58F,
    ];
    assert_eq!(sums, want, "{}", sums.map(|s| format!("{s:#018X}")).join(", "));
    Ok(())
}

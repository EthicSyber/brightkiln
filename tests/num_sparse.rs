//! `num::sparse`: arithmetic and products beside full matrices, files that SciPy made, equations with known answers, and the same bits on every system.

use brightkiln::compress::zip::{EntryOptions, ZipLimits, ZipWriter};
use brightkiln::num::sparse::{self, Help, Sparse, Steps};
use brightkiln::num::{linalg, npy, AnyArray, Array, Complex, NumError};
use brightkiln::rng::Rng;
use brightkiln::ErrorKind;
use proptest::prelude::*;

#[path = "support/sparse_checks.rs"]
mod checks;
use checks::{off, tidy};

type S = Sparse<f64>;

/// Heat on a grid of `m` x `m` points, held at 0 around it, with a wind across it.
fn grid(m: usize, wind: f64) -> S {
    let one = |x| Array::scalar(x);
    let line =
        |w: f64| S::from_diagonals([m, m], &[(-1, &one(-1.0 - w)), (0, &one(2.0)), (1, &one(-1.0 + w))]).unwrap();
    let eye = S::eye(m).unwrap();
    line(wind).kronecker(&eye).unwrap().add(&eye.kronecker(&line(0.0)).unwrap()).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]
    #[test]
    fn any_matrices(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        checks::run(&bytes);
    }

    #[test]
    fn any_bytes_are_a_file_or_an_error(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
        let _ = sparse::read::<f64>(bytes, &ZipLimits::default());
    }
}

#[test]
fn files_of_scipy_in_every_layout() {
    let want = S::from_triplets([4, 6], [(0, 1, 1.5), (1, 0, 2.5), (1, 4, -3.0), (3, 2, 4.0), (3, 5, 7.0)]).unwrap();
    for name in ["csr", "csc", "coo", "dia", "bsr"] {
        let path = format!("{}/tests/assets/num/sparse/{name}.npz", env!("CARGO_MANIFEST_DIR"));
        let a = sparse::load::<f64>(&path, &ZipLimits::default()).unwrap();
        tidy(&a);
        assert_eq!(a, want, "{name}");
        // the numbers 1.5 and 2.5 are cut off, by the rules of `cast`
        assert_eq!(sparse::load::<i32>(&path, &ZipLimits::default()).unwrap().get(1, 0), Some(2));
    }
}

/// A file with these entries; the layout's name is written as SciPy does.
fn file(layout: &str, entries: &[(&str, AnyArray)]) -> Result<S, ErrorKind> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let header = format!("{{'descr': '|S{}', 'fortran_order': False, 'shape': ()}}\n", layout.len());
    let mut word = b"\x93NUMPY\x01\x00".to_vec();
    word.extend([header.len() as u8, 0]);
    word.extend([header.as_bytes(), layout.as_bytes()].concat());
    zip.add("format.npy", &word, &EntryOptions::stored()).unwrap();
    for (name, a) in entries {
        zip.add(&format!("{name}.npy"), &npy::write(a).unwrap(), &EntryOptions::stored()).unwrap();
    }
    sparse::read(zip.finish().unwrap().into_inner(), &ZipLimits::default()).map_err(|e| e.kind)
}

#[test]
fn bad_files() {
    let i = |v: &[i64]| AnyArray::from(Array::from(v));
    let f = |v: &[f64]| AnyArray::from(Array::from(v));
    let csr = |shape: &[i64], starts: &[i64], columns: &[i64], data: &[f64]| {
        file("csr", &[("shape", i(shape)), ("indptr", i(starts)), ("indices", i(columns)), ("data", f(data))])
    };
    assert_eq!(csr(&[1, 2], &[0, 1], &[1], &[5.0]).unwrap().get(0, 1), Some(5.0));
    // columns out of order, and one twice, as SciPy allows
    assert_eq!(csr(&[1, 3], &[0, 3], &[2, 0, 2], &[5.0, 1.0, 2.0]).unwrap().values(), [1.0, 7.0]);
    for (shape, starts, columns, data) in [
        (&[1, 2][..], &[0, 1][..], &[2][..], &[5.0][..]),
        (&[1, 2], &[0, 1], &[-1], &[5.0]),
        (&[1, 2], &[1, 1], &[1], &[5.0]),
        (&[1, 2], &[0, 2], &[1], &[5.0]),
        (&[1, 2], &[0, 1, 1], &[1], &[5.0]),
        (&[2, 2], &[0, 2, 1], &[1], &[5.0]),
        (&[1, 2], &[0, 1], &[1], &[5.0, 6.0]),
        (&[1, -2], &[0, 1], &[1], &[5.0]),
        (&[1, 2], &[], &[1], &[5.0]),
    ] {
        assert_eq!(csr(shape, starts, columns, data).unwrap_err(), ErrorKind::Decode, "{shape:?} {starts:?}");
    }
    assert_eq!(csr(&[4], &[0, 1], &[1], &[5.0]).unwrap_err(), ErrorKind::Unsupported);
    // small files that ask for much memory
    let coo =
        |shape: &[i64]| file("coo", &[("shape", i(shape)), ("row", i(&[0])), ("col", i(&[0])), ("data", f(&[5.0]))]);
    assert_eq!(coo(&[1, 1]).unwrap().get(0, 0), Some(5.0));
    assert_eq!(coo(&[4_000_000_000, 1]).unwrap_err(), ErrorKind::Limit);
    assert_eq!(coo(&[5_000_000_000, 1]).unwrap_err(), ErrorKind::Limit);
    assert_eq!(coo(&[0, 1]).unwrap_err(), ErrorKind::Decode);
    let csc = [("shape", i(&[4_000_000_000, 1])), ("indptr", i(&[0, 1])), ("indices", i(&[7])), ("data", f(&[5.0]))];
    assert_eq!(file("csc", &csc).unwrap_err(), ErrorKind::Limit);
    assert_eq!(file("lil", &[("shape", i(&[1, 1])), ("data", f(&[5.0]))]).unwrap_err(), ErrorKind::Unsupported);
    // diagonals that lie outside, one at the far end of its type
    let data = AnyArray::from(Array::new(&[3, 2], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap());
    let dia = [("shape", i(&[2, 2])), ("offsets", i(&[1, i64::MIN, 9])), ("data", data)];
    assert_eq!(file("dia", &dia).unwrap(), S::from_triplets([2, 2], [(0, 1, 2.0)]).unwrap());
    let blocks = AnyArray::from(Array::<f64>::ones(&[1, 2, 0]).unwrap());
    let bsr = [("shape", i(&[2, 2])), ("indptr", i(&[0, 1])), ("indices", i(&[0])), ("data", blocks)];
    assert_eq!(file("bsr", &bsr).unwrap_err(), ErrorKind::Decode);
    // an archive of other things
    let other = npy::write_npz(&[("a", &f(&[1.0]))], true).unwrap();
    assert_eq!(sparse::read::<f64>(other, &ZipLimits::default()).unwrap_err().kind, ErrorKind::Decode);
}

#[test]
fn what_is_wrong_is_an_error() -> Result<(), NumError> {
    let a = Sparse::from_triplets([2, 3], [(0, 0, 100i8), (1, 2, 100)])?;
    let kind = |r: Result<Sparse<i8>, NumError>| r.unwrap_err().kind;
    assert_eq!(kind(a.add(&a)), ErrorKind::Limit);
    assert_eq!(kind(a.scale(2)), ErrorKind::Limit);
    assert_eq!(kind(Sparse::from_triplets([1, 1], [(0, 0, 100), (0, 0, 100)])), ErrorKind::Limit);
    assert_eq!(kind(a.matmul_sparse(&a)), ErrorKind::Invalid);
    assert_eq!(kind(a.add(&a.transpose()?)), ErrorKind::Invalid);
    assert_eq!(kind(a.matmul_sparse(&a.transpose()?)), ErrorKind::Limit);
    assert_eq!(a.matmul(&Array::from(vec![2, 2, 2])).unwrap_err().kind, ErrorKind::Limit);
    assert_eq!(a.matmul(&Array::from(vec![1, 1])).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(kind(Sparse::from_triplets([1, 1], [(0, 1, 1)])), ErrorKind::Invalid);
    assert_eq!(kind(Sparse::zeros([usize::MAX, 1])), ErrorKind::Limit);
    assert_eq!(kind(Sparse::zeros([1, 1 << 33])), ErrorKind::Limit);
    assert_eq!(kind(Sparse::from_diagonals([2, 2], &[(3, &Array::scalar(1))])), ErrorKind::Invalid);
    assert_eq!(kind(Sparse::from_diagonals([2, 2], &[(isize::MIN, &Array::scalar(1))])), ErrorKind::Invalid);
    assert_eq!(kind(Sparse::from_diagonals([3, 3], &[(0, &Array::from(vec![1, 1]))])), ErrorKind::Invalid);
    assert_eq!(kind(Sparse::from_blocks(&[&[Some(&a), None]])), ErrorKind::Invalid);
    assert_eq!(kind(Sparse::from_blocks(&[&[Some(&a)], &[Some(&a.transpose()?)]])), ErrorKind::Invalid);
    assert_eq!(kind(Sparse::from_blocks(&[&[Some(&a)], &[]])), ErrorKind::Invalid);
    let wide = Sparse::<i8>::zeros([1, u32::MAX as usize])?;
    assert_eq!(kind(wide.kronecker(&a)), ErrorKind::Limit);
    assert_eq!(Sparse::<i8>::from_blocks(&[])?.shape(), [0, 0]);
    assert_eq!((a.row(2), a.row(usize::MAX)), ((&[][..], &[][..]), (&[][..], &[][..])));
    Ok(())
}

#[test]
fn stored_zeros_change_nothing() -> Result<(), NumError> {
    let a = Sparse::from_triplets([2, 2], [(0, 0, 1.0), (1, 1, 2.0)])?;
    let none = a.sub(&a)?;
    assert_eq!((none.stored(), none.prune()?.stored()), (2, 0));
    assert_eq!(none, Sparse::zeros([2, 2])?);
    assert_ne!(a, none);
    // beside an infinite number too
    assert_eq!(a.matmul(&Array::from(vec![1.0, f64::INFINITY]))?.to_vec(), [1.0, f64::INFINITY]);
    Ok(())
}

#[test]
fn every_solver_with_every_help() -> Result<(), NumError> {
    let (heat, wind) = (grid(40, 0.0), grid(40, 0.7));
    let b = Array::from_fn(&[1600], |i| ((i[0] * 7919) % 101) as f64 - 50.0)?;
    let want = linalg::solve(&wind.to_array()?, &b)?;
    for help in [Help::Nothing, Help::Diagonal, Help::Incomplete] {
        let steps = Steps { help, ..Steps::default() };
        let c = sparse::conjugate_gradients(&heat, &b, None, &steps)?;
        let g = sparse::gmres(&wind, &b, None, &steps)?;
        let s = sparse::bicgstab(&wind, &b, None, &steps)?;
        for (a, s) in [(&heat, &c), (&wind, &g), (&wind, &s)] {
            let off = off(a, &b, &s.x);
            assert!(off <= 1.001e-10 && s.steps < 800, "{help:?}: {off:e} after {}", s.steps);
        }
        assert!(g.x.close(&want, 1e-7, 1e-7)?.all() && s.x.close(&want, 1e-7, 1e-7)?.all());
        if help == Help::Incomplete {
            assert!(c.steps < 60 && g.steps < 80 && s.steps < 50, "{} {} {}", c.steps, g.steps, s.steps);
        }
        // from the answer there is nothing left to do
        assert_eq!(sparse::gmres(&wind, &b, Some(&g.x), &steps)?.steps, 0);
        // from a place far away it still gets there
        let far = Array::full(&[1600], 1e9)?;
        assert!(off(&heat, &b, &sparse::conjugate_gradients(&heat, &b, Some(&far), &steps)?.x) < 1.001e-10);
    }
    Ok(())
}

#[test]
fn a_large_grid_with_wind() -> Result<(), NumError> {
    // (here `bicgstab` lost what it began with on the way, and gave up)
    let wind = grid(300, 0.3);
    let b = Array::ones(&[90_000])?;
    for help in [Help::Diagonal, Help::Incomplete] {
        let s = sparse::bicgstab(&wind, &b, None, &Steps { help, ..Steps::default() })?;
        assert!(s.steps < 600 && s.residual <= 1e-10, "{} {:e}", s.steps, s.residual);
    }
    Ok(())
}

#[test]
fn numbers_of_every_size_and_kind() -> Result<(), NumError> {
    let a = grid(8, 0.3);
    let b = Array::from_fn(&[64], |i| i[0] as f64 - 20.0)?;
    let want = sparse::gmres(&a, &b, None, &Steps::default())?.x;
    for (ka, kb) in [(1e300, 1.0), (1e-300, 1e-300), (1e-170, 1e130), (1e200, 1e-100)] {
        let (a, b) = (a.scale(ka)?, b.mul(kb)?);
        for s in [sparse::gmres(&a, &b, None, &Steps::default())?, sparse::bicgstab(&a, &b, None, &Steps::default())?] {
            assert!(s.x.div(kb / ka)?.close(&want, 1e-8, 1e-8)?.all(), "{ka:e} {kb:e}");
        }
        let s = sparse::least_squares(&a, &b, 0.0, None, &Steps::default())?;
        assert!(s.x.div(kb / ka)?.close(&want, 1e-6, 1e-6)?.all(), "{ka:e} {kb:e}");
    }
    // too large for its type
    let e = sparse::gmres(&a.scale(1e-300)?, &b.mul(1e100)?, None, &Steps::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    // complex: Hermitian, and not
    let i = |x: f64| Complex::new(0.0, x);
    let turn = Sparse::from_triplets([64, 64], (0..63).flat_map(|k| [(k, k + 1, i(0.5)), (k + 1, k, i(-0.5))]))?;
    let h = a.add(&a.transpose()?)?.cast::<Complex<f64>>()?.add(&turn)?;
    let cb = Array::complex(&b, 3.0)?;
    for help in [Help::Nothing, Help::Diagonal, Help::Incomplete] {
        let steps = Steps { help, ..Steps::default() };
        assert!(off(&h, &cb, &sparse::conjugate_gradients(&h, &cb, None, &steps)?.x) < 1.001e-10);
        let other = h.add(&turn.scale(i(2.0))?)?;
        assert!(off(&other, &cb, &sparse::gmres(&other, &cb, None, &steps)?.x) < 1.001e-10);
        assert!(off(&other, &cb, &sparse::bicgstab(&other, &cb, None, &steps)?.x) < 1.001e-10);
        if help != Help::Incomplete {
            assert!(off(&other, &cb, &sparse::least_squares(&other, &cb, 0.0, None, &steps)?.x) < 1e-8);
        }
    }
    // in `f32` the answer is rounded to it
    let s = sparse::gmres(&a.cast::<f32>()?, &b.cast()?, None, &Steps::default())?;
    assert!(s.x.cast::<f64>()?.close(&want, 1e-5, 1e-5)?.all());
    Ok(())
}

#[test]
fn equations_that_cannot_be_solved() -> Result<(), NumError> {
    let b = Array::from(vec![1.0, 2.0, 4.0]);
    let of = |v: [f64; 9]| Sparse::from_array(&Array::new(&[3, 3], v.to_vec()).unwrap()).unwrap();
    let singular = of([1.0, 2.0, 3.0, 2.0, 4.0, 6.0, 0.0, 0.0, 1.0]);
    let not_positive = of([1.0, 2.0, 0.0, 2.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    let empty = Sparse::zeros([3, 3])?;
    for help in [Help::Nothing, Help::Diagonal, Help::Incomplete] {
        let steps = Steps { help, ..Steps::default() };
        // (the second row is twice the first, and 3 is not twice 1)
        let against = Array::from(vec![1.0, 3.0, 4.0]);
        for a in [&singular, &empty] {
            assert!(sparse::conjugate_gradients(a, &against, None, &steps).is_err());
            assert!(sparse::gmres(a, &against, None, &steps).is_err());
            assert!(sparse::bicgstab(a, &against, None, &steps).is_err());
        }
        assert!(off(&not_positive, &b, &sparse::gmres(&not_positive, &b, None, &steps)?.x) < 1e-9);
        // nothing on the right: nothing to do
        let zero = Array::zeros(&[3])?;
        assert_eq!(sparse::bicgstab(&not_positive, &zero, Some(&b), &steps)?.x, zero);
    }
    let down = not_positive.scale(-1.0)?;
    assert_eq!(sparse::conjugate_gradients(&down, &b, None, &Steps::default()).unwrap_err().kind, ErrorKind::Invalid);
    let nan = Array::from(vec![1.0, f64::NAN, 0.0]);
    assert_eq!(sparse::gmres(&singular, &nan, None, &Steps::default()).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(sparse::gmres(&singular, &b, Some(&nan), &Steps::default()).unwrap_err().kind, ErrorKind::Invalid);
    for steps in [
        Steps { tolerance: 0.0, ..Steps::default() },
        Steps { tolerance: f64::NAN, ..Steps::default() },
        Steps { restart: 0, ..Steps::default() },
    ] {
        assert_eq!(sparse::gmres(&not_positive, &b, None, &steps).unwrap_err().kind, ErrorKind::Invalid);
    }
    // too few steps
    let few = Steps { most: 3, ..Steps::default() };
    let e = sparse::conjugate_gradients(&grid(20, 0.0), &Array::ones(&[400])?, None, &few).unwrap_err();
    assert!(e.kind == ErrorKind::Limit && e.message.starts_with("after 3 steps"), "{e}");
    Ok(())
}

#[test]
fn least_squares_beside_full_ones() -> Result<(), NumError> {
    let mut r = Rng::new(5);
    for (m, n) in [(60, 20), (20, 60), (40, 40)] {
        let all: Vec<_> = (0..300)
            .map(|_| (r.next_u32() as usize % m, r.next_u32() as usize % n, f64::from(r.range(-1.0, 1.0))))
            .collect();
        let a = Sparse::from_triplets([m, n], all)?;
        let b = Array::from_fn(&[m], |_| f64::from(r.range(-1.0, 1.0)))?;
        let want = linalg::lstsq(&a.to_array()?, &b, None)?.x;
        let steps = Steps { tolerance: 1e-13, help: Help::Nothing, ..Steps::default() };
        // the shortest of the good ones
        let got = sparse::least_squares(&a, &b, 0.0, None, &steps)?.x;
        assert!(got.close(&want, 1e-6, 1e-6)?.all(), "{m} x {n}");
        // damped: as if there were an equation more for each unknown
        let more = Sparse::eye(n)?.scale(0.5)?;
        let long = Sparse::from_blocks(&[&[Some(&a)], &[Some(&more)]])?.to_array()?;
        let want = linalg::lstsq(&long, &Array::concat(&[&b, &Array::zeros(&[n])?], 0)?, None)?.x;
        for help in [Help::Nothing, Help::Diagonal] {
            let got = sparse::least_squares(&a, &b, 0.5, None, &Steps { help, ..steps })?.x;
            assert!(got.close(&want, 1e-8, 1e-8)?.all(), "{m} x {n}, damped, {help:?}");
        }
    }
    let a = S::eye(2)?;
    let b = Array::ones(&[2])?;
    for damp in [-1.0, f64::NAN, f64::INFINITY] {
        assert!(sparse::least_squares(&a, &b, damp, None, &Steps::default()).is_err());
    }
    Ok(())
}

#[test]
fn the_same_bits_on_every_system() -> Result<(), NumError> {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut put = |v: &Array<f64>| v.iter().for_each(|x| h = (h ^ x.to_bits()).wrapping_mul(0x100_0000_01b3));
    let (heat, wind) = (grid(25, 0.0), grid(25, 0.7));
    let b = Array::from_fn(&[625], |i| 1.0 / (1.0 + i[0] as f64))?;
    for help in [Help::Nothing, Help::Diagonal, Help::Incomplete] {
        let steps = Steps { help, ..Steps::default() };
        put(&sparse::conjugate_gradients(&heat, &b, None, &steps)?.x);
        put(&sparse::gmres(&wind, &b, None, &steps)?.x);
        put(&sparse::bicgstab(&wind, &b, None, &steps)?.x);
    }
    put(&sparse::least_squares(&wind, &b, 0.1, None, &Steps::default())?.x);
    put(&Array::from(wind.matmul_sparse(&heat)?.values()));
    assert_eq!(h, 0x9352_e9fc_aeb0_79a6, "{h:#x}");
    Ok(())
}

#[test]
#[ignore = "a bench"]
fn speed() {
    for m in [100, 300, 1000] {
        let t = std::time::Instant::now();
        let a = grid(m, 0.0);
        let made = t.elapsed();
        let x = Array::ones(&[m * m]).unwrap();
        let t = std::time::Instant::now();
        (0..10).for_each(|_| drop(a.matmul(&x).unwrap()));
        let times = t.elapsed() / 10;
        let t = std::time::Instant::now();
        a.matmul_sparse(&a).unwrap();
        println!("{m}: made {made:?}, times a vector {times:?}, times itself {:?}", t.elapsed());
        if m > 300 {
            continue;
        }
        let wind = grid(m, 0.3);
        for help in [Help::Diagonal, Help::Incomplete] {
            let steps = Steps { help, ..Steps::default() };
            let time = |f: &dyn Fn() -> usize| {
                let t = std::time::Instant::now();
                (f(), t.elapsed())
            };
            let c = time(&|| sparse::conjugate_gradients(&a, &x, None, &steps).unwrap().steps);
            let b = time(&|| sparse::bicgstab(&wind, &x, None, &steps).unwrap().steps);
            println!("  {help:?}: conjugate_gradients {c:?}, bicgstab {b:?}");
            if m == 100 {
                println!("  gmres {:?}", time(&|| sparse::gmres(&wind, &x, None, &steps).unwrap().steps));
            }
        }
    }
}

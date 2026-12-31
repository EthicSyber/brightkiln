//! `num::Array`: random programs against a slow and plain model (`support/num_model.rs`), every element type at its ends, NaN and signed
//! zeros, and shapes that no memory holds.

use brightkiln::num::{Array, Complex, DType, Element, Integer, NumError, Slice};
use brightkiln::ErrorKind;
use proptest::prelude::*;

#[path = "support/num_model.rs"]
mod model;

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]

    #[test]
    fn programs_match_the_plain_way(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        model::run(&bytes);
    }

    #[test]
    fn floats_divide_as_python_does(a in -1e6..1e6f64, b in -100.0..100.0f64) {
        prop_assume!(b != 0.0);
        let x = Array::scalar(a);
        let (q, r) = (x.floor_div(b).unwrap().item().unwrap(), x.rem(b).unwrap().item().unwrap());
        prop_assert!(q == q.trunc() && r.abs() <= b.abs() && (r == 0.0 || (r < 0.0) == (b < 0.0)));
        prop_assert!((q * b + r - a).abs() <= 1e-9 * (1.0 + a.abs()));
    }
}

fn limit<T>(r: Result<T, NumError>) {
    match r {
        Err(e) => assert_eq!(e.kind, ErrorKind::Limit),
        Ok(_) => panic!("not refused"),
    }
}

/// Every pair of an 8-bit type, against the exact answer.
fn every_pair<T: Integer + TryFrom<i32> + Into<i32>>() {
    let all: Vec<T> = (-128..256).filter_map(|v| T::try_from(v).ok()).collect();
    assert_eq!(all.len(), 256);
    type Op<T> = fn(&Array<T>, T) -> Result<Array<T>, NumError>;
    type Exact = fn(i32, i32) -> Option<i32>;
    let power = |a: i32, b: i32| if b < 0 { None } else { a.checked_pow(b as u32) };
    let floor = |a: i32, b: i32| if b == 0 { None } else { Some((f64::from(a) / f64::from(b)).floor() as i32) };
    let ops: [(Op<T>, Exact); 6] = [
        (|a, b| a.add(b), |a, b| Some(a + b)),
        (|a, b| a.sub(b), |a, b| Some(a - b)),
        (|a, b| a.mul(b), |a, b| Some(a * b)),
        (|a, b| a.floor_div(b), floor),
        (|a, b| a.rem(b), |a, b| if b == 0 { None } else { Some(((a % b) + b) % b) }),
        (|a, b| a.pow(b), power),
    ];
    for &a in &all {
        let x = Array::scalar(a);
        for &b in &all {
            for (k, (op, exact)) in ops.iter().enumerate() {
                let want = exact(a.into(), b.into()).and_then(|v| T::try_from(v).ok());
                let got = op(&x, b).ok().and_then(|v| v.item());
                assert_eq!(got, want, "{k}: {a} {b}");
            }
        }
    }
}

#[test]
fn whole_numbers_are_exact_or_an_error() {
    every_pair::<i8>();
    every_pair::<u8>();
    let a = Array::from(vec![i64::MIN, -1, 0, i64::MAX]);
    limit(a.sub(1));
    limit(a.neg());
    limit(a.abs());
    limit(a.floor_div(-1));
    limit(a.pow(2));
    assert_eq!(a.rem(-1).unwrap().to_vec(), [0; 4]);
    assert_eq!(a.wrapping_sub(1).unwrap().to_vec(), [i64::MAX, -2, -1, i64::MAX - 1]);
    assert_eq!(a.wrapping_mul(2).unwrap().to_vec(), [0, -2, 0, -2]);
    assert_eq!(a.sum().unwrap(), -2);
    limit(Array::from(vec![i64::MAX, 1]).sum());
    assert_eq!(Array::from(vec![i64::MAX, 1, -1]).sum().unwrap(), i64::MAX);
    limit(Array::from(vec![u64::MAX, 2]).product());
    assert!(Array::from(vec![0u8, 0]).neg().is_ok() && Array::from(vec![0u8, 1]).neg().is_err());
    assert_eq!(Array::from(vec![255u8; 1000]).sum().unwrap(), 255_000);
    assert_eq!(Array::from(vec![-128i8; 1000]).mean().unwrap(), -128.0);
}

#[test]
fn nan_and_signed_zeros() {
    let a = Array::from(vec![2.0, f64::NAN, -1.0, 0.0, -0.0]);
    assert!(a.min().unwrap().is_nan() && a.max().unwrap().is_nan() && a.sum().unwrap().is_nan());
    assert_eq!((a.argmin().unwrap(), a.argmax().unwrap()), (1, 1));
    let s = a.sort(0).unwrap().to_vec();
    assert_eq!(s[..4], [-1.0, 0.0, 0.0, 2.0]);
    assert!(s[4].is_nan() && !s[1].is_sign_negative() && s[2].is_sign_negative());
    assert_eq!(a.argsort(0).unwrap().to_vec(), [2, 3, 4, 0, 1]);
    assert_eq!(a.is_nan().unwrap().to_vec(), [false, true, false, false, false]);
    assert!(a != a.clone());
    let (values, counts) = Array::from(vec![f32::NAN, 1.0, f32::NAN]).unique().unwrap();
    assert!(values.len() == 2 && values.get(&[1]).unwrap().is_nan());
    assert_eq!(counts.to_vec(), [1, 2]);
    for (x, y) in [(f64::NAN, 1.0), (1.0, f64::NAN)] {
        let x = Array::scalar(x);
        assert!(x.minimum(y).unwrap().item().unwrap().is_nan() && x.maximum(y).unwrap().item().unwrap().is_nan());
    }
    let bits = |a: Array<f64>| a.iter().map(f64::to_bits).collect::<Vec<_>>();
    assert_eq!(bits(Array::from(vec![0.0, -0.0]).neg().unwrap()), bits(Array::from(vec![-0.0, 0.0])));
    // the values that Python gives
    let q = |a: f64, b: f64| Array::scalar(a).floor_div(b).unwrap().item().unwrap();
    assert_eq!((q(-1.0, f64::INFINITY), q(1.0, 0.1), q(-7.5, 2.0)), (-1.0, 9.0, -4.0));
    assert!(q(f64::INFINITY, 2.0).is_nan() && q(1.0, 0.0) == f64::INFINITY);
    let close = Array::from(vec![1.0, f64::INFINITY, f64::NAN, 1.0]);
    let to = Array::from(vec![1.0 + 1e-9, f64::INFINITY, f64::NAN, f64::INFINITY]);
    assert_eq!(close.close(&to, 1e-8, 0.0).unwrap().to_vec(), [true, true, false, false]);
}

/// A number of `T` into every type and back.
fn round_trip<T: Element>(one: T, d: DType) {
    let a = Array::from(vec![T::default(), one]);
    assert_eq!((a.dtype(), a.dtype().size()), (d, size_of::<T>()));
    macro_rules! through {
        ($($t:ty),*) => {$(
            let b = a.cast::<$t>().unwrap();
            assert_eq!(b, Array::from(vec![<$t>::default(), <$t>::one()]));
            assert_eq!((b.cast::<T>().unwrap(), b.cast_clamped::<T>().unwrap()), (a.clone(), a.clone()));
        )*};
    }
    through!(bool, i8, i16, i32, i64, u8, u16, u32, u64, f32, f64, Complex<f32>, Complex<f64>);
}

#[test]
fn every_type_becomes_every_other() {
    round_trip(true, DType::Bool);
    round_trip(1i8, DType::I8);
    round_trip(1i16, DType::I16);
    round_trip(1i32, DType::I32);
    round_trip(1i64, DType::I64);
    round_trip(1u8, DType::U8);
    round_trip(1u16, DType::U16);
    round_trip(1u32, DType::U32);
    round_trip(1u64, DType::U64);
    round_trip(1f32, DType::F32);
    round_trip(1f64, DType::F64);
    round_trip(Complex::new(1f32, 0.0), DType::C64);
    round_trip(Complex::new(1f64, 0.0), DType::C128);
    // the ends, exactly
    let two63 = 9_223_372_036_854_775_808.0;
    let f = |v: f64| Array::scalar(v);
    assert_eq!(f(-two63).cast::<i64>().unwrap().item(), Some(i64::MIN));
    assert!(f(two63).cast::<i64>().is_err() && f(f64::NAN).cast::<i32>().is_err() && f(-1.0).cast::<u8>().is_err());
    assert_eq!(f(-0.9).cast::<u8>().unwrap().item(), Some(0));
    assert_eq!(f(255.9).cast::<u8>().unwrap().item(), Some(255));
    assert!(f(256.0).cast::<u8>().is_err() && f(-129.0).cast::<i8>().is_err());
    assert_eq!(f(-128.5).cast::<i8>().unwrap().item(), Some(-128));
    assert_eq!(f(2.0 * two63).cast_clamped::<u64>().unwrap().item(), Some(u64::MAX));
    assert_eq!(f(f64::NAN).cast_clamped::<i16>().unwrap().item(), Some(0));
    assert!(Array::scalar(Complex::new(1.0, 2.0)).cast::<f64>().is_err());
    assert!(Array::scalar(u64::MAX).cast::<i64>().is_err());
}

#[test]
fn huge_shapes_are_errors_or_cost_nothing() {
    let big = usize::MAX;
    limit(Array::<f64>::zeros(&[big]));
    limit(Array::<u8>::zeros(&[big, big]));
    limit(Array::<f64>::zeros(&[1 << 59]));
    limit(Array::<u8>::zeros(&[1; 65]));
    limit(Array::arange(0i64, i64::MAX, 1));
    limit(Array::arange(0.0, 1e300, 1.0));
    limit(Array::linspace(0.0, 1.0, big));
    limit(Array::<f32>::eye(1 << 40));
    let one = Array::scalar(1u8);
    limit(one.broadcast_to(&[1 << 40, 1 << 40]));
    let wide = one.broadcast_to(&[1 << 50]).unwrap();
    assert_eq!((wide.len(), wide.get(&[(1 << 50) - 1])), (1 << 50, Some(1)));
    limit(wide.add(1));
    limit(wide.compact());
    limit(wide.clone().fill(2));
    assert_eq!(wide.slice(&[Slice::At(-1)]).unwrap().item(), Some(1));
    // nothing in it, however long the other axes are
    limit(Array::<u8>::zeros(&[0, big]));
    let big = isize::MAX as usize;
    let none = Array::<u8>::zeros(&[0, big, big]).unwrap();
    assert!(none.is_empty() && none.to_vec().is_empty() && none.sum().unwrap() == 0);
    let odd = Slice::Range { from: Some(5), to: None, step: isize::MIN };
    assert!(none.slice(&[Slice::All, Slice::At(-2), odd]).unwrap().is_empty());
    assert!(none.transpose().add(1).unwrap().is_empty() && none.flip(1).unwrap().is_empty());
    assert!(none.flatten().unwrap().is_empty() && none.take(&[1], 2).unwrap().is_empty());
    limit(none.sum_axis(0));
    assert!(none.sum_axis(1).is_ok() && none.sort(2).is_ok() && none.to_string().starts_with("[]"));
    assert!(none.reshape(&[-1, 0]).is_err() && none.reshape(&[isize::MIN]).is_err());
}

#[test]
fn sums_are_the_same_however_the_numbers_lie() {
    let a = Array::from_fn(&[7, 300, 5], |i| ((i[0] * 31 + i[1] * 17 + i[2]) as f64).sin() * 1e3).unwrap();
    // the same array with another layout in memory
    let b = a.permute(&[2, 0, 1]).unwrap().compact().unwrap().permute(&[1, 2, 0]).unwrap();
    assert!(b == a && b.as_slice().is_none());
    assert_eq!(a.sum().unwrap().to_bits(), b.sum().unwrap().to_bits());
    assert_eq!(a.var(1).unwrap().to_bits(), b.var(1).unwrap().to_bits());
    for axis in -3..3 {
        assert_eq!(a.sum_axis(axis).unwrap(), b.sum_axis(axis).unwrap());
        assert_eq!(a.std_axis(axis, 0).unwrap(), b.std_axis(axis, 0).unwrap());
        // and as the line taken by itself
        let first =
            a.slice(&(0..3).map(|k| if k == (axis + 3) % 3 { Slice::All } else { Slice::At(0) }).collect::<Vec<_>>());
        assert_eq!(a.sum_axis(axis).unwrap().iter().next(), Some(first.unwrap().sum().unwrap()));
    }
    // ten million times 0.1: one after the other is wrong in the ninth digit
    let s = Array::full(&[10_000_000], 0.1f64).unwrap().sum().unwrap();
    assert!((s - 1e6).abs() < 1e-8, "{s}");
    assert_eq!(Array::from(vec![1.0f32; 1 << 25]).sum().unwrap(), 33_554_432.0);
}

#[test]
fn complex_numbers() {
    let a = Array::complex(&Array::from(vec![3.0, 0.0]), Array::from(vec![4.0, -1.0])).unwrap();
    assert_eq!(a.magnitude().unwrap().to_vec(), [5.0, 1.0]);
    assert_eq!(a.mul(a.conj().unwrap()).unwrap().re().unwrap().to_vec(), [25.0, 1.0]);
    assert_eq!(a.div(&a).unwrap(), Array::ones(&[2]).unwrap());
    assert_eq!(a.sum().unwrap(), Complex::new(3.0, 3.0));
    assert_eq!(a.to_string(), "[ 3.0+4.0i 0.0-1.0i]".replace("[ ", "["));
    // near the end of the range, where the plain formula overflows
    let big = Complex::new(1e300, 1e300);
    assert_eq!(big / big, Complex::new(1.0, 0.0));
    let r = Complex::new(-4.0, 0.0).sqrt();
    assert_eq!((r, Complex::new(-4.0, -0.0).sqrt()), (Complex::new(0.0, 2.0), Complex::new(0.0, -2.0)));
    let z = Complex::new(0.3, -1.2);
    assert!((z.ln().exp() - z).abs() < 1e-15 && (z.sqrt() * z.sqrt() - z).abs() < 1e-15);
}

/// What the random programs leave out, against what NumPy gives.
#[test]
fn the_rest_is_as_in_numpy() {
    let a = Array::arange(0i64, 6, 1).unwrap().reshape(&[2, 3]).unwrap();
    assert_eq!(a.diagonal(0).unwrap().to_vec(), [0, 4]);
    assert_eq!(a.diagonal(1).unwrap().to_vec(), [1, 5]);
    assert_eq!(a.diagonal(-1).unwrap().to_vec(), [3]);
    assert!(a.diagonal(isize::MAX).unwrap().is_empty() && a.diagonal(isize::MIN).unwrap().is_empty());
    assert_eq!(a.swap_axes(0, -1).unwrap(), a.transpose());
    let s = Array::stack(&[&a, &a], -1).unwrap();
    assert_eq!((s.shape(), s.slice(&[Slice::Rest, Slice::At(1)]).unwrap()), (&[2, 3, 2][..], a.clone()));
    let one = a.insert_axis(0).unwrap().insert_axis(-1).unwrap();
    assert_eq!((one.shape(), one.squeeze()), (&[1, 2, 3, 1][..], a.clone()));
    assert_eq!(one.remove_axis(0).unwrap().remove_axis(-1).unwrap(), a);
    assert!(one.remove_axis(1).is_err() && a.insert_axis(3).is_err() && Array::<u8>::concat(&[], 0).is_err());
    assert_eq!(Array::<i64>::eye(2).unwrap().to_vec(), [1, 0, 0, 1]);
    assert_eq!(a.running_product(1).unwrap().to_vec(), [0, 0, 0, 3, 12, 60]);
    assert_eq!(a.product_axis(0).unwrap().to_vec(), [0, 4, 10]);
    assert_eq!(a.product().unwrap(), 0);
    assert_eq!(a.clip(1, 4).unwrap().to_vec(), [1, 1, 2, 3, 4, 4]);
    assert_eq!(a.argmin_axis(0).unwrap().to_vec(), [0; 3]);
    assert_eq!(a.mean_axis(1).unwrap().to_vec(), [1.0, 4.0]);
    assert_eq!(a.greater(2).unwrap().count_true_axis(0).unwrap().to_vec(), [1, 1, 1]);
    assert_eq!(Array::arange(5, 0, -2).unwrap().to_vec(), [5, 3, 1]);
    assert_eq!(Array::arange(0u8, 255, 100).unwrap().to_vec(), [0, 100, 200]);
    assert_eq!(Array::arange(0.0, 1.0, 0.25).unwrap().to_vec(), [0.0, 0.25, 0.5, 0.75]);
    assert!(Array::arange(0, 5, 0).is_err() && Array::arange(0.0, f64::NAN, 1.0).is_err());
    assert!(Array::arange(3, 1, 1).unwrap().is_empty() && Array::arange(3.0, 1.0, 1.0).unwrap().is_empty());
    let far = Array::linspace(-f64::MAX, f64::MAX, 3).unwrap();
    assert_eq!(far.to_vec(), [-f64::MAX, 0.0, f64::MAX]);
    assert_eq!(Array::linspace(2.0, 3.0, 1).unwrap().to_vec(), [2.0]);
    let bits = Array::from(vec![12u8, 10]);
    let six = Array::from(vec![10u8, 6]);
    assert_eq!(bits.and(&six).unwrap().to_vec(), [8, 2]);
    assert_eq!(bits.or(&six).unwrap().to_vec(), [14, 14]);
    assert_eq!(bits.xor(&six).unwrap().to_vec(), [6, 12]);
    assert_eq!(bits.not().unwrap().to_vec(), [243, 245]);
    assert_eq!(Array::from(vec![0.5, 1.5, -2.5]).round().unwrap().to_vec(), [0.0, 2.0, -2.0]);
    assert!(!bits.equal(&six).unwrap().any() && bits.not_equal(&six).unwrap().all());
    assert_eq!(Array::from(vec![1.0]).var(1).unwrap().to_bits() & f64::NAN.to_bits(), f64::NAN.to_bits());
    assert!(Array::<f64>::from(vec![]).mean().is_err() && Array::<f64>::from(vec![]).max().is_err());
    let list = Array::from(vec![1, 2, 2, 4]);
    let find = Array::from(vec![0, 2, 5]);
    assert_eq!(list.search_sorted(&find, false).unwrap().to_vec(), [0, 1, 4]);
    assert_eq!(list.search_sorted(&find, true).unwrap().to_vec(), [0, 3, 4]);
    // a change to one never shows in the other
    let mut b = a.slice(&[Slice::At(0)]).unwrap();
    b.fill(9).unwrap();
    b.set(&[1], 8).unwrap();
    assert_eq!((a.sum().unwrap(), b.to_vec()), (15, vec![9, 8, 9]));
}

#[test]
fn text() {
    let a = Array::arange(0, 24, 1).unwrap().reshape(&[2, 3, 4]).unwrap();
    let want =
        "[[[ 0  1  2  3]\n  [ 4  5  6  7]\n  [ 8  9 10 11]]\n\n [[12 13 14 15]\n  [16 17 18 19]\n  [20 21 22 23]]]";
    assert_eq!(a.to_string(), want);
    let long = Array::arange(0, 2000, 1).unwrap();
    assert_eq!(long.to_string(), "[   0    1    2 ... 1997 1998 1999]");
    assert_eq!(Array::from(vec![1e300, 0.1]).to_string(), "[1e300   0.1]");
    assert_eq!(Array::scalar(true).to_string(), "true");
    let table = Array::<u8>::zeros(&[1001, 7]).unwrap().to_string();
    assert_eq!(table, format!("[{r}\n {r}\n {r}\n ...\n {r}\n {r}\n {r}]", r = "[0 0 0 ... 0 0 0]"));
    let shape = [vec![2; 9], vec![40]].concat();
    assert!(Array::<u8>::zeros(&shape).unwrap().to_string().len() < 20_000);
}

fn seconds<R>(what: &str, mut f: impl FnMut() -> R) {
    let best = (0..5).map(|_| {
        let t = std::time::Instant::now();
        std::hint::black_box(f());
        t.elapsed().as_secs_f64() * 1e3
    });
    println!("{what:24} {:8.2} ms", best.fold(f64::MAX, f64::min));
}

/// How long it all takes: `cargo test --release --test num_array -- --ignored --nocapture`.
#[test]
#[ignore = "a bench"]
fn bench() {
    let n = 1000;
    let a = Array::from_fn(&[n, n], |i| (i[0] * 7 + i[1]) as f64).unwrap();
    let row = Array::linspace(0.0, 1.0, n).unwrap();
    let t = a.transpose();
    let w = a.cast::<i32>().unwrap();
    let small = w.rem(1000).unwrap();
    println!("a million elements, f64 unless it says otherwise");
    seconds("a + b", || a.add(&a).unwrap());
    seconds("a + b, transposed", || a.add(&t).unwrap());
    seconds("a + row", || a.add(&row).unwrap());
    seconds("a + b, i32, checked", || w.add(&w).unwrap());
    seconds("a * b, i32, checked", || small.mul(&small).unwrap());
    seconds("a + b, i32, wrapping", || w.wrapping_add(&w).unwrap());
    seconds("sin", || a.sin().unwrap());
    seconds("sum", || a.sum().unwrap());
    seconds("sum, i32", || w.sum().unwrap());
    seconds("sum, transposed", || t.sum().unwrap());
    seconds("sum over axis 0", || a.sum_axis(0).unwrap());
    seconds("sum over axis 1", || a.sum_axis(1).unwrap());
    seconds("max over axis 0", || a.max_axis(0).unwrap());
    seconds("sort axis 0", || a.sin().unwrap().sort(0).unwrap());
    seconds("transpose, copied", || t.compact().unwrap());
}

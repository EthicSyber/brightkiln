//! `num::fft`: every length up to 2,048 and large primes against the definition, known answers, sizes that are wrong, and any small array
//! (`tests/support/fft_checks.rs`).

use brightkiln::num::fft::{self, Method, Mode};
use brightkiln::num::{Array, Complex, Element, NumError};
use brightkiln::rng::Rng;
use brightkiln::ErrorKind;
use proptest::prelude::*;

#[path = "support/fft_checks.rs"]
mod checks;

type C = Complex<f64>;

fn random(r: &mut Rng, shape: &[usize]) -> Array<f64> {
    Array::from_fn(shape, |_| f64::from(r.range(-1.0, 1.0)) + f64::from(r.next_f32()) * 1e-8).unwrap()
}

fn complex(r: &mut Rng, shape: &[usize]) -> Array<C> {
    Array::complex(&random(r, shape), random(r, shape)).unwrap()
}

fn length(a: &Array<C>) -> f64 {
    a.iter().map(|x| x.re * x.re + x.im * x.im).sum::<f64>().sqrt()
}

/// Lines of every length: a few results of each against the sum that defines them, all of them by going back, and those of real numbers against these.
#[test]
fn every_length_up_to_2048_and_some_large_ones() -> Result<(), NumError> {
    let mut r = Rng::new(1);
    let large = [2053, 4096, 4099, 6561, 10_007, 15_625, 16_384, 30_030, 65_536, 65_537, 99_991, 100_000, 131_071];
    for n in (1..=2048).chain(large) {
        let z = complex(&mut r, &[n]);
        let y = fft::fft(&z, None, 0)?;
        let size = length(&y);
        let by = (2.0 + (n as f64).log2()) * 2e-16;
        let (back, same) = (fft::ifft(&y, None, 0)?, length(&z));
        let apart = length(&back.sub(&z)?);
        assert!(apart <= by * same, "{n}: {apart:e} apart after going back, of {same}");
        for k in [0, 1, n / 2, n - 1, r.next_u32() as usize % n] {
            let k = k % n;
            let sum = z.iter().enumerate().fold(C::default(), |s, (j, x)| s + x * checks::turn(j * k, n));
            let d = (y.get(&[k]).unwrap() - sum).abs();
            // (the plain sum is the less exact of the two)
            assert!(d <= by * size + 4e-16 * same * (n as f64).sqrt(), "{n}: result {k} is {d:e} off");
        }
        let x = z.re()?;
        let (half, whole) = (fft::rfft(&x, None, 0)?, fft::fft(&Array::complex(&x, 0.0)?, None, 0)?);
        let whole = whole.slice(&[(0..n as isize / 2 + 1).into()])?;
        checks::near("rfft", &half, &whole, by * size);
        checks::near("irfft", &fft::irfft(&half, Some(n), 0)?, &x, by * same);
    }
    Ok(())
}

#[test]
fn known_answers() -> Result<(), NumError> {
    // one number among zeros has the same strength everywhere; the same number everywhere, a strength at 0 only
    for n in [1, 2, 3, 4, 5, 8, 12, 17, 64, 67, 100] {
        let mut x = Array::<f64>::zeros(&[n])?;
        x.set(&[0], 2.0)?;
        assert!(fft::fft(&x, None, 0)?.iter().all(|y| y == C::new(2.0, 0.0)) || n == 67, "{n}");
        let y = fft::fft(&Array::full(&[n], 1.0)?, None, 0)?;
        checks::near("ones", &y, &x.mul(n as f64 / 2.0)?, 1e-14 * n as f64);
    }
    // zeros at the end, and numbers left out
    let x = Array::from(vec![1.0, 2.0, 3.0]);
    assert_eq!(fft::fft(&x, Some(5), 0)?, fft::fft(&Array::from(vec![1.0, 2.0, 3.0, 0.0, 0.0]), None, 0)?);
    assert_eq!(fft::fft(&x, Some(2), 0)?.to_vec(), [C::new(3.0, 0.0), C::new(-1.0, 0.0)]);
    assert_eq!(fft::irfft(&Array::from(vec![3.0, -1.0]), None, 0)?.to_vec(), [1.0, 2.0]);
    // `f32` stays `f32`
    let y: Array<Complex<f32>> = fft::rfft(&Array::from(vec![1f32, 2.0]), None, 0)?;
    assert_eq!(y.to_vec(), [Complex::new(3.0, 0.0), Complex::new(-1.0, 0.0)]);
    // frequencies
    assert_eq!(fft::fftfreq(4, 0.5)?.to_vec(), [0.0, 0.5, -1.0, -0.5]);
    assert_eq!(fft::rfftfreq(5, 1.0)?.to_vec(), [0.0, 0.2, 0.4]);
    assert_eq!(fft::fftshift(&Array::from(vec![0, 1, 2, -2, -1]), None)?.to_vec(), [-2, -1, 0, 1, 2]);
    assert_eq!([0, 1, 7, 9, 16, 17, 1000, 1025].map(fft::fast_length), [1, 1, 8, 12, 16, 20, 1000, 1080]);
    Ok(())
}

/// Numbers at the ends of the range: nothing goes over or under on the way.
#[test]
fn the_largest_and_smallest_numbers() -> Result<(), NumError> {
    let mut r = Rng::new(3);
    for n in [6, 16, 67, 100, 101] {
        let z = complex(&mut r, &[n]);
        let y = fft::fft(&z, None, 0)?;
        for e in [1010, -1000] {
            // (in two steps, as the power itself is out of range)
            let by = |a: &Array<C>, e: i32| {
                a.map(|x| {
                    C::new(x.re * 2f64.powi(e / 2) * 2f64.powi(e / 2), x.im * 2f64.powi(e / 2) * 2f64.powi(e / 2))
                })
            };
            let far = by(&fft::fft(&by(&z, e)?, None, 0)?, -e)?;
            checks::near("far out", &far, &y, 1e-14 * length(&y));
        }
    }
    let huge = Array::from(vec![1e300, 2e300]);
    let one = Array::from(vec![1e-300, 1e-300, 0.0]);
    for method in [Method::Direct, Method::Fft] {
        let c = fft::convolve_with(&huge, &one, Mode::Full, method)?;
        assert!(c.close(Array::from(vec![1.0, 3.0, 2.0, 0.0]), 0.0, 1e-14)?.all(), "{c}");
    }
    let c = fft::convolve_with(&huge, &huge, Mode::Full, Method::Fft)?;
    assert!(c.iter().all(|x| x == f64::INFINITY), "{c}");
    Ok(())
}

#[test]
fn several_dimensions() {
    let mut r = Rng::new(4);
    for shape in [&[1, 1][..], &[5, 1], &[17, 40], &[40, 17], &[3, 4, 5], &[2, 3, 1, 7], &[33, 2, 9]] {
        let z = complex(&mut r, shape);
        checks::several(&z, f64::EPSILON);
        for (axis, &n) in shape.iter().enumerate() {
            checks::check(&z, n, axis, f64::EPSILON);
            checks::check(&z.transpose().re().unwrap(), 6, axis, f64::EPSILON);
        }
    }
    // chosen axes and lengths
    let z = complex(&mut r, &[4, 5, 6]);
    let both = fft::fftn(&z, Some(&[7, 3]), Some(&[2, 0])).unwrap();
    let one = fft::fft(&fft::fft(&z, Some(3), 0).unwrap(), Some(7), 2).unwrap();
    checks::near("two axes", &both, &one, 1e-13);
    assert_eq!(fft::rfftn(&z.re().unwrap(), Some(&[8]), None).unwrap().shape(), [4, 5, 5]);
    assert_eq!(fft::irfftn(&z, None, None).unwrap().shape(), [4, 5, 10]);
    assert_eq!(fft::fftn(&Array::<f64>::zeros(&[0, 3]).unwrap(), None, Some(&[1])).unwrap().shape(), [0, 3]);
}

#[test]
fn convolutions_of_every_kind() -> Result<(), NumError> {
    let mut r = Rng::new(5);
    for (a, b) in [(1, 1), (5, 5), (3, 90), (400, 7), (1000, 900), (1500, 2100)] {
        checks::convolutions(&random(&mut r, &[a]), &random(&mut r, &[b]), f64::EPSILON);
        checks::convolutions(&complex(&mut r, &[a]), &complex(&mut r, &[b]), f64::EPSILON);
        let whole = |a: Array<f64>| a.map(|x| (x * 30_000.0) as i64);
        checks::convolutions(&whole(random(&mut r, &[a]))?, &whole(random(&mut r, &[b]))?, 0.0);
    }
    checks::convolutions(&random(&mut r, &[20, 30]), &random(&mut r, &[25, 4]), f64::EPSILON);
    checks::convolutions(&random(&mut r, &[6, 7, 8]), &random(&mut r, &[3, 3, 3]), f64::EPSILON);
    checks::convolutions(&Array::scalar(3), &Array::scalar(-5), 0.0);
    // whole numbers stay exact as far as they go, whichever way is quicker
    let n = 3000;
    let a = Array::from_fn(&[n], |_| i64::from(r.next_u32()) << 20)?;
    let one = Array::from_fn(&[n], |i| i64::from(i[0] % 2 == 0))?;
    let c = fft::convolve(&a, &one, Mode::Full)?;
    assert_eq!(c.get(&[n - 1]), Some(a.iter().skip(1).step_by(2).sum()));
    assert_eq!(fft::convolve_with(&a, &one, Mode::Full, Method::Fft).unwrap_err().kind, ErrorKind::Limit);
    // small types: sums that go over and come back are fine, results that do not fit are not
    let c = fft::convolve(&Array::from(vec![100i8, 100, -100]), &Array::from(vec![1i8, 1, 1]), Mode::Valid)?;
    assert_eq!(c.to_vec(), [100]);
    assert!(fft::convolve(&Array::from(vec![100u8, 200]), &Array::from(vec![1u8, 1]), Mode::Full).is_err());
    // one NaN spoils only what it is part of
    let mut x = random(&mut r, &[3000]);
    x.set(&[1000], f64::NAN)?;
    let c = fft::convolve(&x, &random(&mut r, &[500]), Mode::Full)?;
    assert_eq!(c.is_nan()?.count_true(), 500);
    Ok(())
}

#[test]
fn sizes_that_are_wrong() -> Result<(), NumError> {
    let x = Array::from(vec![1.0, 2.0, 3.0]);
    let none = Array::<f64>::zeros(&[0])?;
    assert!(fft::fft(&x, Some(0), 0).is_err() && fft::fft(&none, None, 0).is_err());
    assert_eq!(fft::fft(&none, Some(2), 0)?.to_vec(), [C::default(); 2]);
    assert!(fft::fft(&x, None, 1).is_err() && fft::fft(&x, None, -2).is_err());
    assert!(fft::fft(&Array::scalar(1.0), None, 0).is_err() && fft::fftn(&Array::scalar(1.0), None, None).is_err());
    assert!(fft::irfft(&Array::from(vec![1.0]), None, 0).is_err());
    assert_eq!(fft::irfft(&Array::from(vec![1.0]), Some(1), 0)?.to_vec(), [1.0]);
    assert!(fft::fftn(&x, None, Some(&[0, -1])).is_err() && fft::fftn(&x, Some(&[1, 2]), None).is_err());
    assert!(fft::fftn(&x, Some(&[1, 2]), Some(&[0])).is_err() && fft::fftn(&x, None, Some(&[])).is_err());
    for n in [usize::MAX, usize::MAX / 2, 1 << 60, isize::MAX as usize, (1 << 61) - 1, 1 << 57, (1 << 57) - 1] {
        assert_eq!(fft::fft(&x, Some(n), 0).unwrap_err().kind, ErrorKind::Limit, "{n}");
        assert_eq!(fft::rfft(&x, Some(n), 0).unwrap_err().kind, ErrorKind::Limit, "{n}");
        assert_eq!(fft::irfft(&x, Some(n), 0).unwrap_err().kind, ErrorKind::Limit, "{n}");
        assert!(fft::fftfreq(n, 1.0).is_err());
        fft::fast_length(n);
    }
    assert!(fft::fftfreq(0, 1.0).is_err() && fft::fftfreq(3, 0.0).is_err() && fft::rfftfreq(3, f64::NAN).is_err());
    assert!(
        fft::convolve(&x, &none, Mode::Full).is_err() && fft::convolve(&x, &Array::scalar(1.0), Mode::Full).is_err()
    );
    let huge = Array::scalar(1.0).broadcast_to(&[1 << 59])?;
    assert!(fft::convolve(&huge, &x, Mode::Full).is_err());
    let huge = Array::scalar(1.0).broadcast_to(&[1 << 57])?;
    for method in [Method::Auto, Method::Direct, Method::Fft] {
        assert!(fft::convolve_with(&huge, &x, Mode::Same, method).is_err());
    }
    // NaN and infinities go through
    assert!(fft::fft(&Array::from(vec![1.0, f64::NAN, 2.0]), None, 0)?.iter().all(|y| y.re.is_nan()));
    fft::rfft(&Array::from(vec![f64::INFINITY; 134]), None, 0)?;
    Ok(())
}

/// One checksum for each part: whatever the processor and the number of its cores.
#[test]
fn the_same_bits_on_every_system() -> Result<(), NumError> {
    fn mix<T: Element>(sum: &mut u64, a: &Array<T>, parts: impl Fn(T) -> [f64; 2]) {
        // (0.0 and -0.0 as one)
        for x in a.iter().flat_map(parts) {
            *sum = (*sum ^ (x + 0.0).to_bits()).wrapping_mul(0x0100_0000_01B3).rotate_left(23);
        }
    }
    let (both, one) = (|x: C| [x.re, x.im], |x: f64| [x, 0.0]);
    let mut r = Rng::new(39);
    let mut sums = [0u64; 4];
    for shape in [&[1024][..], &[1000], &[4093], &[2310], &[59 * 53], &[70_000], &[120, 77], &[8, 9, 10]] {
        let z = complex(&mut r, shape);
        let x = random(&mut r, shape);
        let [full, back, real, convolved] = &mut sums;
        mix(full, &fft::fftn(&z, None, None)?, both);
        mix(back, &fft::ifftn(&z, None, None)?, both);
        let half = fft::rfftn(&x, None, None)?;
        mix(real, &half, both);
        mix(real, &fft::irfftn(&half, Some(shape), None)?, one);
        for method in [Method::Auto, Method::Fft] {
            let small: Vec<usize> = shape.iter().map(|n| n.div_ceil(50)).collect();
            mix(convolved, &fft::convolve_with(&x, &random(&mut r, &small), Mode::Same, method)?, one);
            mix(convolved, &fft::convolve_with(&z, &complex(&mut r, &small), Mode::Full, method)?, both);
        }
    }
    // transforms, the way back, those of real numbers, convolutions
    let want = [0xFD47_2B2C_BDE8_C6A2, 0xDD46_AE60_5012_49ED, 0x06E6_2043_AE7F_8B32, 0x9073_FDC6_9F93_F8F2];
    assert_eq!(sums, want, "{}", sums.map(|s| format!("{s:#018X}")).join(", "));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn any_small_array(bytes in prop::collection::vec(any::<u8>(), 4..300)) {
        checks::run(&bytes);
    }
}

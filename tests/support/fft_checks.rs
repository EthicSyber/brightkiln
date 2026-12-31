//! Checks of `num::fft` on any array: against the definitions, summed up one by one, and against each other. `tests/num_fft.rs` and the fuzz
//! target `num_fft` share it.

use brightkiln::num::fft::{self, Method, Mode};
use brightkiln::num::linalg::Linear;
use brightkiln::num::{math, Array, Complex, Element, Number, Slice};

type C = Complex<f64>;

/// `exp(-2 pi i k / n)`
pub fn turn(k: usize, n: usize) -> C {
    let x = 2.0 * (k % n) as f64 / n as f64;
    C::new(math::cos_pi(x), -math::sin_pi(x))
}

fn wide<T: Element>(a: &Array<T>) -> Array<C> {
    a.cast().unwrap()
}

fn length(a: &Array<C>) -> f64 {
    a.iter().map(|x| x.re * x.re + x.im * x.im).sum::<f64>().sqrt()
}

pub fn near<A: Element, B: Element>(what: &str, a: &Array<A>, b: &Array<B>, by: f64) {
    assert_eq!(a.shape(), b.shape(), "{what}");
    let d = length(&wide(a).sub(wide(b)).unwrap());
    assert!(d <= by, "{what}: {d:e} apart, not {by:e}, for\n{a}\n{b}");
}

/// The transform as it is defined, along one axis.
fn slow(a: &Array<C>, n: usize, axis: usize, back: bool) -> Array<C> {
    let mut shape = a.shape().to_vec();
    shape[axis] = n;
    Array::from_fn(&shape, |at| {
        let mut from = at.to_vec();
        let sum = (0..n).fold(C::default(), |s, j| {
            from[axis] = j;
            let w = turn((j * at[axis]) % n, n);
            s + a.get(&from).unwrap_or_default() * if back { w.conj() } else { w }
        });
        if back {
            C::new(sum.re / n as f64, sum.im / n as f64)
        } else {
            sum
        }
    })
    .unwrap()
}

/// All there is on one array of finite numbers, along one axis with `n` numbers of it. `eps` is the precision of its type.
pub fn check<T: Linear>(a: &Array<T>, n: usize, axis: usize, eps: f64) {
    let (w, k) = (wide(a), axis as isize);
    let grown = (4.0 + (n as f64).log2()) * eps;
    let long = (n as f64).sqrt();
    let y = fft::fft(a, Some(n), k).unwrap();
    let want = slow(&w, n, axis, false);
    let size = length(&want) + f64::MIN_POSITIVE;
    near("fft", &y, &want, grown * size);
    near("ifft", &fft::ifft(a, Some(n), k).unwrap(), &slow(&w, n, axis, true), grown * size / n as f64);
    // there and back
    let mut same = Array::<C>::zeros(want.shape()).unwrap();
    let kept: Vec<Slice> =
        (0..a.ndim()).map(|i| if i == axis { (0..n.min(a.shape()[i]) as isize).into() } else { Slice::All }).collect();
    same.assign(&kept, w.slice(&kept).unwrap()).unwrap();
    near("and back", &fft::ifft(&y, None, k).unwrap(), &same, 2.0 * grown * size / long);
    // the real part alone
    let x = w.re().unwrap();
    let half = fft::rfft(&x, Some(n), k).unwrap();
    let whole = fft::fft(&x, Some(n), k).unwrap();
    let mut first = vec![Slice::All; a.ndim()];
    first[axis] = (0..(n / 2 + 1) as isize).into();
    assert!(half == whole.slice(&first).unwrap(), "rfft is not the first half of fft for\n{x}");
    near("fft of real numbers", &whole, &slow(&wide(&x), n, axis, false), grown * size);
    near("irfft", &fft::irfft(&half, Some(n), k).unwrap(), &same.re().unwrap(), 2.0 * grown * size / long);
}

/// Several axes at once are the same as one after the other.
pub fn several<T: Linear>(a: &Array<T>, eps: f64) {
    let w = wide(a);
    let want = (0..a.ndim()).fold(w.clone(), |x, k| slow(&x, a.shape()[k], k, false));
    let grown = (4.0 * a.ndim() as f64 + (a.len() as f64).log2()) * eps * (length(&want) + f64::MIN_POSITIVE);
    let y = fft::fftn(a, None, None).unwrap();
    near("fftn", &y, &want, grown);
    let long = (a.len() as f64).sqrt();
    near("ifftn", &fft::ifftn(&y, None, None).unwrap(), &w, 2.0 * grown / long);
    let x = w.re().unwrap();
    let half = fft::rfftn(&x, None, None).unwrap();
    near("irfftn", &fft::irfftn(&half, Some(a.shape()), None).unwrap(), &x, 2.0 * grown / long);
    assert!(fft::ifftshift(&fft::fftshift(a, None).unwrap(), None).unwrap() == *a);
}

/// A convolution as it is defined; `None` if a whole number does not fit.
fn summed<T: Number>(a: &Array<T>, b: &Array<T>) -> Option<Array<T>> {
    let shape: Vec<usize> = a.shape().iter().zip(b.shape()).map(|(a, b)| a + b - 1).collect();
    let (one, two) = (a.cast::<C>().unwrap(), b.cast::<C>().unwrap());
    let sums = Array::from_fn(&shape, |at| {
        let mut sum = C::default();
        let mut j = vec![0; at.len()];
        for x in one.iter() {
            let rest: Option<Vec<usize>> = at.iter().zip(&j).map(|(a, j)| a.checked_sub(*j)).collect();
            if let Some(y) = rest.and_then(|r| two.get(&r)) {
                sum = sum + x * y;
            }
            for k in (0..j.len()).rev() {
                j[k] += 1;
                if j[k] < a.shape()[k] {
                    break;
                }
                j[k] = 0;
            }
        }
        sum
    });
    sums.unwrap().cast().ok()
}

/// Convolutions of two arrays in every way. `eps` is the precision of their type, and 0 for whole numbers (small enough for `f64`).
pub fn convolutions<T: Number + Element>(a: &Array<T>, b: &Array<T>, eps: f64) {
    let want = summed(a, b);
    let by = (6.0 + (a.len() as f64 + b.len() as f64).log2()) * eps * 2.0;
    let by = by * (length(&wide(a)) * length(&wide(b)) * ((a.len() + b.len()) as f64).sqrt() + f64::MIN_POSITIVE);
    for method in [Method::Auto, Method::Direct, Method::Fft] {
        let got = fft::convolve_with(a, b, Mode::Full, method);
        let Some(want) = &want else {
            assert!(got.is_err(), "{method:?} gives a result that does not fit for\n{a}\n{b}");
            continue;
        };
        let got = got.unwrap();
        near(&format!("{method:?}"), &got, want, by);
        // the parts of it, and correlation
        let middle: Vec<Slice> = (a.shape().iter().zip(b.shape()))
            .map(|(&a, &b)| (((b - 1) / 2) as isize..((b - 1) / 2 + a) as isize).into())
            .collect();
        assert!(fft::convolve_with(a, b, Mode::Same, method).unwrap() == got.slice(&middle).unwrap());
        let mut turned = b.clone();
        for k in 0..b.ndim() {
            turned = turned.flip(k as isize).unwrap();
        }
        let turned: Array<T> = turned.cast::<C>().unwrap().conj().unwrap().cast().unwrap();
        assert!(fft::correlate_with(a, &turned, Mode::Full, method).unwrap() == got);
        let fits = |x: &[usize], y: &[usize]| x.iter().zip(y).all(|(x, y)| x >= y);
        let (sa, sb) = (a.shape(), b.shape());
        let valid = fft::convolve_with(a, b, Mode::Valid, method);
        if fits(sa, sb) || fits(sb, sa) {
            let inner: Vec<Slice> =
                (sa.iter().zip(sb)).map(|(&a, &b)| (a.min(b) as isize - 1..a.max(b) as isize).into()).collect();
            assert!(valid.unwrap() == got.slice(&inner).unwrap());
        } else {
            assert!(valid.is_err());
        }
    }
}

/// An array of up to three dimensions made from bytes, with what to do to it.
pub fn run(bytes: &[u8]) {
    let mut bytes = bytes.iter().copied();
    let mut next = || bytes.next().unwrap_or(0) as usize;
    let kind = next();
    let dims = 1 + next() % 3;
    let longest = [0, 200, 14, 6][dims];
    let shape: Vec<usize> = (0..dims).map(|_| 1 + next() % longest).collect();
    let other: Vec<usize> = (0..dims).map(|_| 1 + next() % longest.min(40)).collect();
    let axis = next() % dims;
    let n = if next().is_multiple_of(2) { shape[axis] } else { 1 + next() % 260 };
    let scale = [1.0, 1.0, 1e-3, 1e30][next() % 4];
    let (seed, some) = (next(), next().is_multiple_of(4));
    let mut place = seed;
    let mut value = || {
        // (after the last byte, numbers that follow from the place)
        place = place.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        let v = (place >> 40) as u8 as f64 + bytes.next().unwrap_or(0) as f64;
        if some && !(v as usize).is_multiple_of(8) {
            0.0
        } else {
            v - 255.0
        }
    };
    let mut make = |shape: &[usize], k: f64| Array::from_fn(shape, |_| C::new(value() * k, value() * k)).unwrap();
    let (a, b) = (make(&shape, scale), make(&other, 1.0));
    let (re, im) = (a.re().unwrap(), b.re().unwrap());
    match kind % 8 {
        0 => check(&a, n, axis, f64::EPSILON),
        1 => check(&re, n, axis, f64::EPSILON),
        2 => check(&re.cast::<f32>().unwrap(), n, axis, f64::from(f32::EPSILON)),
        3 => several(&a, f64::EPSILON),
        4 => convolutions(&a, &b, f64::EPSILON),
        5 => convolutions(&re.cast::<f32>().unwrap(), &im.cast().unwrap(), f64::from(f32::EPSILON)),
        6 => convolutions(&re.cast_clamped::<i16>().unwrap(), &im.cast().unwrap(), 0.0),
        _ => convolutions(&re.cast_clamped::<i32>().unwrap(), &im.cast().unwrap(), 0.0),
    }
}

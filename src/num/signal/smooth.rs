//! Smoothing by polynomials through a few neighbours (Savitzky and Golay's).

use super::super::array::room;
use super::super::fft::{convolve, Mode};
use super::super::{Array, NumError, Real};
use super::each_line;

/// Smooths a signal: each number is that of the polynomial of a degree that comes nearest to the `window` numbers around it (Savitzky and Golay's way). Unlike a mean over neighbours it keeps the height and the width of peaks.
///
/// The window is an odd number, and larger than the degree; 2 or 3 is a good degree. At the ends it is the polynomial of the first and the last whole window.
///
/// ```
/// use brightkiln::num::{signal::smooth, Array};
/// // a parabola stays as it is
/// let x = Array::from((0..9).map(|i| f64::from(i * i)).collect::<Vec<_>>());
/// assert!(smooth(&x, 5, 2)?.iter().zip(x.iter()).all(|(a, b)| (a - b).abs() < 1e-13));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn smooth<T: Real>(x: &Array<T>, window: usize, degree: usize) -> Result<Array<f64>, NumError> {
    smooth_derivative(x, window, degree, 0, 1.0)
}

/// The slope of a noisy signal, or with `derivative` 2 how much it bends, and so on: that of the polynomials of [`smooth`]. `spacing` is how far apart the numbers are (`savgol_filter` in SciPy).
///
/// ```
/// use brightkiln::num::{signal::smooth_derivative, Array};
/// let x = Array::from((0..9).map(|i| f64::from(i * i)).collect::<Vec<_>>());
/// let slope = smooth_derivative(&x, 5, 2, 1, 1.0)?;
/// assert!(slope.iter().enumerate().all(|(i, s)| (s - 2.0 * i as f64).abs() < 1e-12));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn smooth_derivative<T: Real>(
    x: &Array<T>,
    window: usize,
    degree: usize,
    derivative: usize,
    spacing: f64,
) -> Result<Array<f64>, NumError> {
    if window.is_multiple_of(2) || degree >= window || degree > 50 {
        return Err(NumError::invalid(format!("smoothing by polynomials of degree {degree} over {window} numbers: that has to be an odd number above the degree, which is at most 50")));
    }
    if spacing == 0.0 || !spacing.is_finite() {
        return Err(NumError::invalid(format!("numbers that are {spacing} apart")));
    }
    let half = window / 2;
    if x.shape().last().is_some_and(|n| *n > 0 && *n < window) {
        return Err(NumError::invalid(format!(
            "a signal of {} numbers is shorter than the window of {window}",
            x.shape()[x.ndim() - 1]
        )));
    }
    if x.is_empty() {
        return each_line(x, |_| Ok(()));
    }
    let basis = Basis::new(window, degree)?;
    // how much each polynomial counts at a place, back from places between -1 and 1
    let at = |i: usize| -> Result<Vec<f64>, NumError> {
        let mut d = basis.at(i, derivative);
        (0..derivative).for_each(|_| d.iter_mut().for_each(|d| *d = *d / basis.half / spacing));
        if d.iter().any(|d| !d.is_finite()) {
            return Err(NumError::invalid(format!("derivative {derivative} of numbers that are {spacing} apart")));
        }
        Ok(d)
    };
    let mut weights = room(window)?;
    weights.resize(window, 0.0);
    for (d, p) in at(half)?.iter().zip(&basis.all) {
        weights.iter_mut().zip(p).for_each(|(w, p)| *w += d * p);
    }
    let edges = (0..half).chain(half + 1..window).map(at).collect::<Result<Vec<_>, _>>()?;
    let sum = |w: &[f64], v: &[f64]| w.iter().zip(v).map(|(w, v)| w * v).sum::<f64>();
    let back: Vec<f64> = weights.iter().rev().copied().collect();
    each_line(x, |line| {
        let n = line.len();
        let parts = |v: &[f64]| basis.all.iter().map(|p| sum(p, v)).collect::<Vec<f64>>();
        let (first, last) = (parts(&line[..window]), parts(&line[n - window..]));
        let mut out = room(n)?;
        out.extend(edges[..half].iter().map(|d| sum(d, &first)));
        if window > 64 {
            out.extend(convolve(&Array::from(line.clone()), &Array::from(back.clone()), Mode::Valid)?.iter());
        } else {
            out.extend(line.windows(window).map(|v| sum(&weights, v)));
        }
        out.extend(edges[half..].iter().map(|d| sum(d, &last)));
        *line = out;
        Ok(())
    })
}

/// Polynomials that are at right angles to each other over a window, and as long as 1, one of each degree. Its places go from -1 to 1.
struct Basis {
    middle: f64,
    half: f64,
    all: Vec<Vec<f64>>,
    /// Each is the one before it times the place, without so much of each of those before, through its length.
    made: Vec<(Vec<f64>, f64)>,
}

impl Basis {
    fn new(window: usize, degree: usize) -> Result<Basis, NumError> {
        let mut b =
            Basis { middle: (window / 2) as f64, half: (window / 2).max(1) as f64, all: Vec::new(), made: Vec::new() };
        for k in 0..=degree {
            let mut p = room(window)?;
            p.extend((0..window).map(|i| if k == 0 { 1.0 } else { b.place(i) * b.all[k - 1][i] }));
            let mut less = vec![0.0; k];
            // (twice, as the first time leaves rounding behind)
            for _ in 0..2 {
                for (less, q) in less.iter_mut().zip(&b.all) {
                    let much: f64 = p.iter().zip(q).map(|(p, q)| p * q).sum();
                    p.iter_mut().zip(q).for_each(|(p, q)| *p -= much * q);
                    *less += much;
                }
            }
            let size = p.iter().map(|p| p * p).sum::<f64>().sqrt();
            p.iter_mut().for_each(|p| *p /= size);
            b.all.push(p);
            b.made.push((less, size));
        }
        Ok(b)
    }

    fn place(&self, i: usize) -> f64 {
        (i as f64 - self.middle) / self.half
    }

    /// A derivative of each at a place.
    fn at(&self, i: usize, derivative: usize) -> Vec<f64> {
        // those of all degrees, for no derivative first
        let t = self.place(i);
        let mut lower: Vec<f64> = self.all.iter().map(|p| p[i]).collect();
        for d in 1..=derivative.min(self.all.len()) {
            let mut now: Vec<f64> = Vec::with_capacity(self.all.len());
            for (k, (less, size)) in self.made.iter().enumerate() {
                let begin = match k {
                    0 => 0.0,
                    _ => t * now[k - 1] + d as f64 * lower[k - 1],
                };
                now.push(less.iter().zip(&now).fold(begin, |s, (l, p)| s - l * p) / size);
            }
            lower = now;
        }
        lower
    }
}

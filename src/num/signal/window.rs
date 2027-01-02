//! Windows: curves that fade the ends of a piece in and out.

use super::super::array::room;
use super::super::math::{cos_pi, exp, pow};
use super::super::NumError;

/// How the ends of a piece of a signal are faded, so that cutting it out does not look like a jump. What is better at telling near frequencies apart is worse at hiding strong ones far away.
///
/// ```
/// use brightkiln::num::signal::Window;
/// assert_eq!(Window::Hann.values(5)?, [0.0, 0.5, 1.0, 0.5, 0.0]);
/// assert_eq!(Window::Hann.periodic(4)?, [0.0, 0.5, 1.0, 0.5]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum Window {
    /// None: all 1.
    Rectangle,
    /// Half a wave, from 0 to 1 and back: good for most things.
    #[default]
    Hann,
    /// One that does not go down to 0, but hides the nearest frequencies better.
    Hamming,
    /// Hides what is 58 dB weaker, and blurs more.
    Blackman,
    /// Hides what is 92 dB weaker (four terms).
    BlackmanHarris,
    /// For reading off how strong a frequency is, to a tenth of a percent, wherever it falls. It blurs the most.
    FlatTop,
    /// Kaiser's, from a rectangle at 0 to ever more hiding and blurring; 14 is a strong one. [`Window::hiding`] finds the number.
    Kaiser(f64),
    /// A bell curve with this standard deviation, in numbers of the signal.
    Gauss(f64),
    /// Flat, with half waves at the ends that take this part of the whole together, from 0 to 1 (Tukey's).
    Tukey(f64),
}

/// Bessel's function I₀ with its exponential growth taken out, `I₀(x) / e^x`, for `x` from 0 on. (The sum has no cancellation.)
fn bessel(x: f64) -> f64 {
    let half = x * 0.5;
    let (mut term, mut sum, mut k) = (exp(-half), 0.0, 0.0);
    // (the second half of the growth is taken out at the end)
    while term > sum * 1e-18 || k < half {
        sum += term;
        k += 1.0;
        term *= (half / k) * (half / k);
    }
    sum * exp(-half)
}

impl Window {
    /// Kaiser's window that holds back what it is to hide by so many decibels.
    pub fn hiding(decibels: f64) -> Window {
        Window::Kaiser(if decibels > 50.0 {
            0.1102 * (decibels - 8.7)
        } else if decibels > 21.0 {
            0.5842 * pow(decibels - 21.0, 0.4) + 0.07886 * (decibels - 21.0)
        } else {
            0.0
        })
    }

    /// The window's `n` numbers, the same from both ends: for designing filters.
    pub fn values(self, n: usize) -> Result<Vec<f64>, NumError> {
        let ok = match self {
            Window::Kaiser(b) => (0.0..=600.0).contains(&b),
            Window::Gauss(s) => s > 0.0 && s.is_finite(),
            Window::Tukey(p) => (0.0..=1.0).contains(&p),
            _ => true,
        };
        if !ok {
            return Err(NumError::invalid(format!("the window {self:?}")));
        }
        let mut w = room(n)?;
        if n == 1 {
            w.push(1.0);
        }
        if n < 2 {
            return Ok(w);
        }
        let last = (n - 1) as f64;
        let waves = |a: &[f64], i: f64| -> f64 {
            a.iter()
                .enumerate()
                .map(|(k, a)| a * cos_pi(2.0 * k as f64 * i / last) * if k % 2 == 0 { 1.0 } else { -1.0 })
                .sum()
        };
        let top = if let Window::Kaiser(b) = self { bessel(b) } else { 1.0 };
        let at = |i: f64| match self {
            Window::Rectangle => 1.0,
            Window::Hann => 0.5 - 0.5 * cos_pi(2.0 * i / last),
            Window::Hamming => waves(&[0.54, 0.46], i),
            Window::Blackman => waves(&[0.42, 0.5, 0.08], i).max(0.0),
            Window::BlackmanHarris => waves(&[0.35875, 0.48829, 0.14128, 0.01168], i),
            Window::FlatTop => waves(&[0.21557895, 0.41663158, 0.277263158, 0.083578947, 0.006947368], i),
            Window::Kaiser(b) => {
                let x = 2.0 * i / last - 1.0;
                let y = b * ((1.0 - x) * (1.0 + x)).max(0.0).sqrt();
                bessel(y) / top * exp(y - b)
            }
            Window::Gauss(s) => {
                let x = (i - last * 0.5) / s;
                exp(-0.5 * x * x)
            }
            Window::Tukey(p) => {
                let edge = p * last * 0.5;
                if i < edge {
                    0.5 - 0.5 * cos_pi(i / edge)
                } else {
                    1.0
                }
            }
        };
        w.extend((0..n.div_ceil(2)).map(|i| at(i as f64)));
        (w.len()..n).for_each(|i| w.push(w[n - 1 - i]));
        Ok(w)
    }

    /// The first `n` numbers of the window for `n + 1`: for pieces of a signal and their frequencies, where the next piece would begin with the last number (`sym=False` in SciPy).
    pub fn periodic(self, n: usize) -> Result<Vec<f64>, NumError> {
        if n < 2 {
            return self.values(n);
        }
        let mut w = self.values(n.saturating_add(1))?;
        w.pop();
        Ok(w)
    }
}

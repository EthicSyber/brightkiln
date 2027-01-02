//! Filters: made, looked at and used.

use super::super::array::room;
use super::super::element::Complex;
use super::super::fft::{convolve, Mode};
use super::super::math::{cos_pi, sin_cos};
use super::super::{Array, NumError, Real};
use super::design::{rests, sections, taps, Shape};
use super::{each_line, good_rate, Window};

/// Which frequencies a [`Filter`] lets through, in the units of its rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Band {
    /// Those below.
    Low(f64),
    /// Those above.
    High(f64),
    /// Those between two.
    Pass(f64, f64),
    /// All but those between two.
    Stop(f64, f64),
}

impl Band {
    /// The edges; the same twice if there is one.
    pub(super) fn edges(self, rate: f64) -> Result<[f64; 2], NumError> {
        good_rate(rate)?;
        let (e, n) = match self {
            Band::Low(f) | Band::High(f) => ([f, f], 1),
            Band::Pass(a, b) | Band::Stop(a, b) => ([a, b], 2),
        };
        let inside = |f: f64| f > 0.0 && f < rate * 0.5;
        if !(inside(e[0]) && inside(e[1]) && (n == 1 || e[0] < e[1])) {
            return Err(NumError::invalid(format!(
                "{self:?}: the edges of a filter grow, and lie between 0 and half of its rate, {rate}"
            )));
        }
        Ok(e)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// One after the other: `b0, b1, b2, 1, a1, a2`.
    Sections(Vec<[f64; 6]>),
    /// `b` and `a`, as long as each other, with `a[0]` 1.
    Ratio(Vec<f64>, Vec<f64>),
}

/// A filter: lets some frequencies of a signal through and holds back others.
///
/// ```
/// use brightkiln::num::{signal::{Band, Filter}, Array};
/// // what is slower than 5 Hz, of a signal with 100 numbers a second
/// let slow = Filter::butterworth(2, Band::Low(5.0), 100.0)?;
/// let step = Array::from(vec![1.0; 200]);
/// let y = slow.apply(&step)?;
/// assert!(y.get(&[0]).unwrap() < 0.03 && (y.get(&[199]).unwrap() - 1.0).abs() < 1e-9);
/// // at the edge half of the power comes through, and far above it next to nothing
/// let r = slow.response(&[5.0, 40.0], 100.0)?;
/// assert!((r[0].abs() - 0.5f64.sqrt()).abs() < 1e-12 && r[1].abs() < 0.01);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// **Which one?** [`butterworth`](Filter::butterworth) for most things; [`chebyshev`](Filter::chebyshev) and [`chebyshev_stop`](Filter::chebyshev_stop) cut more sharply, at the price of ripples; [`weights`](Filter::weights) delays all
/// frequencies by the same time. [`notch`](Filter::notch) takes out one frequency, such as the hum of the mains.
///
/// A higher order cuts more sharply and rings longer. The filters are kept in sections of two, so that high orders stay exact.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter(Kind);

impl Filter {
    /// The one that is flattest in its band. At the edges half of the power comes through (3 dB less).
    pub fn butterworth(order: usize, band: Band, rate: f64) -> Result<Filter, NumError> {
        sections(order, Shape::Butterworth, band, rate).map(|s| Filter(Kind::Sections(s)))
    }

    /// One that cuts more sharply, with ripples of so many decibels in its band: 1, or 0.1 (Chebyshev's first kind). The edge is where it goes below the ripples.
    pub fn chebyshev(order: usize, ripple: f64, band: Band, rate: f64) -> Result<Filter, NumError> {
        sections(order, Shape::Ripple(ripple), band, rate).map(|s| Filter(Kind::Sections(s)))
    }

    /// One that is flat in its band, and holds back the rest by at least so many decibels, such as 40 or 60 (Chebyshev's second kind). The edge is where that is reached.
    pub fn chebyshev_stop(order: usize, hold: f64, band: Band, rate: f64) -> Result<Filter, NumError> {
        sections(order, Shape::Hold(hold), band, rate).map(|s| Filter(Kind::Sections(s)))
    }

    /// Takes out one frequency; `quality` is that frequency divided by the width of what goes with it, such as 30.
    pub fn notch(frequency: f64, quality: f64, rate: f64) -> Result<Filter, NumError> {
        Band::Low(frequency).edges(rate)?;
        if !(quality > 0.0 && quality.is_finite()) {
            return Err(NumError::invalid(format!("a notch of the quality {quality}")));
        }
        let turn = 2.0 * frequency / rate;
        let (s, c) = sin_cos(std::f64::consts::PI * turn / quality * 0.5);
        if c <= 0.0 {
            return Err(NumError::invalid(format!(
                "a notch of the quality {quality} at {frequency} of {rate} leaves nothing"
            )));
        }
        let gain = 1.0 / (1.0 + s / c);
        let middle = -2.0 * cos_pi(turn) * gain;
        Ok(Filter(Kind::Sections(vec![[gain, middle, gain, 1.0, middle, 2.0 * gain - 1.0]])))
    }

    /// One that weighs the last `many` numbers, and nothing else (an FIR filter, `firwin` in SciPy). Every frequency is late by the same `(many - 1) / 2` numbers, so the signal keeps its shape. More weights cut more sharply.
    ///
    /// The window says how well it holds back: [`Window::Hamming`] 50 dB, [`Window::hiding`] as much as is asked. At the edges half of the height comes through. What lets the highest frequencies through needs an odd number of weights.
    pub fn weights(many: usize, band: Band, rate: f64, window: Window) -> Result<Filter, NumError> {
        let b = taps(many, band, rate, window)?;
        Filter::ratio(&b, &[1.0])
    }

    /// From coefficients (`b, a` in SciPy): `a[0] y[n] = b[0] x[n] + b[1] x[n - 1] + ... - a[1] y[n - 1] - ...`. With `a` only 1 it is a list of weights. For high orders sections are more exact.
    pub fn ratio(b: &[f64], a: &[f64]) -> Result<Filter, NumError> {
        let first = a.first().copied().unwrap_or(0.0);
        if b.is_empty() || first == 0.0 || b.iter().chain(a).any(|x| !(x / first).is_finite()) {
            return Err(NumError::invalid("a filter needs finite coefficients, of which the first of a is not 0"));
        }
        let n = a.len().max(b.len());
        let all = |v: &[f64]| -> Result<Vec<f64>, NumError> {
            let mut all = room(n)?;
            all.extend(v.iter().map(|x| x / first));
            all.resize(n, 0.0);
            Ok(all)
        };
        Ok(Filter(Kind::Ratio(all(b)?, all(a)?)))
    }

    /// From sections one after the other (`sos` in SciPy), each with `b0, b1, b2, a0, a1, a2`.
    pub fn from_sections(all: &[[f64; 6]]) -> Result<Filter, NumError> {
        let mut own = room(all.len())?;
        own.extend(all.iter().map(|s| s.map(|x| x / s[3])));
        if all.is_empty() || own.iter().flatten().any(|x: &f64| !x.is_finite()) {
            return Err(NumError::invalid("a filter needs sections with finite coefficients, of which a0 is not 0"));
        }
        Ok(Filter(Kind::Sections(own)))
    }

    /// The sections, each with `b0, b1, b2, 1, a1, a2`. `None` for a filter from weights or coefficients.
    pub fn sections(&self) -> Option<&[[f64; 6]]> {
        match &self.0 {
            Kind::Sections(s) => Some(s),
            Kind::Ratio(..) => None,
        }
    }

    /// The coefficients `b` and `a` of a filter from weights or coefficients; for weights `a` is 1 and zeros. `None` for one in sections.
    pub fn coefficients(&self) -> Option<(&[f64], &[f64])> {
        match &self.0 {
            Kind::Sections(_) => None,
            Kind::Ratio(b, a) => Some((b, a)),
        }
    }

    /// Does it come to rest? One that does not grows without end, whatever goes in.
    pub fn is_stable(&self) -> bool {
        match &self.0 {
            Kind::Sections(s) => s.iter().all(rests),
            Kind::Ratio(_, a) => {
                // (Schur's way: the order goes down by one, and each time the last coefficient is less than the first)
                let end = a.iter().rposition(|a| *a != 0.0).map_or(0, |i| i + 1);
                let mut a = a[..end].to_vec();
                while a.len() > 1 {
                    let last = a[a.len() - 1];
                    if last.is_nan() || last.abs() >= 1.0 {
                        return false;
                    }
                    let n = a.len() - 1;
                    a = (0..n).map(|i| (a[i] - last * a[n - i]) / (1.0 - last * last)).collect();
                }
                true
            }
        }
    }

    /// What comes out for waves of these frequencies: how much of each is [`abs`](Complex::abs), and by how much of a turn it is late is in [`arg`](Complex::arg).
    pub fn response(&self, frequencies: &[f64], rate: f64) -> Result<Vec<Complex<f64>>, NumError> {
        good_rate(rate)?;
        let mut all = room(frequencies.len())?;
        for f in frequencies {
            if !f.is_finite() {
                return Err(NumError::invalid(format!("the response at {f}")));
            }
            let (s, c) = sin_cos(std::f64::consts::TAU * (f / rate % 1.0));
            let back = Complex::new(c, -s);
            let sum =
                |v: &[f64]| v.iter().rev().fold(Complex::new(0.0, 0.0), |sum, x| sum * back + Complex::new(*x, 0.0));
            all.push(match &self.0 {
                Kind::Sections(s) => {
                    s.iter().fold(Complex::new(1.0, 0.0), |all, s| all * (sum(&s[..3]) / sum(&s[3..])))
                }
                Kind::Ratio(b, a) => sum(b) / sum(a),
            });
        }
        Ok(all)
    }

    /// The signal as it comes out, each number from those before it, as if there had been zeros before the first. Filters are late: [`apply_both`](Filter::apply_both) is not.
    pub fn apply<T: Real>(&self, x: &Array<T>) -> Result<Array<f64>, NumError> {
        each_line(x, |line| self.through(line, false))
    }

    /// Goes over the signal forwards and then backwards, so that nothing is late, for signals that are there as a whole (`filtfilt` and `sosfiltfilt` in SciPy). Frequencies are held back twice as much, in decibels. The ends are continued by
    /// turning the signal round its first and its last number.
    pub fn apply_both<T: Real>(&self, x: &Array<T>) -> Result<Array<f64>, NumError> {
        if !self.is_stable() {
            return Err(NumError::invalid("a filter that is not stable cannot go both ways"));
        }
        let pad = match &self.0 {
            Kind::Sections(s) => {
                let short = |i: usize| s.iter().filter(|s| s[i] == 0.0).count();
                3 * (2 * s.len() + 1 - short(2).min(short(5)))
            }
            Kind::Ratio(b, _) => 3 * b.len(),
        };
        each_line(x, |line| {
            let n = line.len();
            let pad = pad.min(n - 1);
            let mut long = room(n + 2 * pad)?;
            long.extend((1..=pad).rev().map(|i| 2.0 * line[0] - line[i]));
            long.extend_from_slice(line);
            long.extend((1..=pad).map(|i| 2.0 * line[n - 1] - line[n - 1 - i]));
            for _ in 0..2 {
                self.through(&mut long, true)?;
                long.reverse();
            }
            line.copy_from_slice(&long[pad..pad + n]);
            Ok(())
        })
    }

    /// `settled`: as if the first number had been there forever.
    fn through(&self, line: &mut Vec<f64>, settled: bool) -> Result<(), NumError> {
        let first = if settled { line[0] } else { 0.0 };
        if let Kind::Ratio(b, a) = &self.0 {
            if b.len() > 32 && a[1..].iter().all(|a| *a == 0.0) {
                // weights only: many of them are quicker by way of frequencies
                let before = if settled { b.len() - 1 } else { 0 };
                let mut long = room(line.len() + before)?;
                long.resize(before, first);
                long.extend_from_slice(line);
                let all = convolve(&Array::from(long), &Array::from(b.clone()), Mode::Full)?;
                let n = line.len();
                line.clear();
                line.extend(all.iter().skip(before).take(n));
                return Ok(());
            }
        }
        let mut run = self.run();
        if settled {
            run.settle(first);
        }
        line.iter_mut().for_each(|x| *x = run.push(*x));
        Ok(())
    }

    /// The filter at work on a signal that comes in bit by bit.
    ///
    /// ```
    /// use brightkiln::num::signal::{Band, Filter};
    /// let mut slow = Filter::butterworth(2, Band::Low(5.0), 100.0)?.run();
    /// slow.settle(20.0); // it has been 20 all the time
    /// assert!((slow.push(20.0) - 20.0).abs() < 1e-12);
    /// assert!(slow.push(25.0) < 20.5);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn run(&self) -> RunningFilter {
        let many = match &self.0 {
            Kind::Sections(s) => 2 * s.len(),
            Kind::Ratio(b, _) => b.len() - 1,
        };
        RunningFilter { filter: self.clone(), state: vec![0.0; many] }
    }
}

/// A [`Filter`] that remembers what came before, from [`Filter::run`]. A clone goes on from the same place.
#[derive(Clone, Debug)]
pub struct RunningFilter {
    filter: Filter,
    state: Vec<f64>,
}

impl RunningFilter {
    /// Takes the next number in, and gives the next one out.
    #[inline]
    pub fn push(&mut self, x: f64) -> f64 {
        match &self.filter.0 {
            Kind::Sections(all) => all.iter().zip(self.state.chunks_exact_mut(2)).fold(x, |x, (s, z)| {
                let y = s[0] * x + z[0];
                z[0] = s[1] * x - s[4] * y + z[1];
                z[1] = s[2] * x - s[5] * y;
                y
            }),
            Kind::Ratio(b, a) => {
                let z = &mut self.state;
                let y = b[0] * x + z.first().copied().unwrap_or(0.0);
                for i in 1..b.len() {
                    let next = z.get(i).copied().unwrap_or(0.0);
                    z[i - 1] = b[i] * x - a[i] * y + next;
                }
                y
            }
        }
    }

    /// As if the signal had been this number forever, so that it does not start with a jump. A filter that would then be without end starts from rest.
    pub fn settle(&mut self, x: f64) {
        // what stays as it is: y is x times the sum of b through that of a
        let rest = |b: &[f64], a: &[f64], x: f64, z: &mut [f64]| {
            let y = x * (b.iter().sum::<f64>() / a.iter().sum::<f64>());
            if !y.is_finite() {
                z.fill(0.0);
                return 0.0;
            }
            let mut next = 0.0;
            for i in (1..b.len()).rev() {
                next += b[i] * x - a[i] * y;
                z[i - 1] = next;
            }
            y
        };
        match &self.filter.0 {
            Kind::Sections(all) => {
                let parts = all.iter().zip(self.state.chunks_exact_mut(2));
                parts.fold(x, |x, (s, z)| rest(&s[..3], &s[3..], x, z));
            }
            Kind::Ratio(b, a) => {
                rest(b, a, x, &mut self.state);
            }
        }
    }

    /// Forgets what came before.
    pub fn clear(&mut self) {
        self.state.fill(0.0);
    }
}

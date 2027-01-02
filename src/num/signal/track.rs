//! Following something by measurements that are not exact (Kalman's filter).

use super::super::array::room;
use super::super::math::ln;
use super::super::{Array, NumError, Real};

/// Follows something that moves, or changes, by noisy measurements: where it is and how fast it goes, and how sure that is (Kalman's filter). For positions from a GPS or a camera, temperatures, or anything whose next state
/// follows from the last one.
///
/// ```
/// use brightkiln::num::{signal::Kalman, Array};
/// // something that goes 2 units a second along a line, measured once a second to about half a unit
/// let seen = Array::new(&[6, 1], vec![0.1, 2.3, 3.8, 6.2, f64::NAN, 9.9])?; // once it was not seen
/// let k = Kalman::motion(1, 1.0, 0.1, 0.5)?;
/// let track = k.follow(&seen)?;
/// let at = |i: usize, what: usize| track.states.get(&[i, what]).unwrap();
/// assert!((at(4, 0) - 8.0).abs() < 0.5); // where it was then
/// assert!((at(5, 1) - 2.0).abs() < 0.2); // and how fast it goes
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// Live, [`predict`](Kalman::predict) moves it on by one step and [`update`](Kalman::update) takes a measurement in. When all measurements are there, [`smooth`](Kalman::smooth) also uses the later ones for the earlier states, which is
/// better than [`follow`](Kalman::follow).
#[derive(Clone, Debug, PartialEq)]
pub struct Kalman {
    /// How the next state follows from the last one.
    step: Mat,
    /// What of a state is measured.
    sees: Mat,
    /// How much the state changes by itself in a step, and how far measurements are off: both as covariances.
    drift: Mat,
    noise: Mat,
    state: Mat,
    spread: Mat,
    likelihood: f64,
}

/// What a [`Kalman`] made of a row of measurements.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Track {
    /// The state at each measurement, one in each row.
    pub states: Array<f64>,
    /// How sure it is: a covariance matrix for each state (the squares of the standard deviations are on its diagonal), one after the other.
    pub spreads: Array<f64>,
    /// The logarithm of how likely these measurements are, for finding the best `drift` and `noise`: the larger, the better.
    pub likelihood: f64,
}

/// A matrix, row after row.
#[derive(Clone, Debug, PartialEq)]
struct Mat {
    m: usize,
    n: usize,
    v: Vec<f64>,
}

impl Mat {
    fn zeros(m: usize, n: usize) -> Mat {
        Mat { m, n, v: vec![0.0; m * n] }
    }

    fn eye(n: usize) -> Mat {
        let mut a = Mat::zeros(n, n);
        (0..n).for_each(|i| a.v[i * n + i] = 1.0);
        a
    }

    fn read<T: Real>(a: &Array<T>, what: &str, shape: [usize; 2]) -> Result<Mat, NumError> {
        if a.shape() != shape {
            return Err(NumError::invalid(format!("the {what} is a matrix of shape {shape:?}, not {:?}", a.shape())));
        }
        let mut v = room(a.len())?;
        v.extend(a.iter().map(T::to_f64));
        if v.iter().any(|x| !x.is_finite()) {
            return Err(NumError::invalid(format!("the {what} is not finite")));
        }
        Ok(Mat { m: shape[0], n: shape[1], v })
    }

    /// A matrix that could say how sure something is: the same on both sides of the diagonal, on which nothing is below 0.
    fn read_spread<T: Real>(a: &Array<T>, what: &str, n: usize) -> Result<Mat, NumError> {
        let a = Mat::read(a, what, [n, n])?;
        let most = a.v.iter().fold(0.0f64, |m, x| m.max(x.abs()));
        let even = (0..n)
            .all(|i| a.v[i * n + i] >= 0.0 && (0..i).all(|j| (a.v[i * n + j] - a.v[j * n + i]).abs() <= 1e-12 * most));
        if even {
            Ok(a)
        } else {
            Err(NumError::invalid(format!(
                "the {what} is a covariance: the same on both sides of the diagonal, on which nothing is below 0"
            )))
        }
    }

    fn times(&self, o: &Mat) -> Mat {
        let mut r = Mat::zeros(self.m, o.n);
        for i in 0..self.m {
            for (k, a) in self.v[i * self.n..(i + 1) * self.n].iter().enumerate() {
                let to = &mut r.v[i * o.n..(i + 1) * o.n];
                to.iter_mut().zip(&o.v[k * o.n..(k + 1) * o.n]).for_each(|(t, b)| *t += a * b);
            }
        }
        r
    }

    fn turned(&self) -> Mat {
        let mut r = Mat::zeros(self.n, self.m);
        for i in 0..self.m {
            for j in 0..self.n {
                r.v[j * self.m + i] = self.v[i * self.n + j];
            }
        }
        r
    }

    fn plus(&self, o: &Mat, by: f64) -> Mat {
        Mat { m: self.m, n: self.n, v: self.v.iter().zip(&o.v).map(|(a, b)| a + by * b).collect() }
    }

    /// The same on both sides of the diagonal, after rounding.
    fn even(mut self) -> Mat {
        let n = self.n;
        for i in 0..n {
            for j in 0..i {
                let x = (self.v[i * n + j] + self.v[j * n + i]) * 0.5;
                (self.v[i * n + j], self.v[j * n + i]) = (x, x);
            }
        }
        self
    }

    /// The triangle L with L Lᵀ this matrix, if all its eigenvalues are above 0.
    fn root(&self) -> Option<Mat> {
        let n = self.n;
        let mut l = Mat::zeros(n, n);
        for i in 0..n {
            for j in 0..=i {
                let sum = (0..j).fold(self.v[i * n + j], |s, k| s - l.v[i * n + k] * l.v[j * n + k]);
                l.v[i * n + j] = if i > j {
                    sum / l.v[j * n + j]
                } else if sum > 0.0 && sum.is_finite() {
                    sum.sqrt()
                } else {
                    return None;
                };
            }
        }
        Some(l)
    }

    /// The X in A X = B, where this is the root of A.
    fn solve(&self, b: &Mat) -> Mat {
        let (n, w) = (self.n, b.n);
        let mut x = b.clone();
        for c in 0..w {
            for i in 0..n {
                let sum = (0..i).fold(x.v[i * w + c], |s, k| s - self.v[i * n + k] * x.v[k * w + c]);
                x.v[i * w + c] = sum / self.v[i * n + i];
            }
            for i in (0..n).rev() {
                let sum = (i + 1..n).fold(x.v[i * w + c], |s, k| s - self.v[k * n + i] * x.v[k * w + c]);
                x.v[i * w + c] = sum / self.v[i * n + i];
            }
        }
        x
    }
}

fn unsure() -> NumError {
    NumError::invalid(
        "the measurements are surer than numbers can hold: the noise cannot be 0 where the state is known",
    )
}

impl Kalman {
    /// For any model. With `n` numbers in a state and `m` in a measurement:
    ///
    /// - `step` (`n` by `n`): the next state is `step` times the last one.
    /// - `sees` (`m` by `n`): a measurement of a state is `sees` times it.
    /// - `drift` (`n` by `n`): how much a state changes by itself in a step, as a covariance.
    /// - `noise` (`m` by `m`): how far measurements are off, as a covariance.
    ///
    /// It begins at a state of zeros that is wholly unsure (a spread of 1e6 times the noise); [`start`](Kalman::start) says better.
    pub fn new<T: Real>(
        step: &Array<T>,
        sees: &Array<T>,
        drift: &Array<T>,
        noise: &Array<T>,
    ) -> Result<Kalman, NumError> {
        let (n, m) = match (step.shape(), sees.shape()) {
            (&[n, _], &[m, _]) if n > 0 && m > 0 => (n, m),
            _ => return Err(NumError::invalid("the step and what is seen are matrices")),
        };
        let step = Mat::read(step, "step", [n, n])?;
        let noise = Mat::read_spread(noise, "noise", m)?;
        let most = (0..m).fold(0.0f64, |w, i| w.max(noise.v[i * m + i]));
        let size = if most > 0.0 { most * 1e6 } else { 1e6 };
        let mut spread = Mat::eye(n);
        spread.v.iter_mut().for_each(|x| *x *= size);
        Ok(Kalman {
            step,
            sees: Mat::read(sees, "matrix of what is seen", [m, n])?,
            drift: Mat::read_spread(drift, "drift", n)?,
            noise,
            state: Mat::zeros(n, 1),
            spread,
            likelihood: 0.0,
        })
    }

    /// For something that moves along a line (`dims` 1), on a plane (2) or in space (3), at a speed that changes slowly, and whose place is measured every `time`.
    ///
    /// A state has the place and then the speed for each direction: `x, vx, y, vy`. `drift` is how much the speed changes in a unit of time, and `noise` how far measurements are off, both as standard deviations.
    pub fn motion(dims: usize, time: f64, drift: f64, noise: f64) -> Result<Kalman, NumError> {
        let good = |x: f64| x > 0.0 && x.is_finite();
        if !(1..=100).contains(&dims) || !good(time) || !(drift >= 0.0 && drift.is_finite()) || !good(noise) {
            return Err(NumError::invalid(format!(
                "motion in {dims} dimensions, measured every {time}, with the drift {drift} and the noise {noise}"
            )));
        }
        let n = 2 * dims;
        let (mut step, mut sees, mut d, mut r) = (Mat::eye(n), Mat::zeros(dims, n), Mat::zeros(n, n), Mat::eye(dims));
        let q = drift * drift;
        for k in 0..dims {
            let (p, v) = (2 * k, 2 * k + 1);
            step.v[p * n + v] = time;
            sees.v[k * n + p] = 1.0;
            d.v[p * n + p] = q * time * time * time / 3.0;
            (d.v[p * n + v], d.v[v * n + p]) = (q * time * time / 2.0, q * time * time / 2.0);
            d.v[v * n + v] = q * time;
            r.v[k * dims + k] = noise * noise;
        }
        let array = |m: &Mat| Array::new(&[m.m, m.n], m.v.clone());
        let mut all = Kalman::new(&array(&step)?, &array(&sees)?, &array(&d)?, &array(&r)?)?;
        // (a speed of which nothing is known: any that goes as far in a step as the place could be off)
        (0..dims).map(|k| 2 * k + 1).for_each(|v| all.spread.v[v * n + v] /= time * time);
        Ok(all)
    }

    /// Begins at a state, with how sure it is, as a covariance.
    pub fn start<T: Real>(&mut self, state: &[T], spread: &Array<T>) -> Result<(), NumError> {
        let n = self.step.n;
        let state: Vec<f64> = state.iter().map(|x| x.to_f64()).collect();
        if state.len() != n || state.iter().any(|x| !x.is_finite()) {
            return Err(NumError::invalid(format!("a state has {n} finite numbers, not {state:?}")));
        }
        self.spread = Mat::read_spread(spread, "spread", n)?;
        self.state = Mat { m: n, n: 1, v: state };
        self.likelihood = 0.0;
        Ok(())
    }

    /// Moves on by one step, as far as that is known without a measurement.
    pub fn predict(&mut self) {
        self.state = self.step.times(&self.state);
        self.spread = self.step.times(&self.spread).times(&self.step.turned()).plus(&self.drift, 1.0).even();
    }

    /// Takes a measurement in. Numbers of it that are NaN were not measured, and count for nothing. An error if it has not as many numbers as it should, or if they are infinite; then nothing changes.
    pub fn update(&mut self, seen: &[f64]) -> Result<(), NumError> {
        let m = self.sees.m;
        if seen.len() != m || seen.iter().any(|x| x.is_infinite()) {
            return Err(NumError::invalid(format!(
                "a measurement has {m} finite numbers, or NaN for what was not seen, not {seen:?}"
            )));
        }
        let there: Vec<usize> = (0..m).filter(|i| !seen[*i].is_nan()).collect();
        if there.is_empty() {
            return Ok(());
        }
        let (k, n) = (there.len(), self.sees.n);
        let sees = Mat { m: k, n, v: there.iter().flat_map(|i| self.sees.v[i * n..(i + 1) * n].to_vec()).collect() };
        let noise = Mat {
            m: k,
            n: k,
            v: there
                .iter()
                .flat_map(|i| there.iter().map(move |j| (i, j)))
                .map(|(i, j)| self.noise.v[i * m + j])
                .collect(),
        };
        let seen = Mat { m: k, n: 1, v: there.iter().map(|i| seen[*i]).collect() };
        // how far it is off what was to be seen, and how far that could be
        let off = seen.plus(&sees.times(&self.state), -1.0);
        let across = self.spread.times(&sees.turned());
        let root = sees.times(&across).plus(&noise, 1.0).even().root().ok_or_else(unsure)?;
        let gain = root.solve(&across.turned()).turned();
        let state = self.state.plus(&gain.times(&off), 1.0);
        // (Joseph's form, which stays a covariance whatever is rounded)
        let left = Mat::eye(n).plus(&gain.times(&sees), -1.0);
        let spread =
            left.times(&self.spread).times(&left.turned()).plus(&gain.times(&noise).times(&gain.turned()), 1.0).even();
        if state.v.iter().chain(&spread.v).any(|x| !x.is_finite()) {
            return Err(NumError::invalid("the state went beyond what numbers can hold"));
        }
        let size: f64 = off.v.iter().zip(&root.solve(&off).v).map(|(a, b)| a * b).sum();
        let logs: f64 = (0..k).map(|i| ln(root.v[i * k + i])).sum();
        self.likelihood -= 0.5 * size + logs + 0.5 * k as f64 * ln(std::f64::consts::TAU);
        (self.state, self.spread) = (state, spread);
        Ok(())
    }

    /// The state as it is known now.
    pub fn state(&self) -> &[f64] {
        &self.state.v
    }

    /// How sure the state is, as a covariance: a matrix, row after row.
    pub fn spread(&self) -> &[f64] {
        &self.spread.v
    }

    /// The logarithm of how likely the measurements so far were.
    pub fn likelihood(&self) -> f64 {
        self.likelihood
    }

    /// The states at all measurements, one in each row of `seen`, each from those up to it. It begins at the present state, which is the one at the first measurement; the filter itself stays as it is.
    pub fn follow<T: Real>(&self, seen: &Array<T>) -> Result<Track, NumError> {
        let all = self.all(seen)?;
        write(&all.now, self.step.n, all.likelihood)
    }

    /// As [`follow`](Kalman::follow), but each state is from all measurements, those after it too (Rauch, Tung and Striebel's way).
    pub fn smooth<T: Real>(&self, seen: &Array<T>) -> Result<Track, NumError> {
        let mut all = self.all(seen)?;
        for i in (1..all.now.len()).rev() {
            let (next_state, next_spread) = all.now[i].clone();
            let (guess_state, guess_spread) = &all.before[i];
            let (state, spread) = &all.now[i - 1];
            // (where nothing was unsure, nothing changes)
            let Some(root) = guess_spread.root() else { continue };
            let gain = root.solve(&self.step.times(spread)).turned();
            let better = state.plus(&gain.times(&next_state.plus(guess_state, -1.0)), 1.0);
            let surer =
                spread.plus(&gain.times(&next_spread.plus(guess_spread, -1.0)).times(&gain.turned()), 1.0).even();
            all.now[i - 1] = (better, surer);
        }
        write(&all.now, self.step.n, all.likelihood)
    }

    fn all<T: Real>(&self, seen: &Array<T>) -> Result<Way, NumError> {
        let m = self.sees.m;
        let many = match *seen.shape() {
            [k, w] if w == m => k,
            [k] if m == 1 => k,
            _ => {
                return Err(NumError::invalid(format!(
                    "measurements of shape {:?}, where each has {m} numbers",
                    seen.shape()
                )))
            }
        };
        let mut v = room(seen.len())?;
        v.extend(seen.iter().map(T::to_f64));
        let (mut now, mut before) = (room(many)?, room(many)?);
        let mut k = self.clone();
        k.likelihood = 0.0;
        for i in 0..many {
            if i > 0 {
                k.predict();
            }
            before.push((k.state.clone(), k.spread.clone()));
            k.update(&v[i * m..(i + 1) * m])?;
            now.push((k.state.clone(), k.spread.clone()));
        }
        Ok(Way { now, before, likelihood: k.likelihood })
    }
}

/// The states with their spreads, after each measurement and before it.
struct Way {
    now: Vec<(Mat, Mat)>,
    before: Vec<(Mat, Mat)>,
    likelihood: f64,
}

fn write(all: &[(Mat, Mat)], n: usize, likelihood: f64) -> Result<Track, NumError> {
    let (mut states, mut spreads) = (room(all.len() * n)?, room(all.len() * n * n)?);
    for (state, spread) in all {
        states.extend_from_slice(&state.v);
        spreads.extend_from_slice(&spread.v);
    }
    Ok(Track {
        states: Array::new(&[all.len(), n], states)?,
        spreads: Array::new(&[all.len(), n, n], spreads)?,
        likelihood,
    })
}

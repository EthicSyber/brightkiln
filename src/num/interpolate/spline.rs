//! Smooth curves with one value for each place.

use super::super::{Array, NumError, Real};
use super::points;

/// What a cubic spline does at its ends, where its points do not say.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Ends {
    /// The first two pieces are one curve, and so are the last two: the best choice if nothing is known, and SciPy's. Through three points it is a parabola, through two a line.
    #[default]
    Smooth,
    /// Without a bend, like a ruler that is held by its points and straight beyond them.
    Natural,
    /// With these slopes at the first and the last point.
    Slopes(f64, f64),
    /// It begins again after the last point, whose value has to be the first one's, without an edge.
    Periodic,
}

/// A curve made of cubic pieces, through points.
#[derive(Clone, Debug, PartialEq)]
pub struct Spline {
    x: Vec<f64>,
    y: Vec<f64>,
    /// The slope at each point.
    slopes: Vec<f64>,
    /// The integral up to each point.
    areas: Vec<f64>,
    periodic: bool,
}

/// What a piece `h` long is at the part `t` of it: `((a t + b) t + c) t + d`.
struct Piece {
    h: f64,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
}

impl Spline {
    /// The cubic spline through values `y` at places `x`, which have to grow. The curve, its slope and its bend have no jumps.
    ///
    /// Between points where the values jump, it swings beyond them; [`monotone`](Spline::monotone) does not.
    ///
    /// ```
    /// use brightkiln::num::{interpolate::{Ends, Spline}, Array};
    /// let x = Array::from(vec![0.0, 1.0, 2.0, 4.0]);
    /// let s = Spline::cubic(&x, &x.map(|x| x * x * x)?, Ends::Smooth)?;
    /// assert!((s.at(3.0) - 27.0).abs() < 1e-13); // a cubic curve is itself
    /// assert!((s.slope(3.0) - 27.0).abs() < 1e-13 && (s.bend(3.0) - 18.0).abs() < 1e-12);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn cubic<X: Real, Y: Real>(x: &Array<X>, y: &Array<Y>, ends: Ends) -> Result<Spline, NumError> {
        let (x, y) = points(x, y, 2)?;
        let n = x.len();
        let (h, d) = differences(&x, &y);
        if let Ends::Slopes(a, b) = ends {
            if !(a.is_finite() && b.is_finite()) {
                return Err(NumError::invalid(format!("slopes of {a} and {b} at the ends")));
            }
        }
        if ends == Ends::Periodic {
            if y[0] != y[n - 1] {
                return Err(NumError::invalid(format!(
                    "a periodic curve ends with the value it begins with, not with {} after {}",
                    y[n - 1],
                    y[0]
                )));
            }
            return Spline::new(x, y, around(&h, &d), true);
        }
        // The slopes at the points: in each row, how much of the one before, the point's own and the one after make up the right side
        let mut rows: Vec<[f64; 4]> = vec![[0.0; 4]; n];
        for i in 1..n - 1 {
            let (a, b) = (h[i - 1], h[i]);
            // (all four divided by a + b, so that small and large distances do no harm)
            let s = a + b;
            rows[i] = [b / s, 2.0, a / s, 3.0 * (b / s * d[i - 1] + a / s * d[i])];
        }
        match ends {
            Ends::Smooth if n == 2 => return Spline::new(x, y, vec![d[0]; 2], false),
            Ends::Smooth if n == 3 => {
                let bend = (d[1] - d[0]) / (h[0] + h[1]);
                let slopes = vec![d[0] - bend * h[0], d[0] + bend * h[0], d[1] + bend * h[1]];
                return Spline::new(x, y, slopes, false);
            }
            Ends::Smooth => {
                let edge = |a: f64, b: f64, d: f64, e: f64| {
                    let s = a + b;
                    [b / s, 1.0, ((a + 2.0 * s) / s * (b / s)) * d + a / s * (a / s) * e]
                };
                let [own, next, right] = edge(h[0], h[1], d[0], d[1]);
                rows[0] = [0.0, own, next, right];
                let [own, next, right] = edge(h[n - 2], h[n - 3], d[n - 2], d[n - 3]);
                rows[n - 1] = [next, own, 0.0, right];
            }
            Ends::Natural => {
                rows[0] = [0.0, 2.0, 1.0, 3.0 * d[0]];
                rows[n - 1] = [1.0, 2.0, 0.0, 3.0 * d[n - 2]];
            }
            Ends::Slopes(a, b) => {
                rows[0] = [0.0, 1.0, 0.0, a];
                rows[n - 1] = [0.0, 1.0, 0.0, b];
            }
            Ends::Periodic => {}
        }
        let slopes = three_diagonals(&rows);
        Spline::new(x, y, slopes, false)
    }

    /// A smooth curve that never goes beyond the values of neighbouring points: where they grow, it grows, and where one is the highest, so is the curve. For the price of a bend that can jump at the points. (Fritsch and Butland's
    /// slopes, SciPy's `PchipInterpolator`.)
    ///
    /// ```
    /// use brightkiln::num::{interpolate::Spline, Array};
    /// let s = Spline::monotone(&Array::from(vec![0, 1, 2, 3]), &Array::from(vec![0, 0, 10, 10]))?;
    /// assert!((0..=30).all(|i| (0.0..=10.0).contains(&s.at(f64::from(i) / 10.0))));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn monotone<X: Real, Y: Real>(x: &Array<X>, y: &Array<Y>) -> Result<Spline, NumError> {
        let (x, y) = points(x, y, 2)?;
        let n = x.len();
        let (h, d) = differences(&x, &y);
        if n == 2 {
            return Spline::new(x, y, vec![d[0]; 2], false);
        }
        let mut slopes = vec![0.0; n];
        let same = |a: f64, b: f64| a != 0.0 && b != 0.0 && (a > 0.0) == (b > 0.0);
        for i in 1..n - 1 {
            let (a, b) = (d[i - 1], d[i]);
            if same(a, b) {
                // the harmonic mean, by the distances
                let (v, w) = (2.0 * h[i] + h[i - 1], h[i] + 2.0 * h[i - 1]);
                slopes[i] = 1.0 / (v / (v + w) / a + w / (v + w) / b);
            }
        }
        let edge = |a: f64, b: f64, d: f64, e: f64| {
            let s = ((2.0 * a + b) * d - a * e) / (a + b);
            if !same(s, d) {
                0.0
            } else if !same(d, e) && s.abs() > 3.0 * d.abs() {
                3.0 * d
            } else {
                s
            }
        };
        slopes[0] = edge(h[0], h[1], d[0], d[1]);
        slopes[n - 1] = edge(h[n - 2], h[n - 3], d[n - 2], d[n - 3]);
        Spline::new(x, y, slopes, false)
    }

    fn new(x: Vec<f64>, y: Vec<f64>, slopes: Vec<f64>, periodic: bool) -> Result<Spline, NumError> {
        let mut s = Spline { x, y, slopes, areas: vec![], periodic };
        let mut sum = 0.0;
        let mut areas = vec![0.0];
        for i in 0..s.x.len() - 1 {
            sum += s.piece(i).area(1.0);
            areas.push(sum);
        }
        if !sum.is_finite() || s.slopes.iter().any(|s| !s.is_finite()) {
            return Err(NumError::invalid("the points are too far apart, or too near to one another, for a curve"));
        }
        s.areas = areas;
        Ok(s)
    }

    /// The places of its points.
    pub fn places(&self) -> &[f64] {
        &self.x
    }

    fn piece(&self, i: usize) -> Piece {
        let h = self.x[i + 1] - self.x[i];
        let d = self.y[i + 1] - self.y[i];
        let (u, v) = (self.slopes[i] * h, self.slopes[i + 1] * h);
        Piece { h, a: u + v - 2.0 * d, b: 3.0 * d - 2.0 * u - v, c: u, d: self.y[i] }
    }

    /// Within its points, for a periodic one: the place, and how many rounds away it was.
    fn within(&self, x: f64) -> (f64, f64) {
        let (low, high) = (self.x[0], self.x[self.x.len() - 1]);
        if !self.periodic || (low..=high).contains(&x) {
            return (x, 0.0);
        }
        let round = high - low;
        let rounds = ((x - low) / round).floor();
        ((x - rounds * round).clamp(low, high), rounds)
    }

    /// The piece at `x`, and which part of it `x` is after its beginning.
    fn find(&self, x: f64) -> (Piece, f64) {
        let i = self.x.partition_point(|&p| p <= x).clamp(1, self.x.len() - 1) - 1;
        let p = self.piece(i);
        let t = (x - self.x[i]) / p.h;
        (p, t)
    }

    /// The curve at `x`. Beyond its points it goes on with its last piece, which soon leads far away; a periodic one goes round. NaN for NaN.
    pub fn at(&self, x: f64) -> f64 {
        let (x, _) = self.within(x);
        let last = self.x.len() - 1;
        if x == self.x[last] {
            return self.y[last];
        }
        let (p, t) = self.find(x);
        ((p.a * t + p.b) * t + p.c) * t + p.d
    }

    /// The slope of the curve at `x`: how much it grows there for each 1 of `x`.
    pub fn slope(&self, x: f64) -> f64 {
        let (p, t) = self.find(self.within(x).0);
        ((3.0 * p.a * t + 2.0 * p.b) * t + p.c) / p.h
    }

    /// The bend of the curve at `x`, its second derivative.
    pub fn bend(&self, x: f64) -> f64 {
        let (p, t) = self.find(self.within(x).0);
        (6.0 * p.a * t + 2.0 * p.b) / p.h / p.h
    }

    /// The area under the curve from `low` to `high`.
    ///
    /// ```
    /// use brightkiln::num::{interpolate::{Ends, Spline}, Array};
    /// let x = Array::from(vec![0.0, 1.0, 2.0]);
    /// let s = Spline::cubic(&x, &x.mul(&x)?, Ends::Smooth)?;
    /// assert!((s.area(0.0, 2.0) - 8.0 / 3.0).abs() < 1e-14);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn area(&self, low: f64, high: f64) -> f64 {
        let to = |x: f64| {
            let (x, rounds) = self.within(x);
            let i = self.x.partition_point(|&p| p <= x).clamp(1, self.x.len() - 1) - 1;
            let p = self.piece(i);
            self.areas[i] + p.area((x - self.x[i]) / p.h) + rounds * self.areas[self.areas.len() - 1]
        };
        to(high) - to(low)
    }

    /// The curve at each place of an array.
    pub fn array<T: Real>(&self, x: &Array<T>) -> Result<Array<f64>, NumError> {
        x.map(|x| self.at(x.to_f64()))
    }
}

impl Piece {
    fn area(&self, t: f64) -> f64 {
        (((self.a / 4.0 * t + self.b / 3.0) * t + self.c / 2.0) * t + self.d) * t * self.h
    }
}

/// The distances between places, and the slopes of the straight lines between points.
fn differences(x: &[f64], y: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let h: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).collect();
    let d = y.windows(2).zip(&h).map(|(w, h)| (w[1] - w[0]) / h).collect();
    (h, d)
}

/// Solves equations with three unknowns in a row each, where the middle one is the largest.
fn three_diagonals(rows: &[[f64; 4]]) -> Vec<f64> {
    let mut up: Vec<(f64, f64)> = Vec::with_capacity(rows.len());
    let mut last = (0.0, 0.0);
    for r in rows {
        let own = r[1] - r[0] * last.0;
        last = (r[2] / own, (r[3] - r[0] * last.1) / own);
        up.push(last);
    }
    let mut x = vec![0.0; rows.len()];
    let mut next = 0.0;
    for (x, (more, right)) in x.iter_mut().zip(up).rev() {
        next = right - more * next;
        *x = next;
    }
    x
}

/// The slopes of a periodic curve, whose last point is its first.
fn around(h: &[f64], d: &[f64]) -> Vec<f64> {
    let n = h.len();
    let row = |i: usize| {
        let before = (i + n - 1) % n;
        let (a, b) = (h[before], h[i]);
        let s = a + b;
        [b / s, 2.0, a / s, 3.0 * (b / s * d[before] + a / s * d[i])]
    };
    if n == 1 {
        return vec![0.0; 2];
    }
    if n == 2 {
        // (the one before and the one after are the same)
        let (p, q) = (row(0), row(1));
        // 2 u + v = p, u + 2 v = q
        let (u, v) = ((2.0 * p[3] - q[3]) / 3.0, (2.0 * q[3] - p[3]) / 3.0);
        return vec![u, v, u];
    }
    // without the last unknown, and what it adds to each of the others (Sherman and Morrison)
    let mut rows: Vec<[f64; 4]> = (0..n - 1).map(row).collect();
    let (first, end) = (rows[0][0], rows[n - 2][2]);
    (rows[0][0], rows[n - 2][2]) = (0.0, 0.0);
    let plain = three_diagonals(&rows);
    for (i, r) in rows.iter_mut().enumerate() {
        r[3] = 0.0;
        if i == 0 {
            r[3] -= first;
        }
        if i == n - 2 {
            r[3] -= end;
        }
    }
    let more = three_diagonals(&rows);
    let last = row(n - 1);
    let own =
        (last[3] - last[2] * plain[0] - last[0] * plain[n - 2]) / (last[1] + last[2] * more[0] + last[0] * more[n - 2]);
    let mut slopes: Vec<f64> = plain.iter().zip(&more).map(|(p, m)| p + own * m).collect();
    slopes.push(own);
    slopes.push(slopes[0]);
    slopes
}

//! A stroke's path: the pulled-string stabiliser, centripetal Catmull-Rom between its points, and the pen's
//! pressure curve (Fritsch-Carlson). Everything here depends on the points given alone (no clock).

use crate::imaging::doc::StrokePoint;

/// The most points one segment of a curve is cut into.
pub(super) const MAX_STEPS: usize = 1024;
/// The shortest step along a curve, in canvas pixels.
const MIN_STEP: f64 = 0.25;

/// A point of the path: canvas coordinates and pressure.
pub(super) type Pt = (f64, f64, f32);

fn dist(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn out(p: Pt) -> StrokePoint {
    StrokePoint::with_pressure(p.0 as f32, p.1 as f32, p.2)
}

/// Turns the pointer's samples into a stroke's points.
///
/// The stabiliser is a string of length `r` (canvas pixels) pulled by the pointer: its end `s` starts at the first
/// sample and stays put while the pointer is within `r` of it; when a sample `q` is farther, `s` moves to the point
/// on the line from `q` to `s` at distance `r` from `q` (`s = q + (s − q) · r / |s − q|`) and takes `q`'s pressure.
/// Each place `s` moves to is a control point (the first sample is the first). With curves, the stroke goes through
/// the control points on centripetal Catmull-Rom segments (the knots spaced by the square root of the distance; the
/// points before the first and after the last are their reflections, `2·c₀ − c₁` and `2·cₙ − cₙ₋₁`), each segment
/// cut into `n = clamp(ceil(|c₂ − c₁| / step), 1, 1024)` equal steps of its parameter, the pressure going linearly;
/// a segment is drawn once the control point after it is known (one point of lag), and the release adds the
/// pointer's real last place as a control point and draws what is left. Without curves the control points are the
/// stroke's points as they come.
#[derive(Clone, Debug)]
pub(super) struct Smoother {
    r: f64,
    curves: bool,
    step: f64,
    s: Option<Pt>,
    ctrl: Vec<Pt>,
    /// Segments drawn so far.
    done: usize,
}

impl Smoother {
    /// A smoother pulling a string of `r` canvas pixels (0: none), with curves or not, cutting curves into steps
    /// of at most `step` canvas pixels (at least a quarter of a pixel).
    pub(super) fn new(r: f64, curves: bool, step: f64) -> Smoother {
        let r = if r.is_finite() { r.max(0.0) } else { 0.0 };
        let step = if step.is_finite() { step.max(MIN_STEP) } else { MIN_STEP };
        Smoother { r, curves, step, s: None, ctrl: Vec::new(), done: 0 }
    }

    /// The control points so far.
    #[cfg(test)]
    pub(super) fn controls(&self) -> &[Pt] {
        &self.ctrl
    }

    /// The pointer at `q`: the stroke's points it makes.
    pub(super) fn add(&mut self, q: Pt) -> Vec<StrokePoint> {
        let Some(s) = self.s else {
            self.s = Some(q);
            self.ctrl.push(q);
            return vec![out(q)];
        };
        let d = dist(q, s);
        if d <= self.r || d == 0.0 {
            return Vec::new();
        }
        let k = self.r / d;
        let n = (q.0 + (s.0 - q.0) * k, q.1 + (s.1 - q.1) * k, q.2);
        if n.0 == s.0 && n.1 == s.1 {
            return Vec::new();
        }
        self.s = Some(n);
        self.control(n)
    }

    /// The pointer let go at `q` (its pressure the last one's): the rest of the stroke.
    pub(super) fn finish(&mut self, q: Pt) -> Vec<StrokePoint> {
        let mut v = Vec::new();
        match self.ctrl.last() {
            None => return self.add(q),
            Some(&l) if l.0 == q.0 && l.1 == q.1 => {}
            Some(_) => {
                self.s = Some(q);
                v = self.control(q);
            }
        }
        if self.curves {
            let m = self.ctrl.len();
            while self.done + 1 < m {
                let j = self.done;
                self.segment(j, &mut v);
                self.done += 1;
            }
        }
        v
    }

    fn control(&mut self, c: Pt) -> Vec<StrokePoint> {
        self.ctrl.push(c);
        if !self.curves {
            return vec![out(c)];
        }
        let mut v = Vec::new();
        // segment j (from c_j to c_j+1) needs c_j+2
        while self.done + 2 < self.ctrl.len() {
            let j = self.done;
            self.segment(j, &mut v);
            self.done += 1;
        }
        v
    }

    /// Segment `j`, its points after `c_j` (the last exactly `c_j+1`).
    fn segment(&self, j: usize, v: &mut Vec<StrokePoint>) {
        let c = &self.ctrl;
        let (p1, p2) = (c[j], c[j + 1]);
        let refl = |a: Pt, b: Pt| (2.0 * a.0 - b.0, 2.0 * a.1 - b.1, a.2);
        let p0 = if j == 0 { refl(p1, p2) } else { c[j - 1] };
        let p3 = if j + 2 < c.len() { c[j + 2] } else { refl(p2, p1) };
        let n = ((dist(p1, p2) / self.step).ceil() as usize).clamp(1, MAX_STEPS);
        for k in 1..=n {
            if k == n {
                v.push(out(p2));
                break;
            }
            let f = k as f64 / n as f64;
            let (x, y) = catmull(p0, p1, p2, p3, f);
            let p = p1.2 + (p2.2 - p1.2) * f as f32;
            v.push(StrokePoint::with_pressure(x as f32, y as f32, p));
        }
    }
}

/// The centripetal Catmull-Rom curve through `p1` and `p2` (with `p0` and `p3` on either side) at `f` (0 at `p1`, 1
/// at `p2`), by the Barry-Goldman pyramid.
pub(super) fn catmull(p0: Pt, p1: Pt, p2: Pt, p3: Pt, f: f64) -> (f64, f64) {
    let knot = |a: Pt, b: Pt| dist(a, b).sqrt();
    let t0 = 0.0;
    let t1 = t0 + knot(p0, p1);
    let t2 = t1 + knot(p1, p2);
    let t3 = t2 + knot(p2, p3);
    if t1 == t0 || t2 == t1 || t3 == t2 {
        // coincident points: a straight line
        return (p1.0 + (p2.0 - p1.0) * f, p1.1 + (p2.1 - p1.1) * f);
    }
    let t = t1 + (t2 - t1) * f;
    let lerp = |a: (f64, f64), b: (f64, f64), ta: f64, tb: f64| {
        let (u, w) = ((tb - t) / (tb - ta), (t - ta) / (tb - ta));
        (a.0 * u + b.0 * w, a.1 * u + b.1 * w)
    };
    let (q0, q1, q2, q3) = ((p0.0, p0.1), (p1.0, p1.1), (p2.0, p2.1), (p3.0, p3.1));
    let a1 = lerp(q0, q1, t0, t1);
    let a2 = lerp(q1, q2, t1, t2);
    let a3 = lerp(q2, q3, t2, t3);
    let b1 = lerp(a1, a2, t0, t2);
    let b2 = lerp(a2, a3, t1, t3);
    lerp(b1, b2, t1, t2)
}

/// The monotone cubic through `points` (x strictly increasing from 0 to 1, y not decreasing) at `x`, by
/// Fritsch-Carlson's tangents; the identity for the two points (0, 0) and (1, 1).
pub(super) fn monotone(points: &[(f32, f32)], x: f32) -> f32 {
    let x = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
    let n = points.len();
    if n < 2 || points == [(0.0, 0.0), (1.0, 1.0)] {
        return x;
    }
    let xs: Vec<f64> = points.iter().map(|p| p.0 as f64).collect();
    let ys: Vec<f64> = points.iter().map(|p| p.1 as f64).collect();
    let d: Vec<f64> = (0..n - 1).map(|k| (ys[k + 1] - ys[k]) / (xs[k + 1] - xs[k])).collect();
    let mut m = vec![0.0f64; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for k in 1..n - 1 {
        m[k] = if d[k - 1] * d[k] > 0.0 { (d[k - 1] + d[k]) / 2.0 } else { 0.0 };
    }
    for k in 0..n - 1 {
        if d[k] == 0.0 {
            m[k] = 0.0;
            m[k + 1] = 0.0;
        } else {
            let (a, b) = (m[k] / d[k], m[k + 1] / d[k]);
            let s = a * a + b * b;
            if s > 9.0 {
                let tau = 3.0 / s.sqrt();
                m[k] = tau * a * d[k];
                m[k + 1] = tau * b * d[k];
            }
        }
    }
    let x = x as f64;
    let k = (0..n - 1).find(|&k| x <= xs[k + 1]).unwrap_or(n - 2);
    let h = xs[k + 1] - xs[k];
    let t = (x - xs[k]) / h;
    let (t2, t3) = (t * t, t * t * t);
    let y = (2.0 * t3 - 3.0 * t2 + 1.0) * ys[k]
        + (t3 - 2.0 * t2 + t) * h * m[k]
        + (-2.0 * t3 + 3.0 * t2) * ys[k + 1]
        + (t3 - t2) * h * m[k + 1];
    y.clamp(0.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_string_holds_still_within_its_length() {
        let mut s = Smoother::new(5.0, false, 1.0);
        assert_eq!(s.add((0.0, 0.0, 1.0)).len(), 1);
        assert!(s.add((3.0, 4.0, 1.0)).is_empty());
        let v = s.add((10.0, 0.0, 0.5));
        assert_eq!(v.len(), 1);
        // pulled to 5 from the pointer, along the line to where it was
        assert!((v[0].x - 5.0).abs() < 1e-6 && v[0].y.abs() < 1e-6 && v[0].pressure == 0.5);
        let t = s.finish((10.0, 0.0, 0.5));
        assert_eq!(t, vec![StrokePoint::with_pressure(10.0, 0.0, 0.5)]);
        assert_eq!(s.controls().len(), 3);
    }

    #[test]
    fn curves_lag_one_point_and_pass_through_the_controls() {
        let mut s = Smoother::new(0.0, true, 1.0);
        assert_eq!(s.add((0.0, 0.0, 1.0)).len(), 1);
        assert!(s.add((10.0, 0.0, 1.0)).is_empty());
        let v = s.add((20.0, 10.0, 1.0));
        assert_eq!(v.len(), 10);
        assert_eq!(*v.last().unwrap(), StrokePoint::new(10.0, 0.0));
        let t = s.finish((20.0, 10.0, 1.0));
        assert_eq!(*t.last().unwrap(), StrokePoint::new(20.0, 10.0));
        assert_eq!(t.len(), 15); // |(10, 10)| = 14.14 → 15 steps
    }

    #[test]
    fn curve_steps_are_capped() {
        let mut s = Smoother::new(0.0, true, 0.25);
        s.add((0.0, 0.0, 1.0));
        s.add((1e6, 0.0, 1.0));
        let v = s.finish((1e6, 0.0, 1.0));
        assert_eq!(v.len(), MAX_STEPS);
    }

    #[test]
    fn the_pressure_curve_is_monotone() {
        let c = [(0.0, 0.0), (0.3, 0.6), (0.31, 0.6), (1.0, 1.0)];
        let mut last = 0.0;
        for i in 0..=1000 {
            let y = monotone(&c, i as f32 / 1000.0);
            assert!(y >= last - 1e-7, "{i}: {y} < {last}");
            last = y;
        }
        for &(x, y) in &c {
            assert!((monotone(&c, x) - y).abs() < 1e-6);
        }
        assert_eq!(monotone(&[(0.0, 0.0), (1.0, 1.0)], 0.37), 0.37);
        assert_eq!(monotone(&[(0.0, 0.5), (1.0, 0.5)], 0.9), 0.5);
    }
}

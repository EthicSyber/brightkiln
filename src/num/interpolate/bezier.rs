//! Bézier curves.

use super::super::math::hypot;
use super::super::NumError;
use crate::num::optimize;

/// A cubic Bézier curve with `N` coordinates (2 in the plane, 3 in space): it goes from the first of its four points to the last, and begins and ends in the directions of the other two.
///
/// ```
/// use brightkiln::num::interpolate::Bezier;
/// let c = Bezier::new([[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]);
/// assert_eq!(c.at(0.5), [0.5, 0.75]);
/// assert_eq!(c.bounds(), ([0.0, 0.0], [1.0, 0.75]));
/// assert!((c.length() - 2.0).abs() < 1e-12);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bezier<const N: usize> {
    /// The two ends, and between them the two points that it leans towards.
    pub points: [[f64; N]; 4],
}

/// The place of a curve that is nearest to a point.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Nearest<const N: usize> {
    /// How far along the curve, as [`Bezier::at`] and [`BezierPath::at`] take it.
    pub t: f64,
    /// The place.
    pub point: [f64; N],
    /// How far it is from the point.
    pub distance: f64,
}

fn mix<const N: usize>(a: [f64; N], b: [f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|i| if a[i] == b[i] { a[i] } else { a[i] * (1.0 - t) + b[i] * t })
}

fn size<const N: usize>(a: [f64; N]) -> f64 {
    a.iter().fold(0.0, |s, x| hypot(s, *x))
}

fn less<const N: usize>(a: [f64; N], b: [f64; N]) -> [f64; N] {
    std::array::from_fn(|i| a[i] - b[i])
}

impl<const N: usize> Bezier<N> {
    /// From its four points.
    pub const fn new(points: [[f64; N]; 4]) -> Bezier<N> {
        Bezier { points }
    }

    /// A straight line, along which it goes at the same speed.
    pub fn line(from: [f64; N], to: [f64; N]) -> Bezier<N> {
        Bezier { points: [from, mix(from, to, 1.0 / 3.0), mix(from, to, 2.0 / 3.0), to] }
    }

    /// A curve with one point between its ends, as in TrueType fonts: the same curve with two.
    pub fn quadratic([a, b, c]: [[f64; N]; 3]) -> Bezier<N> {
        Bezier { points: [a, mix(a, b, 2.0 / 3.0), mix(c, b, 2.0 / 3.0), c] }
    }

    /// The place at `t`, from 0 at the beginning to 1 at the end. Equal steps of `t` are not equally long: for that, see [`t_at`](Bezier::t_at).
    pub fn at(&self, t: f64) -> [f64; N] {
        self.split(t).0.points[3]
    }

    /// Where it goes at `t`, and how fast: how much the place changes for each 1 of `t`.
    pub fn velocity(&self, t: f64) -> [f64; N] {
        let [a, b, c, d] = self.points;
        let (p, q, r) = (less(b, a), less(c, b), less(d, c));
        mix(mix(p, q, t), mix(q, r, t), t).map(|v| 3.0 * v)
    }

    /// How the velocity changes at `t`.
    pub fn acceleration(&self, t: f64) -> [f64; N] {
        let [a, b, c, d] = self.points;
        let (p, q) = (less(less(c, b), less(b, a)), less(less(d, c), less(c, b)));
        mix(p, q, t).map(|v| 6.0 * v)
    }

    /// The part up to `t`, and the part from there on. Together they are the same curve.
    pub fn split(&self, t: f64) -> (Bezier<N>, Bezier<N>) {
        let [a, b, c, d] = self.points;
        let (p, q, r) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
        let (u, v) = (mix(p, q, t), mix(q, r, t));
        let m = if t == 1.0 { d } else { mix(u, v, t) };
        (Bezier { points: [a, p, u, m] }, Bezier { points: [m, v, r, d] })
    }

    /// The part from one `t` to another; backwards if the second is less.
    pub fn part(&self, from: f64, to: f64) -> Bezier<N> {
        // each point is the curve's own rule with one place or the other for each of its three steps
        let [a, b, c, d] = self.points;
        let mixed = |s: f64, t: f64, u: f64| {
            let (p, q, r) = (mix(a, b, s), mix(b, c, s), mix(c, d, s));
            mix(mix(p, q, t), mix(q, r, t), u)
        };
        let ends = |t: f64| if t == 1.0 { d } else { mixed(t, t, t) };
        Bezier { points: [ends(from), mixed(from, from, to), mixed(from, to, to), ends(to)] }
    }

    /// The same curve from its end to its beginning.
    pub fn reversed(&self) -> Bezier<N> {
        let [a, b, c, d] = self.points;
        Bezier { points: [d, c, b, a] }
    }

    /// The corners of the smallest upright box around it: the least and the greatest of each coordinate.
    pub fn bounds(&self) -> ([f64; N], [f64; N]) {
        let [a, .., d] = self.points;
        let (mut low, mut high) = (a, a);
        for i in 0..N {
            let mut reach = |v: f64| {
                low[i] = low[i].min(v);
                high[i] = high[i].max(v);
            };
            reach(d[i]);
            // where this coordinate turns round
            let [p, q, r, s] = self.points.map(|p| p[i]);
            for t in turns(q - p, r - q, s - r).into_iter().flatten() {
                reach(self.at(t)[i]);
            }
        }
        (low, high)
    }

    /// How long it is, to about 11 digits. NaN or infinite if its points are not finite.
    pub fn length(&self) -> f64 {
        self.length_to(1.0)
    }

    /// How long the part up to `t` is.
    fn length_to(&self, t: f64) -> f64 {
        if self.points.iter().flatten().any(|x| x.is_nan()) {
            return f64::NAN;
        }
        // its velocity is 3 times a quadratic curve through these
        let [a, b, c, d] = self.points;
        let ways = [less(b, a), less(c, b), less(d, c)];
        let most = ways.iter().flatten().fold(0.0f64, |m, v| m.max(if v.is_nan() { f64::INFINITY } else { v.abs() }));
        if most == 0.0 || !most.is_finite() {
            return most;
        }
        // (made about 1 in size, so that no square is too large or too small)
        let speed = Speed(ways.map(|w| w.map(|v| v / most)));
        // Where the curve comes nearly to a stop its speed has an edge, which takes long to measure over: so it is taken in parts that end there.
        let mut places = speed.least();
        places.retain(|&p| p < t);
        places.insert(0, 0.0);
        places.push(t);
        places.windows(2).map(|w| speed.measured(w[0], w[1], 0)).sum::<f64>() * 3.0 * most
    }

    /// The `t` at which it is `distance` long from its beginning: 0 for less than 0, 1 for more than its length. For something that moves along it at an even speed.
    ///
    /// ```
    /// use brightkiln::num::interpolate::Bezier;
    /// let c = Bezier::new([[0.0], [0.0], [0.0], [8.0]]); // slow at first: at t it is 8 t^3 long
    /// assert!((c.t_at(1.0) - 0.5).abs() < 1e-12);
    /// ```
    pub fn t_at(&self, distance: f64) -> f64 {
        let all = self.length();
        if distance.is_nan() || all.is_nan() {
            return f64::NAN;
        }
        if distance <= 0.0 || all == 0.0 {
            return 0.0;
        }
        if distance >= all {
            return 1.0;
        }
        optimize::root(|t| self.length_to(t) - distance, 0.0, 1.0).map_or(f64::NAN, |r| r.x)
    }

    /// The place that is nearest to a point.
    ///
    /// ```
    /// use brightkiln::num::interpolate::Bezier;
    /// let c = Bezier::line([0.0, 0.0], [10.0, 0.0]);
    /// let n = c.nearest([4.0, 3.0]);
    /// assert!((n.t - 0.4).abs() < 1e-12 && (n.distance - 3.0).abs() < 1e-12);
    /// ```
    pub fn nearest(&self, to: [f64; N]) -> Nearest<N> {
        let near = |t: f64| {
            let point = self.at(t);
            Nearest { t, point, distance: size(less(point, to)) }
        };
        // The distance is least at an end, or where the way to the point is square to the curve: at a root of a polynomial of degree 5.
        let from = self.points.map(|p| less(p, to));
        let most = from.iter().flatten().fold(0.0f64, |m, v| m.max(v.abs()));
        let mut places = vec![1.0];
        if most > 0.0 && most.is_finite() {
            let mut across = [0.0; 6];
            for i in 0..N {
                let [a, b, c, d] = from.map(|p| p[i] / most);
                // the curve by powers of t, the highest first
                let powers = [d - a - 3.0 * (c - b), 3.0 * (c - b - (b - a)), 3.0 * (b - a), a];
                for (j, x) in powers.iter().enumerate() {
                    for (k, y) in powers[..3].iter().enumerate() {
                        across[j + k] += x * y * (3 - k) as f64;
                    }
                }
            }
            places.extend(roots_within(&across));
        }
        places.into_iter().map(near).fold(near(0.0), |best, n| if n.distance < best.distance { n } else { best })
    }

    /// Points on it, the two ends among them, so that straight lines between them are nowhere further from it than `within`. No more than 1,025.
    pub fn flat(&self, within: f64) -> Vec<[f64; N]> {
        // a line between places h apart is off by at most h^2 / 8 times the greatest acceleration
        let bend = size(self.acceleration(0.0)).max(size(self.acceleration(1.0)));
        let n = if bend == 0.0 { 1.0 } else { (bend / (8.0 * within.max(0.0))).sqrt().ceil() };
        let n = if n.is_finite() { n.clamp(1.0, 1024.0) } else { 1024.0 };
        (0..=n as usize).map(|i| self.at(i as f64 / n)).collect()
    }
}

/// Gauss' rule with 10 points: the places on one side of the middle, and their weights.
const GAUSS: [(f64, f64); 5] = [
    (0.14887433898163122, 0.29552422471475287),
    (0.4333953941292472, 0.26926671930999635),
    (0.6794095682990244, 0.21908636251598204),
    (0.8650633666889845, 0.1494513491505806),
    (0.9739065285171717, 0.06667134430868814),
];

/// The velocity of a curve without its factor 3: a quadratic curve through three points.
struct Speed<const N: usize>([[f64; N]; 3]);

impl<const N: usize> Speed<N> {
    /// Where between 0 and 1 it is slower than around there, in order, and where it is faster.
    fn least(&self) -> Vec<f64> {
        let [p, q, r] = self.0;
        // the velocity is u t^2 + v t + p; the slope of half its square is a cubic curve
        let u: [f64; N] = std::array::from_fn(|i| p[i] - 2.0 * q[i] + r[i]);
        let v: [f64; N] = std::array::from_fn(|i| 2.0 * (q[i] - p[i]));
        let dot = |a: [f64; N], b: [f64; N]| a.iter().zip(&b).map(|(a, b)| a * b).sum::<f64>();
        roots_within(&[2.0 * dot(u, u), 3.0 * dot(u, v), dot(v, v) + 2.0 * dot(u, p), dot(v, p)])
    }

    /// The integral of the speed, whose greatest value is about 1.
    fn measured(&self, from: f64, to: f64, deep: u32) -> f64 {
        let middle = (from + to) * 0.5;
        let two = self.gauss(from, middle) + self.gauss(middle, to);
        if (self.gauss(from, to) - two).abs() > 1e-14 * two + 1e-17 && deep < 40 {
            return self.measured(from, middle, deep + 1) + self.measured(middle, to, deep + 1);
        }
        two
    }

    /// The same by Gauss' rule with 10 points.
    fn gauss(&self, from: f64, to: f64) -> f64 {
        let (middle, half) = ((from + to) * 0.5, (to - from) * 0.5);
        let [p, q, r] = self.0;
        let at = |t: f64| size(mix(mix(p, q, t), mix(q, r, t), t));
        GAUSS.iter().map(|(x, w)| w * (at(middle - half * x) + at(middle + half * x))).sum::<f64>() * half
    }
}

/// Where `p (1 - t)^2 + 2 q t (1 - t) + r t^2` is 0 between 0 and 1.
fn turns(p: f64, q: f64, r: f64) -> [Option<f64>; 2] {
    let most = p.abs().max(q.abs()).max(r.abs());
    let (p, q, r) = (p / most, q / most, r / most);
    let (a, b) = (p - 2.0 * q + r, p - q);
    let square = b * b - a * p;
    if square < 0.0 || square.is_nan() {
        return [None; 2];
    }
    // (the way that does not take nearly equal numbers from one another)
    let s = b + if b < 0.0 { -square.sqrt() } else { square.sqrt() };
    [s / a, p / s].map(|t| Some(t).filter(|t| *t > 0.0 && *t < 1.0))
}

/// Where a polynomial, its highest power first, changes its sign between 0 and 1, in order. Between two places where its slope does, it does so at most once.
fn roots_within(c: &[f64]) -> Vec<f64> {
    let top = c.len().saturating_sub(1);
    if top == 0 {
        return vec![];
    }
    let slope: Vec<f64> = c[..top].iter().enumerate().map(|(i, c)| c * (top - i) as f64).collect();
    let mut places = roots_within(&slope);
    places.insert(0, 0.0);
    places.push(1.0);
    let at = |t: f64| c.iter().fold(0.0, |s, c| s * t + c);
    let mut found = vec![];
    for w in places.windows(2) {
        if (at(w[0]) < 0.0) != (at(w[1]) < 0.0) {
            found.extend(optimize::root(at, w[0], w[1]).ok().map(|r| r.x).filter(|t| *t > 0.0 && *t < 1.0));
        }
    }
    found
}

/// Bézier curves one after another, each beginning where the last one ends.
///
/// ```
/// use brightkiln::num::interpolate::BezierPath;
/// let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
/// let ring = BezierPath::through(&corners, true)?;
/// assert_eq!(ring.curves().len(), 4);
/// assert_eq!(ring.at(0.25), [10.0, 0.0]);
/// // 100 beads on it, equally far apart
/// let beads = ring.even(100)?;
/// assert_eq!(beads.len(), 100);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct BezierPath<const N: usize> {
    curves: Vec<Bezier<N>>,
    /// How long it is up to the end of each.
    lengths: Vec<f64>,
}

impl<const N: usize> BezierPath<N> {
    /// From curves of which each begins exactly where the last one ends.
    pub fn new(curves: Vec<Bezier<N>>) -> Result<BezierPath<N>, NumError> {
        if curves.is_empty() || curves.iter().flat_map(|c| c.points).flatten().any(|x| !x.is_finite()) {
            return Err(NumError::invalid("a path has one curve or more, with finite points"));
        }
        if let Some(i) = curves.windows(2).position(|w| w[0].points[3] != w[1].points[0]) {
            return Err(NumError::invalid(format!(
                "curve {} begins at {:?}, not where the last one ends, at {:?}",
                i + 1,
                curves[i + 1].points[0],
                curves[i].points[3]
            )));
        }
        let mut sum = 0.0;
        let lengths: Vec<f64> = curves
            .iter()
            .map(|c| {
                sum += c.length();
                sum
            })
            .collect();
        if !sum.is_finite() {
            return Err(NumError::invalid("a path too long to be measured"));
        }
        Ok(BezierPath { curves, lengths })
    }

    /// A smooth path through points, or a ring back to the first if `closed`. A point that is there twice in a row counts once.
    ///
    /// Each point pulls only on the curves next to it, and there are no loops or peaks that the points do not have (Catmull and Rom's curves, with the distances' roots as times).
    pub fn through(points: &[[f64; N]], closed: bool) -> Result<BezierPath<N>, NumError> {
        let mut p = points.to_vec();
        p.dedup();
        while closed && p.len() > 1 && p.first() == p.last() {
            p.pop();
        }
        if p.len() < 2 || (closed && p.len() < 3) {
            return Err(NumError::invalid("a path through points needs two different ones, and a ring three"));
        }
        let n = p.len();
        let gaps = if closed { n } else { n - 1 };
        // how long each gap takes
        let times: Vec<f64> = (0..gaps).map(|i| size(less(p[(i + 1) % n], p[i])).sqrt()).collect();
        // the velocity at each point: of the parabola through it and its neighbours
        let through = |a: usize, b: usize, c: usize, s: f64, t: f64| -> [f64; N] {
            std::array::from_fn(|i| {
                let (u, v) = ((p[b][i] - p[a][i]) / s, (p[c][i] - p[b][i]) / t);
                (u * t + v * s) / (s + t)
            })
        };
        let velocity = |i: usize| -> [f64; N] {
            if closed {
                through((i + n - 1) % n, i, (i + 1) % n, times[(i + n - 1) % n], times[i])
            } else if n == 2 {
                less(p[1], p[0]).map(|d| d / times[0])
            } else if i == 0 || i == n - 1 {
                // the same parabola as at the next point
                let (a, k) = if i == 0 { (0, 0) } else { (n - 3, n - 2) };
                let m = through(a, a + 1, a + 2, times[a], times[a + 1]);
                std::array::from_fn(|j| 2.0 * (p[k + 1][j] - p[k][j]) / times[k] - m[j])
            } else {
                through(i - 1, i, i + 1, times[i - 1], times[i])
            }
        };
        let curves = (0..gaps)
            .map(|i| {
                let j = (i + 1) % n;
                let (u, v, t) = (velocity(i), velocity(j), times[i] / 3.0);
                Bezier {
                    points: [
                        p[i],
                        std::array::from_fn(|k| p[i][k] + u[k] * t),
                        std::array::from_fn(|k| p[j][k] - v[k] * t),
                        p[j],
                    ],
                }
            })
            .collect();
        BezierPath::new(curves)
    }

    /// Its curves.
    pub fn curves(&self) -> &[Bezier<N>] {
        &self.curves
    }

    /// The curve at `t` from 0 to 1, and how far along that is.
    fn find(&self, t: f64) -> (usize, f64) {
        let n = self.curves.len();
        let t = t.clamp(0.0, 1.0) * n as f64;
        let i = (t as usize).min(n - 1);
        (i, t - i as f64)
    }

    /// The place at `t`, from 0 at the beginning to 1 at the end; each curve has an equal part of that. NaN for NaN.
    pub fn at(&self, t: f64) -> [f64; N] {
        let (i, t) = self.find(t);
        self.curves[i].at(t)
    }

    /// Where it goes at `t`: how much the place changes for each 1 of `t`.
    pub fn velocity(&self, t: f64) -> [f64; N] {
        let (i, t) = self.find(t);
        self.curves[i].velocity(t).map(|v| v * self.curves.len() as f64)
    }

    /// How long it is.
    pub fn length(&self) -> f64 {
        self.lengths[self.lengths.len() - 1]
    }

    /// The `t` at which it is `distance` long from its beginning: 0 for less than 0, 1 for more than its length.
    pub fn t_at(&self, distance: f64) -> f64 {
        if distance.is_nan() {
            return distance;
        }
        let i = self.lengths.partition_point(|&l| l < distance);
        if i == self.curves.len() {
            return 1.0;
        }
        let before = if i == 0 { 0.0 } else { self.lengths[i - 1] };
        (i as f64 + self.curves[i].t_at(distance - before)) / self.curves.len() as f64
    }

    /// `n` places on it, equally far apart along it: with both ends if the ends differ, and round a ring with one distance from the last to the first.
    pub fn even(&self, n: usize) -> Result<Vec<[f64; N]>, NumError> {
        let mut out = super::super::array::room(n)?;
        let ring = self.curves[0].points[0] == self.curves[self.curves.len() - 1].points[3];
        let gaps = if ring { n } else { n.saturating_sub(1) }.max(1) as f64;
        out.extend((0..n).map(|i| self.at(self.t_at(self.length() * (i as f64 / gaps)))));
        Ok(out)
    }

    /// The corners of the smallest upright box around it.
    pub fn bounds(&self) -> ([f64; N], [f64; N]) {
        let (mut low, mut high) = self.curves[0].bounds();
        for c in &self.curves[1..] {
            let (l, h) = c.bounds();
            low = std::array::from_fn(|i| low[i].min(l[i]));
            high = std::array::from_fn(|i| high[i].max(h[i]));
        }
        (low, high)
    }

    /// The place that is nearest to a point.
    pub fn nearest(&self, to: [f64; N]) -> Nearest<N> {
        let mut best: Option<Nearest<N>> = None;
        for (i, c) in self.curves.iter().enumerate() {
            let n = c.nearest(to);
            if best.is_none_or(|b| n.distance < b.distance) {
                best = Some(Nearest { t: (i as f64 + n.t) / self.curves.len() as f64, ..n });
            }
        }
        best.unwrap_or(Nearest { t: f64::NAN, point: [f64::NAN; N], distance: f64::NAN })
    }

    /// Points on it, so that straight lines between them are nowhere further from it than `within`: for drawing it. No more than 1,024 for each curve, and one.
    pub fn flat(&self, within: f64) -> Vec<[f64; N]> {
        let mut out = vec![self.curves[0].points[0]];
        for c in &self.curves {
            out.extend(&c.flat(within)[1..]);
        }
        out
    }
}

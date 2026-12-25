//! Paths and their coverage: the shapes selections and painting draw, filled with brightkiln's own rasterizer, and
//! their outlines stroked ([`Path::stroked`] with a [`LineStyle`]: width, [`Join`]s and [`Cap`]s).
//!
//! A [`Path`] is a set of subpaths made of lines and quadratic and cubic Bézier curves, plus rectangles, ellipses
//! and polygons. For filling every subpath counts as closed. [`coverage`] gives, for each pixel of a rectangle,
//! how much of it the path covers:
//!
//! - **antialiased**: the area of the path inside the pixel, each part counted by its winding number (the number
//!   of times the outline goes around it, counter-clockwise positive), the total's magnitude capped at 1. For a
//!   shape whose outline does not cross itself this is exactly the shape's area inside the pixel; where a
//!   self-crossing outline (a lasso drawn in a figure eight, say) overlaps itself, the overlap counts fully and
//!   a pixel holding a crossing gets the capped sum of its parts.
//! - **not antialiased**: 1 where the winding number at the pixel's centre is not 0 (the nonzero rule), else 0.
//!   A centre exactly on an edge belongs to the side the edge's left-to-right order puts it on: an edge crossing
//!   the centre's row at `x` counts for centres right of `x` (`x < x_c`).
//!
//! Curves are flattened into lines before drawing: quadratics and cubics by uniform steps whose largest
//! distance from the curve is at most 1/64 pixel, ellipses through points exactly on them (from the rational
//! parametrization of the circle, no trigonometry) at most 1/64 pixel from the arcs between them, so an
//! ellipse's drawn area is within 1/64 times its perimeter of the true one. Only additions, multiplications,
//! divisions and square roots are used, in 64-bit floats: results are the same on every machine.
//!
//! ```
//! use brightkiln::imaging::path::{coverage, Path};
//! use brightkiln::Rect;
//!
//! let mut p = Path::new();
//! p.rect(0.5, 0.0, 2.0, 1.0); // half of pixel 0, all of pixel 1, half of pixel 2
//! let c = coverage(&p, Rect { x: 0, y: 0, w: 4, h: 1 }, true).unwrap();
//! let v: Vec<f32> = (0..4).map(|x| c.get_pixel(x, 0).unwrap()[0]).collect();
//! assert_eq!(v, [0.5, 1.0, 0.5, 0.0]);
//! ```

use super::{ColorSpace, Depth, ImagingError, Mode, PixelFormat, Raster};
use crate::surface::Rect;

/// The most points a path may hold once flattened.
const MAX_POINTS: usize = 1 << 20;
/// The largest coordinate magnitude a path takes (f32 holds every whole number up to it).
const MAX_COORD: f32 = 16_777_216.0;
/// The largest distance between a curve and the lines drawn for it, in pixels.
const TOLERANCE: f64 = 1.0 / 64.0;
/// The most pixel rows a path's edges may cross, summed over the edges (what drawing costs).
const MAX_WORK: u64 = 1 << 31;
/// Rows drawn at once.
const BAND: usize = 64;

/// A path: subpaths of lines and curves, flattened as they are added (see the [module documentation](self)).
///
/// The drawing calls never fail: a coordinate that is not finite or larger than 2²⁴ in magnitude, or more than
/// 2²⁰ points in all, is kept as the path's error, which [`Path::check`] and [`coverage`] give.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    subs: Vec<Vec<[f64; 2]>>,
    /// Whether each subpath was closed ([`Path::close`]): filling counts every subpath as closed, stroking only
    /// these.
    closed: Vec<bool>,
    /// The current subpath is open (lines go on from its last point).
    open: bool,
    /// The point the next subpath starts from after `close` (the closed subpath's first point).
    start: Option<[f64; 2]>,
    points: usize,
    err: Option<String>,
}

impl Path {
    /// An empty path.
    pub fn new() -> Path {
        Path::default()
    }

    /// A closed polygon through `points` (fewer than three points cover nothing).
    pub fn polygon(points: &[[f32; 2]]) -> Path {
        let mut p = Path::new();
        p.add_polygon(points);
        p
    }

    fn ok(&mut self, x: f32, y: f32) -> Option<[f64; 2]> {
        if self.err.is_some() {
            return None;
        }
        if !(x.is_finite() && y.is_finite()) || x.abs() > MAX_COORD || y.abs() > MAX_COORD {
            self.err = Some(format!("a path coordinate is not finite or larger than 2^24: ({x}, {y})"));
            return None;
        }
        Some([x as f64, y as f64])
    }

    fn push(&mut self, p: [f64; 2]) {
        if self.err.is_some() {
            return;
        }
        self.points += 1;
        if self.points > MAX_POINTS {
            self.err = Some(format!("a path holds more than {MAX_POINTS} points"));
            return;
        }
        if let Some(s) = self.subs.last_mut().filter(|_| self.open) {
            s.push(p);
        } else {
            self.subs.push(vec![p]);
            self.closed.push(false);
            self.open = true;
        }
    }

    fn last(&self) -> Option<[f64; 2]> {
        if self.open {
            self.subs.last().and_then(|s| s.last().copied())
        } else {
            self.start
        }
    }

    /// Starts a new subpath at `(x, y)`.
    pub fn move_to(&mut self, x: f32, y: f32) {
        if let Some(p) = self.ok(x, y) {
            self.open = false;
            self.start = None;
            self.push(p);
        }
    }

    /// A line from the current point to `(x, y)` (from `(x, y)` itself when there is none: it then starts a
    /// subpath).
    pub fn line_to(&mut self, x: f32, y: f32) {
        if let Some(p) = self.ok(x, y) {
            self.start_from_last();
            self.push(p);
        }
    }

    fn start_from_last(&mut self) {
        if !self.open {
            if let Some(s) = self.start.take() {
                self.push(s);
            }
        }
    }

    /// A quadratic Bézier curve from the current point through the control point `(cx, cy)` to `(x, y)`.
    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (Some(c), Some(e)) = (self.ok(cx, cy), self.ok(x, y)) else { return };
        self.start_from_last();
        let Some(s) = self.last() else {
            self.push(e);
            return;
        };
        let dd = [s[0] - 2.0 * c[0] + e[0], s[1] - 2.0 * c[1] + e[1]];
        let n = steps((dd[0] * dd[0] + dd[1] * dd[1]).sqrt() / (4.0 * TOLERANCE));
        for k in 1..=n {
            let t = k as f64 / n as f64;
            let u = 1.0 - t;
            let p =
                [u * u * s[0] + 2.0 * u * t * c[0] + t * t * e[0], u * u * s[1] + 2.0 * u * t * c[1] + t * t * e[1]];
            self.push(if k == n { e } else { p });
        }
    }

    /// A cubic Bézier curve from the current point through `(c1x, c1y)` and `(c2x, c2y)` to `(x, y)`.
    pub fn cubic_to(&mut self, c1: [f32; 2], c2: [f32; 2], x: f32, y: f32) {
        let (Some(a), Some(b), Some(e)) = (self.ok(c1[0], c1[1]), self.ok(c2[0], c2[1]), self.ok(x, y)) else {
            return;
        };
        self.start_from_last();
        let Some(s) = self.last() else {
            self.push(e);
            return;
        };
        let d1 = [s[0] - 2.0 * a[0] + b[0], s[1] - 2.0 * a[1] + b[1]];
        let d2 = [a[0] - 2.0 * b[0] + e[0], a[1] - 2.0 * b[1] + e[1]];
        let m = (d1[0] * d1[0] + d1[1] * d1[1]).max(d2[0] * d2[0] + d2[1] * d2[1]).sqrt();
        let n = steps(0.75 * m / TOLERANCE);
        for k in 1..=n {
            let t = k as f64 / n as f64;
            let u = 1.0 - t;
            let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            let p = [w0 * s[0] + w1 * a[0] + w2 * b[0] + w3 * e[0], w0 * s[1] + w1 * a[1] + w2 * b[1] + w3 * e[1]];
            self.push(if k == n { e } else { p });
        }
    }

    /// Closes the current subpath (a line back to its first point); the next line starts from that point.
    pub fn close(&mut self) {
        if self.open {
            if let Some(c) = self.closed.last_mut() {
                *c = true;
            }
            self.open = false;
            self.start = self.subs.last().and_then(|s| s.first().copied());
        }
    }

    /// Adds a closed polygon through `points` as a subpath of its own.
    pub fn add_polygon(&mut self, points: &[[f32; 2]]) {
        let mut first = true;
        for p in points {
            if first {
                self.move_to(p[0], p[1]);
                first = false;
            } else {
                self.line_to(p[0], p[1]);
            }
        }
        self.close();
    }

    /// Adds a rectangle as a closed subpath (a negative width or height covers nothing).
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if w <= 0.0 || h <= 0.0 {
            self.check_values(&[x, y, w, h]);
            return;
        }
        self.add_polygon(&[[x, y], [x + w, y], [x + w, y + h], [x, y + h]]);
    }

    /// Adds the ellipse filling the rectangle `(x, y, w, h)` as a closed subpath (see the
    /// [module documentation](self) for how it is drawn; a negative width or height covers nothing).
    pub fn ellipse(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.check_values(&[x, y, w, h, x + w, y + h]);
        if self.err.is_some() || w <= 0.0 || h <= 0.0 {
            return;
        }
        let (rx, ry) = (w as f64 / 2.0, h as f64 / 2.0);
        let (cx, cy) = (x as f64 + rx, y as f64 + ry);
        // the quarter's parameter t gives the angle 2·atan(t), whose step is at most 2/n: a chord's sagitta is
        // then at most r / (2 n²), at most TOLERANCE for n ≥ 2·sqrt(r / (2·TOLERANCE))
        let r = rx.max(ry);
        let n = steps(2.0 * (r / (2.0 * TOLERANCE)).sqrt()).max(2);
        if self.points + 4 * n > MAX_POINTS {
            self.err = Some(format!("a path holds more than {MAX_POINTS} points"));
            return;
        }
        self.open = false;
        self.start = None;
        let mut q = Vec::with_capacity(n);
        for k in 0..n {
            let t = k as f64 / n as f64;
            let d = 1.0 + t * t;
            q.push(((1.0 - t * t) / d, 2.0 * t / d));
        }
        for quarter in 0..4 {
            for &(c, s) in &q {
                let (u, v) = match quarter {
                    0 => (c, s),
                    1 => (-s, c),
                    2 => (-c, -s),
                    _ => (s, -c),
                };
                self.push([cx + rx * u, cy + ry * v]);
            }
        }
        self.close();
    }

    fn check_values(&mut self, v: &[f32]) {
        for p in v.chunks(2) {
            if self.ok(p[0], *p.get(1).unwrap_or(&0.0)).is_none() {
                return;
            }
        }
    }

    /// The path's error (a coordinate out of range, too many points), if any.
    pub fn check(&self) -> Result<(), ImagingError> {
        match &self.err {
            Some(e) => Err(ImagingError::invalid(e.clone())),
            None => Ok(()),
        }
    }

    /// Whether the path holds no points.
    pub fn is_empty(&self) -> bool {
        self.points == 0
    }

    /// How many points the path holds once flattened.
    pub fn len(&self) -> usize {
        self.points
    }

    /// The smallest rectangle of whole pixels holding every point (`None` for an empty path).
    pub fn bounds(&self) -> Option<Rect> {
        let mut b: Option<[f64; 4]> = None;
        for p in self.subs.iter().flatten() {
            b = Some(match b {
                None => [p[0], p[1], p[0], p[1]],
                Some(q) => [q[0].min(p[0]), q[1].min(p[1]), q[2].max(p[0]), q[3].max(p[1])],
            });
        }
        let b = b?;
        let (x0, y0) = (b[0].floor(), b[1].floor());
        let (x1, y1) = (b[2].ceil().max(x0 + 1.0), b[3].ceil().max(y0 + 1.0));
        Some(Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 })
    }

    /// Every edge (closing ones included), in path order.
    fn edges(&self) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
        self.subs.iter().filter(|s| s.len() > 1).flat_map(|s| (0..s.len()).map(move |i| (s[i], s[(i + 1) % s.len()])))
    }
}

// ------------------------------------------------------------------ stroking (0.34)

/// The widest stroke.
const MAX_WIDTH: f32 = 4096.0;

/// How the outline of a stroke turns at a corner.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Join {
    /// The two edges extended until they meet, unless the miter would be longer than `limit` times the width
    /// (`1 / sin(φ / 2)` for an angle `φ` between the lines; 1 to 100): then [`Join::Bevel`].
    Miter(f32),
    /// An arc around the corner.
    Round,
    /// The two edges' ends joined by a straight line.
    Bevel,
}

/// How an open line of a stroke ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cap {
    /// Square at the end point.
    #[default]
    Butt,
    /// A half disc around the end point.
    Round,
    /// Square, half the width past the end point.
    Square,
}

/// How a path is stroked ([`Path::stroked`]): its width and how it turns and ends.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LineStyle {
    /// The width in pixels, 0 to 4096 (default 1).
    pub width: f32,
    /// The joins (default a miter of limit 4).
    pub join: Join,
    /// The caps of open lines (default butt).
    pub cap: Cap,
}

impl Default for LineStyle {
    fn default() -> LineStyle {
        LineStyle { width: 1.0, join: Join::Miter(4.0), cap: Cap::Butt }
    }
}

impl LineStyle {
    /// A style of this width, mitered joins (limit 4) and butt caps.
    pub fn new(width: f32) -> LineStyle {
        LineStyle { width, ..LineStyle::default() }
    }

    /// Checks the values: a width of 0 to 4096, a miter limit of 1 to 100.
    pub fn check(&self) -> Result<(), ImagingError> {
        if !(self.width.is_finite() && (0.0..=MAX_WIDTH).contains(&self.width)) {
            return Err(ImagingError::invalid("a line's width is 0 to 4096 pixels"));
        }
        if let Join::Miter(l) = self.join {
            if !(l.is_finite() && (1.0..=100.0).contains(&l)) {
                return Err(ImagingError::invalid("a miter limit is 1 to 100"));
            }
        }
        Ok(())
    }
}

type P = [f64; 2];

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn mul(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn unit(a: P) -> P {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l]
}

/// `a` turned a quarter (`(x, y)` to `(−y, x)`): the left normal of a direction.
fn left(a: P) -> P {
    [-a[1], a[0]]
}

/// The arc around `c` of radius `h` from direction `u` to `v` (unit vectors less than half a turn apart, the arc
/// the shorter way), as points after its start, at most [`TOLERANCE`] from the arc (halved until then).
fn arc(out: &mut Vec<P>, c: P, h: f64, u: P, v: P, depth: u32) {
    let m = add(u, v);
    let l = dot(m, m).sqrt();
    if depth >= 24 || h * (1.0 - l / 2.0) <= TOLERANCE || l == 0.0 {
        out.push(add(c, mul(v, h)));
        return;
    }
    let m = [m[0] / l, m[1] / l];
    arc(out, c, h, u, m, depth + 1);
    arc(out, c, h, m, v, depth + 1);
}

/// The corner at `p` of a side of a stroke walked from direction `a` to direction `b` (its offset `h` along each
/// direction's left normal), as points after the offset end of the line before it.
fn corner(out: &mut Vec<P>, p: P, a: P, b: P, h: f64, join: Join) {
    let (na, nb) = (left(a), left(b));
    let (c, d) = (cross(a, b), dot(a, b));
    if c == 0.0 && d > 0.0 {
        out.push(add(p, mul(nb, h)));
        return;
    }
    if c > 0.0 {
        // the inner side: through the corner itself, so the outline never cuts into the stroke
        out.push(p);
        out.push(add(p, mul(nb, h)));
        return;
    }
    match join {
        Join::Bevel => out.push(add(p, mul(nb, h))),
        Join::Miter(limit) => {
            let k = 1.0 + dot(na, nb);
            // the miter's length over the width is 1 / cos(θ / 2) = sqrt(2 / (1 + na·nb))
            if k > 0.0 && 2.0 <= (limit as f64) * (limit as f64) * k {
                out.push(add(p, mul(add(na, nb), h / k)));
            }
            out.push(add(p, mul(nb, h)));
        }
        Join::Round => {
            if d < 0.0 {
                // more than a quarter turn: through its middle first. Turning almost straight back, the normals' sum is
                // nothing but rounding and could point anywhere; the directions' difference is the same way and is long.
                let sum = add(na, nb);
                let m = if dot(sum, sum) > 1e-8 { unit(sum) } else { unit(sub(a, b)) };
                arc(out, p, h, na, m, 0);
                arc(out, p, h, m, nb, 0);
            } else {
                arc(out, p, h, na, nb, 0);
            }
        }
    }
}

/// The cap at end point `p` of a line going in direction `d`: from its left offset (already given) to its right.
fn cap(out: &mut Vec<P>, p: P, d: P, h: f64, cap: Cap) {
    let n = left(d);
    match cap {
        Cap::Butt => out.push(sub(p, mul(n, h))),
        Cap::Square => {
            let e = add(p, mul(d, h));
            out.push(add(e, mul(n, h)));
            out.push(sub(e, mul(n, h)));
            out.push(sub(p, mul(n, h)));
        }
        Cap::Round => {
            arc(out, p, h, n, d, 0);
            arc(out, p, h, d, mul(n, -1.0), 0);
        }
    }
}

/// Twice a loop's signed area (the shoelace sum).
fn twice_area(v: &[P]) -> f64 {
    (0..v.len()).map(|i| cross(v[i], v[(i + 1) % v.len()])).sum()
}

/// A loop turned to wind positively (so that every part of an outline adds up under the nonzero rule, overlapping
/// parts included).
fn positive(mut v: Vec<P>) -> Vec<P> {
    if twice_area(&v) < 0.0 {
        v.reverse();
    }
    v
}

impl Path {
    /// Adds a closed subpath of points already checked (no conversion).
    fn add_raw(&mut self, pts: &[P]) {
        if pts.len() < 3 || self.err.is_some() {
            return;
        }
        if self.points + pts.len() > MAX_POINTS {
            self.err = Some(format!("a path holds more than {MAX_POINTS} points"));
            return;
        }
        self.open = false;
        self.start = None;
        for &p in pts {
            self.push(p);
        }
        self.close();
    }

    /// The outline of the path stroked with `style`, as a path to fill (the nonzero rule): each subpath's lines
    /// widened to `style.width`, centred on them, turning at corners by `style.join` (on the outer side; the inner
    /// side goes through the corner) and, for subpaths not closed, ending in `style.cap`. A subpath of one point
    /// (or of points all the same) is a dot for round and square caps (a disc, or a square on the axes) and nothing
    /// for butt caps. Where the outline overlaps itself (inner corners of sharp turns, lines crossing or shorter than
    /// the width) coverage counts the parts' sum, capped at 1, as for any path; every part winds the same way, so parts
    /// of different subpaths add up rather than cancel. The path's own error, a bad style
    /// or an outline of more than 2²⁰ points is kept as the result's error.
    pub fn stroked(&self, style: &LineStyle) -> Path {
        let mut out = Path::new();
        if let Some(e) = &self.err {
            out.err = Some(e.clone());
            return out;
        }
        if let Err(e) = style.check() {
            out.err = Some(e.message);
            return out;
        }
        let h = style.width as f64 / 2.0;
        if h == 0.0 {
            return out;
        }
        for (s, &closed) in self.subs.iter().zip(&self.closed) {
            // consecutive points the same count once (and the last when it is the first again, closed)
            let mut pts: Vec<P> = Vec::with_capacity(s.len());
            for &p in s {
                if pts.last() != Some(&p) {
                    pts.push(p);
                }
            }
            if closed && pts.len() > 1 && pts.first() == pts.last() {
                pts.pop();
            }
            // a closed back-and-forth is the line with its joins as caps
            let (closed, end) = match (closed && pts.len() == 2, style.join) {
                (true, Join::Round) => (false, Cap::Round),
                (true, _) => (false, Cap::Butt),
                _ => (closed, style.cap),
            };
            match pts.len() {
                0 => {}
                1 => {
                    let p = pts[0];
                    match end {
                        Cap::Butt => {}
                        Cap::Square => out.add_raw(&positive(vec![
                            [p[0] - h, p[1] - h],
                            [p[0] + h, p[1] - h],
                            [p[0] + h, p[1] + h],
                            [p[0] - h, p[1] + h],
                        ])),
                        Cap::Round => {
                            let mut v = vec![[p[0] + h, p[1]]];
                            let q = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0], [1.0, 0.0]];
                            for w in q.windows(2) {
                                arc(&mut v, p, h, w[0], w[1], 0);
                            }
                            v.pop();
                            out.add_raw(&positive(v));
                        }
                    }
                }
                n => {
                    let segs = if closed { n } else { n - 1 };
                    let dirs: Vec<P> = (0..segs).map(|i| unit(sub(pts[(i + 1) % n], pts[i]))).collect();
                    if closed {
                        // two loops: the left side forwards, the right side backwards
                        let mut l = Vec::new();
                        for i in 0..n {
                            let (a, b) = (dirs[(i + segs - 1) % segs], dirs[i]);
                            l.push(add(pts[i], mul(left(a), h)));
                            corner(&mut l, pts[i], a, b, h, style.join);
                        }
                        let mut r = Vec::new();
                        for i in (0..n).rev() {
                            let (a, b) = (mul(dirs[i], -1.0), mul(dirs[(i + segs - 1) % segs], -1.0));
                            r.push(add(pts[i], mul(left(a), h)));
                            corner(&mut r, pts[i], a, b, h, style.join);
                        }
                        // the two loops wind opposite ways (a ring): the larger one positively
                        let (al, ar) = (twice_area(&l), twice_area(&r));
                        if (if al.abs() >= ar.abs() { al } else { ar }) < 0.0 {
                            l.reverse();
                            r.reverse();
                        }
                        out.add_raw(&l);
                        out.add_raw(&r);
                    } else {
                        // one loop: the left side, the end cap, the right side back, the start cap
                        let mut v = vec![add(pts[0], mul(left(dirs[0]), h))];
                        for i in 1..n - 1 {
                            v.push(add(pts[i], mul(left(dirs[i - 1]), h)));
                            corner(&mut v, pts[i], dirs[i - 1], dirs[i], h, style.join);
                        }
                        let last = dirs[segs - 1];
                        v.push(add(pts[n - 1], mul(left(last), h)));
                        cap(&mut v, pts[n - 1], last, h, end);
                        for i in (1..n - 1).rev() {
                            let (a, b) = (mul(dirs[i], -1.0), mul(dirs[i - 1], -1.0));
                            v.push(add(pts[i], mul(left(a), h)));
                            corner(&mut v, pts[i], a, b, h, style.join);
                        }
                        v.push(sub(pts[0], mul(left(dirs[0]), h)));
                        cap(&mut v, pts[0], mul(dirs[0], -1.0), h, end);
                        v.pop();
                        out.add_raw(&positive(v));
                    }
                }
            }
            if out.err.is_some() {
                break;
            }
        }
        out
    }
}

/// Uniform steps for a curve: `ceil(v)`, from 1 to 2¹⁶.
fn steps(v: f64) -> usize {
    if v.is_finite() {
        v.ceil().clamp(1.0, 65_536.0) as usize
    } else {
        65_536
    }
}

/// The coverage of `path` over `rect` (in canvas pixels): a grey 32-bit float raster of `rect`'s size, linear
/// (values as computed), antialiased or not as the [module documentation](self) says. Fails for the path's own
/// error, an empty rectangle, and a path whose edges cross more than 2³¹ pixel rows in all.
pub fn coverage(path: &Path, rect: Rect, antialias: bool) -> Result<Raster, ImagingError> {
    if rect.w <= 0 || rect.h <= 0 {
        return Err(ImagingError::invalid("the rectangle is empty"));
    }
    let fmt = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
    let mut out = Raster::new(rect.w as u32, rect.h as u32, fmt)?;
    let mut row = vec![0u8; rect.w as usize * 4];
    rows(path, rect, antialias, |y, c| {
        for (d, v) in row.as_chunks_mut::<4>().0.iter_mut().zip(c) {
            *d = v.to_ne_bytes();
        }
        out.put_row(0, y as u32, &row);
        Ok(())
    })?;
    Ok(out)
}

/// An edge in the rectangle's coordinates, top to bottom, with its direction.
#[derive(Clone, Copy, Debug)]
struct Edge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    dir: f64,
}

impl Edge {
    fn of(a: [f64; 2], b: [f64; 2], ox: f64, oy: f64) -> Option<Edge> {
        let (a, b) = ([a[0] - ox, a[1] - oy], [b[0] - ox, b[1] - oy]);
        if a[1] == b[1] {
            return None;
        }
        Some(if a[1] < b[1] {
            Edge { x0: a[0], y0: a[1], x1: b[0], y1: b[1], dir: 1.0 }
        } else {
            Edge { x0: b[0], y0: b[1], x1: a[0], y1: a[1], dir: -1.0 }
        })
    }

    fn x_at(&self, y: f64) -> f64 {
        if y <= self.y0 {
            self.x0
        } else if y >= self.y1 {
            self.x1
        } else {
            self.x0 + (y - self.y0) * (self.x1 - self.x0) / (self.y1 - self.y0)
        }
    }
}

/// Calls `f(row, coverage)` for each row of `rect`, top to bottom (`coverage` holds `rect.w` values).
pub(crate) fn rows(
    path: &Path,
    rect: Rect,
    antialias: bool,
    f: impl FnMut(usize, &[f32]) -> Result<(), ImagingError>,
) -> Result<(), ImagingError> {
    rows_of(&[path], rect, antialias, f)
}

/// [`rows`] of several paths drawn as one (their edges together, in order): what text layers draw glyphs with.
pub(crate) fn rows_of(
    paths: &[&Path],
    rect: Rect,
    antialias: bool,
    mut f: impl FnMut(usize, &[f32]) -> Result<(), ImagingError>,
) -> Result<(), ImagingError> {
    for p in paths {
        p.check()?;
    }
    let (w, h) = (rect.w.max(0) as usize, rect.h.max(0) as usize);
    let (ox, oy) = (rect.x as f64, rect.y as f64);
    let hf = h as f64;
    let mut edges = Vec::new();
    let mut work = 0u64;
    for (a, b) in paths.iter().flat_map(|p| p.edges()) {
        if let Some(e) = Edge::of(a, b, ox, oy) {
            if e.y1 <= 0.0 || e.y0 >= hf {
                continue;
            }
            let rows = (e.y1.min(hf).ceil() - e.y0.max(0.0).floor()) as u64;
            work = work.saturating_add(rows);
            edges.push(e);
        }
    }
    if work > MAX_WORK {
        return Err(ImagingError::limit("the path is too complex to draw (its edges cross too many rows)"));
    }
    if antialias {
        edges = clip_x(edges, w as f64);
    }
    // edges by their first band, then a list of those active in each band
    edges.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut active: Vec<Edge> = Vec::new();
    let mut next = 0;
    let stride = w + 2;
    let mut acc = vec![0f64; stride * BAND.min(h.max(1))];
    let mut out = vec![0f32; w];
    let mut band = 0;
    while band < h {
        let rows_here = BAND.min(h - band);
        let (b0, b1) = (band as f64, (band + rows_here) as f64);
        active.retain(|e| e.y1 > b0);
        while next < edges.len() && edges[next].y0 < b1 {
            active.push(edges[next]);
            next += 1;
        }
        acc[..stride * rows_here].iter_mut().for_each(|v| *v = 0.0);
        for e in &active {
            if e.y0 < b1 && e.y1 > b0 {
                if antialias {
                    area(&mut acc, stride, band, rows_here, e);
                } else {
                    centres(&mut acc, stride, band, rows_here, w, e);
                }
            }
        }
        for r in 0..rows_here {
            let line = &acc[r * stride..r * stride + w];
            let mut s = 0f64;
            for (o, a) in out.iter_mut().zip(line) {
                s += a;
                *o = if antialias {
                    s.abs().min(1.0) as f32
                } else if s.round() != 0.0 {
                    1.0
                } else {
                    0.0
                };
            }
            f(band + r, &out)?;
        }
        band += rows_here;
    }
    Ok(())
}

/// Cuts edges at `x = 0` and `x = w`: parts on the left become vertical at 0 (they cover every pixel to their
/// right), parts on the right are dropped (they cover no pixel of the rectangle).
fn clip_x(edges: Vec<Edge>, w: f64) -> Vec<Edge> {
    let mut out = Vec::with_capacity(edges.len());
    for e in edges {
        let mut ts = vec![0.0, 1.0];
        for xc in [0.0, w] {
            if (e.x0 - xc) * (e.x1 - xc) < 0.0 {
                ts.push((xc - e.x0) / (e.x1 - e.x0));
            }
        }
        ts.sort_by(f64::total_cmp);
        let at = |t: f64| -> [f64; 2] {
            if t == 0.0 {
                [e.x0, e.y0]
            } else if t == 1.0 {
                [e.x1, e.y1]
            } else {
                [e.x0 + t * (e.x1 - e.x0), e.y0 + t * (e.y1 - e.y0)]
            }
        };
        for p in ts.windows(2) {
            let (a, b) = (at(p[0]), at(p[1]));
            if b[1] <= a[1] {
                continue;
            }
            let mid = (a[0] + b[0]) / 2.0;
            if mid >= w {
                continue;
            }
            let (xa, xb) = if mid <= 0.0 { (0.0, 0.0) } else { (a[0].clamp(0.0, w), b[0].clamp(0.0, w)) };
            out.push(Edge { x0: xa, y0: a[1], x1: xb, y1: b[1], dir: e.dir });
        }
    }
    out
}

/// Adds an edge's signed areas to the rows of a band (`x` inside `[0, w]`): after a running sum along a row,
/// each pixel holds the winding-weighted area of the shape inside it.
fn area(acc: &mut [f64], stride: usize, band: usize, rows: usize, e: &Edge) {
    let dxdy = (e.x1 - e.x0) / (e.y1 - e.y0);
    let first = (e.y0.floor() as i64).max(band as i64) as usize;
    let last = (e.y1.ceil() as i64).min((band + rows) as i64) as usize;
    for y in first..last {
        let (ya, yb) = (e.y0.max(y as f64), e.y1.min((y + 1) as f64));
        if yb <= ya {
            continue;
        }
        let x = if ya == e.y0 { e.x0 } else { e.x0 + (ya - e.y0) * dxdy };
        let xn = if yb == e.y1 { e.x1 } else { e.x0 + (yb - e.y0) * dxdy };
        let d = (yb - ya) * e.dir;
        let base = (y - band) * stride;
        let line = &mut acc[base..base + stride];
        let (x0, x1) = if x < xn { (x, xn) } else { (xn, x) };
        let x0f = x0.floor();
        let x0i = x0f as usize;
        let x1c = x1.ceil();
        let x1i = x1c as usize;
        if x1i <= x0i + 1 {
            let xm = 0.5 * (x + xn) - x0f;
            line[x0i] += d - d * xm;
            line[x0i + 1] += d * xm;
        } else {
            let s = 1.0 / (x1 - x0);
            let fx0 = x0 - x0f;
            let a0 = 0.5 * s * (1.0 - fx0) * (1.0 - fx0);
            let fx1 = x1 - x1c + 1.0;
            let am = 0.5 * s * fx1 * fx1;
            line[x0i] += d * a0;
            if x1i == x0i + 2 {
                line[x0i + 1] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - fx0);
                line[x0i + 1] += d * (a1 - a0);
                for v in &mut line[x0i + 2..x1i - 1] {
                    *v += d * s;
                }
                let a2 = a1 + (x1i - x0i - 3) as f64 * s;
                line[x1i - 1] += d * (1.0 - a2 - am);
            }
            line[x1i] += d * am;
        }
    }
}

/// Adds an edge's crossings of the band's pixel-centre lines: after a running sum along a row, each pixel holds
/// the winding number at its centre.
fn centres(acc: &mut [f64], stride: usize, band: usize, rows: usize, w: usize, e: &Edge) {
    // centres y + 0.5 with y0 <= y + 0.5 < y1
    let first = ((e.y0 - 0.5).ceil() as i64).max(band as i64);
    let last = ((e.y1 - 0.5).ceil() as i64).min((band + rows) as i64);
    for y in first..last {
        let yc = y as f64 + 0.5;
        let xc = e.x_at(yc);
        // counts for the centres x + 0.5 > xc
        let i = (xc - 0.5).floor() + 1.0;
        let i = if i < 0.0 {
            0
        } else if i > w as f64 {
            w
        } else {
            i as usize
        };
        acc[(y as usize - band) * stride + i] += e.dir;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cov(p: &Path, w: i32, h: i32, aa: bool) -> Vec<f32> {
        let mut out = Vec::new();
        rows(p, Rect { x: 0, y: 0, w, h }, aa, |_, r| {
            out.extend_from_slice(r);
            Ok(())
        })
        .unwrap();
        out
    }

    #[test]
    fn a_rectangle_on_the_grid_is_exact() {
        let mut p = Path::new();
        p.rect(1.0, 1.0, 2.0, 2.0);
        let c = cov(&p, 4, 4, true);
        let want = [0., 0., 0., 0., 0., 1., 1., 0., 0., 1., 1., 0., 0., 0., 0., 0.];
        assert_eq!(c, want);
        assert_eq!(cov(&p, 4, 4, false), want);
    }

    #[test]
    fn a_triangle_has_its_area() {
        let p = Path::polygon(&[[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]]);
        let total: f32 = cov(&p, 4, 4, true).iter().sum();
        assert!((total - 8.0).abs() < 1e-5, "{total}");
    }

    #[test]
    fn both_orientations_and_offsets_cover_the_same() {
        let a = Path::polygon(&[[0.3, 0.2], [5.7, 1.1], [2.2, 6.9]]);
        let b = Path::polygon(&[[2.2, 6.9], [5.7, 1.1], [0.3, 0.2]]);
        assert_eq!(cov(&a, 8, 8, true), cov(&b, 8, 8, true));
        let mut shifted = Vec::new();
        rows(&a, Rect { x: -2, y: -3, w: 12, h: 12 }, true, |y, r| {
            if (3..11).contains(&y) {
                shifted.extend_from_slice(&r[2..10]);
            }
            Ok(())
        })
        .unwrap();
        let direct = cov(&a, 8, 8, true);
        for (s, d) in shifted.iter().zip(&direct) {
            assert!((s - d).abs() < 1e-6);
        }
    }

    #[test]
    fn bad_values_fail() {
        let mut p = Path::new();
        p.line_to(f32::NAN, 0.0);
        assert!(p.check().is_err());
        let mut p = Path::new();
        p.move_to(0.0, 0.0);
        p.line_to(3e7, 0.0);
        assert!(coverage(&p, Rect { x: 0, y: 0, w: 2, h: 2 }, true).is_err());
    }
}

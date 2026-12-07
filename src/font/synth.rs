//! Synthesized styles: an outline emboldened (its contours moved outwards) or sheared into an oblique, for text
//! that asks for bold or italic where the font set has no such face (piece 0.35 4a).

use super::{Outline, Segment};

/// How far a corner's turn may come back on itself before its point is left where it is (FreeType's −0.9375,
/// the cosine between the edges in and out).
const REVERSAL: f32 = -0.9375;

/// The orientation of all of an outline's contours together: true when clockwise (y up), as TrueType outlines are.
fn clockwise(contours: &[Vec<[f32; 2]>]) -> bool {
    let mut area = 0f64;
    for c in contours {
        for (i, p) in c.iter().enumerate() {
            let q = c[(i + 1) % c.len()];
            area += f64::from(p[0]) * f64::from(q[1]) - f64::from(q[0]) * f64::from(p[1]);
        }
    }
    area < 0.0
}

/// The outline's points, one list per contour (control points included, in order), and back.
fn points(segments: &[Segment]) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    for s in segments {
        match *s {
            Segment::Move(p) => out.push(vec![p]),
            Segment::Line(p) => out.last_mut().into_iter().for_each(|c| c.push(p)),
            Segment::Quad(a, p) => out.last_mut().into_iter().for_each(|c| c.extend([a, p])),
            Segment::Cubic(a, b, p) => out.last_mut().into_iter().for_each(|c| c.extend([a, b, p])),
            Segment::Close => {}
        }
    }
    out
}

fn rebuild(segments: &[Segment], contours: &[Vec<[f32; 2]>]) -> Vec<Segment> {
    // `points` gave one list per `Move`, in order: walk them with the segments.
    let mut contour: Option<&Vec<[f32; 2]>> = None;
    let mut k = 0usize;
    let mut started = 0usize;
    let next = |contour: Option<&Vec<[f32; 2]>>, k: &mut usize| {
        let p = contour.and_then(|c| c.get(*k)).copied().unwrap_or_default();
        *k += 1;
        p
    };
    let mut out = Vec::with_capacity(segments.len());
    for s in segments {
        let seg = match *s {
            Segment::Move(_) => {
                contour = contours.get(started);
                started += 1;
                k = 0;
                Segment::Move(next(contour, &mut k))
            }
            Segment::Line(_) => Segment::Line(next(contour, &mut k)),
            Segment::Quad(..) => {
                let a = next(contour, &mut k);
                Segment::Quad(a, next(contour, &mut k))
            }
            Segment::Cubic(..) => {
                let a = next(contour, &mut k);
                let b = next(contour, &mut k);
                Segment::Cubic(a, b, next(contour, &mut k))
            }
            Segment::Close => Segment::Close,
        };
        out.push(seg);
    }
    out
}

impl Outline {
    /// The outline emboldened as FreeType's `FT_Outline_EmboldenXY` emboldens it: every point, control points
    /// included, moves outwards (by the direction of the outline's contours taken together, so counters shrink)
    /// along the bisector of its two edges, `strength` from each edge (the full miter at outer corners, less at
    /// inner corners that turn sharply), so each stroke grows by `2 · strength`; points where the contour turns
    /// back on itself stay. The result is then moved right by `strength`, so the left side bearing stays and the
    /// glyph's advance should grow by `2 · strength`. Font units, like the outline. A `strength` that is not a
    /// finite number gives the outline unchanged.
    ///
    /// ```
    /// use brightkiln::font::{Outline, Segment};
    ///
    /// // A 100-unit square, clockwise as TrueType draws it.
    /// let square = Outline::from_segments(vec![
    ///     Segment::Move([0.0, 0.0]),
    ///     Segment::Line([0.0, 100.0]),
    ///     Segment::Line([100.0, 100.0]),
    ///     Segment::Line([100.0, 0.0]),
    ///     Segment::Close,
    /// ]);
    /// let bold = square.embolden(10.0);
    /// assert_eq!(bold.control_bounds(), Some([0.0, -10.0, 120.0, 110.0]));
    /// ```
    pub fn embolden(&self, strength: f32) -> Outline {
        if !strength.is_finite() || strength == 0.0 || self.segments.is_empty() {
            return self.clone();
        }
        let mut contours = points(&self.segments);
        let cw = clockwise(&contours);
        for c in &mut contours {
            let n = c.len();
            if n < 2 {
                continue;
            }
            let orig = c.clone();
            let distinct = |a: [f32; 2], b: [f32; 2]| a != b;
            for (i, (&p, out)) in orig.iter().zip(c.iter_mut()).enumerate() {
                // The nearest distinct points before and after (around the contour).
                let prev = (1..n).map(|k| orig[(i + n - k) % n]).find(|&q| distinct(q, p));
                let next = (1..n).map(|k| orig[(i + k) % n]).find(|&q| distinct(q, p));
                let (Some(prev), Some(next)) = (prev, next) else { continue };
                let unit = |a: [f32; 2], b: [f32; 2]| {
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let l = (dx * dx + dy * dy).sqrt();
                    [dx / l, dy / l]
                };
                let (din, dout) = (unit(prev, p), unit(p, next));
                let d = din[0] * dout[0] + din[1] * dout[1];
                if d.is_nan() || d <= REVERSAL {
                    continue;
                }
                let d = d + 1.0;
                // Outward normals: left of the edge for clockwise contours (y up), right for counter-clockwise.
                let normal = |v: [f32; 2]| if cw { [-v[1], v[0]] } else { [v[1], -v[0]] };
                let (nin, nout) = (normal(din), normal(dout));
                let cross = din[0] * dout[1] - din[1] * dout[0];
                // Positive where the corner turns inwards (into the fill): there the miter is capped.
                let q = if cw { cross } else { -cross };
                let f = if q <= d { strength / d } else { strength / q };
                *out = [p[0] + (nin[0] + nout[0]) * f, p[1] + (nin[1] + nout[1]) * f];
            }
            for p in c.iter_mut() {
                p[0] += strength;
            }
        }
        Outline { segments: rebuild(&self.segments, &contours) }
    }

    /// The outline sheared into an oblique: every point's x moves by its y times `tan(degrees)` (y up, so a
    /// positive angle leans the glyph right, about its baseline). Angles are clamped to ±89°; one that is not a
    /// finite number gives the outline unchanged.
    ///
    /// ```
    /// use brightkiln::font::{Outline, Segment};
    ///
    /// let line = Outline::from_segments(vec![Segment::Move([0.0, 0.0]), Segment::Line([0.0, 100.0]), Segment::Close]);
    /// let slanted = line.oblique(45.0);
    /// assert_eq!(slanted.segments()[1], Segment::Line([100.0, 100.0]));
    /// ```
    pub fn oblique(&self, degrees: f32) -> Outline {
        if !degrees.is_finite() || degrees == 0.0 {
            return self.clone();
        }
        let t = shear(degrees);
        let m = |p: [f32; 2]| [p[0] + p[1] * t, p[1]];
        let segments = self
            .segments
            .iter()
            .map(|s| match *s {
                Segment::Move(p) => Segment::Move(m(p)),
                Segment::Line(p) => Segment::Line(m(p)),
                Segment::Quad(a, p) => Segment::Quad(m(a), m(p)),
                Segment::Cubic(a, b, p) => Segment::Cubic(m(a), m(b), m(p)),
                Segment::Close => Segment::Close,
            })
            .collect();
        Outline { segments }
    }

    /// An outline of these segments, for drawing shapes of one's own through the same paths as glyphs. Each
    /// contour should start with [`Segment::Move`] and end with [`Segment::Close`].
    pub fn from_segments(segments: Vec<Segment>) -> Outline {
        Outline { segments }
    }
}

/// The shear factor of an oblique angle: `tan(degrees)`, the angle clamped to ±89°. Computed with series in
/// `f64` (additions, multiplications and divisions only, so every platform gives the same bits, which stored test
/// outputs rely on; the platform's `tan` may differ in its last bit).
pub(crate) fn shear(degrees: f32) -> f32 {
    let x = f64::from(degrees.clamp(-89.0, 89.0)) * (std::f64::consts::PI / 180.0);
    // |x| ≤ 1.554: 30 terms of each series reach far past f64's precision.
    let (mut sin, mut cos) = (0f64, 0f64);
    let (mut s_term, mut c_term) = (x, 1f64);
    for k in 0..30u32 {
        sin += s_term;
        cos += c_term;
        let n = f64::from(2 * k + 2);
        s_term = -s_term * x * x / (n * (n + 1.0));
        c_term = -c_term * x * x / ((n - 1.0) * n);
    }
    (sin / cos) as f32
}

//! Shapes a view draws over the canvas for tools ([`Overlay`]): rubber bands, outlines, handles, a brush's outline
//! and shading, in canvas coordinates but drawn at a fixed size on the screen.

use super::Rect64;
use crate::imaging::path::{rows, Cap, Join, LineStyle, Path};
use crate::imaging::ImagingError;
use crate::surface::Rect;

/// The side of a handle, in logical pixels (rounded to physical, made odd).
pub(super) const HANDLE: f64 = 7.0;
/// The most points a view's overlay holds in all.
const MAX_POINTS: usize = 1 << 20;
/// How far past the area drawn lines are kept before they are cut (physical pixels).
const MARGIN: f64 = 4096.0;

/// How an overlay's line is drawn: one logical pixel wide (rounded to physical, at least 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlayLine {
    /// Dashes of black and white four line widths long, moved along by [`View::set_ants_phase`](super::View::set_ants_phase)
    /// as the selection's outline is.
    Ants,
    /// One colour (RGBA, mixed by its alpha).
    Solid([u8; 4]),
    /// Black on a white line three times as wide, seen on any background (a brush's outline).
    Contrast,
}

/// The look of a handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HandleKind {
    /// A square.
    Square,
    /// A disc.
    Round,
}

/// A shape a [`View`](super::View) draws over the canvas, after everything else ([`View::set_overlay`](super::View::set_overlay)).
/// Coordinates are canvas coordinates (a pixel's centre is at `x + 0.5`); lines are one logical pixel wide and
/// handles 7 logical pixels a side (rounded to physical pixels, made odd) whatever the zoom, so they keep their size on the
/// screen. Points are mapped to the screen (with the view's rotation and flip), then put on the nearest pixel centre
/// (for lines an odd number of pixels wide; on pixel corners for even widths), so lines along the screen's axes are
/// sharp. Lines and shading are drawn through the coverage rasterizer ([`path`](crate::imaging::path)), antialiased.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Overlay {
    /// A line through `points`, back to the first when `closed`.
    Path {
        /// The points.
        points: Vec<(f64, f64)>,
        /// Whether the last joins the first.
        closed: bool,
        /// How it is drawn.
        line: OverlayLine,
    },
    /// The outline of the ellipse in the canvas rectangle `(x, y, w, h)` (a circle when `w == h`).
    Ellipse {
        /// The rectangle's left edge.
        x: f64,
        /// Its top edge.
        y: f64,
        /// Its width.
        w: f64,
        /// Its height.
        h: f64,
        /// How it is drawn.
        line: OverlayLine,
    },
    /// A handle centred on a canvas point: white with a black border one logical pixel wide, or blue when `hot`
    /// (under the pointer, or being dragged).
    Handle {
        /// The centre's x.
        x: f64,
        /// Its y.
        y: f64,
        /// Its look.
        kind: HandleKind,
        /// Whether it is highlighted.
        hot: bool,
    },
    /// Everything outside the polygon darkened by half (a crop's rectangle, say).
    Shade {
        /// The polygon.
        points: Vec<(f64, f64)>,
    },
}

impl Overlay {
    fn points(&self) -> usize {
        match self {
            Overlay::Path { points, .. } | Overlay::Shade { points } => points.len(),
            _ => 1,
        }
    }

    fn finite(&self) -> bool {
        let ok = |v: &[(f64, f64)]| v.iter().all(|p| p.0.is_finite() && p.1.is_finite());
        match self {
            Overlay::Path { points, .. } | Overlay::Shade { points } => ok(points),
            Overlay::Ellipse { x, y, w, h, .. } => [x, y, w, h].iter().all(|v| v.is_finite()),
            Overlay::Handle { x, y, .. } => x.is_finite() && y.is_finite(),
        }
    }
}

/// Checks an overlay: finite coordinates, at most 2²⁰ points in all.
pub(super) fn check(v: &[Overlay]) -> Result<(), ImagingError> {
    if !v.iter().all(Overlay::finite) {
        return Err(ImagingError::invalid("overlay coordinates must be finite"));
    }
    if v.iter().map(Overlay::points).fold(0usize, usize::saturating_add) > MAX_POINTS {
        return Err(ImagingError::limit("an overlay holds at most 2^20 points"));
    }
    Ok(())
}

/// How overlays are put on the screen.
pub(super) struct Draw<'a> {
    /// Canvas to screen, physical.
    pub(super) map: &'a dyn Fn(f64, f64) -> (f64, f64),
    /// A line's width in physical pixels.
    pub(super) e: i64,
    /// The device scale.
    pub(super) scale: f64,
    /// The ants' phase (0 to 7).
    pub(super) phase: u8,
}

impl Draw<'_> {
    /// A canvas point on the screen, on a pixel centre (odd widths) or corner (even).
    fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let (sx, sy) = (self.map)(x, y);
        let snap = |v: f64| if self.e % 2 == 1 { v.floor() + 0.5 } else { v.round() };
        (snap(sx), snap(sy))
    }

    /// The handle's side in physical pixels (odd).
    fn handle_side(&self) -> i64 {
        let s = ((HANDLE * self.scale).round() as i64).max(3);
        s | 1
    }

    /// The ellipse as screen points.
    fn ellipse(&self, x: f64, y: f64, w: f64, h: f64) -> Vec<(f64, f64)> {
        let (cx, cy, rx, ry) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
        // enough points for about two physical pixels each along the outline on the screen
        let (ax, ay) = (self.map)(cx + rx, cy);
        let (bx, by) = (self.map)(cx, cy + ry);
        let (ox, oy) = (self.map)(cx, cy);
        let r = ((ax - ox).hypot(ay - oy)).max((bx - ox).hypot(by - oy));
        let n = ((std::f64::consts::TAU * r / 2.0).ceil() as usize).clamp(16, 4096);
        (0..n)
            .map(|k| {
                let t = std::f64::consts::TAU * k as f64 / n as f64;
                (self.map)(cx + rx * t.cos(), cy + ry * t.sin())
            })
            .collect()
    }

    /// The screen box an overlay may draw on (physical, not cut).
    #[cfg(feature = "gpu")]
    pub(super) fn bounds(&self, v: &[Overlay]) -> Option<Rect64> {
        let mut b: Option<(f64, f64, f64, f64)> = None;
        let mut add = |x: f64, y: f64, m: f64| {
            let r = b.get_or_insert((x, y, x, y));
            *r = (r.0.min(x - m), r.1.min(y - m), r.2.max(x + m), r.3.max(y + m));
        };
        let m = 3.0 * self.e as f64 + 2.0;
        for o in v {
            match o {
                Overlay::Path { points, .. } => points.iter().for_each(|p| {
                    let (x, y) = (self.map)(p.0, p.1);
                    add(x, y, m)
                }),
                Overlay::Ellipse { x, y, w, h, .. } => {
                    self.ellipse(*x, *y, *w, *h).into_iter().for_each(|(x, y)| add(x, y, m))
                }
                Overlay::Handle { x, y, .. } => {
                    let (x, y) = (self.map)(*x, *y);
                    add(x, y, self.handle_side() as f64 + 2.0)
                }
                Overlay::Shade { .. } => add(-1e9, -1e9, 0.0),
            }
            if matches!(o, Overlay::Shade { .. }) {
                add(1e9, 1e9, 0.0);
            }
        }
        let c = |v: f64| v.clamp(-1e12, 1e12) as i64;
        b.map(|(x0, y0, x1, y1)| Rect64 {
            x0: c(x0.floor()),
            y0: c(y0.floor()),
            x1: c(x1.ceil()) + 1,
            y1: c(y1.ceil()) + 1,
        })
    }

    /// Draws the overlays onto `out`, the RGBA8 pixels of screen box `area`.
    pub(super) fn draw(&self, out: &mut [u8], area: Rect64, v: &[Overlay]) -> Result<(), ImagingError> {
        if area.is_empty() {
            return Ok(());
        }
        let mut it: Vec<&Overlay> = v.iter().filter(|o| matches!(o, Overlay::Shade { .. })).collect();
        it.extend(v.iter().filter(|o| matches!(o, Overlay::Path { .. } | Overlay::Ellipse { .. })));
        it.extend(v.iter().filter(|o| matches!(o, Overlay::Handle { .. })));
        for o in it {
            match o {
                Overlay::Shade { points } => {
                    let pts: Vec<(f64, f64)> = points.iter().map(|p| (self.map)(p.0, p.1)).collect();
                    self.shade(out, area, &pts)?;
                }
                Overlay::Path { points, closed, line } => {
                    let pts: Vec<(f64, f64)> = points.iter().map(|p| self.at(p.0, p.1)).collect();
                    self.line(out, area, &pts, *closed, *line)?;
                }
                Overlay::Ellipse { x, y, w, h, line } => {
                    let pts = self.ellipse(*x, *y, *w, *h);
                    self.line(out, area, &pts, true, *line)?;
                }
                Overlay::Handle { x, y, kind, hot } => {
                    let (sx, sy) = (self.map)(*x, *y);
                    self.handle(out, area, (sx, sy), *kind, *hot)?;
                }
            }
        }
        Ok(())
    }

    fn line(
        &self,
        out: &mut [u8],
        area: Rect64,
        pts: &[(f64, f64)],
        closed: bool,
        line: OverlayLine,
    ) -> Result<(), ImagingError> {
        if pts.is_empty() {
            return Ok(());
        }
        let e = self.e as f64;
        let mut segs = clipped(pts, closed, area);
        if !closed && line == OverlayLine::Ants {
            // the ends reach half a line width past the points (as square ends would), so dashes start on a corner
            for run in &mut segs {
                extend(run, e / 2.0);
            }
        }
        match line {
            OverlayLine::Solid(c) => {
                let p = polyline(&segs);
                stroke(out, area, &p, e, c, Cap::Square)
            }
            OverlayLine::Contrast => {
                let p = polyline(&segs);
                stroke(out, area, &p, 3.0 * e, [255, 255, 255, 255], Cap::Square)?;
                stroke(out, area, &p, e, [0, 0, 0, 255], Cap::Square)
            }
            OverlayLine::Ants => {
                // dashes by distance along the line, from the first point
                let (mut black, mut white) = (Path::new(), Path::new());
                let dash = 4.0 * e;
                let mut d = self.phase as f64 * e;
                for run in &segs {
                    for w in run.windows(2) {
                        let (a, b) = (w[0], w[1]);
                        let len = (b.0 - a.0).hypot(b.1 - a.1);
                        let mut t = 0.0;
                        while t < len {
                            let k = (d / dash).floor();
                            let step = ((k + 1.0) * dash - d).min(len - t).max(1e-9);
                            let p = |s: f64| (a.0 + (b.0 - a.0) * s / len, a.1 + (b.1 - a.1) * s / len);
                            let (p0, p1) = (p(t), p(t + step));
                            let path = if (k as i64).rem_euclid(2) == 0 { &mut black } else { &mut white };
                            path.move_to(p0.0 as f32, p0.1 as f32);
                            path.line_to(p1.0 as f32, p1.1 as f32);
                            t += step;
                            d += step;
                        }
                    }
                }
                stroke(out, area, &black, e, [0, 0, 0, 255], Cap::Butt)?;
                stroke(out, area, &white, e, [255, 255, 255, 255], Cap::Butt)
            }
        }
    }

    fn shade(&self, out: &mut [u8], area: Rect64, pts: &[(f64, f64)]) -> Result<(), ImagingError> {
        let poly = clip_polygon(pts, area);
        let mut p = Path::new();
        if poly.len() >= 3 {
            let v: Vec<[f32; 2]> = poly.iter().map(|q| [q.0 as f32, q.1 as f32]).collect();
            p.add_polygon(&v);
        }
        let w = (area.x1 - area.x0) as usize;
        rows(&p, rect_of(area), true, |y, cov| {
            for (x, c) in cov.iter().enumerate() {
                let t = (((1.0 - c.clamp(0.0, 1.0)) * 128.0).round()) as u32;
                let k = (y * w + x) * 4;
                for v in &mut out[k..k + 3] {
                    *v = ((*v as u32 * (256 - t) + 128) >> 8) as u8;
                }
            }
            Ok(())
        })
    }

    fn handle(
        &self,
        out: &mut [u8],
        area: Rect64,
        (sx, sy): (f64, f64),
        kind: HandleKind,
        hot: bool,
    ) -> Result<(), ImagingError> {
        if !(sx.abs() < 1e12 && sy.abs() < 1e12) {
            return Ok(());
        }
        let s = self.handle_side();
        let (cx, cy) = (sx.floor() as i64, sy.floor() as i64);
        let (x0, y0) = (cx - s / 2, cy - s / 2);
        let fill = if hot { [0, 160, 255, 255] } else { [255, 255, 255, 255] };
        match kind {
            HandleKind::Square => {
                let e = self.e.min(s / 2);
                put_rect(out, area, Rect64 { x0, y0, x1: x0 + s, y1: y0 + s }, [0, 0, 0, 255]);
                put_rect(out, area, Rect64 { x0: x0 + e, y0: y0 + e, x1: x0 + s - e, y1: y0 + s - e }, fill);
                Ok(())
            }
            HandleKind::Round => {
                let (fx, fy, r) = (cx as f64 + 0.5, cy as f64 + 0.5, s as f64 / 2.0);
                let disc = |r: f64| {
                    let mut p = Path::new();
                    p.ellipse((fx - r) as f32, (fy - r) as f32, (2.0 * r) as f32, (2.0 * r) as f32);
                    p
                };
                fill_path(out, area, &disc(r), [0, 0, 0, 255])?;
                fill_path(out, area, &disc((r - self.e as f64).max(0.5)), fill)
            }
        }
    }
}

fn rect_of(a: Rect64) -> Rect {
    Rect { x: a.x0 as i32, y: a.y0 as i32, w: (a.x1 - a.x0) as i32, h: (a.y1 - a.y0) as i32 }
}

/// Mixes colour `c` into the pixel at `k` by coverage `cov`.
fn mix(px: &mut [u8], cov: f32, c: [u8; 4]) {
    let t = ((cov.clamp(0.0, 1.0) * c[3] as f32 / 255.0 * 256.0).round()) as u32;
    if t == 0 {
        return;
    }
    for (v, &cc) in px[..3].iter_mut().zip(&c[..3]) {
        *v = ((cc as u32 * t + *v as u32 * (256 - t) + 128) >> 8) as u8;
    }
}

fn fill_path(out: &mut [u8], area: Rect64, p: &Path, c: [u8; 4]) -> Result<(), ImagingError> {
    let w = (area.x1 - area.x0) as usize;
    rows(p, rect_of(area), true, |y, cov| {
        for (x, &v) in cov.iter().enumerate() {
            if v > 0.0 {
                let k = (y * w + x) * 4;
                mix(&mut out[k..k + 4], v, c);
            }
        }
        Ok(())
    })
}

fn stroke(out: &mut [u8], area: Rect64, p: &Path, width: f64, c: [u8; 4], cap: Cap) -> Result<(), ImagingError> {
    if p.is_empty() {
        return Ok(());
    }
    let mut style = LineStyle::new(width as f32);
    style.join = Join::Miter(4.0);
    style.cap = cap;
    fill_path(out, area, &p.stroked(&style), c)
}

fn put_rect(out: &mut [u8], area: Rect64, r: Rect64, c: [u8; 4]) {
    let m = r.meet(&area);
    let w = (area.x1 - area.x0) as usize;
    for y in m.y0..m.y1 {
        for x in m.x0..m.x1 {
            let k = ((y - area.y0) as usize * w + (x - area.x0) as usize) * 4;
            out[k..k + 4].copy_from_slice(&c);
        }
    }
}

/// Moves a run's first and last points `by` outwards along its end segments.
fn extend(run: &mut [(f64, f64)], by: f64) {
    let n = run.len();
    if n < 2 {
        return;
    }
    let push = |a: (f64, f64), b: (f64, f64)| {
        let len = (a.0 - b.0).hypot(a.1 - b.1);
        if len > 0.0 {
            (a.0 + (a.0 - b.0) / len * by, a.1 + (a.1 - b.1) / len * by)
        } else {
            a
        }
    };
    run[0] = push(run[0], run[1]);
    run[n - 1] = push(run[n - 1], run[n - 2]);
}

/// A path of open runs.
fn polyline(runs: &[Vec<(f64, f64)>]) -> Path {
    let mut p = Path::new();
    for r in runs {
        if r.len() < 2 {
            continue;
        }
        p.move_to(r[0].0 as f32, r[0].1 as f32);
        for q in &r[1..] {
            p.line_to(q.0 as f32, q.1 as f32);
        }
    }
    p
}

/// The line through `pts` (closed or not) cut to `area` grown by [`MARGIN`]: runs of points.
fn clipped(pts: &[(f64, f64)], closed: bool, area: Rect64) -> Vec<Vec<(f64, f64)>> {
    let (bx0, by0) = (area.x0 as f64 - MARGIN, area.y0 as f64 - MARGIN);
    let (bx1, by1) = (area.x1 as f64 + MARGIN, area.y1 as f64 + MARGIN);
    let n = pts.len();
    let segs = if closed && n > 2 { n } else { n.saturating_sub(1) };
    let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
    if n == 1 {
        return runs;
    }
    let mut cur: Vec<(f64, f64)> = Vec::new();
    for k in 0..segs {
        let (a, b) = (pts[k], pts[(k + 1) % n]);
        match clip_segment(a, b, (bx0, by0, bx1, by1)) {
            Some((p, q)) => {
                if cur.last() != Some(&p) {
                    if cur.len() >= 2 {
                        runs.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                    cur.push(p);
                }
                cur.push(q);
            }
            None => {
                if cur.len() >= 2 {
                    runs.push(std::mem::take(&mut cur));
                }
                cur.clear();
            }
        }
    }
    if cur.len() >= 2 {
        runs.push(cur);
    }
    runs
}

/// Liang–Barsky: the part of segment `a`-`b` inside the box.
fn clip_segment(
    a: (f64, f64),
    b: (f64, f64),
    (x0, y0, x1, y1): (f64, f64, f64, f64),
) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, a.0 - x0), (dx, x1 - a.0), (-dy, a.1 - y0), (dy, y1 - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    if t0 > t1 {
        return None;
    }
    let at = |t: f64| {
        if t == 0.0 {
            a
        } else if t == 1.0 {
            b
        } else {
            (a.0 + dx * t, a.1 + dy * t)
        }
    };
    Some((at(t0), at(t1)))
}

/// Sutherland–Hodgman: the polygon cut to `area` grown by [`MARGIN`].
fn clip_polygon(pts: &[(f64, f64)], area: Rect64) -> Vec<(f64, f64)> {
    let (bx0, by0) = (area.x0 as f64 - MARGIN, area.y0 as f64 - MARGIN);
    let (bx1, by1) = (area.x1 as f64 + MARGIN, area.y1 as f64 + MARGIN);
    let mut poly = pts.to_vec();
    type Side = (fn((f64, f64), f64) -> bool, fn((f64, f64), (f64, f64), f64) -> (f64, f64), f64);
    let ix = |a: (f64, f64), b: (f64, f64), x: f64| (x, a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0));
    let iy = |a: (f64, f64), b: (f64, f64), y: f64| (a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1), y);
    let sides: [Side; 4] = [
        (|p, v| p.0 >= v, ix, bx0),
        (|p, v| p.0 <= v, ix, bx1),
        (|p, v| p.1 >= v, iy, by0),
        (|p, v| p.1 <= v, iy, by1),
    ];
    for (inside, cut, v) in sides {
        if poly.is_empty() {
            break;
        }
        let mut next = Vec::with_capacity(poly.len() + 4);
        for k in 0..poly.len() {
            let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
            let (ia, ib) = (inside(a, v), inside(b, v));
            if ia {
                next.push(a);
            }
            if ia != ib {
                next.push(cut(a, b, v));
            }
        }
        poly = next;
    }
    poly
}

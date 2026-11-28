//! Projective maps (perspective) and the sampler that follows them (0.34 2d2).

use super::affine::{snap, Affine, Footprint};
use super::crop::for_edge;
use super::kernel::Table;
use super::transform::{empty_frame, pick_index, BLOCK, MARGIN, MAX_COORD, MAX_WINDOW};
use super::{transform, Frame, Sampler, Transform};
use crate::imaging::convert::encode_color;
use crate::imaging::filter::work::Work;
use crate::imaging::filter::Light;
use crate::imaging::{ConvertOptions, Edge, ImagingError, Raster, Runner};
use crate::surface::Rect;

/// A projective map from source to output coordinates (a perspective): `x' = (a·x + b·y + c) / w`,
/// `y' = (d·x + e·y + f) / w`, with `w = g·x + h·y + i`.
///
/// Coordinates are pixel-area coordinates, as for [`Affine`]. A point is mapped only where `w > 0` (in front of the
/// horizon, the line `w = 0`); a matrix and its negative are therefore different maps here. With `g = h = 0` and
/// `i > 0` the map is affine ([`Projective::to_affine`]).
///
/// ```
/// use brightkiln::imaging::resample::{Affine, Projective};
///
/// // the 4 x 2 rectangle onto a quad whose top edge is shorter
/// let m = Projective::quad([0.0, 0.0, 4.0, 2.0], [[1.0, 0.0], [3.0, 0.0], [4.0, 2.0], [0.0, 2.0]]).unwrap();
/// let (x, y) = m.apply(4.0, 0.0).unwrap();
/// assert!((x - 3.0).abs() < 1e-12 && y.abs() < 1e-12);
/// assert!(m.to_affine().is_none());
/// let back = m.inverse().unwrap().apply(x, y).unwrap();
/// assert!((back.0 - 4.0).abs() < 1e-12 && back.1.abs() < 1e-12);
/// // a parallelogram gives an affine map exactly
/// let p = Projective::quad([0.0, 0.0, 4.0, 2.0], [[1.0, 0.0], [5.0, 0.0], [4.0, 2.0], [0.0, 2.0]]).unwrap();
/// assert_eq!(p.to_affine(), Some(Affine { a: 1.0, b: -0.5, c: 1.0, d: 0.0, e: 1.0, f: 0.0 }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projective {
    /// x numerator per x.
    pub a: f64,
    /// x numerator per y.
    pub b: f64,
    /// x numerator offset.
    pub c: f64,
    /// y numerator per x.
    pub d: f64,
    /// y numerator per y.
    pub e: f64,
    /// y numerator offset.
    pub f: f64,
    /// `w` per x.
    pub g: f64,
    /// `w` per y.
    pub h: f64,
    /// `w` offset.
    pub i: f64,
}

impl Default for Projective {
    fn default() -> Projective {
        Projective::IDENTITY
    }
}

impl From<Affine> for Projective {
    fn from(m: Affine) -> Projective {
        Projective { a: m.a, b: m.b, c: m.c, d: m.d, e: m.e, f: m.f, g: 0.0, h: 0.0, i: 1.0 }
    }
}

impl Projective {
    /// The map that leaves every point where it is.
    pub const IDENTITY: Projective =
        Projective { a: 1.0, b: 0.0, c: 0.0, d: 0.0, e: 1.0, f: 0.0, g: 0.0, h: 0.0, i: 1.0 };

    /// The map taking the rectangle `rect` (`[x, y, w, h]`) onto the quad `to`: its top-left, top-right,
    /// bottom-right and bottom-left corners go to `to[0]` to `to[3]`. When the quad is a parallelogram
    /// (`to[0] + to[2] == to[1] + to[3]` exactly) the map is affine ([`Projective::to_affine`]).
    ///
    /// Fails for a rectangle without area, numbers that are not finite, three corners on one line, and quads that
    /// fold over (not convex, or crossing themselves: a corner would lie behind the horizon).
    pub fn quad(rect: [f64; 4], to: [[f64; 2]; 4]) -> Result<Projective, ImagingError> {
        let [rx, ry, rw, rh] = rect;
        if !(rect.iter().all(|v| v.is_finite()) && rw > 0.0 && rh > 0.0) {
            return Err(ImagingError::invalid("a quad's rectangle is finite, with a width and a height above 0"));
        }
        if !to.iter().flatten().all(|v| v.is_finite()) {
            return Err(ImagingError::invalid("a quad's corners are finite"));
        }
        let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = to;
        let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
        let m = if sx == 0.0 && sy == 0.0 {
            let (a, b, d, e) = ((x1 - x0) / rw, (x3 - x0) / rh, (y1 - y0) / rw, (y3 - y0) / rh);
            Projective::from(Affine { a, b, c: x0 - a * rx - b * ry, d, e, f: y0 - d * rx - e * ry })
        } else {
            // the unit square onto the quad (Heckbert), after the rectangle onto the unit square
            let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
            let den = dx1 * dy2 - dx2 * dy1;
            if den == 0.0 || !den.is_finite() {
                return Err(ImagingError::invalid("three of a quad's corners lie on one line"));
            }
            let g = (sx * dy2 - dx2 * sy) / den;
            let h = (dx1 * sy - sx * dy1) / den;
            let q = Projective {
                a: x1 - x0 + g * x1,
                b: x3 - x0 + h * x3,
                c: x0,
                d: y1 - y0 + g * y1,
                e: y3 - y0 + h * y3,
                f: y0,
                g,
                h,
                i: 1.0,
            };
            Projective::from(Affine { a: 1.0 / rw, c: -rx / rw, e: 1.0 / rh, f: -ry / rh, ..Affine::IDENTITY }).then(&q)
        };
        if !m.is_finite() || m.det() == 0.0 || !m.det().is_finite() {
            return Err(ImagingError::invalid("three of a quad's corners lie on one line"));
        }
        let corners = [(rx, ry), (rx + rw, ry), (rx + rw, ry + rh), (rx, ry + rh)];
        if !corners.iter().all(|&(x, y)| m.w(x, y) > 0.0) {
            return Err(ImagingError::invalid("the quad folds over (a corner would lie behind the horizon)"));
        }
        Ok(m)
    }

    /// This map followed by `next`.
    pub fn then(&self, next: &Projective) -> Projective {
        let (p, q) = (self, next);
        Projective {
            a: q.a * p.a + q.b * p.d + q.c * p.g,
            b: q.a * p.b + q.b * p.e + q.c * p.h,
            c: q.a * p.c + q.b * p.f + q.c * p.i,
            d: q.d * p.a + q.e * p.d + q.f * p.g,
            e: q.d * p.b + q.e * p.e + q.f * p.h,
            f: q.d * p.c + q.e * p.f + q.f * p.i,
            g: q.g * p.a + q.h * p.d + q.i * p.g,
            h: q.g * p.b + q.h * p.e + q.i * p.h,
            i: q.g * p.c + q.h * p.f + q.i * p.i,
        }
    }

    /// The determinant of the matrix.
    fn det(&self) -> f64 {
        self.a * (self.e * self.i - self.f * self.h) - self.b * (self.d * self.i - self.f * self.g)
            + self.c * (self.d * self.h - self.e * self.g)
    }

    /// The map that undoes this one (the inverse matrix, so its `w` at a mapped point is one over this map's `w`
    /// at the source point), if there is one (not for a singular or non-finite matrix).
    pub fn inverse(&self) -> Option<Projective> {
        let s = self;
        let det = s.det();
        if !s.is_finite() || det == 0.0 || !det.is_finite() {
            return None;
        }
        let m = Projective {
            a: (s.e * s.i - s.f * s.h) / det,
            b: -(s.b * s.i - s.c * s.h) / det,
            c: (s.b * s.f - s.c * s.e) / det,
            d: -(s.d * s.i - s.f * s.g) / det,
            e: (s.a * s.i - s.c * s.g) / det,
            f: -(s.a * s.f - s.c * s.d) / det,
            g: (s.d * s.h - s.e * s.g) / det,
            h: -(s.a * s.h - s.b * s.g) / det,
            i: (s.a * s.e - s.b * s.d) / det,
        };
        m.is_finite().then_some(m)
    }

    /// Where the map takes the point (`x`, `y`): `None` behind the horizon (`w ≤ 0`) or past the `f64` range.
    pub fn apply(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let (px, py, w) = self.apply3(x, y);
        if !front(w) {
            return None;
        }
        let (u, v) = (px / w, py / w);
        (u.is_finite() && v.is_finite()).then_some((u, v))
    }

    /// The map as an affine one, when it is (`g = h = 0`, `i > 0`; the other entries divided by `i`).
    pub fn to_affine(&self) -> Option<Affine> {
        if self.g != 0.0 || self.h != 0.0 || !front(self.i) || !self.is_finite() {
            return None;
        }
        let i = self.i;
        let m = Affine { a: self.a / i, b: self.b / i, c: self.c / i, d: self.d / i, e: self.e / i, f: self.f / i };
        m.is_finite().then_some(m)
    }

    /// The whole-pixel rectangle covering a `w` x `h` image after the map (what [`project`]'s [`Frame::Fit`]
    /// gives; [`Affine::bounds`] for an affine map), or `None` when a corner lies behind the horizon or the
    /// rectangle is beyond the `i32` range.
    pub fn bounds(&self, w: u32, h: u32) -> Option<Rect> {
        if let Some(a) = self.to_affine() {
            return a.bounds(w, h);
        }
        let (fw, fh) = (w as f64, h as f64);
        let mut pts = [(0.0, 0.0); 4];
        for (p, (x, y)) in pts.iter_mut().zip([(0.0, 0.0), (fw, 0.0), (0.0, fh), (fw, fh)]) {
            *p = self.apply(x, y)?;
        }
        let lo = |f: fn(&(f64, f64)) -> f64| snap(pts.iter().map(f).fold(f64::INFINITY, f64::min)).floor();
        let hi = |f: fn(&(f64, f64)) -> f64| snap(pts.iter().map(f).fold(f64::NEG_INFINITY, f64::max)).ceil();
        let (x0, x1, y0, y1) = (lo(|p| p.0), hi(|p| p.0), lo(|p| p.1), hi(|p| p.1));
        let fits = |v: f64| v.is_finite() && v.abs() <= i32::MAX as f64;
        if !(fits(x0) && fits(y0) && fits(x1 - x0) && fits(y1 - y0)) {
            return None;
        }
        Some(Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 })
    }

    pub(crate) fn is_finite(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f, self.g, self.h, self.i].iter().all(|v| v.is_finite())
    }

    /// The homogeneous image of (`x`, `y`): both numerators and `w`.
    pub(crate) fn apply3(&self, x: f64, y: f64) -> (f64, f64, f64) {
        (self.a * x + self.b * y + self.c, self.d * x + self.e * y + self.f, self.w(x, y))
    }

    /// `w` at (`x`, `y`).
    fn w(&self, x: f64, y: f64) -> f64 {
        self.g * x + self.h * y + self.i
    }

    /// Whether the four corners of a `w` x `h` rectangle at the origin lie in front of the horizon (then all of
    /// it does).
    pub(crate) fn in_front(&self, w: u32, h: u32) -> bool {
        let (w, h) = (w as f64, h as f64);
        [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].iter().all(|&(x, y)| self.w(x, y) > 0.0)
    }
}

/// `img` mapped through the projective map `m` (source to output) into `t.frame` (the fitted bounds by default,
/// [`Projective::bounds`]).
///
/// An affine map (`g = h = 0`) is [`transform`] exactly. Otherwise every output pixel's centre `(x', y')` is
/// mapped back through the inverse matrix, `(X, Y, W) = M⁻¹·(x', y', 1)`: where `W ≤ 0` it lies behind the
/// horizon and is the edge colour; else the source point is `s = (X / W, Y / W)`, and the pixel is weighed as
/// [`transform`]'s 2D sampler weighs it for the affine map with the linear part
/// `J = W·[[a − g·x', b − h·x'], [d − g·y', e − h·y']]` (the forward map's Jacobian at `s`): the footprint
/// `B = V·min(max(Σ, 1/128), 1)·Vᵀ` from the singular values of `J` (a window is stretched at most 128 times, so
/// a pixel near the horizon averages at most 128 source pixels along an axis), the window it gives around `s`, the same kernel table and
/// the same order of sums, weights normalized per pixel. A pixel whose window lies wholly outside the image is the
/// edge colour exactly: its box misses the image (as for [`transform`]), or the window mapped to the output by
/// `J` (the parallelogram `x' + J·d` for `|B·d| ≤ r`, `r` the kernel's radius) misses the quad of the image's
/// mapped pixel centres. For an affine map the two tests agree; near the horizon the second keeps a pixel just
/// outside the quad from weighing the image through a window the linear model stretches across it. [`Sampler::Nearest`] picks the stored pixel under `s`, keeping the format.
///
/// Fails for a map that is not finite or is singular, when a corner of the image lies behind the horizon, and with
/// a repeating edge
/// ([`Edge::Clamp`], [`Mirror`](Edge::Mirror), [`Wrap`](Edge::Wrap)) when an output pixel lies behind the horizon.
///
/// ```
/// use brightkiln::imaging::resample::{project, Projective, Transform};
/// use brightkiln::imaging::{PixelFormat, Raster};
///
/// let mut img = Raster::new(40, 30, PixelFormat::RGBA8).unwrap();
/// img.fill([0.2, 0.6, 0.9, 1.0]);
/// let m = Projective::quad([0.0, 0.0, 40.0, 30.0], [[10.0, 0.0], [30.0, 0.0], [40.0, 30.0], [0.0, 30.0]]).unwrap();
/// let out = project(&img, &m, &Transform::default()).unwrap();
/// assert_eq!((out.width(), out.height()), (40, 30));
/// assert_eq!(out.get_pixel(0, 0).unwrap()[3], 0.0); // outside the quad: the transparent edge
/// assert_eq!(out.get_pixel(20, 20), img.get_pixel(0, 0)); // inside, a flat image stays flat
/// ```
pub fn project(img: &Raster, m: &Projective, t: &Transform) -> Result<Raster, ImagingError> {
    if !m.is_finite() {
        return Err(ImagingError::invalid("the map must be finite"));
    }
    let inv = m.inverse().ok_or_else(|| ImagingError::invalid("the map must not be singular"))?;
    if !m.in_front(img.width(), img.height()) {
        return Err(ImagingError::invalid("the image's corners must lie in front of the horizon"));
    }
    if let Some(a) = m.to_affine() {
        return transform(img, &a, t);
    }
    let frame = match t.frame {
        Frame::Fit => {
            m.bounds(img.width(), img.height()).ok_or_else(|| ImagingError::limit("the mapped image is too large"))?
        }
        Frame::Same => Rect { x: 0, y: 0, w: img.width() as i32, h: img.height() as i32 },
        Frame::Rect(r) => r,
    };
    perspective(img, m, &inv, frame, t)
}

/// Whether a `w` is in front of the horizon (above 0; NaN is not).
fn front(w: f64) -> bool {
    w > 0.0
}

/// The output centre of pixel (`x`, `y`) of `frame`.
fn centre(frame: Rect, x: i64, y: i64) -> (f64, f64) {
    (frame.x as f64 + x as f64 + 0.5, frame.y as f64 + y as f64 + 0.5)
}

/// The perspective route of [`project`] (also tested on affine maps).
pub(crate) fn perspective(
    img: &Raster,
    m: &Projective,
    inv: &Projective,
    frame: Rect,
    t: &Transform,
) -> Result<Raster, ImagingError> {
    if frame.w < 0 || frame.h < 0 {
        return Err(ImagingError::invalid("the output rectangle must not have a negative size"));
    }
    let edge = t.base.edge;
    let colour_edge = matches!(edge, Edge::Transparent | Edge::Constant(_));
    let (fw, fh) = (frame.w as u32, frame.h as u32);
    let picks = t.sampler == Sampler::Nearest;
    if fw == 0 || fh == 0 || img.width() == 0 || img.height() == 0 {
        return empty_frame(img, edge, picks, (fw, fh));
    }
    let (lx, ly) = (fw as i64 - 1, fh as i64 - 1);
    let corners = [(0, 0), (lx, 0), (0, ly), (lx, ly)].map(|(x, y)| centre(frame, x, y));
    let behind = corners.iter().any(|&(x, y)| !front(inv.apply3(x, y).2));
    if behind && !colour_edge {
        return Err(ImagingError::invalid(
            "with a repeating edge, every output pixel must lie in front of the horizon",
        ));
    }
    let mut runner = Runner::new(t.base.threads);
    if let Some(c) = &t.base.cancel {
        runner = runner.with_cancel(c.clone());
    }
    if picks {
        let (w, h) = (img.width() as f64, img.height() as f64);
        let outside = behind
            || corners.iter().any(|&(x, y)| {
                let (sx, sy, sw) = inv.apply3(x, y);
                let (sx, sy) = (sx / sw, sy / sw);
                !(sx >= MARGIN && sy >= MARGIN && sx <= w - MARGIN && sy <= h - MARGIN)
            });
        return nearest(img, inv, frame, edge, outside, &runner);
    }
    let linear = t.base.light != Light::Stored;
    let work = Work::sized(img, &t.base, linear, (fw, fh))?;
    let s = Sampling {
        img,
        work: &work,
        m: *m,
        inv: *inv,
        frame,
        table: Table::new(t.sampler),
        radius: t.sampler.radius(),
        colour_edge,
        sw: img.width() as f64,
        sh: img.height() as f64,
        quad: pixel_quad(m, img.width() as f64, img.height() as f64),
    };
    s.run()
}

/// The centres of a `w` x `h` image's corner pixels mapped through `m` (in front of the horizon: the image's
/// corners are), in order around the image.
fn pixel_quad(m: &Projective, w: f64, h: f64) -> [(f64, f64); 4] {
    let (x0, y0, x1, y1) = (0.5, 0.5, w - 0.5, h - 0.5);
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| {
        let (px, py, pw) = m.apply3(x, y);
        (px / pw, py / pw)
    })
}

/// Nearest pick through the inverse map: the stored source pixel under each mapped centre, the edge colour
/// behind the horizon (as [`transform`]'s pick, with `outside` telling whether a pick may fall outside).
fn nearest(
    img: &Raster,
    inv: &Projective,
    frame: Rect,
    edge: Edge,
    outside: bool,
    runner: &Runner,
) -> Result<Raster, ImagingError> {
    let (w, h) = (img.width(), img.height());
    let src = if outside { for_edge(img, edge)? } else { img.clone() };
    let fmt = src.format();
    let bpp = fmt.bytes_per_pixel();
    let edge_px = match (outside, edge) {
        (true, Edge::Transparent) => Some(vec![0u8; bpp]),
        (true, Edge::Constant(c)) => Some(encode_color(c, fmt, &ConvertOptions::default())?),
        _ => None,
    };
    let out = runner.map_tiles(frame.w as u32, frame.h as u32, fmt, |r, px| {
        let rw = r.w as usize * bpp;
        for (j, row) in px.chunks_exact_mut(rw).enumerate() {
            for (i, d) in row.chunks_exact_mut(bpp).enumerate() {
                let (ox, oy) = centre(frame, r.x as i64 + i as i64, r.y as i64 + j as i64);
                let (x, y, sw) = inv.apply3(ox, oy);
                if !front(sw) {
                    if let Some(e) = &edge_px {
                        d.copy_from_slice(e);
                    }
                    continue;
                }
                let (sx, sy) = (x / sw, y / sw);
                match (pick_index(sx, w, edge), pick_index(sy, h, edge), &edge_px) {
                    (Some(x), Some(y), _) => src.raw_row(x, y, d),
                    (_, _, Some(e)) => d.copy_from_slice(e),
                    _ => {
                        let x = pick_index(sx, w, Edge::Clamp).unwrap_or(0);
                        let y = pick_index(sy, h, Edge::Clamp).unwrap_or(0);
                        src.raw_row(x, y, d)
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(out.with_palette(src.palette().to_vec()))
}

/// The most a perspective stretches a pixel's window (the footprint's singular values are held at or above one
/// over it), which bounds every window well under the cap.
const MAX_STRETCH: f64 = 128.0;

/// One output pixel of the perspective sampler.
#[derive(Clone, Copy)]
enum Px {
    /// The edge colour exactly (behind the horizon, or its window wholly outside a colour edge).
    Edge,
    /// The source centre minus 0.5 (so source pixel `k` lies at `k`), the footprint, and the window's first and
    /// last source columns and rows.
    Win { c: (f64, f64), fp: Footprint, k: [i64; 4] },
}

struct Sampling<'a> {
    img: &'a Raster,
    work: &'a Work,
    m: Projective,
    inv: Projective,
    frame: Rect,
    table: Table,
    radius: f64,
    colour_edge: bool,
    sw: f64,
    sh: f64,
    /// The image's pixel centres mapped to the output: a convex quad, corner by corner around it.
    quad: [(f64, f64); 4],
}

/// Whether two convex quads (corners in order around each) are apart: some edge's normal separates them.
fn separated(a: &[(f64, f64); 4], b: &[(f64, f64); 4]) -> bool {
    let apart = |p: &[(f64, f64); 4], q: &[(f64, f64); 4]| {
        (0..4).any(|k| {
            let (x0, y0) = p[k];
            let (x1, y1) = p[(k + 1) % 4];
            let n = (y1 - y0, x0 - x1);
            let proj = |v: &(f64, f64)| n.0 * v.0 + n.1 * v.1;
            let (plo, phi) =
                p.iter().map(proj).fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(v), a.1.max(v)));
            let (qlo, qhi) =
                q.iter().map(proj).fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(v), a.1.max(v)));
            phi < qlo || qhi < plo
        })
    };
    apart(a, b) || apart(b, a)
}

/// A block of output pixels of one tile, relative to the tile: (x, y, w, h).
type Block = (usize, usize, usize, usize);

impl Sampling<'_> {
    fn run(&self) -> Result<Raster, ImagingError> {
        let nc = self.work.nc;
        self.work.output(|r| {
            let (tw, th) = (r.w as usize, r.h as usize);
            let mut px = Vec::with_capacity(tw * th);
            for y in 0..th {
                for x in 0..tw {
                    px.push(self.pixel(centre(self.frame, r.x as i64 + x as i64, r.y as i64 + y as i64))?);
                }
            }
            let mut out = vec![0.0f32; tw * th * nc];
            self.block(tw, (0, 0, tw, th), &px, &mut out)?;
            self.work.unpremultiply(&mut out);
            if let Some(e) = self.work.edge_px() {
                for (o, _) in out.chunks_exact_mut(nc).zip(&px).filter(|p| matches!(p.1, Px::Edge)) {
                    o.copy_from_slice(e);
                }
            }
            Ok(out)
        })
    }

    /// The pixel whose output centre is `(ox, oy)`.
    fn pixel(&self, (ox, oy): (f64, f64)) -> Result<Px, ImagingError> {
        let far = || ImagingError::limit("the transform reads too far from the image");
        let (x, y, w) = self.inv.apply3(ox, oy);
        if !front(w) {
            return if self.colour_edge { Ok(Px::Edge) } else { Err(far()) };
        }
        let m = &self.m;
        let j = [[w * (m.a - m.g * ox), w * (m.b - m.h * ox)], [w * (m.d - m.g * oy), w * (m.e - m.h * oy)]];
        let c = (x / w - 0.5, y / w - 0.5);
        if !(c.0.is_finite() && c.1.is_finite() && j.iter().flatten().all(|v| v.is_finite())) {
            return if self.colour_edge { Ok(Px::Edge) } else { Err(far()) };
        }
        let fp = Footprint::of_at_least(j, 1.0 / MAX_STRETCH);
        let reach = fp.reach(self.radius);
        let (x0, x1) = ((c.0 - reach.0).ceil(), (c.0 + reach.0).floor());
        let (y0, y1) = ((c.1 - reach.1).ceil(), (c.1 + reach.1).floor());
        if self.colour_edge
            && (x1 < 0.0 || y1 < 0.0 || x0 >= self.sw || y0 >= self.sh || self.misses((ox, oy), &j, &fp))
        {
            return Ok(Px::Edge);
        }
        let span = |r: f64| 2.0 * r.ceil() + 2.0;
        let taps = span(reach.0) * span(reach.1);
        if taps.is_nan() || taps > MAX_WINDOW {
            return Err(ImagingError::limit("a transformed pixel would read too many source pixels"));
        }
        if ![x0, x1, y0, y1].iter().all(|v| v.abs() <= MAX_COORD) {
            return Err(far());
        }
        Ok(Px::Win { c, fp, k: [x0 as i64, x1 as i64, y0 as i64, y1 as i64] })
    }

    /// Whether the window, mapped to the output by `j` (a parallelogram around the output centre `o`), misses
    /// the quad of the image's mapped pixel centres: separated along one of the eight edges' normals.
    fn misses(&self, o: (f64, f64), j: &[[f64; 2]; 2], fp: &Footprint) -> bool {
        let inv = match *fp {
            Footprint::Axes { bx, by } => [[1.0 / bx, 0.0], [0.0, 1.0 / by]],
            Footprint::General([[b11, b12], [_, b22]]) => {
                let det = b11 * b22 - b12 * b12;
                [[b22 / det, -b12 / det], [-b12 / det, b11 / det]]
            }
        };
        let r = self.radius;
        let mut win = [(0.0, 0.0); 4];
        for (v, (u1, u2)) in win.iter_mut().zip([(r, r), (r, -r), (-r, -r), (-r, r)]) {
            let d = (inv[0][0] * u1 + inv[0][1] * u2, inv[1][0] * u1 + inv[1][1] * u2);
            *v = (o.0 + j[0][0] * d.0 + j[0][1] * d.1, o.1 + j[1][0] * d.0 + j[1][1] * d.1);
        }
        separated(&win, &self.quad)
    }

    /// Fills block `b` of a tile `tw` wide (premultiplied results in `out`), splitting it while its source read
    /// is larger than [`BLOCK`].
    fn block(&self, tw: usize, b: Block, px: &[Px], out: &mut [f32]) -> Result<(), ImagingError> {
        let (bx, by, bw, bh) = b;
        let nc = self.work.nc;
        let (mut x0, mut x1, mut y0, mut y1) = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
        for y in by..by + bh {
            for p in &px[y * tw + bx..y * tw + bx + bw] {
                if let Px::Win { k, .. } = p {
                    (x0, x1, y0, y1) = (x0.min(k[0]), x1.max(k[1]), y0.min(k[2]), y1.max(k[3]));
                }
            }
        }
        if x0 > x1 || y0 > y1 {
            return Ok(());
        }
        let area = (x1 - x0 + 1) as f64 * (y1 - y0 + 1) as f64 * nc as f64;
        if area > BLOCK as f64 && (bw > 1 || bh > 1) {
            if bw >= bh {
                let h = bw / 2;
                self.block(tw, (bx, by, h, bh), px, out)?;
                return self.block(tw, (bx + h, by, bw - h, bh), px, out);
            }
            let h = bh / 2;
            self.block(tw, (bx, by, bw, h), px, out)?;
            return self.block(tw, (bx, by + h, bw, bh - h), px, out);
        }
        self.work.check_cancel()?;
        let rect = Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0 + 1) as i32, h: (y1 - y0 + 1) as i32 };
        let v = self.work.read(self.img, rect)?;
        let src = Src { v: &v, x0, y0, w: rect.w as usize };
        match nc {
            1 => self.pixels::<1>(tw, b, px, &src, out),
            2 => self.pixels::<2>(tw, b, px, &src, out),
            3 => self.pixels::<3>(tw, b, px, &src, out),
            _ => self.pixels::<4>(tw, b, px, &src, out),
        }
        Ok(())
    }

    fn pixels<const N: usize>(&self, tw: usize, b: Block, px: &[Px], src: &Src, out: &mut [f32]) {
        let (bx, by, bw, bh) = b;
        let mut wx = Vec::new();
        let mut wy = Vec::new();
        for y in by..by + bh {
            for x in bx..bx + bw {
                let i = y * tw + x;
                let Px::Win { c: (cx, cy), fp, k: [kx0, kx1, ky0, ky1] } = px[i] else { continue };
                let (acc, sum) = match fp {
                    Footprint::Axes { bx: fx, by: fy } => {
                        wx.clear();
                        wy.clear();
                        wx.extend((kx0..=kx1).map(|k| self.table.get(fx * (k as f64 - cx))));
                        wy.extend((ky0..=ky1).map(|k| self.table.get(fy * (k as f64 - cy))));
                        let sum = wx.iter().map(|&w| w as f64).sum::<f64>() * wy.iter().map(|&w| w as f64).sum::<f64>();
                        let mut acc = [0.0f64; N];
                        for (l, &wl) in (ky0..=ky1).zip(&wy) {
                            if wl == 0.0 {
                                continue;
                            }
                            let row = src.row::<N>(l, kx0, wx.len());
                            let mut part = [0.0f32; N];
                            for (p, &w) in row.iter().zip(&wx) {
                                for c in 0..N {
                                    part[c] += w * p[c];
                                }
                            }
                            for c in 0..N {
                                acc[c] += wl as f64 * part[c] as f64;
                            }
                        }
                        (acc, sum)
                    }
                    Footprint::General([[b11, b12], [_, b22]]) => {
                        let mut acc = [0.0f64; N];
                        let mut sum = 0.0f64;
                        for l in ky0..=ky1 {
                            let dy = l as f64 - cy;
                            let row = src.row::<N>(l, kx0, (kx1 - kx0 + 1) as usize);
                            let mut part = [0.0f32; N];
                            let mut rsum = 0.0f32;
                            for (k, p) in (kx0..=kx1).zip(row) {
                                let dx = k as f64 - cx;
                                let w = self.table.get(b11 * dx + b12 * dy) * self.table.get(b12 * dx + b22 * dy);
                                rsum += w;
                                for c in 0..N {
                                    part[c] += w * p[c];
                                }
                            }
                            sum += rsum as f64;
                            for c in 0..N {
                                acc[c] += part[c] as f64;
                            }
                        }
                        (acc, sum)
                    }
                };
                let o = &mut out[i * N..i * N + N];
                if sum > 0.0 {
                    for c in 0..N {
                        o[c] = (acc[c] / sum) as f32;
                    }
                } else {
                    let p = src.row::<N>((cy + 0.5).floor() as i64, (cx + 0.5).floor() as i64, 1)[0];
                    o.copy_from_slice(&p);
                }
            }
        }
    }
}

/// A source read: premultiplied working floats of `w` columns from source column `x0`, rows from `y0`.
struct Src<'a> {
    v: &'a [f32],
    x0: i64,
    y0: i64,
    w: usize,
}

impl Src<'_> {
    /// `n` pixels of source row `y` from column `x`.
    fn row<const N: usize>(&self, y: i64, x: i64, n: usize) -> &[[f32; N]] {
        let start = ((y - self.y0) as usize * self.w + (x - self.x0) as usize) * N;
        self.v[start..start + n * N].as_chunks::<N>().0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::PixelFormat;

    fn noise(w: u32, h: u32, fmt: PixelFormat) -> Raster {
        let mut s = 0x9e37_79b9_u32;
        let mut r = Raster::new(w, h, fmt).unwrap();
        for y in 0..h {
            for x in 0..w {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let v = s.to_le_bytes().map(|b| b as f32 / 255.0);
                assert!(r.set_pixel(x, y, [v[0], v[1], v[2], 0.25 + 0.75 * v[3]]));
            }
        }
        r
    }

    #[test]
    fn quads_map_their_corners_and_compose() {
        let to = [[3.0, 1.0], [20.0, -2.0], [25.0, 18.0], [-1.0, 12.0]];
        let m = Projective::quad([2.0, 4.0, 10.0, 6.0], to).unwrap();
        for ((x, y), t) in [(2.0, 4.0), (12.0, 4.0), (12.0, 10.0), (2.0, 10.0)].iter().zip(to) {
            let (u, v) = m.apply(*x, *y).unwrap();
            assert!((u - t[0]).abs() < 1e-9 && (v - t[1]).abs() < 1e-9, "{u} {v} {t:?}");
        }
        let inv = m.inverse().unwrap();
        let (u, v) = m.then(&inv).apply(5.5, 7.25).unwrap();
        assert!((u - 5.5).abs() < 1e-9 && (v - 7.25).abs() < 1e-9);
        // folds and lines refused
        assert!(Projective::quad([0.0, 0.0, 1.0, 1.0], [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]).is_err());
        assert!(Projective::quad([0.0, 0.0, 1.0, 1.0], [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [0.0, 1.0]]).is_err());
        assert!(Projective::quad([0.0, 0.0, 1.0, 1.0], [[0.0, 0.0], [4.0, 0.0], [1.0, 1.0], [0.0, 4.0]]).is_err());
        assert!(Projective::quad([0.0, 0.0, 0.0, 1.0], to).is_err());
        assert!(Projective::quad([0.0, 0.0, 1.0, 1.0], [[f64::NAN, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).is_err());
        let a = Affine::rotate(30.0).then(&Affine::translate(4.0, 2.0));
        assert_eq!(Projective::from(a).to_affine(), Some(a));
        assert_eq!(Projective { i: -1.0, ..Projective::IDENTITY }.to_affine(), None);
    }

    #[test]
    fn the_perspective_route_is_close_to_transform_on_affine_maps() {
        for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA16, PixelFormat::GREY8] {
            let img = noise(37, 23, fmt);
            for a in [
                Affine::rotate(17.0),
                Affine::scale(0.4, 0.7).then(&Affine::rotate(-33.0)),
                Affine::shear(0.3, -0.2).then(&Affine::translate(2.5, -1.25)),
            ] {
                for sampler in [Sampler::Lanczos3, Sampler::Bilinear, Sampler::Nearest, Sampler::Box] {
                    let t = Transform {
                        sampler,
                        base: FilterOptions { light: Light::Stored, ..t0() },
                        ..Default::default()
                    };
                    let want = transform(&img, &a, &t).unwrap();
                    let frame = a.bounds(37, 23).unwrap();
                    let p = Projective::from(a);
                    let got = perspective(&img, &p, &p.inverse().unwrap(), frame, &t).unwrap();
                    assert_eq!((got.width(), got.height(), got.format()), (want.width(), want.height(), want.format()));
                    let top = if fmt.depth == crate::imaging::Depth::U16 { 1 } else { 0 };
                    let (g, w) = (got.to_bytes(), want.to_bytes());
                    let diff = if top == 1 {
                        g.as_chunks::<2>()
                            .0
                            .iter()
                            .zip(w.as_chunks::<2>().0)
                            .map(|(a, b)| (u16::from_ne_bytes(*a) as i32 - u16::from_ne_bytes(*b) as i32).abs())
                            .max()
                    } else {
                        g.iter().zip(&w).map(|(a, b)| (*a as i32 - *b as i32).abs()).max()
                    };
                    assert!(diff.unwrap_or(0) <= 1, "{fmt:?} {a:?} {sampler:?}: {diff:?}");
                }
            }
        }
    }

    fn t0() -> FilterOptions {
        Transform::default().base
    }

    use crate::imaging::filter::FilterOptions;
}

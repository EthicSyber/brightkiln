//! Overlap tests between two cores (convex point sets grown by a radius).
//!
//! When the cores overlap, the separating axis test over the cores' face normals gives the shortest way out, and
//! the incident edge clipped against the reference face gives up to two contact points. When they do not, the
//! closest points between them decide (only shapes with a radius can still overlap then).

use super::exact::{self, V};
use super::shape::Core;
use super::{Contact, Vec2};

/// Where an axis comes from on its core: an edge (start, end), or a single point (a segment's end).
#[derive(Clone, Copy, Debug)]
enum Face {
    Edge(Vec2, Vec2),
    Point(Vec2),
}

#[derive(Clone, Copy, Debug)]
struct Axis {
    /// Unit vector pointing out of the core.
    u: Vec2,
    /// The core's furthest reach along `u`.
    offset: f32,
    face: Face,
}

/// The normal used when nothing better can be told: moving the first shape back along it moves it up the screen.
const FALLBACK_NORMAL: Vec2 = Vec2 { x: 0.0, y: 1.0 };

/// The core's outward face normals: one per polygon edge; both sides and both ends for a segment; none for a point.
fn axes(c: &Core) -> ([Axis; 8], usize) {
    let mut out = [Axis { u: Vec2::ZERO, offset: 0.0, face: Face::Point(Vec2::ZERO) }; 8];
    let mut k = 0;
    let mut push = |ax: Axis| {
        out[k] = ax;
        k += 1;
    };
    match c.n {
        1 => {}
        2 => {
            let (a, b) = (c.v[0], c.v[1]);
            if let Some(d) = (b - a).normalized() {
                let n = Vec2::new(d.y, -d.x);
                // Ends first, so segments touching end to end get the normal along their line.
                push(Axis { u: d, offset: b.dot(d), face: Face::Point(b) });
                push(Axis { u: -d, offset: -a.dot(d), face: Face::Point(a) });
                push(Axis { u: n, offset: a.dot(n), face: Face::Edge(a, b) });
                push(Axis { u: -n, offset: -a.dot(n), face: Face::Edge(b, a) });
            }
        }
        n => {
            for i in 0..n {
                let (a, b) = c.edge(i);
                if let Some(d) = (b - a).normalized() {
                    let u = Vec2::new(d.y, -d.x);
                    push(Axis { u, offset: a.dot(u), face: Face::Edge(a, b) });
                }
            }
        }
    }
    (out, k)
}

fn min_along(c: &Core, u: Vec2) -> f32 {
    c.points().iter().map(|v| v.dot(u)).fold(f32::INFINITY, f32::min)
}

/// The closest pair of points (on `a`, on `b`) of two cores that do not overlap.
fn closest_pair(a: &Core, b: &Core) -> (Vec2, Vec2) {
    let mut best = (f32::INFINITY, a.v[0], b.v[0]);
    for &p in a.points() {
        let q = b.closest_on_boundary(p);
        let d = (q - p).length_squared();
        if d < best.0 {
            best = (d, p, q);
        }
    }
    for &q in b.points() {
        let p = a.closest_on_boundary(q);
        let d = (q - p).length_squared();
        if d < best.0 {
            best = (d, p, q);
        }
    }
    (best.1, best.2)
}

enum Class {
    Apart,
    /// The cores overlap: the least separation (not positive), its axis, and whether that axis is `a`'s.
    Cores(f32, Axis, bool),
    /// The cores are apart but within the radii: the closest points.
    Rounded(Vec2, Vec2),
}

/// Whether the boxes of two cores are more than `r` apart. The sides of a polygon that is almost a line are all but parallel and do not
/// tell where it ends, so this does.
fn apart(a: &Core, b: &Core, r: f32) -> bool {
    let range = |c: &Core, of: fn(&Vec2) -> f32| {
        c.points().iter().map(of).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    [(|p: &Vec2| p.x) as fn(&Vec2) -> f32, |p| p.y].into_iter().any(|of| {
        let ((a0, a1), (b0, b1)) = (range(a, of), range(b, of));
        b0 - a1 > r || a0 - b1 > r
    })
}

fn classify(a: &Core, b: &Core) -> Class {
    let r = a.r + b.r;
    if apart(a, b, r) {
        return Class::Apart;
    }
    let mut best: Option<(f32, Axis, bool)> = None;
    let (ax_a, na) = axes(a);
    for ax in &ax_a[..na] {
        let sep = min_along(b, ax.u) - ax.offset;
        if best.is_none_or(|(s, _, _)| sep > s) {
            best = Some((sep, *ax, true));
        }
    }
    let (ax_b, nb) = axes(b);
    for ax in &ax_b[..nb] {
        let sep = min_along(a, ax.u) - ax.offset;
        if best.is_none_or(|(s, _, _)| sep > s) {
            best = Some((sep, *ax, false));
        }
    }
    match best {
        // The separation along an axis is never more than the distance between the cores.
        Some((sep, _, _)) if sep > r => Class::Apart,
        Some((sep, ax, is_a)) if sep <= 0.0 && !apart(a, b, 0.0) => Class::Cores(sep, ax, is_a),
        _ => {
            let (pa, pb) = closest_pair(a, b);
            if (pb - pa).length_squared() > r * r {
                Class::Apart
            } else {
                Class::Rounded(pa, pb)
            }
        }
    }
}

pub(crate) fn overlaps(a: &Core, b: &Core) -> bool {
    !matches!(classify(a, b), Class::Apart)
}

pub(crate) fn collide(a: &Core, b: &Core) -> Option<Contact> {
    match classify(a, b) {
        Class::Apart => None,
        Class::Rounded(pa, pb) => {
            let delta = pb - pa;
            let d = delta.length();
            let n = if d > 1e-3 * exact::extent(a, b) {
                delta.normalized()
            } else {
                // Too close for the difference of rounded points to have a direction.
                let still = V::new(0.0, 0.0);
                exact::direction(a, still, b, exact::closest(a, still, b).0).map(V::to_f32)
            };
            let n = n.unwrap_or(FALLBACK_NORMAL);
            let point = (pa + n * a.r + pb - n * b.r) * 0.5;
            Some(Contact { normal: n, depth: (a.r + b.r) - d, points: [point, Vec2::ZERO], point_count: 1 })
        }
        Class::Cores(sep, ax, ref_is_a) => {
            let (r, i) = if ref_is_a { (a, b) } else { (b, a) };
            let (points, point_count) = clip(r, i, &ax);
            let normal = if ref_is_a { ax.u } else { -ax.u };
            Some(Contact { normal, depth: (a.r + b.r) - sep, points, point_count })
        }
    }
}

/// Contact points between reference core `r` (whose face `ax` is) and incident core `i`, each halfway through the
/// overlap at that spot.
fn clip(r: &Core, i: &Core, ax: &Axis) -> ([Vec2; 2], u8) {
    let u = ax.u;
    let at = |x: Vec2| {
        let s = x.dot(u) - ax.offset;
        (s, x + u * ((r.r - i.r - s) * 0.5))
    };
    let deepest = || {
        let mut best = i.v[0];
        for &v in &i.points()[1..] {
            if v.dot(u) < best.dot(u) {
                best = v;
            }
        }
        ([at(best).1, Vec2::ZERO], 1)
    };
    let (v1, v2) = match ax.face {
        Face::Edge(v1, v2) => (v1, v2),
        Face::Point(p) => {
            // A segment's end poking in: halfway between it and the nearest point of the other core.
            let x = if i.polygon_contains(p) { p } else { i.closest_on_boundary(p) };
            return ([((p + u * r.r) + (x - u * i.r)) * 0.5, Vec2::ZERO], 1);
        }
    };
    // The incident feature: the edge of `i` facing most against `u`.
    let (mut p, mut q) = match i.n {
        1 => return deepest(),
        2 => (i.v[0], i.v[1]),
        n => {
            let mut best = (f32::INFINITY, 0);
            for k in 0..n {
                let (a, b) = i.edge(k);
                let e = b - a;
                let len = e.length();
                if len > 0.0 {
                    let facing = (e.y * u.x - e.x * u.y) / len;
                    if facing < best.0 {
                        best = (facing, k);
                    }
                }
            }
            i.edge(best.1)
        }
    };
    // Keep the part of the incident edge beside the reference face.
    let t = v2 - v1;
    for (origin, dir) in [(v1, t), (v2, -t)] {
        let (fp, fq) = ((p - origin).dot(dir), (q - origin).dot(dir));
        if fp < 0.0 && fq < 0.0 {
            return deepest();
        }
        if fp < 0.0 {
            p = p + (q - p) * (fp / (fp - fq));
        } else if fq < 0.0 {
            q = q + (p - q) * (fq / (fq - fp));
        }
    }
    let mut out = [Vec2::ZERO; 2];
    let mut k = 0;
    for x in [p, q] {
        let (s, pt) = at(x);
        if s <= r.r + i.r && (k == 0 || out[0] != pt) {
            out[k] = pt;
            k += 1;
        }
    }
    if k == 0 {
        return deepest();
    }
    (out, k as u8)
}

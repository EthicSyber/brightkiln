//! Collision against plain reference versions on random shapes: the overlap depth is the least over a set of
//! directions that holds the answer (face normals, and directions to round shapes' centers), point tests and
//! segment casts against signed distances computed separately.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::collide::{collide, overlaps, Aabb, Polygon, Shape, Vec2};
use proptest::prelude::*;

const TOL: f32 = 2e-3;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

/// The shape as points plus a radius (a rectangle as its corners, a circle as its center).
fn hull(s: &Shape) -> (Vec<Vec2>, f32) {
    match s {
        Shape::Rect(r) => (vec![r.min, v(r.max.x, r.min.y), r.max, v(r.min.x, r.max.y)], 0.0),
        Shape::Circle(c) => (vec![c.center], c.radius),
        Shape::Polygon(p) => (p.points().to_vec(), 0.0),
        Shape::Segment(s) => (vec![s.a, s.b], 0.0),
    }
}

/// How far the shape reaches along unit `u`.
fn support(s: &Shape, u: Vec2) -> f32 {
    let (pts, r) = hull(s);
    pts.iter().map(|p| p.dot(u)).fold(f32::NEG_INFINITY, f32::max) + r
}

/// How much the shapes overlap along unit `u` (from `a` toward `b`); negative when that direction separates them.
fn overlap_along(a: &Shape, b: &Shape, u: Vec2) -> f32 {
    support(a, u) + support(b, -u)
}

/// Face normals of a shape's outline, both ways (for segments and flat rectangles too), and its edge directions.
fn directions(s: &Shape, out: &mut Vec<Vec2>) {
    let (pts, _) = hull(s);
    for i in 0..pts.len() {
        let e = pts[(i + 1) % pts.len()] - pts[i];
        if let Some(d) = e.normalized() {
            out.extend([d, -d, d.perp(), -d.perp()]);
        }
    }
}

/// The least overlap over every direction that can hold the answer for two convex shapes.
fn reference_depth(a: &Shape, b: &Shape) -> f32 {
    let mut dirs = vec![v(1.0, 0.0), v(-1.0, 0.0), v(0.0, 1.0), v(0.0, -1.0)];
    directions(a, &mut dirs);
    directions(b, &mut dirs);
    let (pa, ra) = hull(a);
    let (pb, rb) = hull(b);
    if ra > 0.0 || rb > 0.0 || pa.len() == 1 || pb.len() == 1 {
        for p in &pa {
            for q in &pb {
                if let Some(d) = (*q - *p).normalized() {
                    dirs.extend([d, -d]);
                }
            }
        }
        // A round shape against an edge: the edge normal is already in, and the closest point on the edge to the
        // center is either an end (a vertex direction) or along that normal.
    }
    dirs.iter().map(|&u| overlap_along(a, b, u)).fold(f32::INFINITY, f32::min)
}

fn point_seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let d = b - a;
    let t = if d.length_squared() > 0.0 { ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + d * t)).length()
}

/// Signed distance from `p` to the shape: negative inside (as far as the nearest edge), 0 on the boundary.
fn signed_dist(s: &Shape, p: Vec2) -> f32 {
    let (pts, r) = hull(s);
    let n = pts.len();
    let edge_dist = (0..n.max(2) - 1 + usize::from(n > 2))
        .map(|i| point_seg_dist(p, pts[i % n], pts[(i + 1) % n]))
        .fold(f32::INFINITY, f32::min);
    let base = if n == 1 { (p - pts[0]).length() } else { edge_dist };
    let area = n > 2 && (0..n).all(|i| (pts[(i + 1) % n] - pts[i]).length() > 0.0);
    let inside = area && (0..n).all(|i| (pts[(i + 1) % n] - pts[i]).cross(p - pts[i]) >= 0.0);
    if inside {
        -base - r
    } else {
        base - r
    }
}

fn coord() -> impl Strategy<Value = f32> {
    -40.0f32..40.0
}

fn point() -> impl Strategy<Value = Vec2> {
    (coord(), coord()).prop_map(|(x, y)| v(x, y))
}

fn convex_hull(mut pts: Vec<Vec2>) -> Vec<Vec2> {
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup();
    let mut lower: Vec<Vec2> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2
            && (lower[lower.len() - 1] - lower[lower.len() - 2]).cross(p - lower[lower.len() - 1]) <= 0.0
        {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2
            && (upper[upper.len() - 1] - upper[upper.len() - 2]).cross(p - upper[upper.len() - 1]) <= 0.0
        {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn shape() -> impl Strategy<Value = Shape> {
    prop_oneof![
        (point(), 0.0f32..30.0, 0.0f32..30.0, 0u8..10).prop_map(|(p, w, h, flat)| {
            // Now and then a rectangle with no width or height (a segment or a point).
            let (w, h) = match flat {
                0 => (0.0, h),
                1 => (w, 0.0),
                _ => (w, h),
            };
            Shape::Rect(Aabb::new(p.x, p.y, w, h))
        }),
        (point(), 0.0f32..20.0).prop_map(|(c, r)| Shape::circle(c, r)),
        (point(), 1.0f32..20.0, 3usize..=8, -360.0f32..360.0)
            .prop_filter_map("regular", |(c, r, n, a)| Polygon::regular(c, r, n, a).ok().map(Shape::Polygon)),
        (point(), 1.0f32..30.0, 1.0f32..30.0, -360.0f32..360.0)
            .prop_filter_map("box", |(c, w, h, a)| { Polygon::rotated_rect(c, v(w, h), a).ok().map(Shape::Polygon) }),
        (point(), proptest::collection::vec((-15.0f32..15.0, -15.0f32..15.0), 3..12)).prop_filter_map(
            "hull",
            |(c, ps)| {
                let h = convex_hull(ps.into_iter().map(|(x, y)| c + v(x, y)).collect());
                if h.len() > 8 {
                    return None;
                }
                Polygon::new(&h).ok().map(Shape::Polygon)
            }
        ),
        (point(), point()).prop_map(|(a, b)| Shape::segment(a, b)),
    ]
}

fn scale(a: &Shape, b: &Shape) -> f32 {
    let bb = a.aabb().union(&b.aabb());
    1.0 + bb.width().max(bb.height())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]

    #[test]
    fn contact_matches_reference(a in shape(), b in shape()) {
        let tol = TOL * scale(&a, &b);
        let reference = reference_depth(&a, &b);
        let got = collide(&a, &b);
        prop_assert_eq!(got.is_some(), overlaps(&a, &b));
        match got {
            None => prop_assert!(reference < tol, "missed an overlap of {reference}"),
            Some(c) => {
                prop_assert!(reference > -tol, "contact where the reference finds a gap of {}", -reference);
                prop_assert!((c.normal.length() - 1.0).abs() < 1e-4);
                prop_assert!((c.depth - reference).abs() <= tol, "depth {} vs reference {reference}", c.depth);
                // Moving `a` back along the normal by the depth separates them exactly.
                prop_assert!((overlap_along(&a, &b, c.normal) - c.depth).abs() <= tol);
                prop_assert!(c.point_count == 1 || c.point_count == 2);
                for p in c.points() {
                    prop_assert!(signed_dist(&a, *p) <= c.depth + tol && signed_dist(&b, *p) <= c.depth + tol,
                        "contact point {p:?} too far from the shapes");
                }
                // Seen the other way round: the same depth, the normal turned around.
                let back = collide(&b, &a).unwrap();
                prop_assert!((back.depth - c.depth).abs() <= tol);
                prop_assert!((overlap_along(&b, &a, back.normal) - back.depth).abs() <= tol);
            }
        }
    }

    #[test]
    fn points_match_reference(s in shape(), p in point()) {
        let d = signed_dist(&s, p);
        let tol = 1e-3 * scale(&s, &s);
        if d > tol { prop_assert!(!s.contains_point(p)); }
        if d < -tol { prop_assert!(s.contains_point(p)); }
    }

    #[test]
    fn casts_match_reference(s in shape(), from in point(), to in point()) {
        let tol = TOL * scale(&s, &Shape::segment(from, to));
        let hit = s.raycast(from, to);
        let dir = to - from;
        const STEPS: usize = 2000;
        let first_inside = (0..=STEPS).map(|i| i as f32 / STEPS as f32).find(|&t| signed_dist(&s, from + dir * t) < -tol);
        match hit {
            None => prop_assert!(first_inside.is_none(), "missed: inside at t = {first_inside:?}"),
            Some(h) if h.inside => {
                prop_assert!(signed_dist(&s, from) <= tol);
                prop_assert_eq!((h.t, h.normal), (0.0, Vec2::ZERO));
            }
            Some(h) => {
                prop_assert!(signed_dist(&s, from) > -tol);
                prop_assert!((0.0..=1.0).contains(&h.t));
                prop_assert!(signed_dist(&s, h.point).abs() <= tol, "hit point off the shape");
                prop_assert!((h.normal.length() - 1.0).abs() < 1e-4);
                prop_assert!(h.normal.dot(dir) <= tol, "normal faces along the cast");
                if let Some(t) = first_inside {
                    prop_assert!(h.t <= t + 1e-6, "hit at {} after being inside at {t}", h.t);
                }
                // Nothing of the shape before the hit.
                let len = dir.length();
                for i in 0..STEPS {
                    let t = h.t * i as f32 / STEPS as f32;
                    if (h.t - t) * len > tol {
                        prop_assert!(signed_dist(&s, from + dir * t) > -tol, "inside at {t} before the hit at {}", h.t);
                    }
                }
            }
        }
        // Segment shapes have no inside: check them against plain intersection.
        if let Shape::Segment(seg) = s {
            let (p, r) = (from, dir);
            let (q, e) = (seg.a, seg.b - seg.a);
            let den = r.cross(e);
            if den.abs() > 1e-3 * r.length() * e.length() {
                let t = (q - p).cross(e) / den;
                let u = (q - p).cross(r) / den;
                let m = 1e-3;
                if (m..=1.0 - m).contains(&t) && (m..=1.0 - m).contains(&u) {
                    let h = hit.expect("missed a crossing segment");
                    prop_assert!((h.t - t).abs() <= 1e-3 || h.inside);
                }
                if t < -m || t > 1.0 + m || u < -m || u > 1.0 + m {
                    prop_assert!(hit.is_none(), "hit a segment the cast does not reach");
                }
            }
        }
    }
}

#[test]
fn reference_sanity() {
    let a = Shape::rect(0.0, 0.0, 10.0, 10.0);
    assert_eq!(reference_depth(&a, &Shape::rect(8.0, 3.0, 10.0, 10.0)), 2.0);
    assert!(reference_depth(&a, &Shape::rect(11.0, 0.0, 1.0, 1.0)) < 0.0);
    assert!((signed_dist(&a, v(5.0, 5.0)) + 5.0).abs() < 1e-6);
    assert!((signed_dist(&Shape::circle(v(0.0, 0.0), 2.0), v(3.0, 4.0)) - 3.0).abs() < 1e-6);
}

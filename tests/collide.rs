//! Collision against plain reference versions on random shapes: the overlap depth is the least over a set of
//! directions that holds the answer (face normals, and directions to round shapes' centers), point tests and
//! segment casts against signed distances computed separately.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::collide::{collide, overlaps, Aabb, Polygon, Shape, ShapeId, SlideOptions, SpatialGrid, Vec2};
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

/// The first time (by fine sampling, then halving) at which `a` moved by `motion * t` overlaps `b`.
fn reference_toi(a: &Shape, motion: Vec2, b: &Shape) -> Option<f32> {
    const N: usize = 2000;
    let at = |t: f32| overlaps(&a.translated(motion * t), b);
    let k = (1..=N).find(|&k| at(k as f32 / N as f32))?;
    let (mut lo, mut hi) = ((k - 1) as f32 / N as f32, k as f32 / N as f32);
    for _ in 0..30 {
        let mid = (lo + hi) * 0.5;
        if at(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(hi)
}

/// Two shapes with no thickness facing each other (a point on a segment, say) touch only exactly on a line, which a
/// nudge seldom lands on: they count as touching when they are within `tol` along `normal` (from `b` toward `a`)
/// and their boxes, grown by `tol`, overlap.
fn flush(a: &Shape, b: &Shape, normal: Vec2, tol: f32) -> bool {
    let sep = -support(a, -normal) - support(b, normal);
    let (ba, bb) = (a.aabb(), b.aabb());
    let pad = v(tol, tol);
    sep.abs() <= tol && Aabb { min: ba.min - pad, max: ba.max + pad }.overlaps(&bb)
}

fn depth_at(a: &Shape, b: &Shape) -> f32 {
    collide(a, b).map_or(0.0, |c| c.depth)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, ..ProptestConfig::default() })]

    #[test]
    fn sweeps_match_reference(a in shape(), b in shape(), m in point()) {
        prop_assume!(!overlaps(&a, &b));
        let tol = TOL * (scale(&a, &b) + m.length());
        let hit = a.cast(m, &b);
        let reference = reference_toi(&a, m, &b);
        match hit {
            Some(h) => {
                prop_assert!(!h.start_overlap);
                prop_assert!((0.0..=1.0).contains(&h.t));
                prop_assert!((h.normal.length() - 1.0).abs() < 1e-3);
                let moved = a.translated(m * h.t);
                prop_assert!(depth_at(&moved, &b) <= tol, "overlaps at the hit: {:?}", collide(&moved, &b));
                // Really touching there: a small nudge toward the other shape overlaps it (small, as a thin
                // shape could pass right through).
                let touching = [1e-3, 1e-2, 0.1, 1.0].iter().any(|k| overlaps(&moved.translated(-h.normal * (tol * k)), &b))
                    || flush(&moved, &b, h.normal, tol);
                prop_assert!(touching, "not touching at the hit {:?}", h);
                if let Some(r) = reference {
                    prop_assert!(h.t <= r + tol / (1.0 + m.length()), "hit late: {} vs {}", h.t, r);
                }
            }
            None => {
                if let Some(r) = reference {
                    // Only a graze shallower than the tolerance may be missed.
                    let mut deepest = 0.0f32;
                    for k in 0..=200 {
                        let t = r + (1.0 - r) * k as f32 / 200.0;
                        deepest = deepest.max(depth_at(&a.translated(m * t), &b));
                    }
                    prop_assert!(deepest <= tol, "missed a hit at {} (depth {})", r, deepest);
                }
            }
        }
    }

    #[test]
    fn grid_matches_brute_force(
        shapes in proptest::collection::vec(shape(), 1..30),
        cell in 2.0f32..40.0,
        removes in proptest::collection::vec(any::<prop::sample::Index>(), 0..5),
        moves in proptest::collection::vec((any::<prop::sample::Index>(), point()), 0..5),
        probe in shape(),
        p in point(),
        from in point(),
        to in point(),
        m in point(),
    ) {
        let mut g = SpatialGrid::new(cell).unwrap();
        let mut live: Vec<(ShapeId, Shape)> = Vec::new();
        for s in &shapes {
            let id = g.insert(*s, 0).unwrap();
            live.push((id, *s));
        }
        for (i, d) in &moves {
            let k = i.index(live.len());
            let moved = live[k].1.translated(*d * 0.5);
            prop_assert!(g.set_shape(live[k].0, moved));
            live[k].1 = moved;
        }
        for i in &removes {
            if !live.is_empty() {
                let k = i.index(live.len());
                let (id, _) = live.remove(k);
                prop_assert!(g.remove(id).is_some());
            }
        }
        prop_assert_eq!(g.len(), live.len());
        let area = probe.aabb();
        let want: Vec<ShapeId> = live.iter().filter(|(_, s)| s.aabb().overlaps(&area)).map(|(i, _)| *i).collect();
        prop_assert_eq!(g.query_aabb(&area), want);
        let want: Vec<ShapeId> = live.iter().filter(|(_, s)| overlaps(&probe, s)).map(|(i, _)| *i).collect();
        prop_assert_eq!(g.query_shape(&probe), want);
        let want: Vec<ShapeId> = live.iter().filter(|(_, s)| s.contains_point(p)).map(|(i, _)| *i).collect();
        prop_assert_eq!(g.query_point(p), want);
        let mut want = Vec::new();
        for (i, (a, sa)) in live.iter().enumerate() {
            for (b, sb) in &live[i + 1..] {
                if overlaps(sa, sb) {
                    want.push((*a, *b));
                }
            }
        }
        prop_assert_eq!(g.pairs(), want.clone());
        prop_assert_eq!(g.contacts().into_iter().map(|(a, b, _)| (a, b)).collect::<Vec<_>>(), want);
        // Nearest first; ties to the smaller id.
        let mut want_ray: Option<(ShapeId, f32)> = None;
        for (id, s) in &live {
            if let Some(h) = s.raycast(from, to) {
                if want_ray.is_none_or(|(_, t)| h.t < t) {
                    want_ray = Some((*id, h.t));
                }
            }
        }
        prop_assert_eq!(g.raycast(from, to).map(|(i, h)| (i, h.t)), want_ray);
        let mut want_cast: Option<(ShapeId, f32)> = None;
        for (id, s) in &live {
            if let Some(h) = probe.cast(m, s) {
                if want_cast.is_none_or(|(_, t)| h.t < t) {
                    want_cast = Some((*id, h.t));
                }
            }
        }
        prop_assert_eq!(g.cast(&probe, m).map(|(i, h)| (i, h.t)), want_cast);
    }

    #[test]
    fn slides_stay_clear(
        shapes in proptest::collection::vec(shape(), 1..15),
        body in shape(),
        m in point(),
        up in point(),
        iterations in 1u32..6,
    ) {
        let mut g = SpatialGrid::new(16.0).unwrap();
        for s in &shapes {
            g.insert(*s, 0).unwrap();
        }
        if !g.query_shape(&body).is_empty() {
            return Ok(());
        }
        let m = m * 2.0;
        let o = SlideOptions { up, max_iterations: iterations, ..SlideOptions::default() };
        let r = g.move_and_slide(&body, m, &o, |_| true);
        let moved = body.translated(r.delta);
        let tol = TOL * (scale(&body, &body) + m.length());
        for (id, s) in g.iter() {
            prop_assert!(depth_at(&moved, s) <= tol, "ended inside {:?}: {:?}", id, collide(&moved, s));
        }
        prop_assert!(r.delta.length() <= m.length() * 1.0001 + 1e-3);
        prop_assert!(r.hits.len() <= iterations as usize);
        prop_assert_eq!(r.on_floor, r.floor_normal.is_some());
        prop_assert_eq!(&g.move_and_slide(&body, m, &o, |_| true), &r);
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

// ------------------------------------------------------------------ the grid at the edges of f32

/// `x` moved `ulps` representable values up (or down).
fn nudge(mut x: f32, ulps: i32) -> f32 {
    for _ in 0..ulps.unsigned_abs() {
        x = if ulps > 0 { x.next_up() } else { x.next_down() };
    }
    x
}

/// Coordinates where rounding decides: around 0, cell borders, and tiny values whose squares vanish.
fn edge_coord() -> impl Strategy<Value = f32> {
    (prop::sample::select(vec![0.0f32, 1.0, 2.0, 4.0, 8.0, 100.0, 6.0e-8, 1.0e-20, 1.0e-38]), any::<bool>(), -3i32..=3)
        .prop_map(|(b, neg, ulps)| nudge(if neg { -b } else { b }, ulps))
}

fn edge_size() -> impl Strategy<Value = f32> {
    (prop::sample::select(vec![0.0f32, 1.0e-38, 1.0e-20, 1.0, 2.0, 4.0]), -2i32..=2)
        .prop_map(|(b, ulps)| nudge(b, ulps).max(0.0))
}

fn edge_point() -> impl Strategy<Value = Vec2> {
    (edge_coord(), edge_coord()).prop_map(|(x, y)| v(x, y))
}

fn edge_shape() -> impl Strategy<Value = Shape> {
    prop_oneof![
        (edge_point(), edge_size(), edge_size()).prop_map(|(p, w, h)| Shape::Rect(Aabb::new(p.x, p.y, w, h))),
        (edge_point(), edge_size()).prop_map(|(c, r)| Shape::circle(c, r)),
        (edge_point(), edge_point()).prop_map(|(a, b)| Shape::segment(a, b)),
        (edge_point(), prop::sample::select(vec![0.0f32, 45.0, 90.0]))
            .prop_filter_map("rotated", |(c, a)| Polygon::rotated_rect(c, v(2.0, 1.0), a).ok().map(Shape::Polygon)),
    ]
}

/// The grid's answers against testing every shape, for shapes a few ulps apart.
fn check_grid_against_every_shape(shapes: &[Shape], cell: f32, probe: &Shape, p: Vec2, from: Vec2, to: Vec2) {
    let mut g = SpatialGrid::new(cell).unwrap();
    let live: Vec<(ShapeId, Shape)> = shapes.iter().map(|s| (g.insert(*s, 0).unwrap(), *s)).collect();
    let want: Vec<ShapeId> = live.iter().filter(|(_, s)| overlaps(probe, s)).map(|(i, _)| *i).collect();
    assert_eq!(g.query_shape(probe), want, "query_shape");
    let want: Vec<ShapeId> = live.iter().filter(|(_, s)| s.contains_point(p)).map(|(i, _)| *i).collect();
    assert_eq!(g.query_point(p), want, "query_point");
    let mut want = Vec::new();
    for (i, (a, sa)) in live.iter().enumerate() {
        for (b, sb) in &live[i + 1..] {
            if overlaps(sa, sb) {
                want.push((*a, *b));
            }
        }
    }
    assert_eq!(g.pairs(), want, "pairs");
    assert_eq!(g.contacts().into_iter().map(|(a, b, _)| (a, b)).collect::<Vec<_>>(), want, "contacts");
    let mut want_ray: Option<(ShapeId, f32)> = None;
    for (id, s) in &live {
        if let Some(h) = s.raycast(from, to) {
            if want_ray.is_none_or(|(_, t)| h.t < t) {
                want_ray = Some((*id, h.t));
            }
        }
    }
    assert_eq!(g.raycast(from, to).map(|(i, h)| (i, h.t)), want_ray, "raycast");
}

#[test]
fn grid_agrees_for_shapes_a_hair_apart() {
    // Found by the Python tests: exact tests that round to touching just outside the exact bounding boxes.
    let point = |x: f32| Shape::Rect(Aabb::new(x, 0.0, 0.0, 0.0));
    let ring = Shape::circle(v(1.0, 0.0), 1.0);
    let o = v(0.0, 0.0);
    check_grid_against_every_shape(&[point(0.0), point(-5.960_464_5e-8), ring], 4.0, &ring, o, o, o);
    let probe = Shape::rect(0.0, 0.0, 0.0, 1.175_494_4e-38);
    check_grid_against_every_shape(&[point(0.0)], 4.0, &probe, probe.center(), o, o);
    // A rect only a subnormal high: its short edges still give normals, so a point 4 away does not overlap it.
    let thin = Shape::Rect(Aabb { min: v(-1.0, 1e-38), max: v(0.0, 1.000_000_1e-38) });
    let dot = Shape::circle(v(4.0, 1e-38), 0.0);
    assert!(!overlaps(&thin, &dot) && !overlaps(&dot, &thin) && !thin.contains_point(v(4.0, 1e-38)));
    check_grid_against_every_shape(&[dot, thin], 1.0, &dot, o, o, o);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]

    #[test]
    fn grid_matches_brute_force_at_the_edges(
        shapes in proptest::collection::vec(edge_shape(), 1..12),
        cell in prop::sample::select(vec![1.0f32, 2.0, 4.0, 3.5]),
        probe in edge_shape(),
        p in edge_point(),
        from in edge_point(),
        to in edge_point(),
    ) {
        let p = if p.x == 0.0 { probe.center() } else { p };
        check_grid_against_every_shape(&shapes, cell, &probe, p, from, to);
    }
}

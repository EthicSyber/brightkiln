use super::*;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-5 * (1.0 + a.abs().max(b.abs()))
}

fn close_v(a: Vec2, b: Vec2) -> bool {
    close(a.x, b.x) && close(a.y, b.y)
}

#[test]
fn vec2_basics() {
    assert_eq!(v(1.0, 2.0) + v(3.0, 4.0), v(4.0, 6.0));
    assert_eq!(v(1.0, 2.0) - v(3.0, 5.0), v(-2.0, -3.0));
    assert_eq!(2.0 * v(1.0, -2.0), v(2.0, -4.0));
    assert_eq!(v(1.0, 2.0).dot(v(3.0, 4.0)), 11.0);
    assert_eq!(v(1.0, 0.0).cross(v(0.0, 1.0)), 1.0);
    assert_eq!(v(1.0, 0.0).perp(), v(0.0, 1.0));
    assert_eq!(v(3.0, 4.0).length(), 5.0);
    assert_eq!(v(0.0, 0.0).normalized(), None);
    assert_eq!(v(f32::NAN, 0.0).normalized(), None);
    assert_eq!(v(0.0, -2.0).normalized(), Some(v(0.0, -1.0)));
    assert_eq!(v(0.0, 0.0).lerp(v(2.0, 4.0), 0.5), v(1.0, 2.0));
}

#[test]
fn polygon_validation_and_winding() {
    let cw = [v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)];
    let p = Polygon::new(&cw).unwrap();
    assert_eq!(p.points(), &cw);
    let mut ccw = cw;
    ccw.reverse();
    // Given the other way round, kept clockwise on screen.
    let q = Polygon::new(&ccw).unwrap();
    let pts = q.points();
    for i in 0..4 {
        assert!((pts[(i + 1) % 4] - pts[i]).cross(pts[(i + 2) % 4] - pts[(i + 1) % 4]) > 0.0);
    }
    assert_eq!(Polygon::new(&cw[..2]), Err(PolygonError::TooFew));
    assert_eq!(Polygon::new(&[v(0.0, 0.0); 9]), Err(PolygonError::TooMany));
    assert_eq!(Polygon::new(&[v(0.0, 0.0), v(f32::NAN, 0.0), v(0.0, 1.0)]), Err(PolygonError::NotFinite));
    // Concave, repeated point, points in a line, a star that turns the same way at every corner.
    assert_eq!(
        Polygon::new(&[v(0.0, 0.0), v(2.0, 0.0), v(1.0, 0.5), v(2.0, 2.0), v(0.0, 2.0)]),
        Err(PolygonError::NotConvex)
    );
    assert_eq!(Polygon::new(&[v(0.0, 0.0), v(1.0, 0.0), v(1.0, 0.0), v(0.0, 1.0)]), Err(PolygonError::NotConvex));
    assert_eq!(Polygon::new(&[v(0.0, 0.0), v(1.0, 0.0), v(2.0, 0.0), v(1.0, 1.0)]), Err(PolygonError::NotConvex));
    assert_eq!(Polygon::new(&[v(0.0, 0.0), v(1.0, 1.0), v(2.0, 2.0)]), Err(PolygonError::NotConvex));
    let star: Vec<Vec2> = (0..5)
        .map(|i| {
            let (s, c) = crate::sprite::sin_cos_deg(144.0 * i as f64);
            v(c as f32, s as f32)
        })
        .collect();
    assert_eq!(Polygon::new(&star), Err(PolygonError::NotConvex));
    assert!(Polygon::regular(v(0.0, 0.0), 1.0, 5, 0.0).is_ok());
    assert_eq!(Polygon::regular(v(0.0, 0.0), 1.0, 9, 0.0), Err(PolygonError::TooMany));
    assert_eq!(Polygon::rotated_rect(v(0.0, 0.0), v(0.0, 1.0), 0.0), Err(PolygonError::NotConvex));
}

#[test]
fn rotation_is_clockwise_on_screen() {
    let r = Polygon::rotated_rect(v(10.0, 10.0), v(4.0, 2.0), 90.0).unwrap();
    // 4 wide by 2 high, a quarter turn later: 2 wide by 4 high, exactly (the series gives exact quarter turns).
    let b = Shape::Polygon(r).aabb();
    assert_eq!(b, Aabb { min: v(9.0, 8.0), max: v(11.0, 12.0) });
    // The point right of the pivot goes below it.
    let p = Polygon::regular(v(0.0, 0.0), 1.0, 4, 90.0).unwrap();
    assert_eq!(p.points()[0], v(0.0, 1.0));
    assert!(close_v(Polygon::regular(v(3.0, 4.0), 2.0, 6, 0.0).unwrap().centroid(), v(3.0, 4.0)));
}

#[test]
fn aabbs() {
    assert_eq!(Aabb::new(10.0, 20.0, -4.0, 6.0), Aabb { min: v(6.0, 20.0), max: v(10.0, 26.0) });
    assert_eq!(Aabb::from_center(v(0.0, 0.0), v(2.0, 4.0)), Aabb { min: v(-1.0, -2.0), max: v(1.0, 2.0) });
    let a = Aabb::new(0.0, 0.0, 1.0, 1.0);
    assert!(a.overlaps(&Aabb::new(1.0, 1.0, 1.0, 1.0)));
    assert!(!a.overlaps(&Aabb::new(1.01, 0.0, 1.0, 1.0)));
    assert_eq!(Shape::circle(v(5.0, 5.0), 2.0).aabb(), Aabb::new(3.0, 3.0, 4.0, 4.0));
    assert_eq!(Shape::segment(v(4.0, 1.0), v(2.0, 3.0)).aabb(), Aabb::new(2.0, 1.0, 2.0, 2.0));
    assert_eq!(Shape::circle(v(0.0, 0.0), -3.0), Shape::circle(v(0.0, 0.0), 0.0));
}

#[test]
fn points_inside() {
    let r = Shape::rect(0.0, 0.0, 10.0, 10.0);
    assert!(r.contains_point(v(0.0, 0.0)) && r.contains_point(v(10.0, 5.0)) && r.contains_point(v(5.0, 5.0)));
    assert!(!r.contains_point(v(10.001, 5.0)));
    let c = Shape::circle(v(0.0, 0.0), 5.0);
    assert!(c.contains_point(v(3.0, 4.0)) && !c.contains_point(v(3.0, 4.01)));
    let s = Shape::segment(v(0.0, 0.0), v(4.0, 4.0));
    assert!(s.contains_point(v(2.0, 2.0)) && !s.contains_point(v(2.0, 2.1)) && !s.contains_point(v(5.0, 5.0)));
    let tri = Shape::polygon(&[v(0.0, 0.0), v(4.0, 0.0), v(0.0, 4.0)]).unwrap();
    assert!(tri.contains_point(v(1.0, 1.0)) && tri.contains_point(v(2.0, 2.0)) && !tri.contains_point(v(2.1, 2.1)));
    // A rectangle with no height is its segment.
    let flat = Shape::rect(0.0, 5.0, 10.0, 0.0);
    assert!(flat.contains_point(v(3.0, 5.0)) && !flat.contains_point(v(3.0, 5.1)));
}

#[test]
fn boxes_overlapping() {
    let a = Shape::rect(0.0, 0.0, 10.0, 10.0);
    // B overlaps A's right side by 2 and its bottom by 7: the way out is right.
    let b = Shape::rect(8.0, 3.0, 10.0, 10.0);
    let c = collide(&a, &b).unwrap();
    assert_eq!(c.normal, v(1.0, 0.0));
    assert_eq!(c.depth, 2.0);
    assert_eq!(c.point_count, 2);
    for p in c.points() {
        assert!(close(p.x, 9.0) && (3.0..=10.0).contains(&p.y), "{p:?}");
    }
    let back = collide(&b, &a).unwrap();
    assert_eq!(back.normal, v(-1.0, 0.0));
    assert_eq!(back.depth, 2.0);
    assert!(overlaps(&a, &b));
}

#[test]
fn touching_counts_with_depth_zero() {
    let a = Shape::rect(0.0, 0.0, 10.0, 10.0);
    let b = Shape::rect(10.0, 0.0, 10.0, 10.0);
    let c = collide(&a, &b).unwrap();
    assert_eq!((c.normal, c.depth), (v(1.0, 0.0), 0.0));
    assert!(collide(&a, &Shape::rect(10.5, 0.0, 10.0, 10.0)).is_none());
    let k = collide(&Shape::circle(v(0.0, 0.0), 1.0), &Shape::circle(v(3.0, 0.0), 2.0)).unwrap();
    assert_eq!((k.normal, k.depth, k.points()), (v(1.0, 0.0), 0.0, &[v(1.0, 0.0)][..]));
}

#[test]
fn circles() {
    let a = Shape::circle(v(0.0, 0.0), 2.0);
    let b = Shape::circle(v(3.0, 4.0), 4.0);
    let c = collide(&a, &b).unwrap();
    assert!(close_v(c.normal, v(0.6, 0.8)) && close(c.depth, 1.0));
    // Halfway between the two surfaces: a's at 2, b's at 1 along the normal.
    assert!(close_v(c.points[0], v(0.6, 0.8) * 1.5));
    // Same center: the normal is (0, 1), so moving `a` back moves it up.
    let same = collide(&a, &Shape::circle(v(0.0, 0.0), 1.0)).unwrap();
    assert_eq!((same.normal, same.depth), (v(0.0, 1.0), 3.0));
    assert!(collide(&a, &Shape::circle(v(10.0, 0.0), 1.0)).is_none());
}

#[test]
fn circle_and_box() {
    let floor = Shape::rect(0.0, 10.0, 100.0, 10.0);
    // A ball sunk 1 into the floor from above: pushed straight up.
    let ball = Shape::circle(v(50.0, 8.0), 3.0);
    let c = collide(&ball, &floor).unwrap();
    assert_eq!(c.normal, v(0.0, 1.0));
    assert!(close(c.depth, 1.0));
    assert!(close_v(c.points[0], v(50.0, 10.5)));
    // Near a corner (outside both faces): the normal points from the corner.
    let corner = collide(&Shape::circle(v(-3.0, 6.0), 5.0), &floor).unwrap();
    assert!(close_v(corner.normal, v(0.6, 0.8)) && close(corner.depth, 0.0));
    // Center inside the box: out through the nearest face.
    let deep = collide(&Shape::circle(v(1.0, 15.0), 2.0), &floor).unwrap();
    assert_eq!(deep.normal, v(1.0, 0.0));
    assert!(close(deep.depth, 3.0));
}

#[test]
fn segments() {
    let wall = Shape::segment(v(0.0, 0.0), v(0.0, 10.0));
    let c = collide(&Shape::circle(v(-1.0, 5.0), 2.0), &wall).unwrap();
    assert!(close_v(c.normal, v(1.0, 0.0)) && close(c.depth, 1.0));
    // Crossing segments, one just poking past the other: the point is at the crossing.
    let x = collide(&Shape::segment(v(-1.0, 5.0), v(3.0, 5.0)), &wall).unwrap();
    assert!(x.depth >= 0.0 && close(x.normal.length(), 1.0));
    let poke = collide(&Shape::segment(v(0.0, 1.0), v(0.0, 6.0)), &Shape::segment(v(-8.0, 5.5), v(20.0, 5.5))).unwrap();
    assert_eq!((poke.normal, poke.depth, poke.points()), (v(0.0, 1.0), 0.5, &[v(0.0, 5.75)][..]));
    // Collinear but apart, and collinear touching.
    assert!(collide(&wall, &Shape::segment(v(0.0, 11.0), v(0.0, 20.0))).is_none());
    let t = collide(&wall, &Shape::segment(v(0.0, 10.0), v(0.0, 20.0))).unwrap();
    assert_eq!((t.normal, t.depth), (v(0.0, 1.0), 0.0));
    // Parallel, apart.
    assert!(collide(&wall, &Shape::segment(v(1.0, 0.0), v(1.0, 10.0))).is_none());
    // A box sitting on a segment floor: two points.
    let floor = Shape::segment(v(-10.0, 0.0), v(10.0, 0.0));
    let b = collide(&Shape::rect(-2.0, -3.0, 4.0, 3.5), &floor).unwrap();
    assert_eq!(b.normal, v(0.0, 1.0));
    assert!(close(b.depth, 0.5) && b.point_count == 2);
}

#[test]
fn rotated_box_on_floor() {
    let floor = Shape::rect(-50.0, 0.0, 100.0, 20.0);
    // A diamond (a box turned 45 degrees) with its bottom corner 1 into the floor.
    let s = 2f32.sqrt();
    let d = Shape::Polygon(Polygon::rotated_rect(v(0.0, 1.0 - 5.0 * s), v(10.0, 10.0), 45.0).unwrap());
    let c = collide(&d, &floor).unwrap();
    assert!(close_v(c.normal, v(0.0, 1.0)) && (c.depth - 1.0).abs() < 1e-4);
    assert_eq!(c.point_count, 1);
    assert!((c.points[0].x).abs() < 1e-4 && (c.points[0].y - 0.5).abs() < 1e-4);
}

#[test]
fn degenerate_shapes() {
    let dot = Shape::rect(5.0, 5.0, 0.0, 0.0);
    assert!(collide(&dot, &Shape::rect(0.0, 0.0, 10.0, 10.0)).is_some());
    assert!(collide(&dot, &Shape::rect(6.0, 0.0, 10.0, 10.0)).is_none());
    let p = Shape::segment(v(1.0, 1.0), v(1.0, 1.0));
    assert!(overlaps(&p, &Shape::circle(v(1.0, 2.0), 1.0)));
    assert!(collide(&p, &p).is_some());
    // NaN never panics.
    let nan = Shape::circle(v(f32::NAN, 0.0), 1.0);
    let _ = collide(&nan, &Shape::rect(0.0, 0.0, 1.0, 1.0));
    let _ = nan.raycast(v(0.0, 0.0), v(1.0, 1.0));
    let _ = Shape::rect(0.0, 0.0, 1.0, 1.0).raycast(v(f32::NAN, 0.0), v(1.0, f32::INFINITY));
}

#[test]
fn raycasts() {
    let r = Shape::rect(10.0, 0.0, 10.0, 10.0);
    let h = r.raycast(v(0.0, 5.0), v(20.0, 5.0)).unwrap();
    assert_eq!((h.t, h.point, h.normal, h.inside), (0.5, v(10.0, 5.0), v(-1.0, 0.0), false));
    assert!(r.raycast(v(0.0, 5.0), v(9.0, 5.0)).is_none());
    assert!(r.raycast(v(0.0, 5.0), v(-20.0, 5.0)).is_none());
    assert!(r.raycast(v(0.0, -1.0), v(30.0, -1.0)).is_none());
    // Grazing the top edge hits where the edge starts (edges count).
    let g = r.raycast(v(0.0, 0.0), v(20.0, 0.0)).unwrap();
    assert_eq!((g.t, g.normal), (0.5, v(-1.0, 0.0)));
    // From inside.
    let i = r.raycast(v(15.0, 5.0), v(100.0, 5.0)).unwrap();
    assert_eq!((i.t, i.normal, i.inside), (0.0, Vec2::ZERO, true));
    // Circle, from below (y down: normal points down the screen, back at the cast).
    let c = Shape::circle(v(0.0, 0.0), 2.0);
    let ch = c.raycast(v(0.0, 10.0), v(0.0, 0.0)).unwrap();
    assert_eq!((ch.t, ch.point, ch.normal), (0.8, v(0.0, 2.0), v(0.0, 1.0)));
    assert!(c.raycast(v(3.0, 10.0), v(3.0, -10.0)).is_none());
    assert!(c.raycast(v(0.0, 10.0), v(0.0, 20.0)).is_none());
    // Segments are hit from either side; along one, at its nearer end.
    let s = Shape::segment(v(0.0, -5.0), v(0.0, 5.0));
    assert_eq!(s.raycast(v(-4.0, 0.0), v(4.0, 0.0)).unwrap().normal, v(-1.0, 0.0));
    assert_eq!(s.raycast(v(4.0, 0.0), v(-4.0, 0.0)).unwrap().normal, v(1.0, 0.0));
    let along = s.raycast(v(0.0, 10.0), v(0.0, -10.0)).unwrap();
    assert_eq!((along.t, along.point, along.normal), (0.25, v(0.0, 5.0), v(0.0, 1.0)));
    // A zero-length cast from outside misses.
    assert!(r.raycast(v(0.0, 0.0), v(0.0, 0.0)).is_none());
    // A polygon.
    let tri = Shape::polygon(&[v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0)]).unwrap();
    let th = tri.raycast(v(10.0, 10.0), v(0.0, 0.0)).unwrap();
    assert!(close(th.t, 0.5) && close_v(th.normal, v(1.0, 1.0) * (0.5f32).sqrt()));
}

#[test]
fn same_inputs_same_bits() {
    let a = Shape::Polygon(Polygon::regular(v(0.3, 0.7), 5.1, 7, 13.0).unwrap());
    let b = Shape::Polygon(Polygon::rotated_rect(v(4.2, 1.1), v(3.3, 6.1), 31.0).unwrap());
    let first = collide(&a, &b).unwrap();
    for _ in 0..10 {
        let again = collide(&a, &b).unwrap();
        assert_eq!(again.normal.x.to_bits(), first.normal.x.to_bits());
        assert_eq!(again.depth.to_bits(), first.depth.to_bits());
        assert_eq!(again.points, first.points);
    }
}

// ---- swept casts ----

#[test]
fn cast_box_onto_floor() {
    let floor = Shape::rect(-100.0, 10.0, 200.0, 10.0);
    let b = Shape::rect(0.0, 0.0, 4.0, 4.0);
    let h = b.cast(v(0.0, 20.0), &floor).unwrap();
    assert!(close(h.t, 0.3) || (h.t - 0.3).abs() < 1e-4, "{h:?}");
    assert_eq!(h.normal, v(0.0, -1.0));
    assert!(!h.start_overlap);
    assert!(
        !overlaps(&b.translated(v(0.0, 20.0 * h.t)), &floor)
            || collide(&b.translated(v(0.0, 20.0 * h.t)), &floor).unwrap().depth < 1e-3
    );
    // Falling short, moving away, sliding along: no hit.
    assert!(b.cast(v(0.0, 5.0), &floor).is_none());
    assert!(b.cast(v(0.0, -50.0), &floor).is_none());
    assert!(b.cast(v(0.0, 0.0), &floor).is_none());
    let resting = Shape::rect(0.0, 6.0, 4.0, 4.0);
    assert!(resting.cast(v(30.0, 0.0), &floor).is_none());
    assert!(resting.cast(v(3.0, -3.0), &floor).is_none());
    let h = resting.cast(v(1.0, 1.0), &floor).unwrap();
    assert!(h.start_overlap && h.t == 0.0 && h.normal == v(0.0, -1.0));
}

#[test]
fn cast_circle_and_corner() {
    let wall = Shape::rect(10.0, 0.0, 10.0, 10.0);
    let c = Shape::circle(v(0.0, 5.0), 2.0);
    let h = c.cast(v(20.0, 0.0), &wall).unwrap();
    assert!((h.t - 0.4).abs() < 1e-4, "{h:?}");
    assert!(close_v(h.normal, v(-1.0, 0.0)));
    assert!(close_v(h.point, v(10.0, 5.0)));
    // Toward the corner at (10, 0) along the diagonal: meets it head on.
    let c = Shape::circle(v(0.0, -10.0), 1.0);
    let h = c.cast(v(20.0, 20.0), &wall).unwrap();
    let s = std::f32::consts::FRAC_1_SQRT_2;
    assert!(close_v(h.normal, v(-s, -s)) || (h.normal - v(-s, -s)).length() < 1e-3, "{h:?}");
    assert!(((v(0.0, -10.0) + v(20.0, 20.0) * h.t) - v(10.0, 0.0)).length() - 1.0 < 1e-3);
    // Just passing the corner.
    assert!(Shape::circle(v(0.0, -2.0), 1.0).cast(v(30.0, 0.0), &wall).is_none());
}

#[test]
fn cast_polygon_and_segment() {
    let ramp = Shape::segment(v(0.0, 10.0), v(10.0, 0.0));
    let tri = Shape::polygon(&[v(0.0, 0.0), v(2.0, 0.0), v(0.0, 2.0)]).unwrap().translated(v(-1.0, -1.0));
    let h = tri.cast(v(10.0, 10.0), &ramp).unwrap();
    assert!(h.t > 0.0 && h.t < 1.0);
    let moved = tri.translated(v(10.0, 10.0) * h.t);
    assert!(collide(&moved, &ramp).is_none_or(|c| c.depth < 1e-3));
    let s = std::f32::consts::FRAC_1_SQRT_2;
    assert!((h.normal - v(-s, -s)).length() < 1e-3, "{h:?}");
}

// ---- grid ----

#[test]
fn grid_basics() {
    assert_eq!(SpatialGrid::new(0.0).unwrap_err(), GridError::BadCellSize);
    assert_eq!(SpatialGrid::new(f32::NAN).unwrap_err(), GridError::BadCellSize);
    let mut g = SpatialGrid::new(10.0).unwrap();
    assert!(g.is_empty());
    assert_eq!(g.insert(Shape::circle(v(f32::INFINITY, 0.0), 1.0), 0), Err(GridError::NonFinite));
    let a = g.insert(Shape::rect(0.0, 0.0, 5.0, 5.0), 7).unwrap();
    let b = g.insert(Shape::circle(v(6.0, 2.0), 2.0), 8).unwrap();
    let c = g.insert(Shape::rect(-1000.0, 50.0, 2000.0, 5.0), 9).unwrap();
    assert_eq!((a, b, c), (ShapeId(1), ShapeId(2), ShapeId(3)));
    assert_eq!(g.len(), 3);
    assert_eq!(g.user_data(b), Some(8));
    assert!(g.set_user_data(b, 80));
    assert_eq!(g.user_data(b), Some(80));
    assert_eq!(g.pairs(), vec![(a, b)]);
    assert_eq!(g.contacts().len(), 1);
    assert_eq!(g.query_point(v(1.0, 1.0)), vec![a]);
    assert_eq!(g.query_point(v(0.0, 52.0)), vec![c]);
    assert_eq!(g.query_aabb(&Aabb::new(-5.0, -5.0, 100.0, 100.0)), vec![a, b, c]);
    assert_eq!(g.query_shape(&Shape::circle(v(5.0, 2.0), 0.1)), vec![a, b]);
    assert_eq!(g.query_shape_filtered(&Shape::circle(v(5.0, 2.0), 0.1), |id| id != a), vec![b]);
    // Moving and removing.
    assert!(g.translate(b, v(0.0, 47.0)));
    assert_eq!(g.pairs(), vec![(b, c)]);
    assert!(g.set_shape(a, Shape::rect(500.0, 48.0, 5.0, 5.0)));
    assert_eq!(g.pairs(), vec![(a, c), (b, c)]);
    assert!(!g.set_shape(a, Shape::circle(v(f32::NAN, 0.0), 1.0)));
    assert_eq!(g.remove(c).map(|s| s.center()), Some(v(0.0, 52.5)));
    assert_eq!(g.remove(c), None);
    assert!(g.pairs().is_empty());
    assert!(!g.translate(c, v(1.0, 1.0)));
    // Ids are not reused, even after clear.
    assert_eq!(g.insert(Shape::circle(v(0.0, 0.0), 1.0), 0), Ok(ShapeId(4)));
    g.clear();
    assert_eq!(g.insert(Shape::circle(v(0.0, 0.0), 1.0), 0), Ok(ShapeId(5)));
    assert_eq!(g.iter().map(|(id, _)| id).collect::<Vec<_>>(), vec![ShapeId(5)]);
}

#[test]
fn grid_raycast_and_cast() {
    let mut g = SpatialGrid::new(4.0).unwrap();
    let far = g.insert(Shape::rect(40.0, -5.0, 2.0, 10.0), 0).unwrap();
    let near = g.insert(Shape::rect(20.0, -5.0, 2.0, 10.0), 0).unwrap();
    let twin = g.insert(Shape::rect(20.0, -5.0, 2.0, 10.0), 0).unwrap();
    let (id, h) = g.raycast(v(0.0, 0.0), v(100.0, 0.0)).unwrap();
    assert_eq!(id, near, "the tie goes to the smaller id");
    assert!(close(h.t, 0.2));
    let (id, _) = g.raycast_filtered(v(0.0, 0.0), v(100.0, 0.0), |i| i != near && i != twin).unwrap();
    assert_eq!(id, far);
    assert!(g.raycast(v(0.0, 0.0), v(10.0, 0.0)).is_none());
    assert!(g.raycast(v(0.0, 0.0), v(0.0, 100.0)).is_none());
    // Backwards, and from inside.
    assert_eq!(g.raycast(v(100.0, 0.0), v(0.0, 0.0)).unwrap().0, far);
    assert!(g.raycast(v(21.0, 0.0), v(0.0, 0.0)).unwrap().1.inside);
    let (id, h) = g.cast(&Shape::circle(v(0.0, 0.0), 1.0), v(100.0, 0.0)).unwrap();
    assert_eq!(id, near);
    assert!((h.t - 0.19).abs() < 1e-4);
}

// ---- move and slide ----

fn room() -> SpatialGrid {
    let mut g = SpatialGrid::new(16.0).unwrap();
    g.insert(Shape::rect(-100.0, 0.0, 200.0, 10.0), 1).unwrap(); // floor, top at y = 0
    g.insert(Shape::rect(50.0, -100.0, 10.0, 100.0), 2).unwrap(); // wall, left side at x = 50
    g.insert(Shape::rect(-100.0, -60.0, 200.0, 10.0), 3).unwrap(); // ceiling, bottom at y = -50
    g
}

#[test]
fn slide_lands_on_floor() {
    let g = room();
    let body = Shape::rect(0.0, -20.0, 10.0, 10.0);
    let o = SlideOptions::default();
    let r = g.move_and_slide(&body, v(5.0, 30.0), &o, |_| true);
    assert!(r.on_floor && !r.on_wall && !r.on_ceiling, "{r:?}");
    assert_eq!(r.floor_normal, Some(v(0.0, -1.0)));
    assert!((r.delta.y - 9.99).abs() < 1e-3, "{r:?}");
    assert!((r.delta.x - 5.0).abs() < 1e-3, "slides on along the floor: {r:?}");
    assert_eq!(r.position, body.center() + r.delta);
    assert_eq!(r.clip(v(3.0, 50.0)), v(3.0, 0.0));
    // Standing still on it, falling a little: stays, still on the floor.
    let standing = body.translated(r.delta);
    let r2 = g.move_and_slide(&standing, v(0.0, 1.0), &o, |_| true);
    assert!(r2.on_floor && r2.delta.y.abs() < 1e-3, "{r2:?}");
    // Walking along it without falling: no hit.
    let r3 = g.move_and_slide(&standing, v(8.0, 0.0), &o, |_| true);
    assert!(r3.hits.is_empty() && r3.delta == v(8.0, 0.0), "{r3:?}");
    // Deterministic.
    assert_eq!(g.move_and_slide(&body, v(5.0, 30.0), &o, |_| true), r);
}

#[test]
fn slide_along_wall_and_ceiling() {
    let g = room();
    let o = SlideOptions::default();
    let body = Shape::rect(30.0, -30.0, 10.0, 10.0);
    let r = g.move_and_slide(&body, v(20.0, -5.0), &o, |_| true);
    assert!(r.on_wall && !r.on_floor, "{r:?}");
    assert!((r.delta.x - 9.99).abs() < 1e-3 && (r.delta.y + 5.0).abs() < 1e-3, "{r:?}");
    let r = g.move_and_slide(&body, v(0.0, -40.0), &o, |_| true);
    assert!(r.on_ceiling && (r.delta.y + 19.99).abs() < 1e-3, "{r:?}");
    assert_eq!(r.clip(v(1.0, -7.0)), v(1.0, 0.0));
    // Into the corner of floor and wall: stops in it.
    let low = Shape::rect(30.0, -12.0, 10.0, 10.0);
    let r = g.move_and_slide(&low, v(30.0, 30.0), &o, |_| true);
    assert!(r.on_wall && r.on_floor, "{r:?}");
    assert!((r.delta.x - 9.99).abs() < 1e-3 && (r.delta.y - 1.9929).abs() < 1e-3, "{r:?}");
}

#[test]
fn slide_slopes_and_options() {
    let mut g = SpatialGrid::new(16.0).unwrap();
    // A 30 degree slope and a 60 degree one, rising to the right (y down).
    let gentle = g.insert(Shape::segment(v(0.0, 0.0), v(100.0, -57.735)), 0).unwrap();
    let body = Shape::circle(v(50.0, -60.0), 2.0);
    let r = g.move_and_slide(&body, v(0.0, 40.0), &SlideOptions::default(), |_| true);
    assert!(r.on_floor && r.hits[0].id == gentle, "{r:?}");
    assert!(r.delta.x < 0.0, "slides down the slope: {r:?}");
    let steep = SlideOptions { floor_max_angle: 20.0, ..SlideOptions::default() };
    let r = g.move_and_slide(&body, v(0.0, 40.0), &steep, |_| true);
    assert!(r.on_wall && !r.on_floor, "{r:?}");
    // Sideways gravity: "up" is to the left.
    let side = SlideOptions { up: v(-1.0, 0.0), ..SlideOptions::default() };
    let wall = g.insert(Shape::rect(200.0, -100.0, 10.0, 200.0), 0).unwrap();
    let r = g.move_and_slide(&Shape::circle(v(150.0, 50.0), 2.0), v(100.0, 0.0), &side, |_| true);
    assert!(r.on_floor && r.hits[0].id == wall, "{r:?}");
    // Filtered out: passes through.
    let r = g.move_and_slide(&Shape::circle(v(150.0, 50.0), 2.0), v(100.0, 0.0), &side, |id| id != wall);
    assert!(r.hits.is_empty() && r.delta == v(100.0, 0.0));
    // One iteration: stops at the first hit without sliding.
    let one = SlideOptions { max_iterations: 1, ..SlideOptions::default() };
    let r = g.move_and_slide(&body, v(0.0, 40.0), &one, |_| true);
    assert_eq!(r.delta.x, 0.0);
}

/// Characters walk over a tiled floor under gravity. Rounding once had a circle a hair above the floor hit it again and again, so it stayed where it was in half of
/// the frames, and a box that came down at a shallow angle caught on the next tile.
#[test]
fn slide_walks_over_tiles_without_sticking() {
    for far in [0.0f32, 100.0, 1000.0, 3000.0] {
        let mut g = SpatialGrid::new(32.0).unwrap();
        for i in -5..30 {
            g.insert(Shape::rect(far + i as f32 * 16.0, far, 16.0, 16.0), 0).unwrap();
        }
        for k in 0..40u8 {
            let (r, step) = (3.0 + f32::from(k) * 0.271, 0.5 + f32::from(k % 7) * 0.43);
            let mut body = if k % 2 == 0 {
                Shape::circle(v(far, far - r - 2.0), r)
            } else {
                Shape::rect(far, far - r - 2.0, r * 0.6, r)
            };
            let mut fall = 0.0;
            for frame in 0..100 {
                fall += 0.2;
                let o = g.move_and_slide(&body, v(step, fall), &SlideOptions::default(), |_| true);
                body = body.translated(o.delta);
                if o.on_floor {
                    fall = 0.0;
                }
                assert!((o.delta.x - step).abs() < 0.05 * step, "{k} at {far}, frame {frame}: {body:?} {o:?}");
                // (to fall just as far as the floor is to touch it)
                let deep = g.contact_dyn(&body, &mut |_| true).iter().any(|(_, c)| c.depth > 1e-3);
                assert!(!o.on_wall && !deep, "{k} at {far}, frame {frame}: {body:?} {o:?}");
            }
        }
    }
    // from any height within the skin, or a hair in the floor
    let g = room();
    for i in 0..600 {
        let (r, gap) = (4.0 + (i % 97) as f32 * 0.171, (i % 61) as f32 * 2e-4 - 3e-4);
        let m = v(5.0 + (i % 7) as f32, 0.27 * (i % 5) as f32);
        let r = g.move_and_slide(&Shape::circle(v(-90.0, -r - gap), r), m, &SlideOptions::default(), |_| true);
        assert!((r.delta.x - m.x).abs() < 0.01, "{i}: {r:?}");
    }
}

#[test]
fn slide_pushes_out_first() {
    let g = room();
    let sunk = Shape::rect(0.0, -7.0, 10.0, 10.0);
    let r = g.move_and_slide(&sunk, v(0.0, 0.0), &SlideOptions::default(), |_| true);
    assert!(r.on_floor && r.hits.len() == 1, "{r:?}");
    assert!((r.delta.y + 3.01).abs() < 1e-4, "{r:?}");
    assert!(!overlaps(&sunk.translated(r.delta), &g.get(ShapeId(1)).copied().unwrap()));
}

/// A rectangle a denormal high said it held the point (0, 0), half a unit to its left: the product that tells the sides apart
/// underflowed to 0, which counts as on the edge.
#[test]
fn shapes_too_thin_for_the_products_hold_nothing_beside_them() {
    let thin = Shape::rect(0.5, 0.0, 1.0, f32::from_bits(1));
    assert!(!thin.contains_point(v(0.0, 0.0)) && !thin.contains_point(v(2.0, 0.0)));
    assert!(thin.contains_point(v(0.5, 0.0)) && thin.contains_point(v(1.0, 0.0)) && thin.contains_point(v(1.5, 0.0)));

    // whatever is well outside a shape's box does not meet it
    let sizes = [0.0, f32::from_bits(1), f32::from_bits(3), 1e-40, 1e-30, 1e-22, 1e-12, 0.1, 1.0, 60.0];
    let places = [-0.0, 0.5, -3.0];
    let mut shapes = Vec::new();
    for x in places {
        for y in places {
            for w in sizes {
                shapes.push(Shape::circle(v(x, y), w));
                for h in sizes {
                    shapes.push(Shape::rect(x, y, w, h));
                    shapes.push(Shape::segment(v(x, y), v(x + w, y - h)));
                    shapes.extend(Shape::polygon(&[v(x, y), v(x + w, y), v(x + w, y + h)]));
                }
            }
        }
    }
    let apart = |a: &Aabb, b: &Aabb| {
        let gap = |a0: f32, a1: f32, b0: f32, b1: f32| (b0 - a1).max(a0 - b1);
        gap(a.min.x, a.max.x, b.min.x, b.max.x).max(gap(a.min.y, a.max.y, b.min.y, b.max.y)) > 0.01
    };
    for a in &shapes {
        let of = a.aabb();
        for x in [-4.0, -0.0, 0.25, 0.5, 2.0, 70.0] {
            for y in [-70.0, -3.0, -1e-3, 0.0, 0.5, 2.0] {
                let p = v(x, y);
                if apart(&of, &Aabb { min: p, max: p }) {
                    assert!(!a.contains_point(p), "{a:?} {p:?}");
                    let q = v(x + 0.001, y);
                    if apart(&of, &Aabb { min: p, max: q }) {
                        assert_eq!(a.raycast(p, q), None, "{a:?} {p:?}");
                    }
                }
            }
        }
        for b in shapes.iter().step_by(7) {
            if apart(&of, &b.aabb()) {
                assert!(!overlaps(a, b) && collide(a, b).is_none(), "{a:?} {b:?}");
            }
        }
    }
}

/// A segment 4e-22 beside the end of another: the way between them was read from the rounding of their closest points, so the sweep
/// met a floor in place of the end, and the slide then went through it.
#[test]
fn shapes_closer_than_rounding_meet_the_right_side() {
    let wall = Shape::rect(0.0, -1.000_01, 2.0, 0.0);
    let body = Shape::segment(v(0.0, -5.0), v(-4.523_798e-22, 0.0));
    assert!(collide(&body, &wall).is_none());
    let h = body.cast(v(1.0, 0.0), &wall).unwrap();
    assert!(h.t < 1e-6 && h.normal.x == -1.0 && h.normal.y.abs() < 1e-6 && !h.start_overlap, "{h:?}");
    assert!(body.cast(v(-1.0, 0.0), &wall).is_none());
    let mut g = SpatialGrid::new(40.0).unwrap();
    g.insert(wall, 0).unwrap();
    let r = g.move_and_slide(&body, v(1.0, 0.0), &SlideOptions::default(), |_| true);
    assert!(r.delta.length() < 0.02 && r.on_wall && !r.on_floor, "{r:?}");

    // a ray through a triangle a millionth of a millionth thin, and one past its end
    let sliver = Shape::polygon(&[v(-114.0, 0.0), v(-147.0, 0.0), v(0.0, -1e-15)]).unwrap();
    let h = sliver.raycast(v(-93.0, 120.0), v(-120.0, -168.0)).unwrap();
    assert!((h.point.y).abs() < 1e-4 && h.normal.y > 0.99, "{h:?}");
    assert_eq!(sliver.raycast(v(20.0, 120.0), v(20.0, -168.0)), None);
    assert!(!sliver.contains_point(v(20.0, 0.0)));
}

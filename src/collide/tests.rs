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

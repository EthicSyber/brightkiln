//! Tests for layers and masks and the rigid body world.

use super::*;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

fn floor(w: &mut World) -> BodyId {
    w.add(&BodyDef::new(BodyKind::Static, Shape::rect(-1000.0, 400.0, 2000.0, 50.0))).unwrap()
}

fn boxed(w: &mut World, x: f32, y: f32, size: f32) -> BodyId {
    w.add(&BodyDef::new(BodyKind::Dynamic, Shape::Rect(Aabb::from_center(v(x, y), v(size, size))))).unwrap()
}

fn run(w: &mut World, seconds: f32) {
    let steps = (seconds / w.fixed_step()).round() as u32;
    for _ in 0..steps {
        w.step_once();
    }
}

#[test]
fn layers_filter_queries_and_pairs() {
    let mut g = SpatialGrid::new(32.0).unwrap();
    let a = g.insert(Shape::rect(0.0, 0.0, 10.0, 10.0), 0).unwrap();
    let b = g.insert(Shape::rect(5.0, 5.0, 10.0, 10.0), 0).unwrap();
    let c = g.insert(Shape::rect(8.0, 8.0, 10.0, 10.0), 0).unwrap();
    assert_eq!(g.layers(a), Some((DEFAULT_LAYER, ALL_LAYERS)));
    assert_eq!(g.pairs(), vec![(a, b), (a, c), (b, c)]);
    assert!(g.set_layers(b, 2, 1));
    assert!(!g.set_layers(ShapeId(99), 2, 1));
    assert_eq!(g.layers(ShapeId(99)), None);
    // b is on 2 and collides only with 1; a and c are on 1 and collide with all.
    assert_eq!(g.pairs(), vec![(a, b), (a, c), (b, c)]);
    assert!(g.set_layers(c, 1, !2));
    assert_eq!(g.pairs(), vec![(a, b), (a, c)]);
    assert_eq!(g.contacts().len(), 2);
    assert!(g.layers_match(a, b) && !g.layers_match(b, c) && !g.layers_match(a, ShapeId(99)));

    let probe = Shape::rect(0.0, 0.0, 20.0, 20.0);
    assert_eq!(g.query_shape_with(&probe, &QueryFilter::new()), vec![a, b, c]);
    assert_eq!(g.query_shape_with(&probe, &QueryFilter::new().with_mask(2)), vec![b]);
    // As c: c passes through itself and its mask leaves out layer 2.
    assert_eq!(g.query_shape_with(&probe, &QueryFilter::new().ignoring(c)), vec![a]);
    assert_eq!(g.query_point_with(v(9.0, 9.0), &QueryFilter::new().with_mask(1)), vec![a, c]);
    assert!(!g.accepts(&QueryFilter::new(), ShapeId(99)));
    assert!(g.accepts(&QueryFilter::new().ignoring(ShapeId(99)), a));
    let hit = g.raycast_with(v(-5.0, 7.0), v(30.0, 7.0), &QueryFilter::new().with_mask(2)).unwrap();
    assert_eq!(hit.0, b);
    let cast = g.cast_with(&Shape::circle(v(-20.0, 12.0), 2.0), v(40.0, 0.0), &QueryFilter::new().with_mask(2));
    assert_eq!(cast.unwrap().0, b);
    assert!(g.cast_with(&Shape::circle(v(-20.0, 12.0), 2.0), v(40.0, 0.0), &QueryFilter::new().with_mask(4)).is_none());
}

#[test]
fn slide_with_follows_layers() {
    let mut g = SpatialGrid::new(32.0).unwrap();
    let wall = g.insert(Shape::rect(50.0, -100.0, 10.0, 200.0), 0).unwrap();
    let me = g.insert(Shape::rect(0.0, 0.0, 10.0, 10.0), 0).unwrap();
    let o = SlideOptions::default();
    let r = g.move_and_slide_with(g.get(me).unwrap(), v(100.0, 0.0), &o, &QueryFilter::new().ignoring(me));
    assert_eq!(r.hits.len(), 1);
    assert_eq!(r.hits[0].id, wall);
    g.set_layers(me, 1, !2);
    g.set_layers(wall, 2, ALL_LAYERS);
    let r = g.move_and_slide_with(g.get(me).unwrap(), v(100.0, 0.0), &o, &QueryFilter::new().ignoring(me));
    assert!(r.hits.is_empty());
    assert_eq!(r.delta, v(100.0, 0.0));
}

#[test]
fn box_lands_and_rests() {
    let mut w = World::new(64.0).unwrap();
    floor(&mut w);
    let b = boxed(&mut w, 0.0, 100.0, 32.0);
    run(&mut w, 3.0);
    let p = w.position(b).unwrap();
    assert!((p.y - 384.0).abs() < 0.5, "{p:?}");
    assert!(p.x.abs() < 1e-3);
    assert!(w.velocity(b).unwrap().length() < 1.0);
    assert_eq!(w.contacts().len(), 1);
    assert!(w.contacts()[0].normal_impulse > 0.0);
}

#[test]
fn stack_settles() {
    let mut w = World::new(64.0).unwrap();
    floor(&mut w);
    let ids: Vec<BodyId> = (0..5).map(|i| boxed(&mut w, 0.0, 380.0 - 34.0 * i as f32 - 2.0, 32.0)).collect();
    run(&mut w, 4.0);
    for (i, &id) in ids.iter().enumerate() {
        let p = w.position(id).unwrap();
        let want = 384.0 - 32.0 * i as f32;
        assert!((p.y - want).abs() < 2.0, "box {i} at {p:?}");
        assert!(p.x.abs() < 0.5, "box {i} at {p:?}");
        assert!(w.velocity(id).unwrap().length() < 2.0);
    }
}

#[test]
fn bouncy_bodies_come_to_rest() {
    // Judging a bounce after this step's gravity would bounce that gravity back too: with the default gravity and
    // bounce threshold, anything bouncier than about 0.18 then hopped on the floor for ever.
    for e in [0.3, 0.6, 0.9] {
        let mut w = World::new(64.0).unwrap();
        floor(&mut w);
        let mut def = BodyDef::new(BodyKind::Dynamic, Shape::circle(v(0.0, 300.0), 10.0));
        def.restitution = e;
        let ball = w.add(&def).unwrap();
        run(&mut w, 20.0);
        for _ in 0..60 {
            w.step_once();
            assert!(w.velocity(ball).unwrap().y.abs() < 1.0, "restitution {e}: {:?}", w.velocity(ball));
        }
        assert!((w.position(ball).unwrap().y - 390.0).abs() < 0.5);
    }
}

#[test]
fn restitution_bounces() {
    let mut w = World::new(64.0).unwrap();
    floor(&mut w);
    let mut def = BodyDef::new(BodyKind::Dynamic, Shape::circle(v(0.0, 200.0), 10.0));
    def.restitution = 1.0;
    let ball = w.add(&def).unwrap();
    let mut top_after_bounce = f32::INFINITY;
    let mut bounced = false;
    for _ in 0..120 {
        w.step_once();
        let vy = w.velocity(ball).unwrap().y;
        if vy < 0.0 {
            bounced = true;
        }
        if bounced {
            top_after_bounce = top_after_bounce.min(w.position(ball).unwrap().y);
        }
    }
    assert!(bounced);
    // Back up to about where it started (y = 200), within a few percent of the 190 drop.
    assert!(top_after_bounce < 215.0, "{top_after_bounce}");

    // No restitution: it stays down.
    let mut w = World::new(64.0).unwrap();
    floor(&mut w);
    let ball = w.add(&BodyDef::new(BodyKind::Dynamic, Shape::circle(v(0.0, 200.0), 10.0))).unwrap();
    for _ in 0..120 {
        w.step_once();
        assert!(w.velocity(ball).unwrap().y > -1.0);
    }
}

#[test]
fn friction_stops_sliding() {
    for (friction, moving) in [(0.5, false), (0.0, true)] {
        let mut w = World::new(64.0).unwrap();
        let f = floor(&mut w);
        w.set_material(f, 0.0, friction);
        let b = boxed(&mut w, 0.0, 384.0, 32.0);
        w.set_material(b, 0.0, friction);
        w.set_velocity(b, v(300.0, 0.0));
        run(&mut w, 2.0);
        let vx = w.velocity(b).unwrap().x;
        if moving {
            assert!((vx - 300.0).abs() < 1e-2, "{vx}");
        } else {
            assert!(vx.abs() < 1e-3, "{vx}");
        }
    }
}

#[test]
fn elastic_collision_conserves_momentum() {
    let mut w = World::new(64.0).unwrap();
    w.set_gravity(Vec2::ZERO);
    let mut a = BodyDef::new(BodyKind::Dynamic, Shape::circle(v(0.0, 0.0), 10.0));
    a.restitution = 1.0;
    a.mass = 1.0;
    a.velocity = v(100.0, 0.0);
    let mut b = a;
    b.shape = Shape::circle(v(100.0, 0.0), 10.0);
    b.mass = 3.0;
    b.velocity = Vec2::ZERO;
    let (a, b) = (w.add(&a).unwrap(), w.add(&b).unwrap());
    run(&mut w, 2.0);
    let (va, vb) = (w.velocity(a).unwrap(), w.velocity(b).unwrap());
    let p = va * 1.0 + vb * 3.0;
    assert!((p.x - 100.0).abs() < 1e-2 && p.y.abs() < 1e-3, "{p:?}");
    // Elastic: a bounces back at -50, b goes on at 50.
    assert!((va.x + 50.0).abs() < 0.5 && (vb.x - 50.0).abs() < 0.5, "{va:?} {vb:?}");
}

#[test]
fn kinematic_pushes_and_is_not_pushed() {
    let mut w = World::new(64.0).unwrap();
    w.set_gravity(Vec2::ZERO);
    let mut k = BodyDef::new(BodyKind::Kinematic, Shape::rect(0.0, 0.0, 20.0, 20.0));
    k.velocity = v(60.0, 0.0);
    let k = w.add(&k).unwrap();
    let b = boxed(&mut w, 50.0, 10.0, 20.0);
    run(&mut w, 1.0);
    assert_eq!(w.velocity(k), Some(v(60.0, 0.0)));
    assert!((w.position(k).unwrap().x - 70.0).abs() < 1e-2);
    // The box is ahead of the platform and moving with it.
    let p = w.position(b).unwrap();
    assert!(p.x >= 70.0 + 20.0 - 0.5, "{p:?}");
    assert!((w.velocity(b).unwrap().x - 60.0).abs() < 1.0);
    // Static bodies ignore velocity; impulses and forces only move dynamic bodies.
    let f = floor(&mut w);
    assert!(!w.set_velocity(f, v(1.0, 0.0)));
    assert!(!w.apply_impulse(k, v(1.0, 0.0)));
    assert!(w.apply_impulse(b, v(20.0 * 20.0, 0.0)));
}

#[test]
fn sensors_report_without_pushing() {
    let mut w = World::new(64.0).unwrap();
    let mut s = BodyDef::new(BodyKind::Static, Shape::rect(-50.0, 100.0, 100.0, 20.0));
    s.sensor = true;
    let s = w.add(&s).unwrap();
    let ball = w.add(&BodyDef::new(BodyKind::Dynamic, Shape::circle(v(0.0, 0.0), 5.0))).unwrap();
    let mut log = Vec::new();
    for _ in 0..60 {
        let before = w.velocity(ball).unwrap().y;
        w.step_once();
        assert!((w.velocity(ball).unwrap().y - before - 980.0 / 60.0).abs() < 1e-3);
        log.extend(w.events().iter().copied());
    }
    assert_eq!(log, vec![ContactEvent { a: s, b: ball, begin: true }, ContactEvent { a: s, b: ball, begin: false }]);
}

#[test]
fn masks_let_bodies_pass() {
    let mut w = World::new(64.0).unwrap();
    let f = floor(&mut w);
    let mut d = BodyDef::new(BodyKind::Dynamic, Shape::rect(-10.0, 300.0, 20.0, 20.0));
    d.layer = 2;
    d.mask = !1;
    let b = w.add(&d).unwrap();
    run(&mut w, 1.0);
    assert!(w.position(b).unwrap().y > 500.0);
    assert!(w.contacts().is_empty());
    // Back on the floor's layers it lands.
    let c = w.add(&BodyDef::new(BodyKind::Dynamic, Shape::rect(-10.0, 300.0, 20.0, 20.0))).unwrap();
    assert!(w.set_layers(c, 2, ALL_LAYERS));
    assert_eq!(w.layers(c), Some((2, ALL_LAYERS)));
    run(&mut w, 1.0);
    assert!((w.position(c).unwrap().y - 390.0).abs() < 1.0);
    assert!(w.layers(f).is_some());
}

#[test]
fn deterministic() {
    let build = || {
        let mut w = World::new(48.0).unwrap();
        floor(&mut w);
        for i in 0..12 {
            let x = (i % 4) as f32 * 23.0 - 40.0;
            let y = 300.0 - (i / 4) as f32 * 40.0;
            let mut d = BodyDef::new(BodyKind::Dynamic, Shape::circle(v(x, y), 9.0 + (i % 3) as f32));
            d.restitution = 0.3;
            w.add(&d).unwrap();
        }
        w
    };
    let (mut a, mut b) = (build(), build());
    for i in 0..200 {
        let dt = 1.0 / 60.0 + (i % 3) as f32 * 0.002;
        assert_eq!(a.step(dt), b.step(dt));
    }
    for id in a.ids() {
        assert_eq!(a.position(id).unwrap().x.to_bits(), b.position(id).unwrap().x.to_bits());
        assert_eq!(a.position(id).unwrap().y.to_bits(), b.position(id).unwrap().y.to_bits());
    }
    assert_eq!(a.contacts(), b.contacts());
}

#[test]
fn step_accumulates() {
    let mut w = World::new(64.0).unwrap();
    assert_eq!(w.step(1.0 / 120.0), 0);
    assert!((w.alpha() - 0.5).abs() < 1e-4);
    assert_eq!(w.step(1.0 / 120.0), 1);
    assert_eq!(w.step(1.0 / 30.0), 2);
    assert_eq!(w.step(1.0), 8);
    assert!(w.alpha() < 1.0);
    assert_eq!(w.step(-1.0), 0);
    assert_eq!(w.step(f32::NAN), 0);
    assert!(w.set_fixed_step(0.01) && !w.set_fixed_step(0.0));
    w.set_max_substeps(0);
    assert_eq!(w.max_substeps(), 1);
}

#[test]
fn forces_last_one_step_call() {
    let mut w = World::new(64.0).unwrap();
    w.set_gravity(Vec2::ZERO);
    let b = w.add(&BodyDef::new(BodyKind::Dynamic, Shape::circle(Vec2::ZERO, 1.0))).unwrap();
    let m = w.mass(b).unwrap();
    assert!((m - std::f32::consts::PI).abs() < 1e-5);
    assert!(w.apply_force(b, v(m * 60.0, 0.0)));
    assert_eq!(w.step(2.0 / 60.0), 2);
    assert!((w.velocity(b).unwrap().x - 2.0).abs() < 1e-3);
    w.step(1.0 / 60.0);
    assert!((w.velocity(b).unwrap().x - 2.0).abs() < 1e-3);
}

#[test]
fn bad_bodies_are_refused() {
    let mut w = World::new(64.0).unwrap();
    let seg = Shape::segment(v(0.0, 0.0), v(10.0, 0.0));
    assert_eq!(w.add(&BodyDef::new(BodyKind::Dynamic, seg)), Err(WorldError::BadMass));
    let mut d = BodyDef::new(BodyKind::Dynamic, seg);
    d.mass = 2.0;
    assert!(w.add(&d).is_ok());
    let mut d = BodyDef::new(BodyKind::Dynamic, Shape::circle(Vec2::ZERO, 1.0));
    d.friction = -1.0;
    assert_eq!(w.add(&d), Err(WorldError::BadValue));
    d.friction = 0.5;
    d.velocity = v(f32::NAN, 0.0);
    assert_eq!(w.add(&d), Err(WorldError::BadValue));
    assert_eq!(World::new(0.0).err(), Some(WorldError::Grid(GridError::BadCellSize)));
    let s = w.add(&BodyDef::new(BodyKind::Static, seg)).unwrap();
    assert_eq!(w.mass(s), Some(0.0));
    assert!(!w.set_mass(s, 1.0));
}

#[test]
fn remove_and_clear() {
    let mut w = World::new(64.0).unwrap();
    let f = floor(&mut w);
    let b = boxed(&mut w, 0.0, 384.0, 32.0);
    w.step_once();
    assert_eq!(w.contacts().len(), 1);
    assert!(w.remove(b).is_some());
    assert!(w.contacts().is_empty() && !w.contains(b) && w.remove(b).is_none());
    w.step_once();
    assert!(w.events().is_empty());
    w.clear();
    assert!(w.is_empty() && w.grid().is_empty() && !w.contains(f));
    let n = boxed(&mut w, 0.0, 0.0, 4.0);
    assert!(n > b);
}

#[test]
fn area_of_shapes() {
    assert_eq!(shape_area(&Shape::rect(0.0, 0.0, 3.0, 4.0)), 12.0);
    let tri = Shape::polygon(&[v(0.0, 0.0), v(4.0, 0.0), v(0.0, 3.0)]).unwrap();
    assert!((shape_area(&tri) - 6.0).abs() < 1e-6);
    assert_eq!(shape_area(&Shape::segment(v(0.0, 0.0), v(1.0, 1.0))), 0.0);
}

#[test]
fn fast_bodies_do_not_tunnel_through_static_bodies() {
    let mut w = World::new(48.0).unwrap();
    w.set_gravity(Vec2::ZERO);
    w.add(&BodyDef::new(BodyKind::Static, Shape::rect(100.0, -50.0, 4.0, 100.0))).unwrap();
    // 2700 px/s is 45 px a step: far more than the wall is thick.
    let mut d = BodyDef::new(BodyKind::Dynamic, Shape::circle(v(0.0, 0.0), 3.0));
    d.velocity = v(2700.0, 0.0);
    let id = w.add(&d).unwrap();
    run(&mut w, 0.5);
    assert!(w.position(id).unwrap().x < 100.0, "went through: {:?}", w.position(id));
    assert!(w.velocity(id).unwrap().x <= 0.0);
}

#[test]
fn a_body_squeezed_fast_into_a_corner_stays_in_the_room() {
    // Found by tests/physics.rs: a heavy fast body landing on a small one shot it sideways into the seam between
    // the floor and a wall, deep enough that it was pushed along the seam and out of the room.
    let mut w = World::new(48.0).unwrap();
    let walls = [
        (-240.0, 200.0, 480.0, 40.0),
        (-240.0, -240.0, 480.0, 40.0),
        (-240.0, -200.0, 40.0, 400.0),
        (200.0, -200.0, 40.0, 400.0),
    ];
    for (x, y, ww, hh) in walls {
        w.add(&BodyDef::new(BodyKind::Static, Shape::rect(x, y, ww, hh))).unwrap();
    }
    let size = 5.4932146f32;
    let mut small = BodyDef::new(
        BodyKind::Dynamic,
        Shape::Rect(Aabb::from_center(v(-140.74037, 142.32993), v(size * 2.0, size * 1.5))),
    );
    small.velocity = v(-270.88995, 114.238846) * 0.3;
    small.restitution = 0.7945351 * 0.5;
    small.friction = 0.029319296;
    let small = w.add(&small).unwrap();
    let mut big = BodyDef::new(
        BodyKind::Dynamic,
        Shape::Polygon(Polygon::regular(v(-100.96927, -107.90752), 19.371769, 5, 0.0).unwrap()),
    );
    big.velocity = v(-254.37495, 148.52045) * 0.3;
    big.friction = 0.0;
    w.add(&big).unwrap();
    for _ in 0..600 {
        w.step_once();
        let p = w.position(small).unwrap();
        assert!(p.x > -200.0 && p.x < 200.0 && p.y > -200.0 && p.y < 200.0, "escaped to {p:?}");
    }
}

#[test]
fn fast_bodies_still_slide_along_a_floor_they_hover_on() {
    // A body resting on a floor ends each step a hair above it, and gravity aims each move slightly down: the sweep
    // hits the floor at once, and the move must slide on along it rather than stop.
    let mut w = World::new(48.0).unwrap();
    floor(&mut w);
    let mut d = BodyDef::new(BodyKind::Dynamic, Shape::circle(v(0.0, 396.0), 4.0));
    d.friction = 0.0;
    let id = w.add(&d).unwrap();
    run(&mut w, 0.5);
    w.set_velocity(id, v(450.0, 0.0));
    run(&mut w, 1.0);
    let p = w.position(id).unwrap();
    assert!((p.x - 450.0).abs() < 10.0 && (p.y - 396.0).abs() < 1.0, "{p:?}");
}

#[test]
fn fast_round_bodies_neither_freeze_nor_glide_without_friction() {
    // The swept move stops a hair before the floor, where nothing touches yet. Left there step after step, the ball
    // kept its speed for ever: in one place, or without friction.
    for i in 0..400u16 {
        let i = f32::from(i);
        let (radius, speed) = (4.0 + 0.0171 * i, 240.0 + 1.7 * i);
        let mut w = World::new(48.0).unwrap();
        w.add(&BodyDef::new(BodyKind::Static, Shape::rect(-5000.0, 200.0, 10_000.0, 40.0))).unwrap();
        let mut d = BodyDef::new(BodyKind::Dynamic, Shape::circle(v(0.0, 150.0 - 0.37 * i), radius));
        d.velocity = v(-speed, 0.0);
        d.friction = 0.6;
        let id = w.add(&d).unwrap();
        let mut landed = false;
        for _ in 0..240 {
            let before = w.position(id).unwrap();
            w.step_once();
            let (p, u) = (w.position(id).unwrap(), w.velocity(id).unwrap());
            assert!((p.x - before.x - u.x * w.fixed_step()).abs() < 0.01, "{i}: at {p:?} with {u:?}, after {before:?}");
            landed |= p.y > 199.0 - radius;
        }
        // friction of sqrt(0.6 * 0.5) stops it from 920 a second in less than 2 seconds
        let (p, u) = (w.position(id).unwrap(), w.velocity(id).unwrap());
        assert!(landed && u.length() < 1.0 && (p.y + radius - 200.0).abs() < 0.1, "{i}: at {p:?} with {u:?}");
    }
}

#[test]
fn a_light_body_squeezed_by_a_fast_heavy_one_stays_out_of_a_tiled_floor() {
    // The solver's passes are not enough for a light body between a floor and a heavy one: what was left of its speed
    // drove it into the floor it touched, and at the seam between two tiles nothing pushed it out again.
    for i in 0..600u16 {
        let i = f32::from(i);
        let mut w = World::new(48.0).unwrap();
        for k in 0..12u8 {
            let x = -240.0 + 40.0 * f32::from(k);
            w.add(&BodyDef::new(BodyKind::Static, Shape::rect(x, 200.0, 40.0, 40.0))).unwrap();
        }
        let (size, x) = (4.0 + (i * 0.37) % 4.0, (i * 1.31) % 12.0 - 6.0);
        let center = v(x, 199.9 - size);
        let shape = match i as u16 % 3 {
            0 => Shape::circle(center, size),
            1 => Shape::Rect(Aabb::from_center(center, v(size * 2.0, size * 2.0))),
            _ => Shape::Polygon(Polygon::regular(center, size, 5, 0.0).unwrap()),
        };
        let light = w.add(&BodyDef::new(BodyKind::Dynamic, shape)).unwrap();
        let mut d = BodyDef::new(BodyKind::Dynamic, Shape::circle(v(x * 0.5, 120.0), 20.0));
        d.velocity = v(0.0, 800.0 + 2.5 * i);
        let heavy = w.add(&d).unwrap();
        for step in 0..240 {
            w.step_once();
            for id in [light, heavy] {
                let p = w.position(id).unwrap();
                assert!(p.y < 200.0, "{i}: at {p:?} in step {step}");
            }
        }
    }
}

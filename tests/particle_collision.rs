//! Particle collision: dying and bouncing on grid shapes, swept moves that never tunnel, layers and masks, local
//! space, tile colliders and physics worlds, and determinism.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::collide::{BodyDef, BodyKind, Shape, SpatialGrid, Vec2, World};
use brightkiln::particles::{Collision, Emitter, EmitterConfig, ParticleSet, Space};
use brightkiln::tiles::{SolidTiles, TileBodyOptions, TileCollider, TileLayer};
use proptest::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn floor_grid() -> SpatialGrid {
    let mut g = SpatialGrid::new(32.0).unwrap();
    g.insert(Shape::rect(-1000.0, 100.0, 2000.0, 4.0), 0).unwrap();
    g
}

fn falling(collision: Collision) -> EmitterConfig {
    EmitterConfig {
        rate: 120.0,
        direction: 90.0,
        spread: 60.0,
        speed: (100.0, 400.0),
        gravity: Vec2::new(0.0, 600.0),
        life: (3.0, 3.0),
        max_particles: 2000,
        collision,
        ..EmitterConfig::default()
    }
}

fn run(cfg: EmitterConfig, grid: &SpatialGrid, steps: usize) -> Emitter {
    let mut e = Emitter::new(cfg, 11).unwrap();
    e.start();
    for _ in 0..steps {
        e.update_colliding(DT, grid);
    }
    e
}

#[test]
fn off_is_the_same_as_update() {
    let grid = floor_grid();
    let a = run(falling(Collision::Off), &grid, 90);
    let mut b = Emitter::new(falling(Collision::Off), 11).unwrap();
    b.start();
    for _ in 0..90 {
        b.update(DT);
    }
    assert_eq!(a.particles(), b.particles());
    assert_eq!(a.hits(), 0);
    assert!(a.particles().iter().any(|p| p.pos.y > 104.0)); // they fell through
}

#[test]
fn die_removes_particles_at_the_floor() {
    let grid = floor_grid();
    let e = run(falling(Collision::Die), &grid, 120);
    assert!(e.hits() > 50);
    assert!(e.particles().iter().all(|p| p.pos.y <= 100.0));
    // Plain update ignores the setting.
    let mut f = Emitter::new(falling(Collision::Die), 11).unwrap();
    f.start();
    for _ in 0..120 {
        f.update(DT);
    }
    assert_eq!(f.hits(), 0);
}

#[test]
fn bounce_keeps_particles_above_and_settles_them() {
    let grid = floor_grid();
    let mut cfg = falling(Collision::Bounce);
    cfg.friction = 0.2;
    cfg.restitution = 0.3;
    cfg.duration = 0.25;
    let e = run(cfg, &grid, 170);
    assert!(e.count() > 20 && e.hits() > 0);
    for p in e.particles() {
        assert!(p.pos.y < 100.0, "{p:?}");
        assert!(p.pos.y > 99.0 && p.vel.y.abs() < 20.0, "settled on the floor: {p:?}");
    }
}

#[test]
fn bounce_reflects_exactly() {
    let grid = floor_grid();
    let cfg = EmitterConfig {
        direction: 45.0,
        speed: (60.0 * 2.0f32.sqrt() * 100.0, 60.0 * 2.0f32.sqrt() * 100.0),
        collision: Collision::Bounce,
        restitution: 1.0,
        friction: 0.5,
        ..EmitterConfig::default()
    };
    let mut e = Emitter::new(cfg, 0).unwrap();
    e.set_position(Vec2::new(0.0, 50.0)).unwrap();
    e.burst(1);
    let v0 = e.particles()[0].vel;
    e.update_colliding(DT, &grid);
    let p = e.particles()[0];
    assert_eq!(p.vel.y, -v0.y); // all the speed into the floor comes back
    assert_eq!(p.vel.x, v0.x * 0.5); // half the speed along it is lost
    assert!(p.pos.y < 100.0 && p.pos.y > 40.0);
    assert_eq!(e.hits(), 1);
}

#[test]
fn zero_restitution_slides() {
    let grid = floor_grid();
    let cfg = EmitterConfig {
        direction: 45.0,
        speed: (12000.0, 12000.0),
        collision: Collision::Bounce,
        restitution: 0.0,
        ..EmitterConfig::default()
    };
    let mut e = Emitter::new(cfg, 0).unwrap();
    e.set_position(Vec2::new(0.0, 90.0)).unwrap();
    e.burst(1);
    e.update_colliding(DT, &grid);
    let p = e.particles()[0];
    assert_eq!(p.vel.y, 0.0);
    assert!(p.pos.y < 100.0 && p.pos.y > 99.9 && p.pos.x > 100.0, "{p:?}");
}

#[test]
fn hits_per_step_are_bounded() {
    // A particle in a narrow box at huge speed: at most 4 hits a step, and it never leaves the box.
    let mut g = SpatialGrid::new(16.0).unwrap();
    for s in [
        Shape::rect(-10.0, -10.0, 10.0, 30.0),
        Shape::rect(10.0, -10.0, 10.0, 30.0),
        Shape::rect(0.0, -10.0, 10.0, 10.0),
        Shape::rect(0.0, 10.0, 10.0, 10.0),
    ] {
        g.insert(s, 0).unwrap();
    }
    let cfg = EmitterConfig {
        direction: 33.0,
        speed: (900_000.0, 900_000.0),
        collision: Collision::Bounce,
        restitution: 1.0,
        life: (100.0, 100.0),
        ..EmitterConfig::default()
    };
    let mut e = Emitter::new(cfg, 0).unwrap();
    e.set_position(Vec2::new(5.0, 5.0)).unwrap();
    e.burst(1);
    for i in 1..=30u64 {
        e.update_colliding(DT, &g);
        assert!(e.hits() <= 4 * i);
        let p = e.particles()[0].pos;
        assert!((0.0..=10.0).contains(&p.x) && (0.0..=10.0).contains(&p.y), "{p:?}");
    }
}

#[test]
fn masks_pick_layers() {
    let mut g = SpatialGrid::new(32.0).unwrap();
    let id = g.insert(Shape::rect(-1000.0, 100.0, 2000.0, 4.0), 0).unwrap();
    g.set_layers(id, 4, u32::MAX);
    let mut cfg = falling(Collision::Die);
    cfg.collision_mask = 3;
    assert_eq!(run(cfg, &g, 120).hits(), 0);
    cfg.collision_mask = 4;
    assert!(run(cfg, &g, 120).hits() > 0);
    cfg.collision_mask = 0;
    assert_eq!(run(cfg, &g, 120).hits(), 0);
}

#[test]
fn starting_inside() {
    let mut g = SpatialGrid::new(32.0).unwrap();
    g.insert(Shape::rect(-50.0, -50.0, 100.0, 100.0), 0).unwrap();
    let mut cfg = EmitterConfig { rate: 60.0, speed: (100.0, 100.0), collision: Collision::Die, ..Default::default() };
    // Born inside: dies with Die...
    let mut e = Emitter::new(cfg, 0).unwrap();
    e.start();
    for _ in 0..30 {
        e.update_colliding(DT, &g);
    }
    assert_eq!(e.count(), 0);
    assert!(e.hits() > 0);
    // ...and gets out with Bounce.
    cfg.collision = Collision::Bounce;
    let mut e = Emitter::new(cfg, 0).unwrap();
    e.start();
    for _ in 0..60 {
        e.update_colliding(DT, &g);
    }
    assert!(e.particles().iter().any(|p| p.pos.y < -50.0));
}

#[test]
fn local_space_particles_collide_where_they_are() {
    let grid = floor_grid();
    let mut cfg = falling(Collision::Die);
    cfg.space = Space::Local;
    let mut e = Emitter::new(cfg, 3).unwrap();
    e.start();
    for i in 0..120 {
        e.set_position(Vec2::new(i as f32 * 2.0, 0.0)).unwrap();
        e.update_colliding(DT, &grid);
    }
    assert!(e.hits() > 50);
    assert!(e.particles().iter().all(|p| p.pos.y <= 100.0));
}

#[test]
fn tiles_and_worlds() {
    // A closed box of tiles, 16..112 by 16..48 inside.
    let layer = TileLayer::from_text(
        "brightkiln tiles 1\nsize 8 4\ntile 16 16\nrows\n1 1 1 1 1 1 1 1\n1 . . . . . . 1\n1 . . . . . . 1\n1 1 1 1 1 1 1 1\n",
    )
    .unwrap();
    let mut col = TileCollider::new(&layer, SolidTiles::any(), 0).unwrap();
    let mut grid = SpatialGrid::new(32.0).unwrap();
    col.sync_grid(&layer, &mut grid, &TileBodyOptions::default()).unwrap();
    let mut world = World::new(32.0).unwrap();
    let mut col2 = TileCollider::new(&layer, SolidTiles::any(), 0).unwrap();
    col2.sync_world(&layer, &mut world, &TileBodyOptions::default()).unwrap();
    world.add(&BodyDef::new(BodyKind::Static, Shape::rect(90.0, 16.0, 4.0, 32.0))).unwrap(); // a pillar
    let mut cfg = falling(Collision::Bounce);
    cfg.spread = 360.0;
    let mut a = Emitter::new(cfg, 9).unwrap();
    let mut b = Emitter::new(cfg, 9).unwrap();
    for e in [&mut a, &mut b] {
        e.set_position(Vec2::new(64.0, 32.0)).unwrap();
        e.start();
    }
    let inside =
        |p: &brightkiln::particles::Particle| p.pos.x > 16.0 && p.pos.x < 112.0 && p.pos.y > 16.0 && p.pos.y < 48.0;
    for _ in 0..120 {
        a.update_colliding(DT, &grid);
        b.update_colliding(DT, world.grid());
        assert!(a.particles().iter().all(inside));
        assert!(b.particles().iter().all(|p| inside(p) && !(p.pos.x > 90.0 && p.pos.x < 94.0)));
    }
    assert!(a.hits() > 0 && b.hits() > a.hits() / 2);
}

#[test]
fn sets_collide_and_one_shots_end() {
    let grid = floor_grid();
    let mut cfg = falling(Collision::Die);
    cfg.rate = 0.0;
    cfg.burst = 30;
    cfg.duration = 0.01;
    cfg.life = (100.0, 100.0);
    let mut set = ParticleSet::new(5);
    let id = set.spawn(cfg, Vec2::ZERO).unwrap();
    for _ in 0..120 {
        set.update_colliding(DT, &grid);
    }
    assert!(set.get(id).is_none(), "all died on the floor, so the one-shot ended");
    assert_eq!(set.particle_count(), 0);
}

/// A step that ends exactly in the corner of two walls: off one of them is on the other, or behind it in an acute corner.
/// The particle was then taken to be inside, and left.
#[test]
fn corners_hold_particles() {
    let v = Vec2::new;
    let walls = [
        // a wall and a segment at a right angle, as CI found it; an acute corner of two segments; one of two triangles
        (
            vec![Shape::rect(-110.0, -100.0, 10.0, 200.0), Shape::segment(v(-100.0, -100.0), v(100.0, -100.0))],
            v(1.0, 1.0),
        ),
        (
            vec![
                Shape::segment(v(-100.0, -100.0), v(100.0, -100.0)),
                Shape::segment(v(-100.0, -100.0), v(100.0, -60.0)),
            ],
            v(1.0, 0.1),
        ),
        (
            vec![
                Shape::polygon(&[v(-100.0, -100.0), v(100.0, -100.0), v(0.0, -140.0)]).unwrap(),
                Shape::polygon(&[v(-100.0, -100.0), v(0.0, 0.0), v(100.0, -60.0)]).unwrap(),
            ],
            v(1.0, 0.1),
        ),
    ];
    for (shapes, way) in walls {
        for order in [[0, 1], [1, 0]] {
            let mut g = SpatialGrid::new(24.0).unwrap();
            for i in order {
                g.insert(shapes[i], 0).unwrap();
            }
            for off in [0.0f32, 1e-5, 1e-4, 1e-3, 0.01, 0.02] {
                let from = v(-100.0 + 40.0 * way.x, -100.0 + 40.0 * way.y);
                let to = v(-100.0, -100.0 + off);
                let mut cfg = falling(Collision::Bounce);
                cfg.gravity = Vec2::ZERO;
                (cfg.rate, cfg.burst, cfg.spread, cfg.restitution) = (0.0, 1, 0.0, 0.7);
                cfg.direction = (to.y - from.y).atan2(to.x - from.x).to_degrees();
                cfg.life = (100.0, 100.0);
                cfg.speed = (9000.0, 9000.0);
                let mut e = Emitter::new(cfg, 1).unwrap();
                e.set_position(from).unwrap();
                e.start();
                for _ in 0..50 {
                    let was: Vec<Vec2> = e.particles().iter().map(|p| p.pos).collect();
                    e.update_colliding(DT, &g);
                    for (p, was) in e.particles().iter().zip(was) {
                        assert!(g.query_point(p.pos).is_empty(), "{off}: {was:?} to {p:?}");
                        // behind the corner, or out through a wall near it
                        assert!(p.pos.x > -100.0, "{off}: {was:?} to {p:?}");
                    }
                }
                assert!(e.hits() > 0);
            }
        }
    }
}

fn snapshot(e: &Emitter) -> Vec<[u32; 4]> {
    e.particles().iter().map(|p| [p.pos.x.to_bits(), p.pos.y.to_bits(), p.vel.x.to_bits(), p.vel.y.to_bits()]).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// However fast and whichever way, no particle ever ends a step inside or past a wall it started in front of.
    #[test]
    fn never_tunnels(dir in 0f32..360.0, speed in 0f32..200_000.0, thin in prop_oneof![Just(0.0f32), 0.01f32..8.0],
                     restitution in 0f32..=1.0, friction in 0f32..=1.0, die in any::<bool>(), seed in any::<u32>()) {
        // A closed box of four walls, the top one possibly a zero-thickness segment.
        let mut g = SpatialGrid::new(24.0).unwrap();
        g.insert(Shape::rect(-110.0, -100.0, 10.0, 200.0), 0).unwrap();
        g.insert(Shape::rect(100.0, -100.0, 10.0, 200.0), 0).unwrap();
        g.insert(Shape::rect(-100.0, 100.0, 200.0, 10.0), 0).unwrap();
        if thin == 0.0 {
            g.insert(Shape::segment(Vec2::new(-100.0, -100.0), Vec2::new(100.0, -100.0)), 0).unwrap();
        } else {
            g.insert(Shape::rect(-100.0, -100.0 - thin, 200.0, thin), 0).unwrap();
        }
        let cfg = EmitterConfig {
            rate: 600.0,
            direction: dir,
            spread: 90.0,
            speed: (speed * 0.5, speed),
            gravity: Vec2::new(0.0, 300.0),
            life: (2.0, 2.0),
            max_particles: 1000,
            shape: brightkiln::particles::SpawnShape::Circle { r: 50.0 },
            collision: if die { Collision::Die } else { Collision::Bounce },
            restitution,
            friction,
            ..EmitterConfig::default()
        };
        let mut e = Emitter::new(cfg, seed).unwrap();
        e.start();
        for _ in 0..40 {
            e.update_colliding(DT, &g);
            for p in e.particles() {
                prop_assert!(p.pos.x > -100.0 && p.pos.x < 100.0 && p.pos.y > -100.0 && p.pos.y < 100.0, "{:?}", p);
            }
        }
    }

    /// Nor out of a triangle of segments, however sharp its corners.
    #[test]
    fn never_leaves_sharp_corners(
        (turn, sharp, size) in (0.0f32..360.0, 2.0f32..80.0, 50.0f32..300.0),
        middle in (-500.0f32..500.0, -500.0f32..500.0),
        (speed, restitution, friction) in (0.0f32..100000.0, 0.0f32..=1.0, 0.0f32..=1.0),
        seed: u32,
    ) {
        let m = Vec2::new(middle.0, middle.1);
        let at = |degrees: f32, far: f32| {
            let (sin, cos) = (turn + degrees).to_radians().sin_cos();
            m + Vec2::new(cos, sin) * far
        };
        let c = [at(0.0, size), at(180.0 - sharp, 40.0), at(180.0 + sharp, 40.0)];
        let mut g = SpatialGrid::new(24.0).unwrap();
        for i in 0..3 {
            g.insert(Shape::segment(c[i], c[(i + 1) % 3]), 0).unwrap();
        }
        // Which side of each wall a point is on.
        let sides = |p: Vec2| [0, 1, 2].map(|i| {
            let (a, b) = (c[i], c[(i + 1) % 3]);
            let d = |p: f32, q: f32| f64::from(p) - f64::from(q);
            d(b.x, a.x) * d(p.y, a.y) > d(b.y, a.y) * d(p.x, a.x)
        });
        let mut cfg = falling(Collision::Bounce);
        (cfg.rate, cfg.spread, cfg.speed) = (600.0, 360.0, (speed * 0.5, speed));
        (cfg.restitution, cfg.friction) = (restitution, friction);
        let mut e = Emitter::new(cfg, seed).unwrap();
        e.set_position(m).unwrap();
        e.start();
        for _ in 0..40 {
            e.update_colliding(DT, &g);
            for p in e.particles() {
                prop_assert_eq!(sides(p.pos), sides(m), "{:?}", p);
            }
        }
    }

    /// The same inputs give bit-identical particles.
    #[test]
    fn deterministic(seed in any::<u32>(), restitution in 0f32..=1.0, friction in 0f32..=1.0) {
        let grid = floor_grid();
        let mut cfg = falling(Collision::Bounce);
        (cfg.restitution, cfg.friction, cfg.spread) = (restitution, friction, 300.0);
        let mut a = Emitter::new(cfg, seed).unwrap();
        let mut b = Emitter::new(cfg, seed).unwrap();
        a.start();
        b.start();
        for _ in 0..60 {
            a.update_colliding(DT, &grid);
            b.update_colliding(DT, &grid);
        }
        prop_assert_eq!(snapshot(&a), snapshot(&b));
        prop_assert_eq!(a.hits(), b.hits());
    }
}

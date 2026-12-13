//! The particle C API against the Rust one: configs survive the trip both ways, a C emitter or set replays exactly
//! what the Rust one does under random call sequences (views of emitters in a set included), drawing through C gives
//! the same pixels as drawing in Rust, and tint and blend reach the core through `BkBlitOptions`.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::collide::Vec2;
use brightkiln::collide::{BodyDef, BodyKind, Shape, SpatialGrid, World};
use brightkiln::particles::{Collision, Emitter, EmitterConfig, ParticleSet, Space, SpawnShape};
use brightkiln::*;
use proptest::prelude::*;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::{bk_surface_new, surface_copy, surface_handle};

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

fn pair(lo: f32, hi: f32) -> impl Strategy<Value = (f32, f32)> {
    (lo..hi, lo..hi).prop_map(|(a, b)| if a <= b { (a, b) } else { (b, a) })
}

fn shape() -> impl Strategy<Value = SpawnShape> {
    prop_oneof![
        Just(SpawnShape::Point),
        (0f32..100.0, 0f32..100.0).prop_map(|(w, h)| SpawnShape::Rect { w, h }),
        (0f32..50.0).prop_map(|r| SpawnShape::Circle { r }),
        (0f32..50.0).prop_map(|r| SpawnShape::Ring { r }),
        (0f32..100.0).prop_map(|len| SpawnShape::Line { len }),
    ]
}

fn config() -> impl Strategy<Value = EmitterConfig> {
    (
        (shape(), 0f32..400.0, 0u32..30, prop_oneof![Just(0.0f32), 0.05f32..2.0], 1u32..200),
        (pair(0.01, 2.0), pair(0.0, 200.0), -720f32..720.0, 0f32..360.0),
        (-500f32..500.0, -500f32..500.0, 0f32..20.0, pair(0.0, 30.0), pair(0.0, 30.0)),
        (pair(-720.0, 720.0), pair(-360.0, 360.0), any::<[u8; 16]>(), 1u8..5, any::<bool>()),
        (0u8..3, 0f32..=1.0, 0f32..=1.0, prop_oneof![Just(u32::MAX), any::<u32>()]),
    )
        .prop_map(|(a, b, c, d, e)| {
            let mut cfg = EmitterConfig::default();
            (cfg.shape, cfg.rate, cfg.burst, cfg.duration, cfg.max_particles) = a;
            (cfg.life, cfg.speed, cfg.direction, cfg.spread) = b;
            cfg.gravity = Vec2::new(c.0, c.1);
            (cfg.drag, cfg.size_start, cfg.size_end) = (c.2, c.3, c.4);
            (cfg.spin, cfg.rotation) = (d.0, d.1);
            for (i, col) in cfg.colors.iter_mut().enumerate() {
                let q = &d.2[i * 4..i * 4 + 4];
                *col = Color { r: q[0], g: q[1], b: q[2], a: q[3] };
            }
            cfg.color_count = d.3;
            cfg.space = if d.4 { Space::Local } else { Space::World };
            cfg.collision = [Collision::Off, Collision::Die, Collision::Bounce][e.0 as usize];
            (cfg.restitution, cfg.friction, cfg.collision_mask) = (e.1, e.2, e.3);
            cfg
        })
}

fn range(p: (f32, f32)) -> BkParticleRange {
    BkParticleRange { min: p.0, max: p.1 }
}

/// The test's own mapping from a Rust config to a C one (independent of the library's).
fn to_c(cfg: &EmitterConfig) -> BkEmitterConfig {
    let (shape, shape_a, shape_b) = match cfg.shape {
        SpawnShape::Point => (BK_SPAWN_POINT, 0.0, 0.0),
        SpawnShape::Rect { w, h } => (BK_SPAWN_RECT, w, h),
        SpawnShape::Circle { r } => (BK_SPAWN_CIRCLE, r, 0.0),
        SpawnShape::Ring { r } => (BK_SPAWN_RING, r, 0.0),
        SpawnShape::Line { len } => (BK_SPAWN_LINE, len, 0.0),
    };
    BkEmitterConfig {
        shape,
        shape_a,
        shape_b,
        rate: cfg.rate,
        burst: cfg.burst,
        duration: cfg.duration,
        max_particles: cfg.max_particles,
        life: range(cfg.life),
        speed: range(cfg.speed),
        direction: cfg.direction,
        spread: cfg.spread,
        gravity: BkVec2 { x: cfg.gravity.x, y: cfg.gravity.y },
        drag: cfg.drag,
        size_start: range(cfg.size_start),
        size_end: range(cfg.size_end),
        spin: range(cfg.spin),
        rotation: range(cfg.rotation),
        colors: cfg.colors.map(Color::to_u32),
        color_count: cfg.color_count as u32,
        space: if cfg.space == Space::Local { BK_SPACE_LOCAL } else { BK_SPACE_WORLD },
        collision: match cfg.collision {
            Collision::Off => BK_COLLISION_OFF,
            Collision::Die => BK_COLLISION_DIE,
            Collision::Bounce => BK_COLLISION_BOUNCE,
        },
        restitution: cfg.restitution,
        friction: cfg.friction,
        collision_mask: cfg.collision_mask,
    }
}

fn c_particle(p: &particles::Particle) -> BkParticle {
    BkParticle {
        pos: BkVec2 { x: p.pos.x, y: p.pos.y },
        vel: BkVec2 { x: p.vel.x, y: p.vel.y },
        age: p.age,
        life: p.life,
        size: p.size,
        angle: p.angle,
        color: p.color.to_u32(),
        size_start: p.size_start,
        size_end: p.size_end,
        spin: p.spin,
    }
}

unsafe fn emitter_particles(e: *const BkEmitter) -> Vec<BkParticle> {
    let mut n = 0usize;
    assert_eq!(bk_emitter_particles(e, null_mut(), 0, &mut n), BK_OK);
    let mut v = vec![BkParticle::default(); n];
    assert_eq!(bk_emitter_particles(e, v.as_mut_ptr(), n, &mut n), BK_OK);
    assert_eq!(v.len(), n);
    v
}

unsafe fn set_particles(s: *const BkParticleSet) -> Vec<BkParticle> {
    let mut n = 0usize;
    assert_eq!(bk_particle_set_particles(s, null_mut(), 0, &mut n), BK_OK);
    let mut v = vec![BkParticle::default(); n];
    assert_eq!(bk_particle_set_particles(s, v.as_mut_ptr(), n, &mut n), BK_OK);
    v
}

/// Bit-for-bit equality (NaN-safe, and -0.0 is not 0.0).
fn same(a: &[BkParticle], b: &[BkParticle]) -> bool {
    let bits = |p: &BkParticle| {
        [p.pos.x, p.pos.y, p.vel.x, p.vel.y, p.age, p.life, p.size, p.angle, p.size_start, p.size_end, p.spin]
            .map(f32::to_bits)
    };
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| bits(x) == bits(y) && x.color == y.color)
}

#[derive(Clone, Debug)]
enum Op {
    Update(f32),
    Move(f32, f32),
    Turn(f32),
    Burst(u32),
    Start,
    Stop,
    Clear,
    Reseed(u32),
    SetConfig(EmitterConfig),
    Spawn(f32, f32),
    RemoveFirst,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0.0f32..0.2).prop_map(Op::Update),
        2 => (-100.0f32..100.0, -100.0f32..100.0).prop_map(|(x, y)| Op::Move(x, y)),
        1 => (-400.0f32..400.0).prop_map(Op::Turn),
        1 => (0u32..40).prop_map(Op::Burst),
        1 => Just(Op::Start),
        1 => Just(Op::Stop),
        1 => Just(Op::Clear),
        1 => any::<u32>().prop_map(Op::Reseed),
        1 => config().prop_map(Op::SetConfig),
        1 => (-50.0f32..50.0, -50.0f32..50.0).prop_map(|(x, y)| Op::Spawn(x, y)),
        1 => Just(Op::RemoveFirst),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn configs_round_trip_and_agree_on_validity(cfg in config(), nudge in 0u8..6) {
        let mut cfg = cfg;
        match nudge {
            1 => cfg.spread = 361.0,
            2 => cfg.life = (cfg.life.1 + 1.0, cfg.life.1),
            3 => cfg.drag = f32::NAN,
            4 => cfg.max_particles = 0,
            5 => cfg.restitution = 1.5,
            _ => {}
        }
        let c = to_c(&cfg);
        unsafe {
            let ok = bk_emitter_config_validate(&c);
            prop_assert_eq!(ok == BK_OK, cfg.validate().is_ok());
            prop_assert!(ok == BK_OK || ok == BK_ERR_INVALID);
            let mut e = null_mut();
            prop_assert_eq!(bk_emitter_new(&c, 1, &mut e), ok);
            if ok == BK_OK {
                let mut back = std::mem::zeroed::<BkEmitterConfig>();
                prop_assert_eq!(bk_emitter_config(e, &mut back), BK_OK);
                prop_assert_eq!(back, c);
                let mut col = 0u32;
                prop_assert_eq!(bk_emitter_config_color_at(&c, 0.3, &mut col), BK_OK);
                prop_assert_eq!(col, cfg.color_at(0.3).to_u32());
                prop_assert_eq!(bk_emitter_free(e), BK_OK);
            }
        }
    }

    #[test]
    fn c_collision_matches_rust(cfg in config(), seed in any::<u32>(), steps in 1usize..40, shift in 0u32..4) {
        // A box of walls, the same in a Rust grid, a C grid and a C physics world; the floor on layer 1 << shift.
        let mut grid = SpatialGrid::new(32.0).unwrap();
        let mut cfg = cfg;
        cfg.collision = if cfg.collision == Collision::Off { Collision::Bounce } else { cfg.collision };
        unsafe {
            let (mut cg, mut cw, mut ce, mut cs) = (null_mut(), null_mut(), null_mut(), null_mut());
            prop_assert_eq!(bk_collide_grid_new(32.0, &mut cg), BK_OK);
            prop_assert_eq!(bk_physics_world_new(32.0, &mut cw), BK_OK);
            let mut world = World::new(32.0).unwrap();
            for (i, (s, cshape)) in walls().into_iter().enumerate() {
                let id = grid.insert(s, 0).unwrap();
                let layer = if i == 1 { 1u32 << shift } else { 1 };
                grid.set_layers(id, layer, u32::MAX);
                let mut cid = 0u32;
                prop_assert_eq!(bk_collide_grid_insert(cg, &cshape, 0, &mut cid), BK_OK);
                prop_assert_eq!(bk_collide_grid_set_layers(cg, cid, layer, u32::MAX), 1);
                let mut def = BodyDef::new(BodyKind::Static, s);
                def.layer = layer;
                world.add(&def).unwrap();
                let mut cdef = std::mem::zeroed::<BkBodyDef>();
                prop_assert_eq!(bk_body_def_defaults(&mut cdef, BK_BODY_STATIC, &cshape), BK_OK);
                cdef.layer = layer;
                prop_assert_eq!(bk_physics_world_add(cw, &cdef, &mut cid), BK_OK);
            }
            let mut rust = Emitter::new(cfg, seed).unwrap();
            let mut rust_set = ParticleSet::new(seed);
            rust.start();
            prop_assert_eq!(bk_emitter_new(&to_c(&cfg), seed, &mut ce), BK_OK);
            prop_assert_eq!(bk_emitter_start(ce), BK_OK);
            prop_assert_eq!(bk_particle_set_new(seed, &mut cs), BK_OK);
            let mut id = 0u32;
            rust_set.spawn(cfg, Vec2::ZERO).unwrap();
            prop_assert_eq!(bk_particle_set_spawn(cs, &to_c(&cfg), BkVec2 { x: 0.0, y: 0.0 }, &mut id), BK_OK);
            for _ in 0..steps {
                rust.update_colliding(1.0 / 30.0, &grid);
                prop_assert_eq!(bk_emitter_update_grid(ce, 1.0 / 30.0, cg), BK_OK);
                rust_set.update_colliding(1.0 / 30.0, world.grid());
                prop_assert_eq!(bk_particle_set_update_world(cs, 1.0 / 30.0, cw), BK_OK);
            }
            let want: Vec<BkParticle> = rust.particles().iter().map(c_particle).collect();
            prop_assert!(same(&emitter_particles(ce), &want));
            let want: Vec<BkParticle> = rust_set.particles().map(c_particle).collect();
            prop_assert!(same(&set_particles(cs), &want));
            let mut hits = 0u64;
            prop_assert_eq!(bk_emitter_hits(ce, &mut hits), BK_OK);
            prop_assert_eq!(hits, rust.hits());
            for h in [bk_emitter_free(ce), bk_particle_set_free(cs), bk_collide_grid_free(cg), bk_physics_world_free(cw)] {
                prop_assert_eq!(h, BK_OK);
            }
        }
    }

    #[test]
    fn c_presets_match_the_rust_text(cfg in config(), nudge in 0u8..4) {
        let mut cfg = cfg;
        if nudge == 1 {
            cfg.spread = 361.0;
        }
        let c = to_c(&cfg);
        unsafe {
            let mut len = 0usize;
            let r = bk_emitter_config_to_text(&c, null_mut(), 0, &mut len);
            if nudge == 1 {
                prop_assert_eq!(r, BK_ERR_INVALID);
                return Ok(());
            }
            prop_assert_eq!(r, BK_OK);
            let want = cfg.to_text();
            prop_assert_eq!(len, want.len());
            let mut buf = vec![0u8; len];
            prop_assert_eq!(bk_emitter_config_to_text(&c, buf.as_mut_ptr(), len, &mut len), BK_OK);
            prop_assert_eq!(std::str::from_utf8(&buf).unwrap(), want.as_str());
            let mut back = std::mem::zeroed::<BkEmitterConfig>();
            let mut line = 0u32;
            prop_assert_eq!(bk_emitter_config_from_text(buf.as_ptr().cast(), len, &mut line, &mut back), BK_OK);
            prop_assert_eq!(back, to_c(&EmitterConfig::from_text(&want).unwrap()));
            prop_assert_eq!(line, 0);
        }
    }

    #[test]
    fn c_emitters_and_sets_replay_the_rust_ones(
        cfg in config(), seed in any::<u32>(), ops in proptest::collection::vec(op(), 1..30),
    ) {
        unsafe {
            // An emitter on its own, and the same emitter added to a set and driven through a view.
            let mut rust = Emitter::new(cfg, seed).unwrap();
            let mut rust_set = ParticleSet::new(seed ^ 0x55);
            rust_set.add(rust.clone()).unwrap();
            let (mut ce, mut cs, mut view) = (null_mut(), null_mut(), null_mut());
            prop_assert_eq!(bk_emitter_new(&to_c(&cfg), seed, &mut ce), BK_OK);
            prop_assert_eq!(bk_particle_set_new(seed ^ 0x55, &mut cs), BK_OK);
            let mut id = 0u32;
            prop_assert_eq!(bk_particle_set_add(cs, ce, &mut id), BK_OK);
            prop_assert_eq!(id, 1);
            prop_assert_eq!(bk_particle_set_emitter(cs, 1, &mut view), 1);
            for o in &ops {
                let (re, rv) = (&mut rust, rust_set.get_mut(1));
                match o.clone() {
                    Op::Update(dt) => {
                        re.update(dt);
                        rust_set.update(dt);
                        bk_emitter_update(ce, dt);
                        bk_particle_set_update(cs, dt);
                    }
                    Op::Move(x, y) => {
                        re.set_position(Vec2::new(x, y)).unwrap();
                        if let Some(v) = rv { v.set_position(Vec2::new(x, y)).unwrap(); }
                        prop_assert_eq!(bk_emitter_set_position(ce, BkVec2 { x, y }), BK_OK);
                        let r = bk_emitter_set_position(view, BkVec2 { x, y });
                        prop_assert!(r == BK_OK || r == BK_ERR_INVALID);
                    }
                    Op::Turn(a) => {
                        re.set_angle(a).unwrap();
                        if let Some(v) = rv { v.set_angle(a).unwrap(); }
                        bk_emitter_set_angle(ce, a);
                        bk_emitter_set_angle(view, a);
                    }
                    Op::Burst(n) => {
                        re.burst(n);
                        if let Some(v) = rv { v.burst(n); }
                        bk_emitter_burst(ce, n);
                        bk_emitter_burst(view, n);
                    }
                    Op::Start => {
                        re.start();
                        if let Some(v) = rv { v.start(); }
                        bk_emitter_start(ce);
                        bk_emitter_start(view);
                    }
                    Op::Stop => {
                        re.stop();
                        if let Some(v) = rv { v.stop(); }
                        bk_emitter_stop(ce);
                        bk_emitter_stop(view);
                    }
                    Op::Clear => {
                        re.clear();
                        if let Some(v) = rv { v.clear(); }
                        bk_emitter_clear(ce);
                        bk_emitter_clear(view);
                    }
                    Op::Reseed(s) => {
                        re.set_rng_state(s);
                        if let Some(v) = rv { v.set_rng_state(s); }
                        bk_emitter_set_rng_state(ce, s);
                        bk_emitter_set_rng_state(view, s);
                    }
                    Op::SetConfig(c) => {
                        re.set_config(c).unwrap();
                        if let Some(v) = rv { v.set_config(c).unwrap(); }
                        prop_assert_eq!(bk_emitter_set_config(ce, &to_c(&c)), BK_OK);
                        bk_emitter_set_config(view, &to_c(&c));
                    }
                    Op::Spawn(x, y) => {
                        let mut puff = cfg;
                        puff.duration = 0.1;
                        let want = rust_set.spawn(puff, Vec2::new(x, y)).unwrap();
                        let mut got = 0u32;
                        prop_assert_eq!(bk_particle_set_spawn(cs, &to_c(&puff), BkVec2 { x, y }, &mut got), BK_OK);
                        prop_assert_eq!(got, want);
                    }
                    Op::RemoveFirst => {
                        let first = rust_set.ids().next();
                        let mut taken = null_mut();
                        let got = bk_particle_set_remove(cs, first.unwrap_or(1_000_000), &mut taken);
                        match first.and_then(|i| rust_set.remove(i)) {
                            Some(e) => {
                                prop_assert_eq!(got, 1);
                                prop_assert!(same(&emitter_particles(taken), &e.particles().iter().map(c_particle).collect::<Vec<_>>()));
                                prop_assert_eq!(bk_emitter_free(taken), BK_OK);
                            }
                            None => prop_assert_eq!(got, 0),
                        }
                    }
                }
                let want: Vec<BkParticle> = rust.particles().iter().map(c_particle).collect();
                prop_assert!(same(&emitter_particles(ce), &want));
                let want: Vec<BkParticle> = rust_set.particles().map(c_particle).collect();
                prop_assert!(same(&set_particles(cs), &want));
                let mut dropped = 0u64;
                prop_assert_eq!(bk_emitter_dropped(ce, &mut dropped), BK_OK);
                prop_assert_eq!(dropped, rust.dropped());
                prop_assert_eq!(bk_emitter_is_done(ce), i32::from(rust.is_done()));
                prop_assert_eq!(bk_emitter_is_emitting(ce), i32::from(rust.is_emitting()));
                let mut st = 0u32;
                prop_assert_eq!(bk_emitter_rng_state(ce, &mut st), BK_OK);
                prop_assert_eq!(st, rust.rng_state());
                match rust_set.get(1) {
                    Some(v) => prop_assert!(same(&emitter_particles(view), &v.particles().iter().map(c_particle).collect::<Vec<_>>())),
                    None => prop_assert_eq!(bk_emitter_count(view, &mut 0), BK_ERR_INVALID),
                }
                let mut ids = [0u32; 64];
                let mut n = 0usize;
                prop_assert_eq!(bk_particle_set_ids(cs, ids.as_mut_ptr(), 64, &mut n), BK_OK);
                let want_ids: Vec<u32> = rust_set.ids().collect();
                prop_assert_eq!(&ids[..n.min(64)], &want_ids[..n.min(64)]);
                prop_assert_eq!(n, want_ids.len());
            }
            for h in [ce, view] {
                prop_assert_eq!(bk_emitter_free(h), BK_OK);
            }
            prop_assert_eq!(bk_particle_set_free(cs), BK_OK);
        }
    }

    #[test]
    fn drawing_through_c_matches_rust(
        cfg in config(), seed in any::<u32>(), steps in 1usize..20, shape_disc in any::<bool>(), add in any::<bool>(),
        sprite in 0u8..3, zoom in prop_oneof![Just(0.0f32), 0.5f32..3.0],
    ) {
        use brightkiln::particles::{BlendMode, ParticleShape, ParticleSprite, ParticleStyle};
        let mut e = Emitter::new(cfg, seed).unwrap();
        e.set_position(Vec2::new(24.0, 20.0)).unwrap();
        e.start();
        for _ in 0..steps {
            e.update(1.0 / 30.0);
        }
        let mut img = Surface::new(4, 2);
        for i in 0..8 {
            img.set(i % 4, i / 4, Color::from_u32(0x8040_20ff ^ (i as u32).wrapping_mul(0x1F3D_5B00)));
        }
        let sheet = SpriteSheet::grid(4, 2, 2, 2).unwrap();
        let cam = (zoom > 0.0).then(|| {
            let mut c = Camera2D::new(Rect { x: 4, y: 2, w: 40, h: 30 }).unwrap();
            c.set_zoom(zoom).unwrap();
            c.set_center(Vec2::new(20.0, 18.0)).unwrap();
            c
        });
        let blend = if add { BlendMode::Add } else { BlendMode::Alpha };
        let shape = if shape_disc { ParticleShape::Disc } else { ParticleShape::Square };
        let rs = match sprite {
            0 => ParticleStyle::solid(shape),
            1 => ParticleStyle::sprite(ParticleSprite::new(&img)),
            _ => ParticleStyle::sprite(ParticleSprite::frames(&img, &sheet, 0, 2)),
        }
        .with_blend(blend);
        let mut want = Surface::new(48, 40);
        want.fill(Color::new(10, 20, 30, 255));
        want.draw_particles(e.particles(), &rs, cam.as_ref());

        unsafe {
            let mut ce = null_mut();
            prop_assert_eq!(bk_emitter_new(&to_c(&cfg), seed, &mut ce), BK_OK);
            bk_emitter_set_position(ce, BkVec2 { x: 24.0, y: 20.0 });
            bk_emitter_start(ce);
            for _ in 0..steps {
                bk_emitter_update(ce, 1.0 / 30.0);
            }
            let mut ccam = null_mut();
            if let Some(c) = &cam {
                let v = c.viewport();
                prop_assert_eq!(bk_camera_new(BkRect { x: v.x, y: v.y, w: v.w, h: v.h }, &mut ccam), BK_OK);
                prop_assert_eq!(bk_camera_set_zoom(ccam, zoom), BK_OK);
                prop_assert_eq!(bk_camera_set_center(ccam, BkVec2 { x: 20.0, y: 18.0 }), BK_OK);
            }
            let mut st = std::mem::zeroed::<BkParticleStyle>();
            prop_assert_eq!(bk_particle_style_init(&mut st), BK_OK);
            st.shape = if shape_disc { BK_PARTICLE_DISC } else { BK_PARTICLE_SQUARE };
            st.blend = if add { BK_BLEND_ADD } else { BK_BLEND_ALPHA };
            if sprite == 2 {
                st.sheet = &sheet;
                st.frames = 2;
            }
            let img_h = surface_handle(&img);
            let image: *const Surface = if sprite == 0 { null() } else { img_h };
            let list: Vec<BkParticle> = emitter_particles(ce);
            let mut set = null_mut();
            let mut id = 0;
            prop_assert_eq!(bk_particle_set_new(0, &mut set), BK_OK);
            prop_assert_eq!(bk_particle_set_add(set, ce, &mut id), BK_OK);
            for which in 0..3 {
                let got = bk_surface_new(48, 40);
                bk_surface_fill(got, Color::new(10, 20, 30, 255).to_u32());
                let r = match which {
                    0 => bk_surface_draw_emitter(got, ce, &st, image, ccam),
                    1 => bk_surface_draw_particles(got, list.as_ptr(), list.len(), &st, image, ccam),
                    _ => bk_surface_draw_particle_set(got, set, &st, image, ccam),
                };
                prop_assert_eq!(r, BK_OK);
                prop_assert!(surface_copy(got) == want, "draw call {} differs", which);
                bk_surface_free(got);
            }
            bk_particle_set_free(set);
            bk_emitter_free(ce);
            bk_camera_free(ccam);
            bk_surface_free(img_h);
        }
    }

    #[test]
    fn tint_and_blend_reach_the_core(
        tint in any::<u32>(), use_tint in any::<bool>(), add in any::<bool>(), alpha in any::<u8>(),
        x in -4.0f32..12.0, y in -4.0f32..12.0, angle in -360.0f32..360.0,
    ) {
        let mut img = Surface::new(3, 3);
        for i in 0..9 {
            img.set(i % 3, i / 3, Color::from_u32(0x60c0_90a0 ^ (i as u32).wrapping_mul(0x2B3C_4D1F)));
        }
        let rust = BlitOptions {
            angle,
            alpha,
            tint: if use_tint { Color::from_u32(tint) } else { Color::new(255, 255, 255, 255) },
            blend: if add { BlendMode::Add } else { BlendMode::Alpha },
            ..Default::default()
        };
        let mut want = Surface::new(12, 12);
        want.fill(Color::new(40, 50, 60, 200));
        want.blit_ex(&img, x, y, &rust);
        unsafe {
            let mut o = CBlitOptions::default();
            prop_assert_eq!(bk_blit_options_init(&mut o), BK_OK);
            o.angle = angle;
            o.alpha = alpha;
            o.tint = tint;
            o.flags = if use_tint { BK_BLIT_TINT } else { 0 };
            o.blend = if add { BK_BLEND_ADD } else { BK_BLEND_ALPHA };
            let got = bk_surface_new(12, 12);
            bk_surface_fill(got, Color::new(40, 50, 60, 200).to_u32());
            let s = surface_handle(&img);
            prop_assert_eq!(bk_surface_blit_ex(got, s, x, y, &o), BK_OK);
            prop_assert!(surface_copy(got) == want);
            bk_surface_free(s);

            // Through a camera's place: the options it hands back keep the tint and blend.
            let mut cam = null_mut();
            prop_assert_eq!(bk_camera_new(BkRect { x: 0, y: 0, w: 12, h: 12 }, &mut cam), BK_OK);
            let (mut px, mut py, mut po) = (0f32, 0f32, CBlitOptions::default());
            let shown = bk_camera_place(cam, 3, 3, BkVec2 { x, y }, &o, &mut px, &mut py, &mut po);
            prop_assert!(shown == 0 || shown == 1);
            if shown == 1 {
                prop_assert_eq!(po.blend, o.blend);
                prop_assert_eq!(po.flags & BK_BLIT_TINT != 0, use_tint && tint != 0xFFFF_FFFF);
                if po.flags & BK_BLIT_TINT != 0 {
                    prop_assert_eq!(po.tint, tint);
                }
            }
            bk_camera_free(cam);
            bk_surface_free(got);
        }
    }
}

#[test]
fn rng_matches_rust() {
    let mut r = rng::Rng::new(42);
    let mut c = BkRng::default();
    unsafe {
        assert_eq!(bk_rng_init(&mut c, 42), BK_OK);
        for i in 0..200u32 {
            let (mut u, mut f) = (0u32, 0f32);
            match i % 5 {
                0 => {
                    assert_eq!(bk_rng_next_u32(&mut c, &mut u), BK_OK);
                    assert_eq!(u, r.next_u32());
                }
                1 => {
                    assert_eq!(bk_rng_next_f32(&mut c, &mut f), BK_OK);
                    assert_eq!(f.to_bits(), r.next_f32().to_bits());
                }
                2 => {
                    assert_eq!(bk_rng_range(&mut c, -3.0, 7.5, &mut f), BK_OK);
                    assert_eq!(f.to_bits(), r.range(-3.0, 7.5).to_bits());
                }
                3 => {
                    assert_eq!(bk_rng_below(&mut c, i, &mut u), BK_OK);
                    assert_eq!(u, r.below(i));
                }
                _ => assert_eq!(bk_rng_chance(&mut c, 0.3), i32::from(r.chance(0.3))),
            }
            assert_eq!(c.state, r.state());
        }
    }
}

#[test]
fn misuse_is_refused_not_crashed() {
    unsafe {
        let mut n = 0usize;
        let cfg = to_c(&EmitterConfig::default());
        let mut e = null_mut();
        assert_eq!(bk_emitter_new(&cfg, 0, &mut e), BK_OK);
        // A handle of another kind, a made-up one, a freed one.
        let mut s = null_mut();
        assert_eq!(bk_particle_set_new(0, &mut s), BK_OK);
        assert_eq!(bk_emitter_count(s as *const BkEmitter, &mut n), BK_ERR_HANDLE);
        assert_eq!(bk_particle_set_len(e as *const BkParticleSet, &mut n), BK_ERR_HANDLE);
        assert_eq!(bk_emitter_count(DEAD_HANDLE as *const BkEmitter, &mut n), BK_ERR_HANDLE);
        assert_eq!(bk_emitter_count(e, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_emitter_particles(e, null_mut(), 3, &mut n), BK_ERR_NULL);
        assert_eq!(bk_particle_set_spawn(s, null(), BkVec2::default(), &mut 0), BK_ERR_NULL);
        assert_eq!(bk_particle_set_spawn(s, &cfg, BkVec2 { x: f32::NAN, y: 0.0 }, &mut 0), BK_ERR_INVALID);
        assert_eq!(bk_particle_set_emitter(s, 1, null_mut()), BK_ERR_NULL);
        let mut p = 0f32;
        assert_eq!(bk_particle_progress(null(), &mut p), BK_ERR_NULL);
        let bad = BkEmitterConfig { space: 2, ..cfg };
        assert_eq!(bk_emitter_set_config(e, &bad), BK_ERR_INVALID);
        let huge = usize::MAX / 2;
        let dst = bk_surface_new(4, 4);
        assert_eq!(
            bk_surface_draw_particles(dst, [BkParticle::default()].as_ptr(), huge, null(), null(), null()),
            BK_ERR_INVALID
        );
        // Particles with NaN, infinite or zero-life values draw nothing harmful.
        let odd = [
            BkParticle { size: f32::NAN, ..Default::default() },
            BkParticle { pos: BkVec2 { x: f32::INFINITY, y: 1.0 }, size: 3.0, ..Default::default() },
            BkParticle { size: 1e30, color: 0xffff_ffff, ..Default::default() },
        ];
        assert_eq!(bk_surface_draw_particles(dst, odd.as_ptr(), odd.len(), null(), null(), null()), BK_OK);
        let img = bk_surface_new(2, 2);
        assert_eq!(bk_surface_draw_particles(dst, odd.as_ptr(), odd.len(), null(), img, null()), BK_OK);
        assert_eq!(bk_emitter_free(e), BK_OK);
        assert_eq!(bk_emitter_free(e), BK_ERR_HANDLE);
        assert_eq!(bk_particle_set_free(s), BK_OK);
        bk_surface_free(dst);
        bk_surface_free(img);
    }
}

#[test]
fn c_preset_errors_files_and_misuse() {
    let dir = std::env::temp_dir().join(format!("bk_ffi_presets_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("smoke.txt");
    let p = path.to_str().unwrap();
    unsafe {
        let mut c = std::mem::zeroed::<BkEmitterConfig>();
        assert_eq!(bk_emitter_config_init(&mut c), BK_OK);
        c.rate = 0.25;
        c.colors = [0x11223344; 4]; // unused stops copy the last used one when read back
        assert_eq!(bk_emitter_config_save(&c, p.as_ptr().cast(), p.len()), BK_OK);
        let mut back = std::mem::zeroed::<BkEmitterConfig>();
        let mut line = 0u32;
        assert_eq!(bk_emitter_config_load(p.as_ptr().cast(), p.len(), &mut line, &mut back), BK_OK);
        assert_eq!(back, c);

        // A wrong line: BK_ERR_INVALID, the line number, and the config left alone.
        let bad = "brightkiln particles 1\n# note\ncolors 12\n";
        let before = back;
        assert_eq!(bk_emitter_config_from_text(bad.as_ptr().cast(), bad.len(), &mut line, &mut back), BK_ERR_INVALID);
        assert_eq!(line, 3);
        assert_eq!(back, before);
        assert_eq!(bk_emitter_config_from_text(bad.as_ptr().cast(), bad.len(), null_mut(), &mut back), BK_ERR_INVALID);
        std::fs::write(&path, bad).unwrap();
        assert_eq!(bk_emitter_config_load(p.as_ptr().cast(), p.len(), &mut line, &mut back), BK_ERR_INVALID);

        // Files that cannot be read or written, invalid configs, nulls and bad UTF-8.
        let missing = dir.join("missing.txt");
        let m = missing.to_str().unwrap();
        line = 0;
        assert_eq!(bk_emitter_config_load(m.as_ptr().cast(), m.len(), &mut line, &mut back), BK_ERR_IO);
        assert_eq!(line, 0);
        let nowhere = dir.join("no/dir.txt");
        let n = nowhere.to_str().unwrap();
        assert_eq!(bk_emitter_config_save(&c, n.as_ptr().cast(), n.len()), BK_ERR_IO);
        let mut wrong = c;
        wrong.color_count = 0;
        assert_eq!(bk_emitter_config_save(&wrong, p.as_ptr().cast(), p.len()), BK_ERR_INVALID);
        let mut len = 0usize;
        assert_eq!(bk_emitter_config_to_text(&wrong, null_mut(), 0, &mut len), BK_ERR_INVALID);
        assert_eq!(bk_emitter_config_to_text(null(), null_mut(), 0, &mut len), BK_ERR_NULL);
        assert_eq!(bk_emitter_config_to_text(&c, null_mut(), 4, &mut len), BK_ERR_NULL);
        assert_eq!(bk_emitter_config_to_text(&c, null_mut(), 0, null_mut()), BK_ERR_NULL);
        let mut small = [0u8; 8];
        assert_eq!(bk_emitter_config_to_text(&c, small.as_mut_ptr(), 8, &mut len), BK_OK);
        assert_eq!(&small, b"brightki");
        assert!(len > 8);
        assert_eq!(bk_emitter_config_from_text(null(), 3, &mut line, &mut back), BK_ERR_NULL);
        assert_eq!(bk_emitter_config_from_text(bad.as_ptr().cast(), bad.len(), &mut line, null_mut()), BK_ERR_NULL);
        let not_utf8 = [0xffu8, 0xfe];
        assert_eq!(bk_emitter_config_from_text(not_utf8.as_ptr().cast(), 2, &mut line, &mut back), BK_ERR_INVALID);
        assert_eq!(bk_emitter_config_save(null(), p.as_ptr().cast(), p.len()), BK_ERR_NULL);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The walls of the collision test, as Rust and C shapes: three rectangles and a segment.
fn walls() -> Vec<(Shape, BkCollideShape)> {
    let rects = [(-120.0, -120.0, 240.0, 8.0), (-120.0, 112.0, 240.0, 8.0), (-120.0, -112.0, 8.0, 224.0)];
    let mut out = Vec::new();
    unsafe {
        for (x, y, w, h) in rects {
            let mut c = std::mem::zeroed::<BkCollideShape>();
            assert_eq!(bk_collide_rect(x, y, w, h, &mut c), BK_OK);
            out.push((Shape::rect(x, y, w, h), c));
        }
        let (a, b) = (Vec2::new(110.0, -110.0), Vec2::new(110.0, 110.0));
        let mut c = std::mem::zeroed::<BkCollideShape>();
        assert_eq!(bk_collide_segment(BkVec2 { x: a.x, y: a.y }, BkVec2 { x: b.x, y: b.y }, &mut c), BK_OK);
        out.push((Shape::segment(a, b), c));
    }
    out
}

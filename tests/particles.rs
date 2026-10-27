//! Particle properties on random configs: bit-identical replays, the pool and life limits always holding, and the
//! emission rate staying exact over many steps.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::collide::Vec2;
use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet, Space, SpawnShape};
use brightkiln::Color;
use proptest::prelude::*;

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
        (shape(), 0f32..2000.0, 0u32..50, prop_oneof![Just(0.0f32), 0.05f32..3.0], 1u32..500),
        (pair(0.01, 3.0), pair(0.0, 400.0), -720f32..720.0, 0f32..360.0),
        (-500f32..500.0, -500f32..500.0, 0f32..20.0, pair(0.0, 30.0), pair(0.0, 30.0)),
        (pair(-720.0, 720.0), pair(-360.0, 360.0), any::<[u8; 16]>(), 1u8..5, any::<bool>()),
    )
        .prop_map(|(a, b, c, d)| {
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
            cfg
        })
}

fn run(cfg: EmitterConfig, seed: u32, steps: &[(f32, f32, f32)]) -> Emitter {
    let mut e = Emitter::new(cfg, seed).unwrap();
    e.start();
    for &(dt, x, angle) in steps {
        e.set_position(Vec2::new(x, x * 0.5)).unwrap();
        e.set_angle(angle).unwrap();
        e.update(dt);
    }
    e
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn replays_are_bit_identical(
        cfg in config(),
        seed in any::<u32>(),
        steps in prop::collection::vec((0.001f32..0.1, -100f32..100.0, -360f32..360.0), 1..40),
    ) {
        let a = run(cfg, seed, &steps);
        let b = run(cfg, seed, &steps);
        prop_assert_eq!(a.count(), b.count());
        prop_assert_eq!(a.dropped(), b.dropped());
        for (p, q) in a.particles().iter().zip(b.particles()) {
            prop_assert_eq!(p.pos.x.to_bits(), q.pos.x.to_bits());
            prop_assert_eq!(p.pos.y.to_bits(), q.pos.y.to_bits());
            prop_assert_eq!(p.age.to_bits(), q.age.to_bits());
            prop_assert_eq!(p.angle.to_bits(), q.angle.to_bits());
            prop_assert_eq!(p.size.to_bits(), q.size.to_bits());
            prop_assert_eq!(p.color, q.color);
        }
    }

    #[test]
    fn limits_hold(
        cfg in config(),
        seed in any::<u32>(),
        steps in prop::collection::vec((0.001f32..0.5, -100f32..100.0, -360f32..360.0), 1..40),
    ) {
        let mut e = Emitter::new(cfg, seed).unwrap();
        e.start();
        for &(dt, x, angle) in &steps {
            e.set_position(Vec2::new(x, 0.0)).unwrap();
            e.set_angle(angle).unwrap();
            e.update(dt);
            prop_assert!(e.count() <= cfg.max_particles as usize);
            let mut prev_age = f32::INFINITY;
            for p in e.particles() {
                prop_assert!(p.age >= 0.0 && p.age < p.life);
                prop_assert!(p.life >= cfg.life.0 && p.life <= cfg.life.1);
                prop_assert!(p.angle >= 0.0 && p.angle < 360.0);
                prop_assert!(p.pos.x.is_finite() && p.pos.y.is_finite());
                let (lo, hi) = (cfg.size_start.0.min(cfg.size_end.0), cfg.size_start.1.max(cfg.size_end.1));
                prop_assert!(p.size >= lo - 1e-3 && p.size <= hi + 1e-3);
                // Born in order: within one emitter an older particle never has a smaller age than a newer one,
                // except where lives differ, so only check birth order through age plus nothing else when lives
                // are all equal.
                if cfg.life.0 == cfg.life.1 {
                    prop_assert!(p.age <= prev_age);
                    prev_age = p.age;
                }
            }
        }
    }

    #[test]
    fn rate_is_exact(rate in 0.1f32..500.0, steps in 1usize..300, dt in 0.001f32..0.05) {
        let cfg = EmitterConfig { rate, life: (3600.0, 3600.0), max_particles: 262_144, ..Default::default() };
        let mut e = Emitter::new(cfg, 0).unwrap();
        e.start();
        let mut t = 0f64;
        for _ in 0..steps {
            e.update(dt);
            t += dt as f64;
        }
        let want = (rate as f64 * t).floor() as usize;
        prop_assert_eq!(e.count(), want);
    }

    #[test]
    fn set_replays_and_ids_only_grow(seed in any::<u32>(), shots in prop::collection::vec((0u32..20, 0f32..100.0), 1..20)) {
        let play = || {
            let mut set = ParticleSet::new(seed);
            let mut ids = Vec::new();
            let mut cfg = EmitterConfig { rate: 0.0, duration: 0.01, spread: 360.0, ..Default::default() };
            for &(burst, x) in &shots {
                cfg.burst = burst;
                ids.push(set.spawn(cfg, Vec2::new(x, 0.0)).unwrap());
                set.update(1.0 / 60.0);
            }
            let snap: Vec<(u32, Vec<u32>)> = set
                .iter()
                .map(|(id, e)| (id, e.particles().iter().map(|p| p.pos.x.to_bits()).collect()))
                .collect();
            (ids, snap)
        };
        let (ids, a) = play();
        prop_assert!(ids.windows(2).all(|w| w[0] < w[1]) && ids[0] == 1);
        prop_assert_eq!(a, play().1);
    }
}

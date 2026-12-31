//! Rigid bodies and layers on random setups: momentum is conserved between free bodies, piles in a closed box stay
//! in it and settle, layer filters agree with a plain reference, and the same steps give the same bits.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::collide::{
    overlaps, Aabb, BodyDef, BodyKind, QueryFilter, Shape, ShapeId, SpatialGrid, Vec2, World, ALL_LAYERS,
};
use proptest::prelude::*;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

/// A body shape around `c`: a circle, a box or a regular polygon.
fn body_shape(c: Vec2, kind: u8, size: f32) -> Shape {
    match kind % 3 {
        0 => Shape::circle(c, size),
        1 => Shape::Rect(Aabb::from_center(c, v(size * 2.0, size * 1.5))),
        _ => Shape::Polygon(brightkiln::collide::Polygon::regular(c, size, 5, 0.0).unwrap()),
    }
}

fn spec() -> impl Strategy<Value = (Vec2, u8, f32, Vec2, f32, f32)> {
    (
        (-150.0f32..150.0, -150.0f32..150.0).prop_map(|(x, y)| v(x, y)),
        any::<u8>(),
        4.0f32..20.0,
        (-300.0f32..300.0, -300.0f32..300.0).prop_map(|(x, y)| v(x, y)),
        0.0f32..1.0,
        0.0f32..1.0,
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn free_bodies_conserve_momentum(bodies in proptest::collection::vec(spec(), 2..10)) {
        let mut w = World::new(48.0).unwrap();
        w.set_gravity(Vec2::ZERO);
        let mut ids = Vec::new();
        for &(c, kind, size, vel, e, mu) in &bodies {
            let mut d = BodyDef::new(BodyKind::Dynamic, body_shape(c, kind, size));
            d.velocity = vel;
            d.restitution = e;
            d.friction = mu;
            ids.push(w.add(&d).unwrap());
        }
        let momentum = |w: &World| {
            ids.iter().fold(Vec2::ZERO, |p, &id| p + w.velocity(id).unwrap() * w.mass(id).unwrap())
        };
        let scale: f32 = ids.iter().map(|&id| w.mass(id).unwrap() * 300.0).sum();
        let before = momentum(&w);
        for _ in 0..90 {
            w.step_once();
        }
        let after = momentum(&w);
        prop_assert!((after - before).length() <= 1e-3 * scale, "{:?} became {:?}", before, after);
        for &id in &ids {
            prop_assert!(w.position(id).unwrap().is_finite() && w.velocity(id).unwrap().is_finite());
        }
    }

    #[test]
    fn piles_stay_in_a_closed_box_and_settle(bodies in proptest::collection::vec(spec(), 1..14)) {
        let mut w = World::new(48.0).unwrap();
        // Walls 40 thick around the room from (-200, -200) to (200, 200).
        for (x, y, ww, hh) in [(-240.0, 200.0, 480.0, 40.0), (-240.0, -240.0, 480.0, 40.0),
                               (-240.0, -200.0, 40.0, 400.0), (200.0, -200.0, 40.0, 400.0)] {
            w.add(&BodyDef::new(BodyKind::Static, Shape::rect(x, y, ww, hh))).unwrap();
        }
        let mut ids = Vec::new();
        for &(c, kind, size, vel, e, mu) in &bodies {
            let mut d = BodyDef::new(BodyKind::Dynamic, body_shape(c, kind, size));
            d.velocity = vel * 0.3;
            d.restitution = e * 0.5;
            d.friction = mu;
            let id = w.add(&d).unwrap();
            // Start out of each other (and the walls) so every body starts in the room.
            if w.grid().query_shape_with(w.shape(id).unwrap(), &QueryFilter::new().ignoring(id)).is_empty() {
                ids.push(id);
            } else {
                w.remove(id);
            }
        }
        for _ in 0..600 {
            w.step_once();
        }
        for &id in &ids {
            let p = w.position(id).unwrap();
            prop_assert!(p.x > -200.0 && p.x < 200.0 && p.y > -200.0 && p.y < 200.0, "escaped to {:?}", p);
            prop_assert!(w.velocity(id).unwrap().length() < 40.0, "still moving: {:?}", w.velocity(id));
        }
        for c in w.contacts() {
            prop_assert!(c.contact.depth < 4.0, "deep overlap {:?}", c);
        }
    }

    #[test]
    fn same_steps_same_bits(
        bodies in proptest::collection::vec(spec(), 1..10),
        dts in proptest::collection::vec(0.0f32..0.05, 1..60),
    ) {
        let build = || {
            let mut w = World::new(32.0).unwrap();
            w.add(&BodyDef::new(BodyKind::Static, Shape::rect(-300.0, 200.0, 600.0, 40.0))).unwrap();
            for &(c, kind, size, vel, e, mu) in &bodies {
                let mut d = BodyDef::new(BodyKind::Dynamic, body_shape(c, kind, size));
                d.velocity = vel;
                d.restitution = e;
                d.friction = mu;
                w.add(&d).unwrap();
            }
            w
        };
        let (mut a, mut b) = (build(), build());
        for &dt in &dts {
            prop_assert_eq!(a.step(dt), b.step(dt));
        }
        for id in a.ids() {
            let (pa, pb) = (a.position(id).unwrap(), b.position(id).unwrap());
            prop_assert_eq!((pa.x.to_bits(), pa.y.to_bits()), (pb.x.to_bits(), pb.y.to_bits()));
        }
        prop_assert_eq!(a.events(), b.events());
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, ..ProptestConfig::default() })]

    #[test]
    fn layers_match_reference(
        items in proptest::collection::vec(
            ((-40.0f32..40.0, -40.0f32..40.0), 1.0f32..20.0, 0u32..16, 0u32..16), 1..25),
        probe in ((-40.0f32..40.0, -40.0f32..40.0), 1.0f32..30.0),
        mask in 0u32..16,
        me in any::<prop::sample::Index>(),
    ) {
        let mut g = SpatialGrid::new(16.0).unwrap();
        let mut live: Vec<(ShapeId, Shape, u32, u32)> = Vec::new();
        for &((x, y), r, layer, m) in &items {
            let s = Shape::circle(v(x, y), r);
            let id = g.insert(s, 0).unwrap();
            prop_assert!(g.set_layers(id, layer, m));
            live.push((id, s, layer, m));
        }
        let mut want = Vec::new();
        for (i, a) in live.iter().enumerate() {
            for b in &live[i + 1..] {
                if a.3 & b.2 != 0 && b.3 & a.2 != 0 && overlaps(&a.1, &b.1) {
                    want.push((a.0, b.0));
                }
            }
        }
        prop_assert_eq!(g.pairs(), want.clone());
        prop_assert_eq!(g.contacts().into_iter().map(|(a, b, _)| (a, b)).collect::<Vec<_>>(), want);

        let ((px, py), pr) = probe;
        let probe = Shape::circle(v(px, py), pr);
        let own = live[me.index(live.len())];
        let f = QueryFilter::new().ignoring(own.0).with_mask(mask);
        let want: Vec<ShapeId> = live
            .iter()
            .filter(|s| s.0 != own.0 && s.2 & mask & own.3 != 0 && overlaps(&probe, &s.1))
            .map(|s| s.0)
            .collect();
        prop_assert_eq!(g.query_shape_with(&probe, &f), want);
        let all: Vec<ShapeId> = live.iter().filter(|s| overlaps(&probe, &s.1)).map(|s| s.0).collect();
        // A shape on no layer matches no mask; the plain query looks at everything.
        let on_some: Vec<ShapeId> = live.iter().filter(|s| s.2 != 0 && all.contains(&s.0)).map(|s| s.0).collect();
        prop_assert_eq!(g.query_shape_with(&probe, &QueryFilter::new().with_mask(ALL_LAYERS)), on_some);
        prop_assert_eq!(g.query_shape(&probe), all);
    }
}

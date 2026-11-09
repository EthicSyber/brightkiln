//! 0.32 piece 5a3b2: world transforms for the physics and particle syncs and for `destroy_keep_children` cost time
//! linear in the hierarchy, with results bit-identical to folding each entity's ancestors.
//! Each deep test runs on a thread with a 2 MiB stack, as test threads have.

use brightkiln::collide::{BodyKind, Vec2, World as Physics};
use brightkiln::ecs::{Collider, Emitter, EmitterSync, Entity, GlobalTransform2D, PhysicsSync, Transform2D, World};
use brightkiln::particles::{EmitterConfig, ParticleSet};
use proptest::prelude::*;
use std::sync::{Arc, Mutex};

const DEEP: usize = 100_000;
const DT: f32 = 1.0 / 60.0;

fn small_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(2 << 20).spawn(f).unwrap().join().unwrap();
}

/// The world transform folded from the topmost ancestor down (what the library computes).
fn reference(w: &World, e: Entity) -> Option<GlobalTransform2D> {
    let mut chain = vec![e];
    let mut a = e;
    while let Some(p) = w.parent(a) {
        chain.push(p);
        a = p;
    }
    let mut g: Option<GlobalTransform2D> = None;
    for &x in chain.iter().rev() {
        if let Some(t) = w.get::<Transform2D>(x) {
            g = Some(match g {
                Some(p) => p.compose(t),
                None => (*t).into(),
            });
        }
    }
    g
}

/// The reference for every entity of a chain, top first, in one walk down (the same fold).
fn chain_globals(w: &World, top: Entity) -> Vec<(Entity, Option<GlobalTransform2D>)> {
    let mut out = Vec::new();
    let mut g: Option<GlobalTransform2D> = None;
    let mut e = Some(top);
    while let Some(x) = e {
        if let Some(t) = w.get::<Transform2D>(x) {
            g = Some(match g {
                Some(p) => p.compose(t),
                None => (*t).into(),
            });
        }
        out.push((x, g));
        e = w.children(x).first().copied();
    }
    out
}

fn bits(g: GlobalTransform2D) -> [u32; 5] {
    [g.pos.x, g.pos.y, g.angle, g.scale.x, g.scale.y].map(f32::to_bits)
}

/// A chain `n` deep built bottom-up; every entity has a Transform2D (a little turn when `angle`).
fn chain(w: &mut World, n: usize, angle: f32) -> (Entity, Vec<Entity>) {
    let mut made = vec![w.spawn()];
    for _ in 1..n {
        let e = w.spawn();
        w.set_parent(*made.last().unwrap(), Some(e), 0).unwrap();
        made.push(e);
    }
    made.reverse();
    for &e in &made {
        w.insert(e, Transform2D { pos: Vec2::new(1.0, 0.0), angle, scale: Vec2::new(1.0, 1.0) });
    }
    (made[0], made)
}

#[test]
fn physics_on_a_deep_chain() {
    small_stack(|| {
        let mut w = World::new();
        let (top, made) = chain(&mut w, DEEP, 0.0);
        let kinds = [BodyKind::Dynamic, BodyKind::Kinematic, BodyKind::Static];
        for (i, &e) in made.iter().enumerate().step_by(10) {
            let kind = kinds[(i / 10) % 3];
            w.insert(e, Collider { kind, size: Vec2::new(0.25, 0.25), ..Collider::default() });
        }
        let index: std::collections::BTreeMap<Entity, usize> = made.iter().enumerate().map(|(i, &e)| (e, i)).collect();
        let mut p = Physics::new(64.0).unwrap();
        p.set_gravity(Vec2::new(0.0, 600.0));
        let mut sync = PhysicsSync::new(Arc::new(Mutex::new(Physics::new(64.0).unwrap())));
        for _ in 0..3 {
            sync.update(&mut w, &mut p, DT);
            // after a push every body sits at its entity's world position
            sync.push(&mut w, &mut p);
            let globals = chain_globals(&w, top);
            let mut checked = 0;
            for (body, e) in sync.bodies() {
                let i = index[&e];
                let g = globals[i].1.unwrap();
                let c = *w.get::<Collider>(e).unwrap();
                let want = g.pos + c.anchor();
                let got = p.position(body).unwrap();
                if c.kind == BodyKind::Dynamic {
                    // a body read back keeps its own position when the entity's (through local_of) rounds
                    // to within an ulp of it
                    assert!((got.x - want.x).abs() < 0.05 && (got.y - want.y).abs() < 0.05, "entity {i}");
                } else {
                    assert_eq!(got, want, "entity {i}");
                }
                checked += 1;
            }
            assert_eq!(checked, DEEP / 10);
            // dynamic bodies fell
            let deepest = globals.last().unwrap().1.unwrap();
            assert!(deepest.pos.y > 0.0);
        }
    });
}

#[test]
fn emitters_on_a_deep_chain() {
    small_stack(|| {
        let mut w = World::new();
        let (top, made) = chain(&mut w, DEEP, 0.01);
        for &e in made.iter().step_by(97) {
            w.insert(e, Emitter { offset: Vec2::new(0.5, 0.25), follow_angle: true, ..Emitter::new("p") });
        }
        let set = Arc::new(Mutex::new(ParticleSet::new(3)));
        let mut sync = EmitterSync::new(set.clone());
        sync.add_preset("p", EmitterConfig { rate: 5.0, ..EmitterConfig::default() }).unwrap();
        let mut s = set.lock().unwrap();
        sync.update(&mut w, &mut s, DT);
        made[50_000..].iter().for_each(|&e| w.get_mut::<Transform2D>(e).unwrap().angle = 0.02);
        sync.update(&mut w, &mut s, DT);
        let globals = chain_globals(&w, top);
        for (i, &(e, g)) in globals.iter().enumerate().step_by(97) {
            let g = g.unwrap();
            let id = w.get::<Emitter>(e).unwrap().id;
            let em = s.get(id).unwrap();
            assert_eq!(em.position(), g.apply(Vec2::new(0.5, 0.25)), "entity {i}");
            assert_eq!(em.angle(), g.angle);
        }
    });
}

#[test]
fn destroy_keep_children_deep_and_wide() {
    small_stack(|| {
        const KIDS: usize = 50_000;
        let mut w = World::new();
        let (_, made) = chain(&mut w, DEEP, 0.003);
        let mid = made[DEEP / 2];
        let parent = made[DEEP / 2 - 1];
        // the rest of the chain is one of mid's children; give mid many more, some without a Transform2D and
        // some with children of their own
        let mut kids = vec![made[DEEP / 2 + 1]];
        for i in 0..KIDS {
            let k = w.spawn();
            w.set_parent(k, Some(mid), usize::MAX).unwrap();
            if i % 3 != 0 {
                let t =
                    Transform2D { pos: Vec2::new(i as f32 * 0.5, -1.0), angle: i as f32, scale: Vec2::new(2.0, 0.5) };
                w.insert(k, t);
            }
            if i % 5 == 0 {
                let g = w.spawn();
                w.set_parent(g, Some(k), 0).unwrap();
            }
            kids.push(k);
        }
        let sib = w.spawn();
        w.set_parent(sib, Some(parent), usize::MAX).unwrap();
        let pg = reference(&w, parent).unwrap();
        // a child's world transform is mid's composed with its own (the reference fold, one level on)
        let mg = reference(&w, mid).unwrap();
        let want: Vec<Option<Transform2D>> =
            kids.iter().map(|&k| w.get::<Transform2D>(k).map(|t| pg.local_of(&mg.compose(t)))).collect();
        assert_eq!(reference(&w, kids[0]).map(bits), Some(bits(mg.compose(w.get::<Transform2D>(kids[0]).unwrap()))));
        assert!(w.destroy_keep_children(mid));
        assert!(!w.alive(mid));
        let mut order = kids.clone();
        order.push(sib);
        assert_eq!(w.children(parent), order);
        for (k, t) in kids.iter().zip(&want) {
            let got = w.get::<Transform2D>(*k).copied();
            assert_eq!(got.map(|t| bits(GlobalTransform2D::from(t))), t.map(|t| bits(t.into())));
        }
        assert_eq!(w.children(kids[0]).len(), 1);
        assert_eq!(w.len(), DEEP - 1 + KIDS + KIDS / 5 + 1);
        assert!(!w.destroy_keep_children(mid));
    });
}

/// The old way: each child moved with set_parent_keep_global, then `e` destroyed.
fn old_destroy_keep_children(w: &mut World, e: Entity) -> bool {
    let Some(index) = w.sibling_index(e) else { return false };
    let parent = w.parent(e);
    for (k, c) in w.children(e).into_iter().enumerate() {
        let _ = w.set_parent_keep_global(c, parent, index + k);
    }
    w.destroy(e)
}

fn scene(parents: &[usize], has: &[(i16, i16, i16, u8, bool)]) -> (World, Vec<Entity>) {
    let mut w = World::new();
    let ents: Vec<Entity> = (0..parents.len()).map(|_| w.spawn()).collect();
    for (i, &p) in parents.iter().enumerate() {
        if i > 0 && p % (i + 1) != i {
            w.set_parent(ents[i], Some(ents[p % (i + 1)]), usize::MAX).unwrap();
        }
        let (x, y, a, s, on) = has[i];
        if on {
            let s = f32::from(s) / 64.0;
            let t = Transform2D {
                pos: Vec2::new(f32::from(x) / 7.0, f32::from(y) / 3.0),
                angle: f32::from(a) / 11.0,
                scale: Vec2::new(s, 1.0 - s),
            };
            w.insert(ents[i], t);
        }
    }
    (w, ents)
}

/// alive, parent, children, Transform2D bits
type Dumped = (bool, Option<Entity>, Vec<Entity>, Option<[u32; 5]>);

fn dump(w: &World, ents: &[Entity]) -> Vec<Dumped> {
    ents.iter()
        .map(|&e| {
            let t = w.get::<Transform2D>(e).map(|t| bits(GlobalTransform2D::from(*t)));
            (w.alive(e), w.parent(e), w.children(e), t)
        })
        .collect()
}

fn same_as_old(parents: &[usize], has: &[(i16, i16, i16, u8, bool)], picks: &[usize]) {
    let (mut a, ents) = scene(parents, has);
    let (mut b, _) = scene(parents, has);
    for &p in picks {
        let e = ents[p % ents.len()];
        assert_eq!(old_destroy_keep_children(&mut a, e), b.destroy_keep_children(e));
        assert_eq!(a.roots(), b.roots());
        assert_eq!(dump(&a, &ents), dump(&b, &ents));
    }
}

fn tr() -> impl Strategy<Value = (i16, i16, i16, u8, bool)> {
    (any::<i16>(), any::<i16>(), any::<i16>(), any::<u8>(), any::<bool>())
}

proptest! {
    #[test]
    fn destroy_keep_children_matches_moving_each_child(
        parents in prop::collection::vec(0usize..64, 1..40),
        has in prop::collection::vec(tr(), 40),
        picks in prop::collection::vec(any::<usize>(), 1..8),
    ) {
        same_as_old(&parents, &has, &picks);
    }
}

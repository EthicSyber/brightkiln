//! Piece 0.32 5a3b2: the world-transform cache agrees bit for bit with `global_opt` through edits and forgets.

use super::transform::{global_opt, Globals};
use super::*;
use crate::collide::Vec2;
use proptest::prelude::*;

fn bits(g: Option<GlobalTransform2D>) -> Option<[u32; 5]> {
    g.map(|g| [g.pos.x, g.pos.y, g.angle, g.scale.x, g.scale.y].map(f32::to_bits))
}

fn transform(v: (i16, i16, i16, u8)) -> Transform2D {
    let s = f32::from(v.3) / 64.0;
    Transform2D {
        pos: Vec2::new(f32::from(v.0) / 7.0, f32::from(v.1) / 3.0),
        angle: f32::from(v.2) / 11.0,
        scale: Vec2::new(s, 1.0 - s),
    }
}

type Op = (u8, usize, (i16, i16, i16, u8));

fn check(parents: &[usize], has: &[Option<(i16, i16, i16, u8)>], ops: &[Op]) {
    let mut w = World::new();
    let ents: Vec<Entity> = (0..parents.len()).map(|_| w.spawn()).collect();
    for (i, &p) in parents.iter().enumerate() {
        // parent among the earlier entities, or none
        if i > 0 && p % (i + 1) != i {
            w.set_parent(ents[i], Some(ents[p % (i + 1)]), usize::MAX).unwrap();
        }
        if let Some(t) = has[i] {
            w.insert(ents[i], transform(t));
        }
    }
    let mut g = Globals::new();
    for &(kind, at, t) in ops {
        let e = ents[at % ents.len()];
        match kind % 4 {
            0 => {
                assert_eq!(bits(g.get(&w, e)), bits(global_opt(&w, e)));
            }
            1 => {
                w.insert(e, transform(t));
                g.forget(&w, e);
            }
            2 => {
                w.remove::<Transform2D>(e);
                g.forget(&w, e);
            }
            _ => {
                // destroying is not followed by the cache: a pass that destroys starts a new one
                w.destroy(e);
                g = Globals::new();
                assert_eq!(g.get(&w, e), None);
            }
        }
        for &x in &ents {
            assert_eq!(bits(g.get(&w, x)), bits(global_opt(&w, x)));
        }
    }
    assert!(g.len() <= w.len());
}

fn tr() -> impl Strategy<Value = (i16, i16, i16, u8)> {
    (any::<i16>(), any::<i16>(), any::<i16>(), any::<u8>())
}

proptest! {
    #[test]
    fn globals_match_global_opt(
        parents in prop::collection::vec(0usize..64, 1..40),
        has in prop::collection::vec(prop::option::of(tr()), 40),
        ops in prop::collection::vec((any::<u8>(), any::<usize>(), tr()), 0..30),
    ) {
        check(&parents, &has, &ops);
    }
}

#[test]
fn forget_drops_only_the_subtree() {
    let mut w = World::new();
    let a = w.spawn();
    let b = w.spawn();
    let c = w.spawn();
    let d = w.spawn();
    w.set_parent(b, Some(a), 0).unwrap();
    w.set_parent(c, Some(b), 0).unwrap();
    w.set_parent(d, Some(a), 1).unwrap();
    for e in [a, b, c, d] {
        w.insert(e, Transform2D::at(Vec2::new(1.0, 2.0)));
    }
    let mut g = Globals::new();
    g.get(&w, c);
    g.get(&w, d);
    assert_eq!(g.len(), 4);
    g.forget(&w, b);
    assert_eq!(g.len(), 2);
    w.get_mut::<Transform2D>(b).unwrap().pos = Vec2::new(5.0, 0.0);
    assert_eq!(g.get(&w, c).unwrap().pos, Vec2::new(7.0, 4.0));
    assert_eq!(g.len(), 4);
}

//! The ECS against a simple model: ids (deterministic first-in first-out reuse, stale ids), components and queries.

use brightkiln::bk_component;
use brightkiln::ecs::{Entity, World};
use proptest::prelude::*;
use std::collections::VecDeque;

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct A { pub v: i32 }
}
bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct B { pub v: i32 }
}

#[derive(Default)]
struct Model {
    gens: Vec<u32>,
    alive: Vec<bool>,
    free: VecDeque<usize>,
    a: Vec<Option<i32>>,
    b: Vec<Option<i32>>,
    ever: Vec<Entity>,
}

fn id(index: usize, generation: u32) -> Entity {
    Entity::from_bits(((generation as u64) << 32) | (index as u64 + 1))
}

impl Model {
    fn live(&self) -> Vec<Entity> {
        (0..self.gens.len()).filter(|&i| self.alive[i]).map(|i| id(i, self.gens[i])).collect()
    }
    fn is_alive(&self, e: Entity) -> bool {
        let i = e.index() as usize;
        !e.is_none() && i < self.gens.len() && self.alive[i] && self.gens[i] == e.generation()
    }
    fn spawn(&mut self) -> Entity {
        let i = match self.free.pop_front() {
            Some(i) => i,
            None => {
                self.gens.push(0);
                self.alive.push(false);
                self.a.push(None);
                self.b.push(None);
                self.gens.len() - 1
            }
        };
        self.alive[i] = true;
        let e = id(i, self.gens[i]);
        self.ever.push(e);
        e
    }
    fn destroy(&mut self, e: Entity) {
        let i = e.index() as usize;
        self.alive[i] = false;
        self.gens[i] += 1;
        self.free.push_back(i);
        self.a[i] = None;
        self.b[i] = None;
    }
}

type Snapshot = Vec<(u64, i32, Option<i32>)>;

fn run(ops: &[(u8, u8, i32)]) -> Vec<Snapshot> {
    let mut w = World::new();
    let mut m = Model::default();
    let mut snaps = Vec::new();
    for &(op, k, v) in ops {
        let live = m.live();
        let target = (!live.is_empty()).then(|| live[k as usize % live.len()]);
        match (op, target) {
            (0 | 1, _) => assert_eq!(w.spawn(), m.spawn()),
            (2, Some(e)) => {
                assert!(w.destroy(e));
                m.destroy(e);
            }
            (3, Some(e)) => {
                assert!(w.insert(e, A { v }));
                m.a[e.index() as usize] = Some(v);
            }
            (4, Some(e)) => {
                assert!(w.insert(e, B { v }));
                m.b[e.index() as usize] = Some(v);
            }
            (5, Some(e)) => assert_eq!(w.remove::<A>(e).map(|c| c.v), m.a[e.index() as usize].take()),
            (6, Some(e)) => assert_eq!(w.remove::<B>(e).map(|c| c.v), m.b[e.index() as usize].take()),
            (7, Some(e)) => {
                if let Some(mut c) = w.get_mut::<A>(e) {
                    c.v = v;
                    m.a[e.index() as usize] = Some(v);
                }
            }
            (8, _) if !m.ever.is_empty() => {
                let e = m.ever[k as usize % m.ever.len()];
                if !m.is_alive(e) {
                    assert!(!w.alive(e));
                    assert!(!w.insert(e, A { v }));
                    assert!(!w.destroy(e));
                    assert!(w.get::<A>(e).is_none());
                }
            }
            _ => {}
        }
        assert_eq!(w.entities(), m.live());
        assert_eq!(w.len(), m.live().len());
        for e in m.live() {
            let i = e.index() as usize;
            assert_eq!(w.get::<A>(e).map(|c| c.v), m.a[i]);
            assert_eq!(w.get::<B>(e).map(|c| c.v), m.b[i]);
        }
        let snap: Snapshot =
            w.query::<(&A, Option<&B>)>().into_iter().map(|(e, (a, b))| (e.to_bits(), a.v, b.map(|b| b.v))).collect();
        let mut sorted = snap.clone();
        sorted.sort();
        let mut want: Snapshot = m
            .live()
            .into_iter()
            .filter_map(|e| {
                let i = e.index() as usize;
                Some((e.to_bits(), m.a[i]?, m.b[i]))
            })
            .collect();
        want.sort();
        assert_eq!(sorted, want);
        snaps.push(snap);
    }
    snaps
}

fn check(ops: &[(u8, u8, i32)]) {
    // Same operations, same order of results.
    assert_eq!(run(ops), run(ops));
}

proptest! {
    #[test]
    fn ecs_matches_model(ops in prop::collection::vec((0u8..9, any::<u8>(), -100i32..100), 0..120)) {
        check(&ops);
    }
}

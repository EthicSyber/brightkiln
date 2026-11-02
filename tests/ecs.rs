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

/// The hierarchy against a model: parents, ordered children and roots after spawns, moves and both destroys; then
/// world text written, read back and written again gives the same text.
#[derive(Default)]
struct Tree {
    live: Vec<Entity>,
    parent: std::collections::BTreeMap<Entity, Option<Entity>>,
    kids: std::collections::BTreeMap<Option<Entity>, Vec<Entity>>,
}

impl Tree {
    fn take(&mut self, e: Entity) -> usize {
        let list = self.kids.entry(self.parent[&e]).or_default();
        let i = list.iter().position(|&x| x == e).unwrap();
        list.remove(i);
        i
    }

    fn subtree(&self, e: Entity, out: &mut Vec<Entity>) {
        out.push(e);
        for &c in self.kids.get(&Some(e)).map(|v| v.as_slice()).unwrap_or(&[]) {
            self.subtree(c, out);
        }
    }

    fn forget(&mut self, e: Entity) {
        self.live.retain(|&x| x != e);
        self.parent.remove(&e);
        self.kids.remove(&Some(e));
    }
}

fn run_tree(ops: &[(u8, u8, u8, u8)]) {
    use brightkiln::ecs::{EcsError, Name};
    let mut w = World::new();
    let mut m = Tree::default();
    for &(op, a, b, c) in ops {
        let pick = |m: &Tree, x: u8| m.live[x as usize % m.live.len()];
        if op % 4 == 0 || m.live.is_empty() {
            let e = w.spawn();
            if a % 2 == 0 {
                w.insert(e, Name::new(&format!("n{}", m.live.len())));
            }
            m.live.push(e);
            m.parent.insert(e, None);
            m.kids.entry(None).or_default().push(e);
        } else if op % 4 == 1 {
            let child = pick(&m, a);
            let parent = if b % 4 == 0 { None } else { Some(pick(&m, b)) };
            let index = if c > 200 { usize::MAX } else { c as usize % 5 };
            let mut up = parent;
            let mut cycle = false;
            while let Some(p) = up {
                cycle |= p == child;
                up = m.parent[&p];
            }
            let got = w.set_parent(child, parent, index);
            if cycle {
                assert_eq!(got, Err(EcsError::Cycle));
            } else {
                assert_eq!(got, Ok(()));
                m.take(child);
                let list = m.kids.entry(parent).or_default();
                list.insert(index.min(list.len()), child);
                m.parent.insert(child, parent);
            }
        } else if op % 4 == 2 {
            let e = pick(&m, a);
            let mut all = Vec::new();
            m.subtree(e, &mut all);
            m.take(e);
            for x in all {
                m.forget(x);
            }
            assert!(w.destroy(e));
        } else {
            let e = pick(&m, a);
            let p = m.parent[&e];
            let i = m.take(e);
            let kids = m.kids.remove(&Some(e)).unwrap_or_default();
            for (k, &x) in kids.iter().enumerate() {
                m.kids.entry(p).or_default().insert(i + k, x);
                m.parent.insert(x, p);
            }
            m.forget(e);
            assert!(w.destroy_keep_children(e));
        }
        assert_eq!(w.len(), m.live.len());
        assert_eq!(w.roots(), m.kids.get(&None).cloned().unwrap_or_default());
        for &e in &m.live {
            assert_eq!(w.parent(e), m.parent[&e]);
            assert_eq!(w.children(e), m.kids.get(&Some(e)).cloned().unwrap_or_default());
        }
    }
    let text = w.to_text();
    let mut v = World::new();
    v.load_text(&text).unwrap();
    assert_eq!(v.to_text(), text);
}

proptest! {
    #[test]
    fn hierarchy_matches_model(ops in prop::collection::vec((0u8..8, any::<u8>(), any::<u8>(), any::<u8>()), 0..80)) {
        run_tree(&ops);
    }
}

//! Entity ids and the slot allocator behind them.

use super::EcsError;
use std::collections::VecDeque;
use std::fmt;

/// An entity: a slot index and the generation that slot had when the entity was made.
///
/// The 64 bits are `generation << 32 | (index + 1)`, so 0 is never an entity (`Entity::default()` is "none"), and
/// the bits can serve as they are as a UI row key or a C `uint64_t`. Destroying an entity bumps its slot's
/// generation, so an old id stays dead after the slot is reused; a slot whose generation would wrap is retired.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Entity(u64);

impl Entity {
    pub(crate) fn new(index: u32, generation: u32) -> Entity {
        Entity(((generation as u64) << 32) | (index as u64 + 1))
    }

    /// The entity with these bits (from [`Entity::to_bits`]). Any bits are accepted; a [`crate::ecs::World`] tells
    /// whether they name a live entity.
    pub fn from_bits(bits: u64) -> Entity {
        Entity(bits)
    }

    /// The 64 bits naming this entity.
    pub fn to_bits(self) -> u64 {
        self.0
    }

    /// True for `Entity::default()` (and any bits whose low half is 0): no entity.
    pub fn is_none(self) -> bool {
        self.0 as u32 == 0
    }

    /// The slot index, from 0.
    pub fn index(self) -> u32 {
        (self.0 as u32).wrapping_sub(1)
    }

    /// The slot's generation when this entity was made.
    pub fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

impl fmt::Display for Entity {
    /// `index v generation`, such as `3v1`, or `none`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_none() {
            f.write_str("none")
        } else {
            write!(f, "{}v{}", self.index(), self.generation())
        }
    }
}

impl fmt::Debug for Entity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Entity({self})")
    }
}

/// Slots: their generations, which are alive, and a first-in first-out queue of free slots (the slot freed longest
/// ago is reused first, so reuse is deterministic and as late as possible).
/// Hierarchy links of a slot. Slots are numbered index + 1 here, 0 meaning none; parent 0 means the root list.
#[derive(Clone, Copy, Default)]
struct Links {
    parent: u32,
    first: u32,
    last: u32,
    prev: u32,
    next: u32,
    count: u32,
}

/// The slot allocator and the hierarchy (shared with [`super::Commands`], so spawns made there are linked at once).
#[derive(Default)]
pub(crate) struct Entities {
    gens: Vec<u32>,
    alive: Vec<bool>,
    free: VecDeque<u32>,
    count: usize,
    links: Vec<Links>,
    // first, last and count of the root list
    roots: Links,
}

impl Entities {
    pub(crate) fn spawn(&mut self) -> Entity {
        self.count += 1;
        let e = if let Some(i) = self.free.pop_front() {
            self.alive[i as usize] = true;
            self.links[i as usize] = Links::default();
            Entity::new(i, self.gens[i as usize])
        } else {
            let i = self.gens.len();
            assert!(i < u32::MAX as usize - 1, "too many entities");
            self.gens.push(0);
            self.alive.push(true);
            self.links.push(Links::default());
            Entity::new(i as u32, 0)
        };
        self.link(e.index() + 1, 0, usize::MAX);
        e
    }

    pub(crate) fn is_alive(&self, e: Entity) -> bool {
        if e.is_none() {
            return false;
        }
        let i = e.index() as usize;
        i < self.gens.len() && self.alive[i] && self.gens[i] == e.generation()
    }

    /// Free `e`'s slot. Children it still has (the world destroys them first) become roots.
    pub(crate) fn destroy(&mut self, e: Entity) -> bool {
        if !self.is_alive(e) {
            return false;
        }
        let s = e.index() + 1;
        while self.ln(s).first != 0 {
            let c = self.ln(s).first;
            self.unlink(c);
            self.link(c, 0, usize::MAX);
        }
        self.unlink(s);
        let i = e.index() as usize;
        self.alive[i] = false;
        self.count -= 1;
        // A slot already at the last generation is retired: it is never handed out again.
        if self.gens[i] < u32::MAX {
            self.gens[i] += 1;
            self.free.push_back(i as u32);
        }
        true
    }

    pub(crate) fn count(&self) -> usize {
        self.count
    }

    pub(crate) fn alive_list(&self) -> Vec<Entity> {
        let mut out = Vec::with_capacity(self.count);
        for (i, (&g, &a)) in self.gens.iter().zip(&self.alive).enumerate() {
            if a {
                out.push(Entity::new(i as u32, g));
            }
        }
        out
    }

    #[cfg(test)]
    pub(crate) fn set_generation(&mut self, index: u32, generation: u32) {
        self.gens[index as usize] = generation;
    }

    // ---- hierarchy ----

    fn ln(&self, s: u32) -> &Links {
        &self.links[s as usize - 1]
    }

    fn ln_mut(&mut self, s: u32) -> &mut Links {
        &mut self.links[s as usize - 1]
    }

    fn list(&self, parent: u32) -> &Links {
        if parent == 0 {
            &self.roots
        } else {
            self.ln(parent)
        }
    }

    fn list_mut(&mut self, parent: u32) -> &mut Links {
        if parent == 0 {
            &mut self.roots
        } else {
            self.ln_mut(parent)
        }
    }

    fn slot(&self, e: Entity) -> Option<u32> {
        self.is_alive(e).then(|| e.index() + 1)
    }

    fn at(&self, s: u32) -> Entity {
        Entity::new(s - 1, self.gens[s as usize - 1])
    }

    fn unlink(&mut self, s: u32) {
        let l = *self.ln(s);
        if l.prev != 0 {
            self.ln_mut(l.prev).next = l.next;
        } else {
            self.list_mut(l.parent).first = l.next;
        }
        if l.next != 0 {
            self.ln_mut(l.next).prev = l.prev;
        } else {
            self.list_mut(l.parent).last = l.prev;
        }
        self.list_mut(l.parent).count -= 1;
        let m = self.ln_mut(s);
        m.parent = 0;
        m.prev = 0;
        m.next = 0;
    }

    fn link(&mut self, s: u32, parent: u32, index: usize) {
        let head = *self.list(parent);
        let mut before = 0;
        if index < head.count as usize {
            before = head.first;
            for _ in 0..index {
                before = self.ln(before).next;
            }
        }
        let prev = if before == 0 { head.last } else { self.ln(before).prev };
        let m = self.ln_mut(s);
        m.parent = parent;
        m.prev = prev;
        m.next = before;
        if prev != 0 {
            self.ln_mut(prev).next = s;
        } else {
            self.list_mut(parent).first = s;
        }
        if before != 0 {
            self.ln_mut(before).prev = s;
        } else {
            self.list_mut(parent).last = s;
        }
        self.list_mut(parent).count += 1;
    }

    fn collect(&self, mut s: u32) -> Vec<Entity> {
        let mut out = Vec::new();
        while s != 0 {
            out.push(self.at(s));
            s = self.ln(s).next;
        }
        out
    }

    pub(crate) fn parent(&self, e: Entity) -> Option<Entity> {
        let p = self.ln(self.slot(e)?).parent;
        (p != 0).then(|| self.at(p))
    }

    pub(crate) fn children(&self, e: Entity) -> Vec<Entity> {
        match self.slot(e) {
            Some(s) => self.collect(self.ln(s).first),
            None => Vec::new(),
        }
    }

    pub(crate) fn child_count(&self, e: Entity) -> usize {
        self.slot(e).map_or(0, |s| self.ln(s).count as usize)
    }

    pub(crate) fn roots(&self) -> Vec<Entity> {
        self.collect(self.roots.first)
    }

    /// `e`'s position among its siblings (or among the roots).
    /// Move all of `e`'s children into `e`'s place among its siblings (in order, just before `e`) in one pass,
    /// leaving `e` childless. No cycle check is needed: they move to an ancestor. False when `e` is dead.
    pub(crate) fn lift_children(&mut self, e: Entity) -> bool {
        let Some(s) = self.slot(e) else {
            return false;
        };
        let l = *self.ln(s);
        if l.first == 0 {
            return true;
        }
        let mut c = l.first;
        while c != 0 {
            self.ln_mut(c).parent = l.parent;
            c = self.ln(c).next;
        }
        if l.prev != 0 {
            self.ln_mut(l.prev).next = l.first;
        } else {
            self.list_mut(l.parent).first = l.first;
        }
        self.ln_mut(l.first).prev = l.prev;
        self.ln_mut(l.last).next = s;
        let m = self.ln_mut(s);
        m.prev = l.last;
        m.first = 0;
        m.last = 0;
        m.count = 0;
        self.list_mut(l.parent).count += l.count;
        true
    }

    pub(crate) fn sibling_index(&self, e: Entity) -> Option<usize> {
        let s = self.slot(e)?;
        let mut c = self.list(self.ln(s).parent).first;
        let mut i = 0;
        while c != s {
            c = self.ln(c).next;
            i += 1;
        }
        Some(i)
    }

    /// `e`'s descendants, depth first, each before its children (`e` itself not included).
    pub(crate) fn descendants(&self, e: Entity) -> Vec<Entity> {
        let mut out = Vec::new();
        let Some(top) = self.slot(e) else {
            return out;
        };
        let mut c = self.ln(top).first;
        while c != 0 {
            out.push(self.at(c));
            if self.ln(c).first != 0 {
                c = self.ln(c).first;
                continue;
            }
            while c != top && self.ln(c).next == 0 {
                c = self.ln(c).parent;
            }
            c = if c == top { 0 } else { self.ln(c).next };
        }
        out
    }

    /// `e` and its descendants, each after its children, siblings in order (`e` last). Empty when `e` is dead.
    pub(crate) fn subtree_children_first(&self, e: Entity) -> Vec<Entity> {
        let mut out = Vec::new();
        let Some(top) = self.slot(e) else {
            return out;
        };
        let mut c = top;
        while self.ln(c).first != 0 {
            c = self.ln(c).first;
        }
        loop {
            out.push(self.at(c));
            if c == top {
                return out;
            }
            if self.ln(c).next != 0 {
                c = self.ln(c).next;
                while self.ln(c).first != 0 {
                    c = self.ln(c).first;
                }
            } else {
                c = self.ln(c).parent;
            }
        }
    }

    pub(crate) fn set_parent(&mut self, child: Entity, parent: Option<Entity>, index: usize) -> Result<(), EcsError> {
        let s = self.slot(child).ok_or(EcsError::DeadEntity)?;
        let p = match parent {
            Some(p) => self.slot(p).ok_or(EcsError::DeadEntity)?,
            None => 0,
        };
        // Only a parent among `child` and its descendants makes a cycle; a childless entity (such as one just
        // spawned while loading a deep hierarchy), or one only moved among its siblings, needs no walk up the
        // parent's ancestors.
        if p == s {
            return Err(EcsError::Cycle);
        }
        if p != 0 && self.ln(s).first != 0 && self.ln(s).parent != p {
            let mut a = self.ln(p).parent;
            while a != 0 {
                if a == s {
                    return Err(EcsError::Cycle);
                }
                a = self.ln(a).parent;
            }
        }
        self.unlink(s);
        self.link(s, p, index);
        Ok(())
    }
}

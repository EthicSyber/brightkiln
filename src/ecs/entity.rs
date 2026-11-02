//! Entity ids and the slot allocator behind them.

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
#[derive(Default)]
pub(crate) struct Entities {
    gens: Vec<u32>,
    alive: Vec<bool>,
    free: VecDeque<u32>,
    count: usize,
}

impl Entities {
    pub(crate) fn spawn(&mut self) -> Entity {
        self.count += 1;
        if let Some(i) = self.free.pop_front() {
            self.alive[i as usize] = true;
            return Entity::new(i, self.gens[i as usize]);
        }
        let i = self.gens.len();
        assert!(i < u32::MAX as usize - 1, "too many entities");
        self.gens.push(0);
        self.alive.push(true);
        Entity::new(i as u32, 0)
    }

    pub(crate) fn is_alive(&self, e: Entity) -> bool {
        if e.is_none() {
            return false;
        }
        let i = e.index() as usize;
        i < self.gens.len() && self.alive[i] && self.gens[i] == e.generation()
    }

    pub(crate) fn destroy(&mut self, e: Entity) -> bool {
        if !self.is_alive(e) {
            return false;
        }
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
}

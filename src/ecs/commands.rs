//! Deferred structural changes.

use super::entity::Entities;
use super::{Component, ComponentId, Entity, Value, World};
use std::sync::{Arc, Mutex};

type Op = Box<dyn FnOnce(&mut World) + Send>;

/// Changes recorded now and applied later by [`World::apply`], in the order they were recorded: use them while a
/// query borrows the world, or to keep a system's changes until a sync point.
///
/// [`Commands::spawn`] makes the entity at once (alive, with no components), so its id can be stored right away;
/// everything else waits for `apply`. Changes aimed at an entity that is dead by then are skipped, as are field
/// values that do not fit.
///
/// ```
/// use brightkiln::bk_component;
/// use brightkiln::ecs::World;
///
/// bk_component! {
///     #[derive(Clone, Copy, Debug, Default, PartialEq)]
///     pub struct Fuse { pub left: i32 }
/// }
///
/// let mut world = World::new();
/// for left in [0, 2] {
///     let e = world.spawn();
///     world.insert(e, Fuse { left });
/// }
/// let mut cmd = world.commands();
/// for (e, mut fuse) in world.query_mut::<&mut Fuse>() {
///     if fuse.left == 0 {
///         cmd.destroy(e);
///         let spark = cmd.spawn();
///         cmd.insert(spark, Fuse { left: 9 });
///     } else {
///         fuse.left -= 1;
///     }
/// }
/// world.apply(&mut cmd).unwrap();
/// let mut left: Vec<i32> = world.query::<&Fuse>().into_iter().map(|(_, f)| f.left).collect();
/// left.sort();
/// assert_eq!(left, [1, 9]);
/// ```
pub struct Commands {
    pub(crate) entities: Arc<Mutex<Entities>>,
    pub(crate) ops: Vec<Op>,
}

impl Commands {
    /// Make an entity now (alive, without components) and return it. If the commands are dropped unapplied the
    /// entity stays, empty.
    pub fn spawn(&mut self) -> Entity {
        self.entities.lock().unwrap_or_else(|p| p.into_inner()).spawn()
    }

    /// Insert (or replace) a component.
    pub fn insert<T: Component>(&mut self, e: Entity, component: T) {
        self.ops.push(Box::new(move |w: &mut World| {
            w.insert(e, component);
        }));
    }

    /// Remove a component.
    pub fn remove<T: Component>(&mut self, e: Entity) {
        self.ops.push(Box::new(move |w: &mut World| {
            w.remove::<T>(e);
        }));
    }

    /// Destroy an entity.
    pub fn destroy(&mut self, e: Entity) {
        self.ops.push(Box::new(move |w: &mut World| {
            w.destroy(e);
        }));
    }

    /// Add a component by id, with default values.
    pub fn add_id(&mut self, e: Entity, id: ComponentId) {
        self.ops.push(Box::new(move |w: &mut World| {
            let _ = w.add_id(e, id);
        }));
    }

    /// Remove a component by id.
    pub fn remove_id(&mut self, e: Entity, id: ComponentId) {
        self.ops.push(Box::new(move |w: &mut World| {
            let _ = w.remove_id(e, id);
        }));
    }

    /// Set a field.
    pub fn set_field(&mut self, e: Entity, id: ComponentId, field: usize, value: Value) {
        self.ops.push(Box::new(move |w: &mut World| {
            let _ = w.set_field(e, id, field, &value);
        }));
    }

    /// Run any change on the world when the commands are applied.
    pub fn push(&mut self, f: impl FnOnce(&mut World) + Send + 'static) {
        self.ops.push(Box::new(f));
    }

    /// How many changes wait (spawns are not counted: they happened already).
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    /// True when no change waits.
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

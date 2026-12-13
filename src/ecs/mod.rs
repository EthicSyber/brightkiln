//! Entities, components and queries (ECS).
//!
//! A [`World`] holds entities ([`Entity`]: a slot index and a generation, so stale ids are caught) and their
//! components. Components are Rust types (made with [`crate::bk_component!`] or a hand-written [`Component`]
//! impl) or registered at run time with a name and fields ([`World::register_dynamic`], used by the C and Python
//! APIs); both kinds list their fields, so inspectors and saving can reach them by index.
//!
//! Each component type is a sparse set: a paged index from entity slot to a dense row. Everything that lists
//! entities does so in a deterministic order (no hash order): queries walk the dense rows of their smallest
//! required component, and [`World::entities`] goes by slot index.
//!
//! Change detection uses ticks: the world has a current tick ([`World::tick`], advanced by
//! [`World::advance_tick`]); adding a component stamps its added and changed ticks, and writing through
//! [`World::get_mut`], [`Mut`], [`World::set_field`] or [`World::set_bytes`] its changed tick. Queries can ask for
//! components added or changed after a tick.
//!
//! Structural changes during a query go through [`Commands`], applied with [`World::apply`].
//!
//! Entities form a hierarchy: each has an optional parent and ordered children, and the parentless ones form an
//! ordered root list ([`World::set_parent`], [`World::children`], [`World::roots`]). Destroying an entity destroys
//! its descendants ([`World::destroy_keep_children`] keeps them). The built-in [`Transform2D`] is relative to the
//! parent; [`propagate_transforms`] computes each [`GlobalTransform2D`].
//!
//! A [`Schedule`] runs named systems in order once per fixed step, applying each system's commands after it.
//! Events ([`World::send_event`], [`World::read_events`] with an [`EventCursor`]) are kept for the step they were
//! sent in and the next; the world sends [`Spawned`], [`Destroyed`], [`ComponentAdded`] and [`ComponentRemoved`].
//!
//! A world saves as indented text ([`World::to_text`], [`World::load_text`]) and as data in any of
//! [`data`](crate::data)'s formats but CSV ([`World::to_data`], [`World::to_element`], [`World::to_json`],
//! [`World::save_data`], [`World::load_data`], [`World::load_json`], [`World::load_data_file`]); one component
//! goes to and from data with [`World::component_to_data`] and [`World::component_from_data`], entity references
//! numbered through an [`EntityMap`]. Prefabs are entity templates kept by the world and saved with it
//! ([`World::define_prefab`], [`World::instantiate`]): instances are written as what differs from their prefab, and
//! redefining a prefab updates every instance where it still holds the old value. Saving, loading, prefabs and
//! destroying work at any hierarchy depth without recursion.
//!
//! Built-in game components cover movement ([`Velocity`], [`integrate_velocity`]), sprites ([`Sprite`],
//! [`SpriteAnim`] played by [`AnimSync`], drawn with [`sprite_draws`] and [`draw_sprites`]), physics ([`Collider`]
//! and [`Body`], kept in step with a [`collide::World`](crate::collide::World) by [`PhysicsSync`], which sends
//! [`Contact`] events), particles ([`Emitter`], [`EmitterSync`]) and the camera ([`CameraFollow`], [`CameraSync`]).
//! A typical schedule runs velocity, physics, [`propagate_transforms`], animation, emitters, then the camera.
//! [`EntityInspector`] and [`Outliner`] show a world in the UI's inspector and tree views.
//!
//! ```
//! use brightkiln::bk_component;
//! use brightkiln::collide::Vec2;
//! use brightkiln::ecs::World;
//!
//! bk_component! {
//!     #[derive(Clone, Copy, Debug, Default, PartialEq)]
//!     pub struct Pos { pub at: Vec2 }
//! }
//! bk_component! {
//!     #[derive(Clone, Copy, Debug, Default, PartialEq)]
//!     pub struct Vel { pub v: Vec2 }
//! }
//!
//! let mut world = World::new();
//! let still = world.spawn();
//! world.insert(still, Pos::default());
//! let moving = world.spawn();
//! world.insert(moving, Pos::default());
//! world.insert(moving, Vel { v: Vec2::new(2.0, 0.0) });
//!
//! let before = world.tick();
//! world.advance_tick();
//! for (_, (mut p, v)) in world.query_mut::<(&mut Pos, &Vel)>() {
//!     p.at = p.at + v.v;
//! }
//! assert_eq!(world.get::<Pos>(moving).unwrap().at, Vec2::new(2.0, 0.0));
//! let changed: Vec<_> = world.query::<&Pos>().changed::<Pos>(before).into_iter().map(|(e, _)| e).collect();
//! assert_eq!(changed, [moving]);
//!
//! world.destroy(moving);
//! assert!(!world.alive(moving));
//! let reused = world.spawn(); // the same slot, a new generation
//! assert_eq!(reused.index(), moving.index());
//! assert!(world.get::<Pos>(moving).is_none());
//! ```

mod builtins;
mod commands;
mod draw;
mod editor;
mod entity;
mod events;
mod hierarchy;
mod layout;
mod mapping;
mod prefab;
mod query;
mod schedule;
mod storage;
mod sync;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_globals;
#[cfg(test)]
mod tests_p2;
#[cfg(test)]
mod tests_p3;
mod text;
mod transform;
mod worlddata;

pub use builtins::{
    integrate_velocity, AnimFinished, Body, CameraFollow, Collider, ColliderShape, Contact, Emitter, Sprite,
    SpriteAnim, Velocity,
};
pub use commands::Commands;
#[cfg(feature = "gpu")]
pub use draw::draw_sprites_gpu;
pub use draw::{draw_sprites, place_sprite, sprite_draws, SpriteDraw};
pub use editor::{entity_label, inspector_field_key, inspector_group_key, EntityInspector, Outliner};
pub(crate) use editor::{
    inspector_count, inspector_property, inspector_set, outliner_fill, outliner_find, outliner_kids, outliner_parent,
};
pub use entity::Entity;
pub use events::{ComponentAdded, ComponentRemoved, Destroyed, EventCursor, EventKind, Spawned};
pub use layout::{Component, ComponentId, ComponentInfo, EcsError, FieldDef, FieldKind, FieldType, Value};
pub use mapping::EntityMap;
pub use query::{Mut, Query, QueryIter, QueryMut, QueryRef, QueryTerm, ReadOnly};
pub use schedule::{Schedule, System, SystemCtx};
pub use sync::{AnimSync, CameraSync, EmitterSync, PhysicsSync};
pub use text::{WorldTextError, WorldTextErrorKind};
pub use transform::{propagate_transforms, GlobalTransform2D, Name, Transform2D};

use entity::Entities;
use std::any::TypeId;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use storage::{BlobColumn, Column, Storage, TypedColumn};

/// Entities and their components. See the [module docs](self).
pub struct World {
    entities: Arc<Mutex<Entities>>,
    infos: Vec<ComponentInfo>,
    columns: Vec<Box<dyn Column>>,
    by_name: BTreeMap<String, ComponentId>,
    by_type: BTreeMap<TypeId, ComponentId>,
    tick: u64,
    events: events::Events,
    prefabs: prefab::Prefabs,
}

impl Default for World {
    fn default() -> Self {
        World::new()
    }
}

impl fmt::Debug for World {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("World")
            .field("entities", &self.len())
            .field("components", &self.infos.iter().map(|c| c.name()).collect::<Vec<_>>())
            .field("tick", &self.tick)
            .finish()
    }
}

impl World {
    /// An empty world at tick 1, with the built-in components registered first: [`Name`] (id 1),
    /// [`Transform2D`] (2), [`GlobalTransform2D`] (3), [`Velocity`] (4), [`Sprite`] (5), [`SpriteAnim`] (6),
    /// [`Body`] (7), [`Collider`] (8), [`Emitter`] (9) and [`CameraFollow`] (10); other components get ids from 11.
    pub fn new() -> World {
        let mut w = World {
            entities: Arc::default(),
            infos: Vec::new(),
            columns: Vec::new(),
            by_name: BTreeMap::new(),
            by_type: BTreeMap::new(),
            tick: 1,
            events: events::Events::new(),
            prefabs: prefab::Prefabs::default(),
        };
        w.register::<Name>().expect("built-in component");
        w.register::<Transform2D>().expect("built-in component");
        w.register::<GlobalTransform2D>().expect("built-in component");
        w.register::<Velocity>().expect("built-in component");
        w.register::<Sprite>().expect("built-in component");
        w.register::<SpriteAnim>().expect("built-in component");
        w.register::<Body>().expect("built-in component");
        w.register::<Collider>().expect("built-in component");
        w.register::<Emitter>().expect("built-in component");
        w.register::<CameraFollow>().expect("built-in component");
        w
    }

    fn ents(&self) -> MutexGuard<'_, Entities> {
        self.entities.lock().unwrap_or_else(|p| p.into_inner())
    }

    // ---- entities ----

    /// Make an entity without components, last among the roots. Freed slots are reused first-in first-out with a
    /// new generation. Sends [`Spawned`].
    pub fn spawn(&mut self) -> Entity {
        let e = self.ents().spawn();
        self.events.spawned(e);
        e
    }

    pub(crate) fn send_spawned(&mut self, e: Entity) {
        self.events.spawned(e);
    }

    /// True when `e` is alive (its slot has not been freed since it was made).
    pub fn alive(&self, e: Entity) -> bool {
        self.ents().is_alive(e)
    }

    /// Destroy `e` with its descendants and their components (children before parents, siblings in order); false
    /// when it was not alive. Each entity sends a [`ComponentRemoved`] per component, then [`Destroyed`].
    pub fn destroy(&mut self, e: Entity) -> bool {
        let order = self.ents().subtree_children_first(e);
        if order.is_empty() {
            return false;
        }
        for x in order {
            for (i, c) in self.columns.iter_mut().enumerate() {
                if c.remove_entity(x) {
                    self.events.removed(x, i as u32 + 1);
                }
            }
            self.events.destroyed(x);
            self.prefabs.links.remove(&x);
            self.ents().destroy(x);
        }
        true
    }

    /// How many entities are alive.
    pub fn len(&self) -> usize {
        self.ents().count()
    }

    /// True when no entity is alive.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The live entities by slot index.
    pub fn entities(&self) -> Vec<Entity> {
        self.ents().alive_list()
    }

    // ---- ticks ----

    /// The current tick, stamped on additions and writes. It starts at 1.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Move to the next tick and return it. Note the tick before a stretch of work, advance, and later ask for
    /// changes after the noted tick.
    pub fn advance_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    // ---- component types ----

    fn push_component(
        &mut self,
        info: ComponentInfo,
        column: Box<dyn Column>,
        ty: Option<TypeId>,
    ) -> Result<ComponentId, EcsError> {
        if self.by_name.contains_key(info.name()) {
            return Err(EcsError::NameTaken(info.name().to_string()));
        }
        let id = ComponentId(self.infos.len() as u32 + 1);
        self.by_name.insert(info.name().to_string(), id);
        if let Some(ty) = ty {
            self.by_type.insert(ty, id);
        }
        self.infos.push(info);
        self.columns.push(column);
        Ok(id)
    }

    /// Register a Rust component type (done for you by [`World::insert`]); registering it again gives the same id.
    pub fn register<T: Component>(&mut self) -> Result<ComponentId, EcsError> {
        if let Some(&id) = self.by_type.get(&TypeId::of::<T>()) {
            return Ok(id);
        }
        let info = ComponentInfo::build(T::name(), T::fields(), true)?;
        self.push_component(info, Box::new(TypedColumn::<T>(Storage::default())), Some(TypeId::of::<T>()))
    }

    /// Register a component by name and fields, stored as bytes laid out like a C struct of the non-text fields
    /// (see [`ComponentInfo::offset`] and [`ComponentInfo::size`]).
    ///
    /// ```
    /// use brightkiln::ecs::{EcsError, FieldDef, FieldKind, Value, World};
    ///
    /// let mut world = World::new();
    /// let kinds = vec!["walk".to_string(), "fly".to_string()];
    /// let fields = [
    ///     FieldDef::new("hp", FieldKind::I32),
    ///     FieldDef::new("mode", FieldKind::Enum(kinds)),
    ///     FieldDef::new("label", FieldKind::Text),
    /// ];
    /// let unit = world.register_dynamic("Unit", &fields).unwrap();
    /// assert_eq!(world.register_dynamic("Unit", &[]), Err(EcsError::NameTaken("Unit".into())));
    /// assert_eq!(world.component_info(unit).unwrap().size(), 8);
    ///
    /// let e = world.spawn();
    /// world.add_id(e, unit).unwrap();
    /// world.set_field(e, unit, 1, &Value::Enum(1)).unwrap();
    /// world.set_field(e, unit, 2, &Value::Text("scout".into())).unwrap();
    /// assert_eq!(world.bytes(e, unit).unwrap(), [0, 0, 0, 0, 1, 0, 0, 0]);
    /// assert_eq!(world.get_field(e, unit, 2), Ok(Value::Text("scout".into())));
    /// ```
    pub fn register_dynamic(&mut self, name: &str, fields: &[FieldDef]) -> Result<ComponentId, EcsError> {
        let info = ComponentInfo::build(name, fields.to_vec(), false)?;
        let kinds = info.fields().iter().map(|f| f.kind.clone()).collect();
        let offsets = (0..info.fields().len()).map(|i| info.offset(i)).collect();
        let column = BlobColumn::new(kinds, offsets, info.size());
        self.push_component(info, Box::new(column), None)
    }

    /// The id of Rust component `T`, if registered.
    pub fn component_id<T: Component>(&self) -> Option<ComponentId> {
        self.by_type.get(&TypeId::of::<T>()).copied()
    }

    /// The id of the component with this name.
    pub fn component_named(&self, name: &str) -> Option<ComponentId> {
        self.by_name.get(name).copied()
    }

    /// A registered component's name and fields.
    pub fn component_info(&self, id: ComponentId) -> Option<&ComponentInfo> {
        self.infos.get(self.col_index(id)?)
    }

    /// Every registered component, in registration order.
    pub fn component_ids(&self) -> Vec<ComponentId> {
        (1..=self.infos.len() as u32).map(ComponentId).collect()
    }

    /// The components `e` has, in registration order (empty when it is dead).
    pub fn components_of(&self, e: Entity) -> Vec<ComponentId> {
        let mut out = Vec::new();
        for (i, c) in self.columns.iter().enumerate() {
            if c.has(e) {
                out.push(ComponentId(i as u32 + 1));
            }
        }
        out
    }

    fn col_index(&self, id: ComponentId) -> Option<usize> {
        (id.0 as usize).checked_sub(1).filter(|&i| i < self.columns.len())
    }

    fn column(&self, id: ComponentId) -> Result<&dyn Column, EcsError> {
        let i = self.col_index(id).ok_or(EcsError::UnknownComponent)?;
        Ok(&*self.columns[i])
    }

    // ---- Rust components ----

    fn typed<T: Component>(&self) -> Option<&Storage<T>> {
        let i = self.col_index(self.component_id::<T>()?)?;
        self.columns[i].as_any().downcast_ref::<TypedColumn<T>>().map(|c| &c.0)
    }

    fn typed_mut<T: Component>(&mut self) -> Option<&mut Storage<T>> {
        let i = self.col_index(self.component_id::<T>()?)?;
        self.columns[i].as_any_mut().downcast_mut::<TypedColumn<T>>().map(|c| &mut c.0)
    }

    /// Give `e` a component, replacing any it had of that type (the added tick stays, the changed tick moves).
    /// False when `e` is dead. Registers `T` first, panicking if its name is invalid or taken. Sends
    /// [`ComponentAdded`] when `e` did not have one.
    pub fn insert<T: Component>(&mut self, e: Entity, component: T) -> bool {
        let id = match self.register::<T>() {
            Ok(id) => id,
            Err(err) => panic!("cannot register component {}: {err}", T::name()),
        };
        if !self.alive(e) {
            return false;
        }
        let tick = self.tick;
        if let Some(s) = self.typed_mut::<T>() {
            if s.insert(e, component, tick).is_none() {
                self.events.added(e, id.0);
            }
        }
        true
    }

    /// Take a component away from `e` (sends [`ComponentRemoved`]).
    pub fn remove<T: Component>(&mut self, e: Entity) -> Option<T> {
        let id = self.component_id::<T>()?;
        let old = self.typed_mut::<T>()?.remove(e);
        if old.is_some() {
            self.events.removed(e, id.0);
        }
        old
    }

    /// `e`'s component of type `T`.
    pub fn get<T: Component>(&self, e: Entity) -> Option<&T> {
        let s = self.typed::<T>()?;
        Some(&s.rows[s.index_of(e)?])
    }

    /// `e`'s component of type `T`, marked changed when written through.
    pub fn get_mut<T: Component>(&mut self, e: Entity) -> Option<Mut<'_, T>> {
        let tick = self.tick;
        let s = self.typed_mut::<T>()?;
        let i = s.index_of(e)?;
        Some(Mut { value: &mut s.rows[i], changed: &mut s.changed[i], tick })
    }

    /// True when `e` has a `T`.
    pub fn has<T: Component>(&self, e: Entity) -> bool {
        self.get::<T>(e).is_some()
    }

    /// A typed query that may write (see [`QueryTerm`]): add filters, then iterate.
    pub fn query_mut<Q: QueryTerm>(&mut self) -> QueryMut<'_, Q> {
        QueryMut::new(self)
    }

    /// A typed query that only reads.
    pub fn query<Q: QueryTerm + ReadOnly>(&self) -> QueryRef<'_, Q> {
        QueryRef::new(self)
    }

    // ---- components by id ----

    /// Give `e` component `id` with default values (Rust components use `Default`). Ok(false) when it had it.
    pub fn add_id(&mut self, e: Entity, id: ComponentId) -> Result<bool, EcsError> {
        let i = self.col_index(id).ok_or(EcsError::UnknownComponent)?;
        if !self.alive(e) {
            return Err(EcsError::DeadEntity);
        }
        let added = self.columns[i].add_default(e, self.tick);
        if added {
            self.events.added(e, id.0);
        }
        Ok(added)
    }

    /// Take component `id` from `e`. Ok(false) when it did not have it.
    pub fn remove_id(&mut self, e: Entity, id: ComponentId) -> Result<bool, EcsError> {
        let i = self.col_index(id).ok_or(EcsError::UnknownComponent)?;
        if !self.alive(e) {
            return Err(EcsError::DeadEntity);
        }
        let removed = self.columns[i].remove_entity(e);
        if removed {
            self.events.removed(e, id.0);
        }
        Ok(removed)
    }

    /// True when `e` has component `id`.
    pub fn has_id(&self, e: Entity, id: ComponentId) -> bool {
        self.column(id).is_ok_and(|c| c.has(e))
    }

    fn check(&self, e: Entity, id: ComponentId, field: usize) -> Result<(usize, &FieldKind), EcsError> {
        let i = self.col_index(id).ok_or(EcsError::UnknownComponent)?;
        let kind = &self.infos[i].fields().get(field).ok_or(EcsError::UnknownField)?.kind;
        if !self.alive(e) {
            return Err(EcsError::DeadEntity);
        }
        if !self.columns[i].has(e) {
            return Err(EcsError::Missing);
        }
        Ok((i, kind))
    }

    /// Field `field` of `e`'s component `id`.
    pub fn get_field(&self, e: Entity, id: ComponentId, field: usize) -> Result<Value, EcsError> {
        let (i, _) = self.check(e, id, field)?;
        self.columns[i].get_value(e, field).ok_or(EcsError::UnknownField)
    }

    /// Set field `field` of `e`'s component `id`, marking it changed.
    pub fn set_field(&mut self, e: Entity, id: ComponentId, field: usize, value: &Value) -> Result<(), EcsError> {
        let (i, kind) = self.check(e, id, field)?;
        if !kind.fits(value) {
            return Err(EcsError::WrongKind);
        }
        let tick = self.tick;
        self.columns[i].set_value(e, field, value, tick)
    }

    fn blob(&self, e: Entity, id: ComponentId) -> Result<&BlobColumn, EcsError> {
        let col = self.column(id)?;
        if !self.alive(e) {
            return Err(EcsError::DeadEntity);
        }
        col.as_any().downcast_ref::<BlobColumn>().ok_or(EcsError::RustComponent)
    }

    /// The bytes of `e`'s runtime component `id` (text fields are not in them).
    pub fn bytes(&self, e: Entity, id: ComponentId) -> Result<&[u8], EcsError> {
        self.blob(e, id)?.bytes(e).ok_or(EcsError::Missing)
    }

    /// Replace the bytes of `e`'s runtime component `id`: exactly [`ComponentInfo::size`] bytes, bools 0 or 1 and
    /// enums naming an option (padding is stored as zeros). Marks it changed.
    pub fn set_bytes(&mut self, e: Entity, id: ComponentId, bytes: &[u8]) -> Result<(), EcsError> {
        self.blob(e, id)?;
        let tick = self.tick;
        let i = self.col_index(id).ok_or(EcsError::UnknownComponent)?;
        match self.columns[i].as_any_mut().downcast_mut::<BlobColumn>() {
            Some(col) => col.set_bytes(e, bytes, tick),
            None => Err(EcsError::RustComponent),
        }
    }

    /// The tick at which `e` got component `id`.
    pub fn added_tick(&self, e: Entity, id: ComponentId) -> Option<u64> {
        Some(self.column(id).ok()?.ticks(e)?.0)
    }

    /// The tick at which `e`'s component `id` last changed.
    pub fn changed_tick(&self, e: Entity, id: ComponentId) -> Option<u64> {
        Some(self.column(id).ok()?.ticks(e)?.1)
    }

    /// The entities matching `q`, in its deterministic order (see [`Query`]).
    pub fn query_entities(&self, q: &Query) -> Vec<Entity> {
        let mut required = Vec::new();
        let ids = q.with.iter().chain(q.changed.iter().map(|c| &c.0)).chain(q.added.iter().map(|c| &c.0));
        for &id in ids {
            match self.col_index(id) {
                Some(i) => required.push(i),
                None => return Vec::new(),
            }
        }
        let without: Vec<usize> = q.without.iter().filter_map(|&id| self.col_index(id)).collect();
        let changed: Vec<(usize, u64)> =
            q.changed.iter().filter_map(|&(id, t)| Some((self.col_index(id)?, t))).collect();
        let added: Vec<(usize, u64)> = q.added.iter().filter_map(|&(id, t)| Some((self.col_index(id)?, t))).collect();
        let pass = |e: Entity| {
            required.iter().all(|&i| self.columns[i].has(e))
                && without.iter().all(|&i| !self.columns[i].has(e))
                && changed.iter().all(|&(i, t)| self.columns[i].ticks(e).is_some_and(|k| k.1 > t))
                && added.iter().all(|&(i, t)| self.columns[i].ticks(e).is_some_and(|k| k.0 > t))
        };
        match required.iter().copied().min_by_key(|&i| self.columns[i].dense().len()) {
            Some(d) => self.columns[d].dense().iter().copied().filter(|&e| pass(e)).collect(),
            None => self.entities().into_iter().filter(|&e| pass(e)).collect(),
        }
    }

    // ---- commands ----

    /// An empty command buffer for this world.
    pub fn commands(&self) -> Commands {
        Commands { entities: Arc::clone(&self.entities), ops: Vec::new(), spawns: 0 }
    }

    /// Apply and clear `commands`, in the order recorded. Fails, applying nothing, when they belong to another world.
    pub fn apply(&mut self, commands: &mut Commands) -> Result<(), EcsError> {
        if !Arc::ptr_eq(&self.entities, &commands.entities) {
            return Err(EcsError::OtherWorld);
        }
        commands.spawns = 0;
        for op in std::mem::take(&mut commands.ops) {
            op(self);
        }
        Ok(())
    }
}

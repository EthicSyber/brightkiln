//! Events: typed and runtime event kinds in queues kept two steps.

use super::{Component, ComponentInfo, EcsError, Entity, FieldDef, FieldKind, Value, World};
use std::any::{Any, TypeId};
use std::collections::BTreeMap;

/// An event kind's id in a [`World`] (from 1, in registration order). The built-in kinds come first:
/// [`Spawned`] 1, [`Destroyed`] 2, [`ComponentAdded`] 3, [`ComponentRemoved`] 4,
/// [`Contact`](super::Contact) 5 and [`AnimFinished`](super::AnimFinished) 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventKind(pub u32);

/// How far a reader got in the event stream: each read returns only the events sent since the last one. A new
/// cursor starts at the oldest event still held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventCursor {
    next: u64,
}

impl EventCursor {
    /// A cursor before every event.
    pub fn new() -> EventCursor {
        EventCursor::default()
    }

    /// A cursor before the event with sequence number `next` (for the C interface).
    pub(crate) fn at(next: u64) -> EventCursor {
        EventCursor { next }
    }

    /// The sequence number this cursor reads from next.
    pub(crate) fn next_seq(&self) -> u64 {
        self.next
    }
}

crate::bk_component! {
    /// Sent when an entity is made: by [`World::spawn`] at once, or for [`super::Commands::spawn`] when the
    /// commands are applied (even if the entity was destroyed in between).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Spawned {
        /// The new entity.
        pub entity: Entity,
    }
}

crate::bk_component! {
    /// Sent when an entity is destroyed, after a [`ComponentRemoved`] for each of its components.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Destroyed {
        /// The destroyed entity.
        pub entity: Entity,
    }
}

crate::bk_component! {
    /// Sent when an entity gets a component it did not have (replacing one sends nothing).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct ComponentAdded {
        /// The entity.
        pub entity: Entity,
        /// The [`super::ComponentId`] number.
        pub component: u32,
    }
}

crate::bk_component! {
    /// Sent when an entity loses a component, also when it is destroyed.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct ComponentRemoved {
        /// The entity.
        pub entity: Entity,
        /// The [`super::ComponentId`] number.
        pub component: u32,
    }
}

/// Events of the last two steps, each with its sequence number (increasing).
struct Buffers<R> {
    prev: Vec<(u64, R)>,
    cur: Vec<(u64, R)>,
}

impl<R> Default for Buffers<R> {
    fn default() -> Self {
        Buffers { prev: Vec::new(), cur: Vec::new() }
    }
}

impl<R> Buffers<R> {
    fn from(&self, seq: u64) -> impl Iterator<Item = &(u64, R)> {
        let a = self.prev.partition_point(|r| r.0 < seq);
        let b = self.cur.partition_point(|r| r.0 < seq);
        self.prev[a..].iter().chain(self.cur[b..].iter())
    }

    fn find(&self, seq: u64) -> Option<&R> {
        let list = if self.cur.first().is_some_and(|r| r.0 <= seq) { &self.cur } else { &self.prev };
        let i = list.binary_search_by_key(&seq, |r| r.0).ok()?;
        Some(&list[i].1)
    }

    fn rotate(&mut self) {
        self.prev = std::mem::take(&mut self.cur);
    }
}

trait Queue: Send {
    fn rotate(&mut self);
    fn seqs(&self, from: u64) -> Vec<u64>;
    /// None when the event is not held.
    fn field(&self, seq: u64, field: usize) -> Option<Option<Value>>;
    /// False when a value does not fit (nothing is sent then).
    fn push_values(&mut self, seq: u64, values: &[Value]) -> bool;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

struct TypedQueue<T>(Buffers<T>);

impl<T: Component> Queue for TypedQueue<T> {
    fn rotate(&mut self) {
        self.0.rotate();
    }
    fn seqs(&self, from: u64) -> Vec<u64> {
        self.0.from(from).map(|r| r.0).collect()
    }
    fn field(&self, seq: u64, field: usize) -> Option<Option<Value>> {
        Some(self.0.find(seq)?.get(field))
    }
    fn push_values(&mut self, seq: u64, values: &[Value]) -> bool {
        let mut t = T::default();
        for (i, v) in values.iter().enumerate() {
            if !t.set(i, v) {
                return false;
            }
        }
        self.0.cur.push((seq, t));
        true
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

struct DynQueue {
    kinds: Vec<FieldKind>,
    rows: Buffers<Vec<Value>>,
}

impl Queue for DynQueue {
    fn rotate(&mut self) {
        self.rows.rotate();
    }
    fn seqs(&self, from: u64) -> Vec<u64> {
        self.rows.from(from).map(|r| r.0).collect()
    }
    fn field(&self, seq: u64, field: usize) -> Option<Option<Value>> {
        Some(self.rows.find(seq)?.get(field).cloned())
    }
    fn push_values(&mut self, seq: u64, values: &[Value]) -> bool {
        if values.iter().zip(&self.kinds).any(|(v, k)| !k.fits(v)) {
            return false;
        }
        let row = self.kinds.iter().enumerate().map(|(i, k)| values.get(i).cloned().unwrap_or(k.default_value()));
        self.rows.cur.push((seq, row.collect()));
        true
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The event kinds of a world and their queues.
pub(crate) struct Events {
    infos: Vec<ComponentInfo>,
    queues: Vec<Box<dyn Queue>>,
    by_name: BTreeMap<String, EventKind>,
    by_type: BTreeMap<TypeId, EventKind>,
    seq: u64,
}

impl Events {
    /// With the built-in kinds registered.
    pub(crate) fn new() -> Events {
        let mut ev = Events {
            infos: Vec::new(),
            queues: Vec::new(),
            by_name: BTreeMap::new(),
            by_type: BTreeMap::new(),
            seq: 1,
        };
        ev.register::<Spawned>().expect("built-in event");
        ev.register::<Destroyed>().expect("built-in event");
        ev.register::<ComponentAdded>().expect("built-in event");
        ev.register::<ComponentRemoved>().expect("built-in event");
        ev.register::<super::builtins::Contact>().expect("built-in event");
        ev.register::<super::builtins::AnimFinished>().expect("built-in event");
        ev
    }

    fn push_kind(&mut self, info: ComponentInfo, q: Box<dyn Queue>, ty: Option<TypeId>) -> Result<EventKind, EcsError> {
        if self.by_name.contains_key(info.name()) {
            return Err(EcsError::NameTaken(info.name().to_string()));
        }
        let kind = EventKind(self.infos.len() as u32 + 1);
        self.by_name.insert(info.name().to_string(), kind);
        if let Some(ty) = ty {
            self.by_type.insert(ty, kind);
        }
        self.infos.push(info);
        self.queues.push(q);
        Ok(kind)
    }

    fn register<T: Component>(&mut self) -> Result<EventKind, EcsError> {
        if let Some(&k) = self.by_type.get(&TypeId::of::<T>()) {
            return Ok(k);
        }
        let info = ComponentInfo::build(T::name(), T::fields(), true)?;
        self.push_kind(info, Box::new(TypedQueue::<T>(Buffers::default())), Some(TypeId::of::<T>()))
    }

    fn index(&self, kind: EventKind) -> Option<usize> {
        (kind.0 as usize).checked_sub(1).filter(|&i| i < self.queues.len())
    }

    fn typed<T: Component>(&self) -> Option<&Buffers<T>> {
        let i = self.index(*self.by_type.get(&TypeId::of::<T>())?)?;
        self.queues[i].as_any().downcast_ref::<TypedQueue<T>>().map(|q| &q.0)
    }

    /// Send an event of a registered Rust kind; returns its sequence number.
    fn send<T: Component>(&mut self, kind: EventKind, event: T) -> u64 {
        let seq = self.seq;
        if let Some(q) = self.queues[kind.0 as usize - 1].as_any_mut().downcast_mut::<TypedQueue<T>>() {
            q.0.cur.push((seq, event));
            self.seq += 1;
        }
        seq
    }

    pub(crate) fn spawned(&mut self, entity: Entity) {
        self.send(EventKind(1), Spawned { entity });
    }

    pub(crate) fn destroyed(&mut self, entity: Entity) {
        self.send(EventKind(2), Destroyed { entity });
    }

    pub(crate) fn added(&mut self, entity: Entity, component: u32) {
        self.send(EventKind(3), ComponentAdded { entity, component });
    }

    pub(crate) fn removed(&mut self, entity: Entity, component: u32) {
        self.send(EventKind(4), ComponentRemoved { entity, component });
    }
}

impl World {
    /// Register a Rust event type (done for you by [`World::send_event`]); registering it again gives the same
    /// kind. Event types are made like components (with [`crate::bk_component!`]) but live in their own namespace.
    pub fn register_event<E: Component>(&mut self) -> Result<EventKind, EcsError> {
        self.events.register::<E>()
    }

    /// Register an event kind by name and fields (like [`World::register_dynamic`]).
    pub fn register_event_dynamic(&mut self, name: &str, fields: &[FieldDef]) -> Result<EventKind, EcsError> {
        let info = ComponentInfo::build(name, fields.to_vec(), false)?;
        let kinds = info.fields().iter().map(|f| f.kind.clone()).collect();
        self.events.push_kind(info, Box::new(DynQueue { kinds, rows: Buffers::default() }), None)
    }

    /// The kind of Rust event type `E`, if registered.
    pub fn event_kind<E: Component>(&self) -> Option<EventKind> {
        self.events.by_type.get(&TypeId::of::<E>()).copied()
    }

    /// The event kind with this name.
    pub fn event_kind_named(&self, name: &str) -> Option<EventKind> {
        self.events.by_name.get(name).copied()
    }

    /// An event kind's name and fields.
    pub fn event_info(&self, kind: EventKind) -> Option<&ComponentInfo> {
        self.events.infos.get(self.events.index(kind)?)
    }

    /// Every event kind, in registration order.
    pub fn event_kinds(&self) -> Vec<EventKind> {
        (1..=self.events.infos.len() as u32).map(EventKind).collect()
    }

    /// Send an event; returns its sequence number (increasing over all kinds). Registers `E` first, panicking if
    /// its name is invalid or taken.
    pub fn send_event<E: Component>(&mut self, event: E) -> u64 {
        match self.events.register::<E>() {
            Ok(kind) => self.events.send(kind, event),
            Err(err) => panic!("cannot register event {}: {err}", E::name()),
        }
    }

    /// Send an event of any kind from field values in order (missing trailing fields take their defaults).
    pub fn send_event_values(&mut self, kind: EventKind, values: &[Value]) -> Result<u64, EcsError> {
        let i = self.events.index(kind).ok_or(EcsError::UnknownEvent)?;
        if values.len() > self.events.infos[i].fields().len() {
            return Err(EcsError::UnknownField);
        }
        let seq = self.events.seq;
        if !self.events.queues[i].push_values(seq, values) {
            return Err(EcsError::WrongKind);
        }
        self.events.seq += 1;
        Ok(seq)
    }

    /// The events of Rust type `E` sent since `cursor` last read, oldest first; moves the cursor past them.
    ///
    /// ```
    /// use brightkiln::ecs::{EventCursor, Spawned, World};
    ///
    /// let mut world = World::new();
    /// let mut cursor = EventCursor::new();
    /// let a = world.spawn();
    /// let got: Vec<_> = world.read_events::<Spawned>(&mut cursor).iter().map(|s| s.entity).collect();
    /// assert_eq!(got, [a]);
    /// assert!(world.read_events::<Spawned>(&mut cursor).is_empty());
    /// ```
    pub fn read_events<E: Component>(&self, cursor: &mut EventCursor) -> Vec<&E> {
        let from = cursor.next;
        cursor.next = self.events.seq;
        match self.events.typed::<E>() {
            Some(b) => b.from(from).map(|r| &r.1).collect(),
            None => Vec::new(),
        }
    }

    /// The sequence numbers of events of `kind` sent since `cursor` last read; moves the cursor past them. Read
    /// their fields with [`World::event_field`].
    pub fn read_event_seqs(&self, kind: EventKind, cursor: &mut EventCursor) -> Result<Vec<u64>, EcsError> {
        let i = self.events.index(kind).ok_or(EcsError::UnknownEvent)?;
        let from = cursor.next;
        cursor.next = self.events.seq;
        Ok(self.events.queues[i].seqs(from))
    }

    /// Field `field` of the event of `kind` with sequence number `seq`; [`EcsError::Missing`] when that event is
    /// no longer (or never was) held.
    pub fn event_field(&self, kind: EventKind, seq: u64, field: usize) -> Result<Value, EcsError> {
        let i = self.events.index(kind).ok_or(EcsError::UnknownEvent)?;
        if field >= self.events.infos[i].fields().len() {
            return Err(EcsError::UnknownField);
        }
        self.events.queues[i].field(seq, field).ok_or(EcsError::Missing)?.ok_or(EcsError::UnknownField)
    }

    /// Start a new step for events: those of the step before last are dropped, so each event is held for the step
    /// it was sent in and the next. [`super::Schedule::run`] calls this first; call it once per step otherwise.
    pub fn update_events(&mut self) {
        for q in &mut self.events.queues {
            q.rotate();
        }
    }
}

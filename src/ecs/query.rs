//! Queries: dynamic ones by component id, and typed ones over Rust components.

use super::storage::{Column, Storage, TypedColumn};
use super::{Component, ComponentId, Entity, World};
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

/// A query by component id: entities that have every `with` component and no `without` one, and whose `changed`
/// (or `added`) components were changed (or added) after the given tick. A `changed` or `added` component is also
/// required. Ids no component has match nothing in `with`, `changed` and `added`, and are ignored in `without`.
///
/// [`World::query_entities`] gives the matching entities in a deterministic order: the dense order of the
/// smallest required component (the first one on a tie), or by entity index when nothing is required.
///
/// ```
/// use brightkiln::ecs::{FieldDef, FieldKind, Query, World};
///
/// let mut world = World::new();
/// let pos = world.register_dynamic("Pos", &[FieldDef::new("x", FieldKind::F32)]).unwrap();
/// let frozen = world.register_dynamic("Frozen", &[]).unwrap();
/// let a = world.spawn();
/// let b = world.spawn();
/// world.add_id(a, pos).unwrap();
/// world.add_id(b, pos).unwrap();
/// world.add_id(b, frozen).unwrap();
/// assert_eq!(world.query_entities(&Query::new().with(pos).without(frozen)), [a]);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// Components every listed entity has.
    pub with: Vec<ComponentId>,
    /// Components no listed entity has.
    pub without: Vec<ComponentId>,
    /// (component, tick): changed after the tick.
    pub changed: Vec<(ComponentId, u64)>,
    /// (component, tick): added after the tick.
    pub added: Vec<(ComponentId, u64)>,
}

impl Query {
    /// A query matching every entity.
    pub fn new() -> Query {
        Query::default()
    }

    /// Require a component.
    pub fn with(mut self, id: ComponentId) -> Query {
        self.with.push(id);
        self
    }

    /// Exclude entities having a component.
    pub fn without(mut self, id: ComponentId) -> Query {
        self.without.push(id);
        self
    }

    /// Require a component changed after `since` (see [`World::tick`]).
    pub fn changed(mut self, id: ComponentId, since: u64) -> Query {
        self.changed.push((id, since));
        self
    }

    /// Require a component added after `since`.
    pub fn added(mut self, id: ComponentId, since: u64) -> Query {
        self.added.push((id, since));
        self
    }
}

/// Mutable access to a component that marks it changed (at the world's current tick) when written through.
pub struct Mut<'a, T> {
    pub(crate) value: &'a mut T,
    pub(crate) changed: &'a mut u64,
    pub(crate) tick: u64,
}

impl<T> Deref for Mut<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value
    }
}

impl<T> DerefMut for Mut<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        *self.changed = self.tick;
        self.value
    }
}

/// One term of a typed query, or a tuple of up to 8 terms: `&T`, `&mut T` (given as [`Mut`]), `Option<&T>` and
/// `Option<&mut T>` for Rust components `T`. A query that names one component twice with `&mut` panics.
///
/// # Safety
///
/// Implemented by brightkiln for the terms above; not meant to be implemented elsewhere.
pub unsafe trait QueryTerm {
    /// What the term gives for one entity.
    type Item<'w>;
    #[doc(hidden)]
    type State: Copy;
    /// Push one id per leaf term (`None` for an unregistered type), the required ones and the accesses; false when
    /// a required type is unregistered.
    #[doc(hidden)]
    fn ids(
        world: &World,
        ids: &mut Vec<Option<ComponentId>>,
        required: &mut Vec<ComponentId>,
        access: &mut Vec<(ComponentId, bool)>,
    ) -> bool;
    /// # Safety
    /// `cols` points at the world's columns (from a `&mut World` when the term writes), `ids` gives what `ids` pushed.
    #[doc(hidden)]
    unsafe fn state(cols: *mut Box<dyn Column>, ids: &mut std::slice::Iter<'_, Option<ComponentId>>) -> Self::State;
    /// # Safety
    /// `e` matches the query and is fetched once.
    #[doc(hidden)]
    unsafe fn fetch<'w>(state: Self::State, e: Entity, tick: u64) -> Self::Item<'w>;
}

/// Marks query terms that only read, usable with [`World::query`].
///
/// # Safety
///
/// Implemented by brightkiln only.
pub unsafe trait ReadOnly: QueryTerm {}

fn leaf_id<T: Component>(
    world: &World,
    ids: &mut Vec<Option<ComponentId>>,
    access: &mut Vec<(ComponentId, bool)>,
    write: bool,
) -> Option<ComponentId> {
    let id = world.component_id::<T>();
    ids.push(id);
    if let Some(id) = id {
        access.push((id, write));
    }
    id
}

unsafe fn shared<T: Component>(cols: *mut Box<dyn Column>, id: ComponentId) -> *const Storage<T> {
    let col: &dyn Column = &**cols.add(id.0 as usize - 1);
    &col.as_any().downcast_ref::<TypedColumn<T>>().expect("column type").0
}

type MutState<T> = (*const Storage<T>, *mut T, *mut u64);

unsafe fn exclusive<T: Component>(cols: *mut Box<dyn Column>, id: ComponentId) -> MutState<T> {
    let col: &mut dyn Column = &mut **cols.add(id.0 as usize - 1);
    let s = &mut col.as_any_mut().downcast_mut::<TypedColumn<T>>().expect("column type").0;
    // The row and tick buffers first: the storage pointer is only read from afterwards.
    let rows = s.rows.as_mut_ptr();
    let changed = s.changed.as_mut_ptr();
    (s as *const Storage<T>, rows, changed)
}

unsafe fn fetch_mut<'w, T>(state: MutState<T>, e: Entity, tick: u64) -> Option<Mut<'w, T>> {
    let i = (*state.0).index_of(e)?;
    Some(Mut { value: &mut *state.1.add(i), changed: &mut *state.2.add(i), tick })
}

unsafe impl<T: Component> QueryTerm for &T {
    type Item<'w> = &'w T;
    type State = *const Storage<T>;
    fn ids(
        world: &World,
        ids: &mut Vec<Option<ComponentId>>,
        required: &mut Vec<ComponentId>,
        access: &mut Vec<(ComponentId, bool)>,
    ) -> bool {
        let id = leaf_id::<T>(world, ids, access, false);
        required.extend(id);
        id.is_some()
    }
    unsafe fn state(cols: *mut Box<dyn Column>, ids: &mut std::slice::Iter<'_, Option<ComponentId>>) -> Self::State {
        shared::<T>(cols, ids.next().copied().flatten().expect("registered"))
    }
    unsafe fn fetch<'w>(state: Self::State, e: Entity, _tick: u64) -> &'w T {
        let s = &*state;
        &*s.rows.as_ptr().add(s.index_of(e).expect("matched entity"))
    }
}

unsafe impl<T: Component> QueryTerm for &mut T {
    type Item<'w> = Mut<'w, T>;
    type State = MutState<T>;
    fn ids(
        world: &World,
        ids: &mut Vec<Option<ComponentId>>,
        required: &mut Vec<ComponentId>,
        access: &mut Vec<(ComponentId, bool)>,
    ) -> bool {
        let id = leaf_id::<T>(world, ids, access, true);
        required.extend(id);
        id.is_some()
    }
    unsafe fn state(cols: *mut Box<dyn Column>, ids: &mut std::slice::Iter<'_, Option<ComponentId>>) -> Self::State {
        exclusive::<T>(cols, ids.next().copied().flatten().expect("registered"))
    }
    unsafe fn fetch<'w>(state: Self::State, e: Entity, tick: u64) -> Mut<'w, T> {
        fetch_mut(state, e, tick).expect("matched entity")
    }
}

unsafe impl<T: Component> QueryTerm for Option<&T> {
    type Item<'w> = Option<&'w T>;
    type State = *const Storage<T>;
    fn ids(
        world: &World,
        ids: &mut Vec<Option<ComponentId>>,
        _required: &mut Vec<ComponentId>,
        access: &mut Vec<(ComponentId, bool)>,
    ) -> bool {
        leaf_id::<T>(world, ids, access, false);
        true
    }
    unsafe fn state(cols: *mut Box<dyn Column>, ids: &mut std::slice::Iter<'_, Option<ComponentId>>) -> Self::State {
        match ids.next().copied().flatten() {
            Some(id) => shared::<T>(cols, id),
            None => std::ptr::null(),
        }
    }
    unsafe fn fetch<'w>(state: Self::State, e: Entity, _tick: u64) -> Option<&'w T> {
        if state.is_null() {
            return None;
        }
        let s = &*state;
        Some(&*s.rows.as_ptr().add(s.index_of(e)?))
    }
}

unsafe impl<T: Component> QueryTerm for Option<&mut T> {
    type Item<'w> = Option<Mut<'w, T>>;
    type State = MutState<T>;
    fn ids(
        world: &World,
        ids: &mut Vec<Option<ComponentId>>,
        _required: &mut Vec<ComponentId>,
        access: &mut Vec<(ComponentId, bool)>,
    ) -> bool {
        leaf_id::<T>(world, ids, access, true);
        true
    }
    unsafe fn state(cols: *mut Box<dyn Column>, ids: &mut std::slice::Iter<'_, Option<ComponentId>>) -> Self::State {
        match ids.next().copied().flatten() {
            Some(id) => exclusive::<T>(cols, id),
            None => (std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut()),
        }
    }
    unsafe fn fetch<'w>(state: Self::State, e: Entity, tick: u64) -> Option<Mut<'w, T>> {
        if state.0.is_null() {
            return None;
        }
        fetch_mut(state, e, tick)
    }
}

unsafe impl<T: Component> ReadOnly for &T {}
unsafe impl<T: Component> ReadOnly for Option<&T> {}

macro_rules! tuple_term {
    ($($n:ident),+) => {
        unsafe impl<$($n: QueryTerm),+> QueryTerm for ($($n,)+) {
            type Item<'w> = ($($n::Item<'w>,)+);
            type State = ($($n::State,)+);
            fn ids(
                world: &World,
                ids: &mut Vec<Option<ComponentId>>,
                required: &mut Vec<ComponentId>,
                access: &mut Vec<(ComponentId, bool)>,
            ) -> bool {
                [$($n::ids(world, ids, required, access)),+].iter().all(|&ok| ok)
            }
            unsafe fn state(
                cols: *mut Box<dyn Column>,
                ids: &mut std::slice::Iter<'_, Option<ComponentId>>,
            ) -> Self::State {
                ($($n::state(cols, ids),)+)
            }
            #[allow(non_snake_case)]
            unsafe fn fetch<'w>(state: Self::State, e: Entity, tick: u64) -> Self::Item<'w> {
                let ($($n,)+) = state;
                ($($n::fetch($n, e, tick),)+)
            }
        }
        unsafe impl<$($n: ReadOnly),+> ReadOnly for ($($n,)+) {}
    };
}
tuple_term!(A);
tuple_term!(A, B);
tuple_term!(A, B, C);
tuple_term!(A, B, C, D);
tuple_term!(A, B, C, D, E);
tuple_term!(A, B, C, D, E, F);
tuple_term!(A, B, C, D, E, F, G);
tuple_term!(A, B, C, D, E, F, G, H);

/// Filters shared by [`QueryMut`] and [`QueryRef`].
#[derive(Default)]
struct Filters {
    query: Query,
    none: bool,
}

impl Filters {
    fn with<T: Component>(&mut self, world: &World) {
        match world.component_id::<T>() {
            Some(id) => self.query.with.push(id),
            None => self.none = true,
        }
    }
    fn without<T: Component>(&mut self, world: &World) {
        if let Some(id) = world.component_id::<T>() {
            self.query.without.push(id);
        }
    }
    fn changed<T: Component>(&mut self, world: &World, since: u64, added: bool) {
        match world.component_id::<T>() {
            Some(id) if added => self.query.added.push((id, since)),
            Some(id) => self.query.changed.push((id, since)),
            None => self.none = true,
        }
    }

    /// The matching entities and the ids for the terms' states.
    fn resolve<Q: QueryTerm>(mut self, world: &World) -> (Vec<Entity>, Vec<Option<ComponentId>>) {
        let mut ids = Vec::new();
        let mut access = Vec::new();
        let ok = Q::ids(world, &mut ids, &mut self.query.with, &mut access);
        for (i, &(id, write)) in access.iter().enumerate() {
            if access[..i].iter().any(|&(other, w)| other == id && (w || write)) {
                let name = world.component_info(id).map_or("?", |c| c.name());
                panic!("query names component {name} twice, once with &mut");
            }
        }
        let list = if ok && !self.none { world.query_entities(&self.query) } else { Vec::new() };
        (list, ids)
    }
}

macro_rules! filter_methods {
    () => {
        /// Also require a component.
        pub fn with<T: Component>(mut self) -> Self {
            self.filters.with::<T>(&*self.world);
            self
        }

        /// Leave out entities having a component.
        pub fn without<T: Component>(mut self) -> Self {
            self.filters.without::<T>(&*self.world);
            self
        }

        /// Only entities whose `T` changed after tick `since` (see [`World::tick`]).
        pub fn changed<T: Component>(mut self, since: u64) -> Self {
            self.filters.changed::<T>(&*self.world, since, false);
            self
        }

        /// Only entities whose `T` was added after tick `since`.
        pub fn added<T: Component>(mut self, since: u64) -> Self {
            self.filters.changed::<T>(&*self.world, since, true);
            self
        }
    };
}

/// A typed query that may write, from [`World::query_mut`]: add filters, then iterate.
pub struct QueryMut<'w, Q: QueryTerm> {
    world: &'w mut World,
    filters: Filters,
    _q: PhantomData<fn() -> Q>,
}

impl<'w, Q: QueryTerm> QueryMut<'w, Q> {
    pub(crate) fn new(world: &'w mut World) -> Self {
        QueryMut { world, filters: Filters::default(), _q: PhantomData }
    }

    filter_methods!();

    /// The matching entities with their items, in the order of [`Query`].
    pub fn iter(self) -> QueryIter<'w, Q> {
        let (list, ids) = self.filters.resolve::<Q>(self.world);
        let tick = self.world.tick;
        let state = if list.is_empty() {
            None
        } else {
            let cols = self.world.columns.as_mut_ptr();
            // SAFETY: the columns come from `&mut World`, held for 'w; ids follow the terms' order.
            Some(unsafe { Q::state(cols, &mut ids.iter()) })
        };
        QueryIter { list: list.into_iter(), state, tick, _w: PhantomData }
    }
}

impl<'w, Q: QueryTerm> IntoIterator for QueryMut<'w, Q> {
    type Item = (Entity, Q::Item<'w>);
    type IntoIter = QueryIter<'w, Q>;
    fn into_iter(self) -> QueryIter<'w, Q> {
        self.iter()
    }
}

/// A typed query that only reads, from [`World::query`].
pub struct QueryRef<'w, Q: QueryTerm + ReadOnly> {
    world: &'w World,
    filters: Filters,
    _q: PhantomData<fn() -> Q>,
}

impl<'w, Q: QueryTerm + ReadOnly> QueryRef<'w, Q> {
    pub(crate) fn new(world: &'w World) -> Self {
        QueryRef { world, filters: Filters::default(), _q: PhantomData }
    }

    filter_methods!();

    /// The matching entities with their items, in the order of [`Query`].
    pub fn iter(self) -> QueryIter<'w, Q> {
        let (list, ids) = self.filters.resolve::<Q>(self.world);
        let state = if list.is_empty() {
            None
        } else {
            let cols = self.world.columns.as_ptr() as *mut Box<dyn Column>;
            // SAFETY: read-only terms never write through `cols`.
            Some(unsafe { Q::state(cols, &mut ids.iter()) })
        };
        QueryIter { list: list.into_iter(), state, tick: self.world.tick, _w: PhantomData }
    }
}

impl<'w, Q: QueryTerm + ReadOnly> IntoIterator for QueryRef<'w, Q> {
    type Item = (Entity, Q::Item<'w>);
    type IntoIter = QueryIter<'w, Q>;
    fn into_iter(self) -> QueryIter<'w, Q> {
        self.iter()
    }
}

/// Iterates a typed query's entities and items. The entities were found when iteration began.
pub struct QueryIter<'w, Q: QueryTerm> {
    list: std::vec::IntoIter<Entity>,
    state: Option<Q::State>,
    tick: u64,
    _w: PhantomData<&'w mut World>,
}

impl<'w, Q: QueryTerm> Iterator for QueryIter<'w, Q> {
    type Item = (Entity, Q::Item<'w>);
    fn next(&mut self) -> Option<Self::Item> {
        let e = self.list.next()?;
        let state = self.state?;
        // SAFETY: each listed entity matches and comes once; the world stays borrowed for 'w.
        Some((e, unsafe { Q::fetch(state, e, self.tick) }))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.list.size_hint()
    }
}

impl<Q: QueryTerm> ExactSizeIterator for QueryIter<'_, Q> {}

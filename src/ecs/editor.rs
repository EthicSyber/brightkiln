//! Editor views of a world: an [`EntityInspector`] for one entity's components and an [`Outliner`] for the
//! hierarchy.

use super::builtins::Body;
use super::transform::{propagate_subtree, GlobalTransform2D, Name, Transform2D};
use super::{ComponentId, Entity, FieldKind, Value, World};
use crate::collide::Vec2;
use crate::ui::{PropValue, Property, PropertySource, RowSource, ViewRow};
use std::sync::{Arc, Mutex, MutexGuard};

fn lock(w: &Mutex<World>) -> MutexGuard<'_, World> {
    w.lock().unwrap_or_else(|p| p.into_inner())
}

/// The key of a component's group row in an [`EntityInspector`].
pub fn inspector_group_key(component: ComponentId) -> u64 {
    (component.0 as u64) << 32
}

/// The key of a field's row in an [`EntityInspector`] (`field` indexes the component's fields).
pub fn inspector_field_key(component: ComponentId, field: usize) -> u64 {
    ((component.0 as u64) << 32) | (((field as u64 + 1) & 0xff_ffff) << 8)
}

/// The label of an entity in editors: its [`Name`], else `#` and its [`Display`](std::fmt::Display) form (such
/// as `#3v1`).
pub fn entity_label(world: &World, e: Entity) -> String {
    match world.get::<Name>(e) {
        Some(n) => n.name.clone(),
        None => format!("#{e}"),
    }
}

/// A [`PropertySource`] showing one entity's components in a shared world: a group row per component (in id order,
/// named after it, key [`inspector_group_key`]) followed by a row per field (key [`inspector_field_key`]).
///
/// Editors by field kind: bool a checkbox, f32 a number, i32 and u32 a text input taking a whole number in range,
/// vec2 two numbers, color a colour, enum a choice, text a text input; entity fields, [`GlobalTransform2D`] and
/// [`Body`] are read-only. An edit advances the world's tick before writing (so syncs see it as a change), and an
/// edited [`Transform2D`] is propagated to the entity's subtree at once. A dead entity shows no rows.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::ecs::{inspector_field_key, EntityInspector, Transform2D, World};
/// use brightkiln::ui::{PropValue, Property, PropertySource};
/// use std::sync::{Arc, Mutex};
///
/// let mut world = World::new();
/// let e = world.spawn();
/// world.insert(e, Transform2D::at(Vec2::new(1.0, 2.0)));
/// let tid = world.component_id::<Transform2D>().unwrap();
/// let world = Arc::new(Mutex::new(world));
/// let mut insp = EntityInspector::new(world.clone(), e);
/// assert_eq!(insp.count(), 4); // the Transform2D group, pos, angle and scale
/// let mut row = Property::default();
/// insp.property(1, &mut row);
/// assert_eq!((row.name.as_str(), row.value.clone()), ("pos", PropValue::vector(&[1.0, 2.0])));
/// assert!(insp.set(inspector_field_key(tid, 1), &PropValue::number(90.0, 0.0, 360.0, 0.0)));
/// assert_eq!(world.lock().unwrap().get::<Transform2D>(e).unwrap().angle, 90.0);
/// ```
pub struct EntityInspector {
    world: Arc<Mutex<World>>,
    entity: Entity,
}

impl EntityInspector {
    /// An inspector of `entity` in `world`.
    pub fn new(world: Arc<Mutex<World>>, entity: Entity) -> EntityInspector {
        EntityInspector { world, entity }
    }

    /// The entity shown.
    pub fn entity(&self) -> Entity {
        self.entity
    }

    /// Show another entity (refresh the inspector widget afterwards).
    pub fn set_entity(&mut self, entity: Entity) {
        self.entity = entity;
    }

    /// The shared world.
    pub fn world(&self) -> &Arc<Mutex<World>> {
        &self.world
    }
}

fn read_only(world: &World, id: ComponentId) -> bool {
    Some(id) == world.component_id::<GlobalTransform2D>() || Some(id) == world.component_id::<Body>()
}

fn prop_value(kind: &FieldKind, value: &Value) -> PropValue {
    let inf = f32::INFINITY;
    match (kind, value) {
        (_, Value::Bool(b)) => PropValue::Bool(*b),
        (_, Value::I32(v)) => PropValue::Text(v.to_string()),
        (_, Value::U32(v)) => PropValue::Text(v.to_string()),
        (_, Value::F32(v)) => PropValue::number(*v, -inf, inf, 0.0),
        (_, Value::Vec2(v)) => PropValue::vector(&[v.x, v.y]),
        (_, Value::Color(c)) => PropValue::Color(*c),
        (_, Value::Entity(e)) => PropValue::Text(if e.is_none() { "none".to_string() } else { format!("#{e}") }),
        (FieldKind::Enum(opts), Value::Enum(i)) => PropValue::Choice { index: *i as usize, options: opts.clone() },
        (_, Value::Enum(i)) => PropValue::Text(i.to_string()),
        (_, Value::Text(t)) => PropValue::Text(t.clone()),
    }
}

fn field_value(kind: &FieldKind, value: &PropValue) -> Option<Value> {
    Some(match (kind, value) {
        (FieldKind::Bool, PropValue::Bool(b)) => Value::Bool(*b),
        (FieldKind::I32, PropValue::Text(t)) => Value::I32(t.trim().parse().ok()?),
        (FieldKind::U32, PropValue::Text(t)) => Value::U32(t.trim().parse().ok()?),
        (FieldKind::F32, PropValue::Number { value, .. }) if value.is_finite() => Value::F32(*value),
        (FieldKind::Vec2, PropValue::Vector { values, .. }) if values[0].is_finite() && values[1].is_finite() => {
            Value::Vec2(Vec2::new(values[0], values[1]))
        }
        (FieldKind::Color, PropValue::Color(c)) => Value::Color(*c),
        (FieldKind::Enum(opts), PropValue::Choice { index, .. }) if *index < opts.len() => Value::Enum(*index as u32),
        (FieldKind::Text, PropValue::Text(t)) => Value::Text(t.clone()),
        _ => return None,
    })
}

/// How many rows an [`EntityInspector`] of `e` shows: a group per component plus one per field (0 for an entity
/// that is not alive).
///
/// ```
/// use brightkiln::ecs::{inspector_count, Transform2D, World};
/// let mut world = World::new();
/// let e = world.spawn();
/// assert_eq!(inspector_count(&world, e), 0);
/// world.insert(e, Transform2D::default());
/// assert_eq!(inspector_count(&world, e), 1 + world.component_info(world.component_id::<Transform2D>().unwrap()).unwrap().fields().len());
/// ```
pub fn inspector_count(w: &World, e: Entity) -> usize {
    w.components_of(e).into_iter().map(|id| 1 + w.component_info(id).map_or(0, |i| i.fields().len())).sum()
}

/// Inspector row `index` of `e`.
pub(crate) fn inspector_property(w: &World, e: Entity, index: usize, out: &mut Property) {
    let mut i = index;
    for id in w.components_of(e) {
        let Some(info) = w.component_info(id) else { continue };
        let fields = info.fields();
        if i == 0 {
            *out = Property::new(inspector_group_key(id), info.name(), PropValue::Group);
            return;
        }
        if i <= fields.len() {
            let f = &fields[i - 1];
            let value = w.get_field(e, id, i - 1).map_or(PropValue::Text(String::new()), |v| prop_value(&f.kind, &v));
            *out = Property::new(inspector_field_key(id, i - 1), &f.name, value);
            out.depth = 1;
            out.read_only = read_only(w, id) || f.kind == FieldKind::Entity;
            return;
        }
        i -= 1 + fields.len();
    }
    *out = Property::default();
}

/// Applies an inspector edit of `e`'s property `key`; false if refused.
pub(crate) fn inspector_set(w: &mut World, e: Entity, key: u64, value: &PropValue) -> bool {
    let id = ComponentId((key >> 32) as u32);
    let Some(field) = ((key >> 8) & 0xff_ffff).checked_sub(1).map(|f| f as usize) else { return false };
    if key & 0xff != 0 || !w.has_id(e, id) || read_only(w, id) {
        return false;
    }
    let Some(kind) = w.component_info(id).and_then(|i| i.fields().get(field)).map(|f| f.kind.clone()) else {
        return false;
    };
    let Some(v) = field_value(&kind, value) else { return false };
    w.advance_tick();
    if w.set_field(e, id, field, &v).is_err() {
        return false;
    }
    if Some(id) == w.component_id::<Transform2D>() {
        propagate_subtree(w, e);
    }
    true
}

impl PropertySource for EntityInspector {
    fn count(&self) -> usize {
        inspector_count(&lock(&self.world), self.entity)
    }

    fn property(&self, index: usize, out: &mut Property) {
        inspector_property(&lock(&self.world), self.entity, index, out);
    }

    fn set(&mut self, key: u64, value: &PropValue) -> bool {
        inspector_set(&mut lock(&self.world), self.entity, key, value)
    }
}

/// A [`RowSource`] over a shared world's hierarchy for a tree view: the roots at the top level, each entity's
/// children under it, in order. A row's key is the entity's bits ([`Entity::to_bits`]) and its one cell its
/// [`entity_label`].
///
/// ```
/// use brightkiln::ecs::{Name, Outliner, World};
/// use brightkiln::ui::{RowSource, ViewRow};
/// use std::sync::{Arc, Mutex};
///
/// let mut world = World::new();
/// let ship = world.spawn();
/// world.insert(ship, Name::new("Ship"));
/// let gun = world.spawn();
/// world.set_parent(gun, Some(ship), 0).unwrap();
/// let mut outliner = Outliner::new(Arc::new(Mutex::new(world)));
/// assert_eq!(outliner.count(None), 1);
/// let mut row = ViewRow::default();
/// outliner.row(None, 0, &mut row);
/// assert_eq!((row.key, row.cells[0].as_str(), row.has_children), (ship.to_bits(), "Ship", true));
/// outliner.row(Some(ship.to_bits()), 0, &mut row);
/// assert_eq!(row.cells[0], format!("#{gun}"));
/// assert_eq!(outliner.parent(gun.to_bits()), Some(ship.to_bits()));
/// ```
pub struct Outliner {
    world: Arc<Mutex<World>>,
}

impl Outliner {
    /// An outliner of `world`.
    pub fn new(world: Arc<Mutex<World>>) -> Outliner {
        Outliner { world }
    }

    /// The shared world.
    pub fn world(&self) -> &Arc<Mutex<World>> {
        &self.world
    }
}

/// The outliner rows under `parent` (the roots for `None`).
pub(crate) fn outliner_kids(w: &World, parent: Option<u64>) -> Vec<Entity> {
    match parent {
        None => w.roots(),
        Some(k) => w.children(Entity::from_bits(k)),
    }
}

pub(crate) fn outliner_count(w: &World, parent: Option<u64>) -> usize {
    match parent {
        None => w.roots().len(),
        Some(k) => w.child_count(Entity::from_bits(k)),
    }
}

/// Fills outliner row `e`.
pub(crate) fn outliner_fill(w: &World, e: Entity, row: &mut ViewRow) {
    row.key = e.to_bits();
    row.cells.clear();
    row.cells.push(entity_label(w, e));
    row.has_children = w.child_count(e) > 0;
}

pub(crate) fn outliner_parent(w: &World, key: u64) -> Option<u64> {
    w.parent(Entity::from_bits(key)).map(|p| p.to_bits())
}

pub(crate) fn outliner_find(w: &World, parent: Option<u64>, key: u64) -> Option<usize> {
    let e = Entity::from_bits(key);
    if !w.alive(e) || w.parent(e).map(|p| p.to_bits()) != parent {
        return None;
    }
    w.sibling_index(e)
}

impl RowSource for Outliner {
    fn count(&mut self, parent: Option<u64>) -> usize {
        outliner_count(&lock(&self.world), parent)
    }

    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        let w = lock(&self.world);
        if let Some(&e) = outliner_kids(&w, parent).get(index) {
            outliner_fill(&w, e, row);
        }
    }

    fn key(&mut self, parent: Option<u64>, index: usize) -> u64 {
        outliner_kids(&lock(&self.world), parent).get(index).map_or(index as u64, |e| e.to_bits())
    }

    fn parent(&mut self, key: u64) -> Option<u64> {
        outliner_parent(&lock(&self.world), key)
    }

    fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
        outliner_find(&lock(&self.world), parent, key)
    }
}

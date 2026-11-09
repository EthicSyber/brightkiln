//! Components as data documents: [`EntityMap`], [`World::component_to_data`] and
//! [`World::component_from_data`].

use std::collections::BTreeMap;

use super::layout::Value as FieldValue;
use super::{ComponentId, EcsError, Entity, FieldKind, World};
use crate::data::{self, DataError, MapOptions, Node, ToData};
use crate::Color;

/// Entities numbered for one document: entity references are written as these local numbers (from 1), like the
/// world text's `#n`, so a document does not depend on the entity ids of the world that wrote it.
///
/// Writing: [`EntityMap::insert`] every entity that may be referenced. Reading: [`EntityMap::bind`] each
/// document number to the entity made for it, then read the components.
#[derive(Clone, Debug, Default)]
pub struct EntityMap {
    local: BTreeMap<Entity, u32>,
    entity: BTreeMap<u32, Entity>,
}

impl EntityMap {
    /// An empty map.
    pub fn new() -> EntityMap {
        EntityMap::default()
    }

    /// The number of `e`, giving it the next free number (one past the highest) if it has none.
    pub fn insert(&mut self, e: Entity) -> u32 {
        if let Some(&n) = self.local.get(&e) {
            return n;
        }
        let next = self.entity.keys().next_back().map_or(Some(1), |&m| m.checked_add(1));
        let n = next.unwrap_or_else(|| (1..=u32::MAX).find(|n| !self.entity.contains_key(n)).unwrap_or(u32::MAX));
        self.local.insert(e, n);
        self.entity.insert(n, e);
        n
    }

    /// Gives `e` the number `n`. False (and no change) when `n` is 0 or either is already in the map.
    pub fn bind(&mut self, n: u32, e: Entity) -> bool {
        if n == 0 || self.entity.contains_key(&n) || self.local.contains_key(&e) {
            return false;
        }
        self.local.insert(e, n);
        self.entity.insert(n, e);
        true
    }

    /// The number of `e`, if it has one.
    pub fn local(&self, e: Entity) -> Option<u32> {
        self.local.get(&e).copied()
    }

    /// The entity numbered `n`, if any.
    pub fn entity(&self, n: u32) -> Option<Entity> {
        self.entity.get(&n).copied()
    }

    /// How many entities are numbered.
    pub fn len(&self) -> usize {
        self.entity.len()
    }

    /// Whether no entity is numbered.
    pub fn is_empty(&self) -> bool {
        self.entity.is_empty()
    }

    /// Every (number, entity), by number.
    pub fn entries(&self) -> Vec<(u32, Entity)> {
        self.entity.iter().map(|(&n, &e)| (n, e)).collect()
    }
}

impl World {
    /// Component `id` of `e` as a data object with an entry per field, in order: bools, ints (i32 and u32),
    /// floats (f32 written as its shortest decimal), vec2 as `[x, y]`, color as `"#rrggbbaa"`, enums by option
    /// name, text as a string, and entities as their number in `map` (null for no entity, a dead one, or one not
    /// in `map`). Works for runtime-registered and Rust components alike.
    ///
    /// ```
    /// use brightkiln::data::{self, MapOptions, WriteOptions};
    /// use brightkiln::ecs::{EntityMap, FieldDef, FieldKind, World};
    ///
    /// let mut w = World::new();
    /// let hp = w.register_dynamic("Health", &[
    ///     FieldDef::new("hp", FieldKind::I32),
    ///     FieldDef::new("mood", FieldKind::Enum(vec!["calm".into(), "angry".into()])),
    ///     FieldDef::new("target", FieldKind::Entity),
    /// ]).unwrap();
    /// let (a, b) = (w.spawn(), w.spawn());
    /// w.add_id(a, hp).unwrap();
    /// w.set_field(a, hp, 0, &brightkiln::ecs::Value::I32(40)).unwrap();
    /// w.set_field(a, hp, 2, &brightkiln::ecs::Value::Entity(b)).unwrap();
    ///
    /// let mut map = EntityMap::new();
    /// map.insert(a);
    /// map.insert(b);
    /// let v = w.component_to_data(a, hp, &map).unwrap();
    /// let json = data::to_json(&v, &WriteOptions::compact()).unwrap();
    /// assert_eq!(json, r#"{"hp":40,"mood":"calm","target":2}"#);
    ///
    /// // Into another world: number 2 is that world's entity d.
    /// let mut w2 = World::new();
    /// let hp2 = w2.register_dynamic("Health", w.component_info(hp).unwrap().fields()).unwrap();
    /// let (c, d) = (w2.spawn(), w2.spawn());
    /// let mut map2 = EntityMap::new();
    /// map2.bind(1, c);
    /// map2.bind(2, d);
    /// let doc = data::Document::parse_json(r#"{"hp": 55, "target": 2}"#).unwrap();
    /// let node = doc.node(doc.root()).unwrap();
    /// w2.component_from_data(c, hp2, node, &map2, &MapOptions::default()).unwrap();
    /// assert_eq!(w2.get_field(c, hp2, 0).unwrap(), brightkiln::ecs::Value::I32(55));
    /// assert_eq!(w2.get_field(c, hp2, 2).unwrap(), brightkiln::ecs::Value::Entity(d));
    ///
    /// let doc = data::Document::parse_json(r#"{"mood": "sleepy"}"#).unwrap();
    /// let err = w2.component_from_data(c, hp2, doc.node(doc.root()).unwrap(), &map2, &MapOptions::default());
    /// assert_eq!(err.unwrap_err().to_string(), r#"line 1, column 10: mood: "sleepy" is not one of: calm, angry"#);
    /// ```
    pub fn component_to_data(&self, e: Entity, id: ComponentId, map: &EntityMap) -> Result<data::Value, EcsError> {
        let info = self.component_info(id).ok_or(EcsError::UnknownComponent)?;
        if !self.alive(e) {
            return Err(EcsError::DeadEntity);
        }
        if !self.has_id(e, id) {
            return Err(EcsError::Missing);
        }
        let mut out = Vec::with_capacity(info.fields().len());
        for (f, def) in info.fields().iter().enumerate() {
            let v = match self.get_field(e, id, f)? {
                FieldValue::Bool(b) => b.to_data(),
                FieldValue::I32(i) => i.to_data(),
                FieldValue::U32(u) => u.to_data(),
                FieldValue::F32(x) => x.to_data(),
                FieldValue::Vec2(v) => v.to_data(),
                FieldValue::Color(c) => c.to_data(),
                FieldValue::Entity(t) => match map.local(t).filter(|_| self.alive(t)) {
                    Some(n) => data::Value::Int(n as i64),
                    None => data::Value::Null,
                },
                FieldValue::Enum(i) => match &def.kind {
                    FieldKind::Enum(options) => match options.get(i as usize) {
                        Some(o) => data::Value::String(o.clone()),
                        None => data::Value::Int(i as i64),
                    },
                    _ => data::Value::Int(i as i64),
                },
                FieldValue::Text(t) => data::Value::String(t),
            };
            out.push((def.name.clone(), v));
        }
        Ok(data::Value::Object(out))
    }

    /// Reads component `id` of `e` from `node`, an object (or an XML element, read in place like a struct) of
    /// fields by name, as [`World::component_to_data`] writes it. The component is added if `e` lacks it;
    /// fields missing from `node` keep their current values (a new component's defaults); unknown fields follow
    /// `opts`. Entity fields take null (no entity) or a number bound in `map`. Every field is read before any is
    /// set, so on an error nothing changes. Errors: `no component 42`, `the entity is not alive`,
    /// `hp: out of range for i32: 3000000000`, `mood: "x" is not one of: calm, angry`,
    /// `target: no entity 7 in this document`.
    pub fn component_from_data(
        &mut self,
        e: Entity,
        id: ComponentId,
        node: Node<'_>,
        map: &EntityMap,
        opts: &MapOptions,
    ) -> Result<(), DataError> {
        let info =
            self.component_info(id).ok_or_else(|| DataError::new(node.pos(), format!("no component {}", id.0)))?;
        let fields = info.fields().to_vec();
        if !self.alive(e) {
            return Err(DataError::new(node.pos(), "the entity is not alive"));
        }
        let mut sets = Vec::new();
        for (i, read, pos) in self.read_component_fields(id, node, opts)? {
            let v = match read {
                FieldRead::Value(v) => v,
                FieldRead::Entity(None) => FieldValue::Entity(Entity::default()),
                FieldRead::Entity(Some(n)) => match map.entity(n) {
                    Some(t) => FieldValue::Entity(t),
                    None => {
                        let k = fields[i].name.as_str();
                        return Err(DataError::new(pos, format!("no entity {n} in this document")).in_key(k));
                    }
                },
            };
            sets.push((i, v));
        }
        let fail = |err: EcsError| DataError::new(node.pos(), err.to_string());
        self.add_id(e, id).map_err(fail)?;
        for (i, v) in sets {
            self.set_field(e, id, i, &v).map_err(fail)?;
        }
        Ok(())
    }
}

/// A component field as read from data: a value, or an entity by its document number (`None`: no entity).
pub(crate) enum FieldRead {
    Value(FieldValue),
    Entity(Option<u32>),
}

impl World {
    /// The fields of component `id` given in `node` (an object, or an XML element read in place): (field index,
    /// value, where it was read), in field order. Fields not given are left out.
    pub(crate) fn read_component_fields(
        &self,
        id: ComponentId,
        node: Node<'_>,
        opts: &MapOptions,
    ) -> Result<Vec<(usize, FieldRead, data::Pos)>, DataError> {
        let info =
            self.component_info(id).ok_or_else(|| DataError::new(node.pos(), format!("no component {}", id.0)))?;
        let fields = info.fields();
        let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
        let obj = data::__macro::object(node, opts, &names)?;
        let mut out = Vec::new();
        for (i, def) in fields.iter().enumerate() {
            let k = def.name.as_str();
            let v = match &def.kind {
                FieldKind::Bool => data::__macro::field::<bool>(obj, k, opts)?.map(FieldValue::Bool),
                FieldKind::I32 => data::__macro::field::<i32>(obj, k, opts)?.map(FieldValue::I32),
                FieldKind::U32 => data::__macro::field::<u32>(obj, k, opts)?.map(FieldValue::U32),
                FieldKind::F32 => data::__macro::field::<f32>(obj, k, opts)?.map(FieldValue::F32),
                FieldKind::Vec2 => data::__macro::field::<crate::collide::Vec2>(obj, k, opts)?.map(FieldValue::Vec2),
                FieldKind::Color => data::__macro::field::<Color>(obj, k, opts)?.map(FieldValue::Color),
                FieldKind::Text => data::__macro::field::<String>(obj, k, opts)?.map(FieldValue::Text),
                FieldKind::Enum(options) => match data::__macro::field::<String>(obj, k, opts)? {
                    Some(s) => match options.iter().position(|o| *o == s) {
                        Some(p) => Some(FieldValue::Enum(p as u32)),
                        None => {
                            return Err(
                                data::__macro::not_one_of_at(data::__macro::field_pos(obj, k), &s, options).in_key(k)
                            )
                        }
                    },
                    None => None,
                },
                FieldKind::Entity => match data::__macro::field::<Option<u32>>(obj, k, opts)? {
                    None => None,
                    Some(n) => {
                        out.push((i, FieldRead::Entity(n), data::__macro::field_pos(obj, k)));
                        continue;
                    }
                },
            };
            if let Some(v) = v {
                out.push((i, FieldRead::Value(v), data::__macro::field_pos(obj, k)));
            }
        }
        Ok(out)
    }
}

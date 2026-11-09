//! The world as a data document: [`World::to_data`], [`World::to_element`], [`World::load_data`] and the
//! shortcuts [`World::to_json`], [`World::load_json`], [`World::save_data`] and [`World::load_data_file`].
//!
//! Both shapes are written from the same model as world text (prefabs, instances written as what differs from
//! their prefab, entity references as local numbers), and reading goes through the same loading, so the rules are
//! the same as for [`World::load_text`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::layout::Value as FieldValue;
use super::mapping::FieldRead;
use super::prefab::{parse_path, path_text, At, Comp, Loc, Slot, Spec};
use super::text::quote;
use super::{ComponentId, Entity, FieldKind, World, WorldTextError};
use crate::data::{self, DataError, Document, Format, Kind, MapOptions, Node, NodeId, Pos, ReadOptions, ToData};
use crate::data::{Value as DataValue, WriteOptions};

const FORMAT: &str = "brightkiln-world";
const VERSION: i64 = 1;
/// Element names an entity's components cannot be written under in XML (they are written in `<component>`).
const RESERVED: [&str; 4] = ["entity", "at", "remove", "component"];

const WORLD_KEYS: [&str; 4] = ["format", "version", "prefabs", "entities"];
const ENTITY_KEYS: [&str; 7] = ["id", "name", "prefab", "components", "remove", "at", "children"];
const PREFAB_KEYS: [&str; 6] = ["id", "prefab", "components", "remove", "at", "children"];
const AT_KEYS: [&str; 6] = ["id", "name", "components", "remove", "children", "removed"];

type Prefabs = Vec<(String, Spec, Loc)>;
type Removes = Vec<(ComponentId, Loc)>;

fn s(t: &str) -> DataValue {
    DataValue::String(t.to_string())
}

fn field_data(kind: &FieldKind, slot: &Slot) -> DataValue {
    match slot {
        Slot::Ref(Some(n)) => DataValue::Int(*n as i64),
        Slot::Ref(None) => DataValue::Null,
        Slot::Value(v) => match v {
            FieldValue::Bool(b) => b.to_data(),
            FieldValue::I32(i) => i.to_data(),
            FieldValue::U32(u) => u.to_data(),
            FieldValue::F32(x) => x.to_data(),
            FieldValue::Vec2(v) => v.to_data(),
            FieldValue::Color(c) => c.to_data(),
            FieldValue::Enum(i) => match kind {
                FieldKind::Enum(options) => options.get(*i as usize).map_or(DataValue::Int(*i as i64), |o| s(o)),
                _ => DataValue::Int(*i as i64),
            },
            FieldValue::Text(t) => s(t),
            FieldValue::Entity(_) => DataValue::Null,
        },
    }
}

// ------------------------------------------------------------------ writing

impl World {
    /// The prefab specs and root specs as written (localized), like world text.
    fn saved_specs(&self, flat: bool) -> (Vec<(String, Spec)>, Vec<Spec>) {
        let groups = if flat { BTreeMap::new() } else { self.groups_for_text() };
        let mut specs: Vec<Spec> = self.roots().into_iter().map(|r| self.live_spec(r, flat, &groups)).collect();
        let _ = self.localize(&mut specs, false);
        let prefabs =
            if flat { Vec::new() } else { self.prefabs.map.iter().map(|(k, p)| (k.clone(), p.spec.clone())).collect() };
        (prefabs, specs)
    }

    fn comp_name(&self, id: ComponentId) -> String {
        self.component_info(id).map_or_else(|| "?".to_string(), |i| i.name().to_string())
    }

    fn comp_object(&self, c: &Comp) -> Option<DataValue> {
        let info = self.component_info(c.id)?;
        let fields = c
            .fields
            .iter()
            .filter_map(|(f, slot, _)| info.fields().get(*f).map(|def| (def.name.clone(), field_data(&def.kind, slot))))
            .collect();
        Some(DataValue::Object(fields))
    }

    fn edits_value(&self, out: &mut Vec<(String, DataValue)>, comps: &[Comp], removes: &[(ComponentId, Loc)]) {
        let comps: Vec<(String, DataValue)> =
            comps.iter().filter_map(|c| Some((self.comp_name(c.id), self.comp_object(c)?))).collect();
        if !comps.is_empty() {
            out.push(("components".into(), DataValue::Object(comps)));
        }
        if !removes.is_empty() {
            out.push((
                "remove".into(),
                DataValue::Array(removes.iter().map(|(id, _)| s(&self.comp_name(*id))).collect()),
            ));
        }
    }

    fn spec_value(&self, sp: &Spec, prefab: bool) -> DataValue {
        let mut o = Vec::new();
        if let Some(n) = sp.id {
            o.push(("id".into(), DataValue::Int(n as i64)));
        }
        if let Some(n) = sp.name.as_deref().filter(|_| !prefab) {
            o.push(("name".into(), s(n)));
        }
        if let Some(f) = &sp.from {
            o.push(("prefab".into(), s(f)));
        }
        self.edits_value(&mut o, &sp.comps, &sp.removes);
        if !sp.ats.is_empty() {
            let ats = sp.ats.iter().map(|at| (path_text(&at.path), self.at_value(at))).collect();
            o.push(("at".into(), DataValue::Object(ats)));
        }
        if !sp.children.is_empty() {
            o.push((
                "children".into(),
                DataValue::Array(sp.children.iter().map(|c| self.spec_value(c, false)).collect()),
            ));
        }
        DataValue::Object(o)
    }

    fn at_value(&self, at: &At) -> DataValue {
        if at.removed {
            return DataValue::Object(vec![("removed".into(), DataValue::Bool(true))]);
        }
        let mut o = Vec::new();
        if let Some(n) = at.id {
            o.push(("id".into(), DataValue::Int(n as i64)));
        }
        if let Some(r) = &at.rename {
            o.push(("name".into(), s(r)));
        }
        self.edits_value(&mut o, &at.comps, &at.removes);
        if !at.children.is_empty() {
            o.push((
                "children".into(),
                DataValue::Array(at.children.iter().map(|c| self.spec_value(c, false)).collect()),
            ));
        }
        DataValue::Object(o)
    }

    fn world_value(&self, flat: bool) -> DataValue {
        let (prefabs, specs) = self.saved_specs(flat);
        let mut o = vec![("format".to_string(), s(FORMAT)), ("version".to_string(), DataValue::Int(VERSION))];
        if !prefabs.is_empty() {
            let p = prefabs.iter().map(|(name, sp)| (name.clone(), self.spec_value(sp, true))).collect();
            o.push(("prefabs".into(), DataValue::Object(p)));
        }
        o.push(("entities".into(), DataValue::Array(specs.iter().map(|sp| self.spec_value(sp, false)).collect())));
        DataValue::Object(o)
    }

    /// The world as a data document (for JSON and the binary form), which [`World::load_data`] reads back:
    ///
    /// ```text
    /// {"format": "brightkiln-world", "version": 1,
    ///  "prefabs": {"Ship": {"id": 1, "components": {"Stats": {"hp": 10, "target": 1}}, "children": [...]}},
    ///  "entities": [{"id": 2, "name": "Player", "prefab": "Ship",
    ///                "components": {"Transform2D": {"angle": 90.0}},
    ///                "remove": ["Sprite"],
    ///                "at": {"Gun": {"name": "Big gun", "components": {...}}, "Light": {"removed": true}},
    ///                "children": [{}]}]}
    /// ```
    ///
    /// It holds what [`World::to_text`] holds, in the same order: `"prefabs"` (only when the world has prefabs),
    /// by name, each written like an entity without a name (`"prefab"` names the prefab it is made from), then
    /// the root `"entities"`. An entity's keys are written only when they have something: `"id"` (when a field
    /// refers to it; local to each prefab), `"name"`, `"prefab"` (an instance, written as what differs from its
    /// prefab), `"components"` by name (an instance's give only changed fields), `"remove"` (prefab components
    /// it no longer has; `"Name"` for a removed name), `"at"` (changed prefab children by path, as in world text;
    /// `{"removed": true}` for a removed one) and `"children"`. Field values are written as by
    /// [`World::component_to_data`]: entities as their `"id"` number, or null.
    ///
    /// ```
    /// use brightkiln::collide::Vec2;
    /// use brightkiln::data::WriteOptions;
    /// use brightkiln::ecs::{Name, Transform2D, World};
    ///
    /// let mut world = World::new();
    /// let ship = world.spawn();
    /// world.insert(ship, Name::new("Ship"));
    /// world.insert(ship, Transform2D::at(Vec2::new(10.0, 20.5)));
    /// let json = world.to_json(&WriteOptions::compact()).unwrap();
    /// assert_eq!(
    ///     json,
    ///     r#"{"format":"brightkiln-world","version":1,"entities":[{"name":"Ship","components":{"Transform2D":{"pos":[10.0,20.5],"angle":0.0,"scale":[1.0,1.0]}}}]}"#
    /// );
    ///
    /// let mut copy = World::new();
    /// copy.load_json(&json).unwrap();
    /// assert_eq!(copy.to_text(), world.to_text());
    /// ```
    pub fn to_data(&self) -> Document {
        Document::from_value(&self.world_value(false)).expect("a world document holds no bignums")
    }

    /// [`World::to_data`] with every instance written in full and no prefabs.
    pub fn to_data_flat(&self) -> Document {
        Document::from_value(&self.world_value(true)).expect("a world document holds no bignums")
    }

    fn comp_element(&self, c: &Comp) -> Option<DataValue> {
        let info = self.component_info(c.id)?;
        let mut fields = Vec::new();
        for (f, slot, _) in &c.fields {
            let Some(def) = info.fields().get(*f) else { continue };
            let v = match (slot, field_data(&def.kind, slot)) {
                (Slot::Ref(None), _) => s(""),
                (Slot::Value(FieldValue::Vec2(_)), DataValue::Array(mut xy)) if xy.len() == 2 => {
                    let y = xy.pop().unwrap_or(DataValue::Null);
                    let x = xy.pop().unwrap_or(DataValue::Null);
                    DataValue::Object(vec![("x".into(), x), ("y".into(), y)])
                }
                (_, v) => v,
            };
            fields.push((def.name.clone(), v));
        }
        let el = data::to_element(info.name(), &DataValue::Object(fields)).ok()?;
        if RESERVED.contains(&info.name()) {
            return Some(DataValue::Element {
                name: "component".into(),
                attrs: vec![("name".into(), info.name().into())],
                children: vec![el],
            });
        }
        Some(el)
    }

    fn edits_elements(&self, out: &mut Vec<DataValue>, comps: &[Comp], removes: &[(ComponentId, Loc)]) {
        out.extend(comps.iter().filter_map(|c| self.comp_element(c)));
        for (id, _) in removes {
            out.push(DataValue::Element {
                name: "remove".into(),
                attrs: vec![("component".into(), self.comp_name(*id))],
                children: Vec::new(),
            });
        }
    }

    fn spec_element(&self, sp: &Spec, title: Option<&str>) -> DataValue {
        let mut attrs = Vec::new();
        if let Some(t) = title {
            attrs.push(("name".to_string(), t.to_string()));
        }
        if let Some(n) = sp.id {
            attrs.push(("id".into(), n.to_string()));
        }
        if let Some(n) = sp.name.as_deref().filter(|_| title.is_none()) {
            attrs.push(("name".into(), n.to_string()));
        }
        if let Some(f) = &sp.from {
            attrs.push(("prefab".into(), f.clone()));
        }
        let mut children = Vec::new();
        self.edits_elements(&mut children, &sp.comps, &sp.removes);
        for at in &sp.ats {
            let mut a = vec![("path".to_string(), path_text(&at.path))];
            let mut kids = Vec::new();
            if at.removed {
                a.push(("removed".into(), "true".into()));
            } else {
                if let Some(n) = at.id {
                    a.push(("id".into(), n.to_string()));
                }
                if let Some(r) = &at.rename {
                    a.push(("name".into(), r.clone()));
                }
                self.edits_elements(&mut kids, &at.comps, &at.removes);
                kids.extend(at.children.iter().map(|c| self.spec_element(c, None)));
            }
            children.push(DataValue::Element { name: "at".into(), attrs: a, children: kids });
        }
        children.extend(sp.children.iter().map(|c| self.spec_element(c, None)));
        let name = if title.is_some() { "prefab" } else { "entity" };
        DataValue::Element { name: name.into(), attrs, children }
    }

    fn world_element(&self, flat: bool) -> Result<Document, DataError> {
        let (prefabs, specs) = self.saved_specs(flat);
        let mut children: Vec<DataValue> = prefabs.iter().map(|(name, sp)| self.spec_element(sp, Some(name))).collect();
        children.extend(specs.iter().map(|sp| self.spec_element(sp, None)));
        let attrs = vec![("format".to_string(), FORMAT.to_string()), ("version".to_string(), VERSION.to_string())];
        Document::from_value(&DataValue::Element { name: "world".into(), attrs, children })
    }

    /// The world as an XML element tree, which [`World::load_data`] reads back. It holds what
    /// [`World::to_data`] holds, as elements:
    ///
    /// ```text
    /// <world format="brightkiln-world" version="1">
    ///   <prefab name="Ship" id="1">
    ///     <Stats hp="10" target="1"/>
    ///     <entity name="Gun"><Stats hp="3" target="1"/></entity>
    ///   </prefab>
    ///   <entity id="2" name="Player" prefab="Ship">
    ///     <Transform2D angle="90"/>
    ///     <remove component="Sprite"/>
    ///     <at path="Gun" name="Big gun"><Stats hp="5"/></at>
    ///     <at path="Light" removed="true"/>
    ///     <entity/>
    ///   </entity>
    /// </world>
    /// ```
    ///
    /// Components are elements named after them, their fields attributes (a vec2 is a child element with `x` and
    /// `y` attributes; an entity field holding no entity is `""`); a component named `entity`, `at`, `remove` or
    /// `component` is written inside `<component name="...">`. Fails only when a text field holds a character
    /// XML cannot (such as a control character).
    pub fn to_element(&self) -> Result<Document, DataError> {
        self.world_element(false)
    }

    /// [`World::to_element`] with every instance written in full and no prefabs.
    pub fn to_element_flat(&self) -> Result<Document, DataError> {
        self.world_element(true)
    }

    /// [`World::to_data`] as JSON.
    pub fn to_json(&self, opts: &WriteOptions) -> Result<String, DataError> {
        let d = self.to_data();
        d.to_json(d.root(), opts)
    }

    /// Writes the world to a file in `format`: JSON and the binary form from [`World::to_data`], XML from
    /// [`World::to_element`]. CSV cannot hold a world (`a world cannot be written as CSV`).
    pub fn save_data(&self, path: impl AsRef<Path>, format: Format, opts: &WriteOptions) -> Result<(), DataError> {
        match format {
            Format::Json => self.to_data().save_json(path, opts),
            Format::Binary => self.to_data().save_binary(path, opts),
            Format::Xml => self.to_element()?.save_xml(path, opts),
            Format::Csv => Err(DataError::plain("a world cannot be written as CSV")),
        }
    }

    // -------------------------------------------------------------- reading

    /// Adds the entities in a world document (from [`World::to_data`] or [`World::to_element`]) at `node` as new
    /// roots after the existing ones, defines its prefabs, and returns the new roots, as [`World::load_text`]
    /// does with text. `node` may be the world object, the `<world>` element, or a document array holding it (as
    /// [`Document::read_xml`] gives).
    ///
    /// The world's own keys (and in XML its element and attribute names) are always checked: an unknown one is an
    /// error. Component fields follow `opts` (unknown ones are ignored with [`MapOptions::default`] and errors with
    /// [`MapOptions::strict`]); values are read as by [`World::component_from_data`]. Errors carry the line,
    /// column and path of the place (`line 4, column 41: entities[0].components.Stats.hp: expected an integer,
    /// found a string`), and on an error nothing changes.
    ///
    /// ```
    /// use brightkiln::data::{Document, MapOptions};
    /// use brightkiln::ecs::World;
    ///
    /// let mut world = World::new();
    /// let doc = Document::parse_json(r#"{"format": "brightkiln-world", "version": 1,
    ///     "entities": [{"name": "Box", "components": {"Transform2D": {"pos": [1, 2], "angle": "up"}}}]}"#).unwrap();
    /// let err = world.load_data(&doc, doc.root(), &MapOptions::default()).unwrap_err();
    /// assert_eq!(
    ///     err.to_string(),
    ///     "line 2, column 89: entities[0].components.Transform2D.angle: expected a number, found a string"
    /// );
    /// assert!(world.roots().is_empty());
    /// ```
    pub fn load_data(&mut self, doc: &Document, node: NodeId, opts: &MapOptions) -> Result<Vec<Entity>, DataError> {
        let n = doc.node(node).ok_or_else(|| DataError::plain(format!("no node {} in this document", node.get())))?;
        let n = match n.kind() {
            Kind::Array => {
                let mut els = n.items().filter(|c| c.kind() == Kind::Element);
                match (els.next(), els.next()) {
                    (Some(e), None) => e,
                    _ => return Err(data::expected(n, "a world object or a <world> element")),
                }
            }
            _ => n,
        };
        let mut rd = Reader { world: self, opts: *opts, locs: Vec::new() };
        let (prefabs, roots) = match n.kind() {
            Kind::Object => rd.object_world(n)?,
            Kind::Element => rd.xml_world(n)?,
            _ => return Err(data::expected(n, "a world object or a <world> element")),
        };
        let locs = rd.locs;
        self.load_specs(prefabs, roots).map_err(|e| text_error(&locs, e))
    }

    /// Reads a world from JSON (see [`World::load_data`]), with [`MapOptions::strict`]: an unknown field is an
    /// error too.
    pub fn load_json(&mut self, text: &str) -> Result<Vec<Entity>, DataError> {
        let d = Document::parse_json(text)?;
        self.load_data(&d, d.root(), &MapOptions::strict())
    }

    /// Reads a world from a file in `format` (see [`World::load_data`]), with [`MapOptions::strict`].
    pub fn load_data_file(
        &mut self,
        path: impl AsRef<Path>,
        format: Format,
        opts: &ReadOptions,
    ) -> Result<Vec<Entity>, DataError> {
        let d = match format {
            Format::Json => Document::load_json(path, opts)?,
            Format::Xml => Document::load_xml(path, opts)?,
            Format::Binary => Document::load_binary(path, opts)?,
            Format::Csv => return Err(DataError::plain("a world cannot be read from CSV")),
        };
        self.load_data(&d, d.root(), &MapOptions::strict())
    }
}

/// A `WorldTextError` from loading specs read from data, with its place and path back.
fn text_error(locs: &[(Pos, Vec<Step>)], e: WorldTextError) -> DataError {
    let mut msg = e.message;
    if let Some(n) = msg.strip_prefix('#').and_then(|r| r.strip_suffix(" is not defined")) {
        msg = format!("no entity {n} in this document");
    }
    match e.line.checked_sub(1).and_then(|i| locs.get(i)) {
        Some((pos, steps)) => wrap(DataError::new(*pos, msg), steps),
        None => DataError::plain(msg),
    }
}

#[derive(Clone, Debug)]
enum Step {
    Key(String),
    Index(usize),
}

fn wrap(mut e: DataError, steps: &[Step]) -> DataError {
    for st in steps.iter().rev() {
        e = match st {
            Step::Key(k) => e.in_key(k),
            Step::Index(i) => e.in_index(*i),
        };
    }
    e
}

fn key(steps: &[Step], k: &str) -> Vec<Step> {
    let mut v = steps.to_vec();
    v.push(Step::Key(k.to_string()));
    v
}

fn index(steps: &[Step], k: &str, i: usize) -> Vec<Step> {
    let mut v = key(steps, k);
    v.push(Step::Index(i));
    v
}

fn fail(pos: Pos, steps: &[Step], msg: impl Into<String>) -> DataError {
    wrap(DataError::new(pos, msg), steps)
}

/// Components and removals of one entity or `at`, checked as world text checks them.
#[derive(Default)]
struct Edits {
    comps: Vec<Comp>,
    removes: Removes,
    removed_at: Vec<(ComponentId, Pos, Vec<Step>)>,
}

struct Reader<'w> {
    world: &'w World,
    opts: MapOptions,
    /// Places of things loading can fail on: a `Loc` (k, 0) is entry k - 1.
    locs: Vec<(Pos, Vec<Step>)>,
}

impl Reader<'_> {
    fn loc(&mut self, pos: Pos, steps: &[Step]) -> Loc {
        self.locs.push((pos, steps.to_vec()));
        (self.locs.len(), 0)
    }

    fn component(&self, name: &str, pos: Pos, steps: &[Step]) -> Result<ComponentId, DataError> {
        self.world.component_named(name).ok_or_else(|| fail(pos, steps, format!("unknown component {name}")))
    }

    fn id(&self, text: Option<i64>, pos: Pos, steps: &[Step], ids: &mut BTreeSet<usize>) -> Result<usize, DataError> {
        let n = match text {
            Some(n) if (1..=u32::MAX as i64).contains(&n) => n as usize,
            _ => return Err(fail(pos, steps, "an id is a whole number from 1 to 4294967295")),
        };
        if !ids.insert(n) {
            return Err(fail(pos, steps, format!("id {n} is used twice")));
        }
        Ok(n)
    }

    fn comp(&mut self, id: ComponentId, node: Node<'_>, steps: &[Step], edits: &mut Edits) -> Result<(), DataError> {
        let name = self.world.comp_name(id);
        if edits.comps.iter().any(|c| c.id == id) {
            return Err(fail(node.pos(), steps, format!("component {name} is given twice")));
        }
        let reads = self.world.read_component_fields(id, node, &self.opts).map_err(|e| wrap(e, steps))?;
        let info = self.world.component_info(id).map(|i| i.fields().to_vec()).unwrap_or_default();
        let mut fields = Vec::with_capacity(reads.len());
        for (f, read, pos) in reads {
            let (slot, loc) = match read {
                FieldRead::Value(v) => (Slot::Value(v), (0, 0)),
                FieldRead::Entity(None) => (Slot::Ref(None), (0, 0)),
                FieldRead::Entity(Some(n)) => {
                    let fname = info.get(f).map_or("", |d| d.name.as_str());
                    (Slot::Ref(Some(n as usize)), self.loc(pos, &key(steps, fname)))
                }
            };
            fields.push((f, slot, loc));
        }
        edits.comps.push(Comp { id, fields });
        Ok(())
    }

    fn remove(&mut self, name: &str, pos: Pos, steps: &[Step], edits: &mut Edits) -> Result<(), DataError> {
        let id = self.component(name, pos, steps)?;
        if edits.removes.iter().any(|r| r.0 == id) {
            return Err(fail(pos, steps, format!("component {name} is removed twice")));
        }
        let loc = self.loc(pos, steps);
        edits.removes.push((id, loc));
        edits.removed_at.push((id, pos, steps.to_vec()));
        Ok(())
    }

    fn finish_edits(&self, edits: Edits) -> Result<(Vec<Comp>, Removes), DataError> {
        for (id, pos, steps) in &edits.removed_at {
            if edits.comps.iter().any(|c| c.id == *id) {
                let name = self.world.comp_name(*id);
                return Err(fail(*pos, steps, format!("component {name} is both given and removed")));
            }
        }
        Ok((edits.comps, edits.removes))
    }

    // ---------------------------------------------------------- object shape

    fn keys(&self, n: Node<'_>, known: &[&str], steps: &[Step]) -> Result<(), DataError> {
        let mut seen = BTreeSet::new();
        for (k, v) in n.entries() {
            if !known.contains(&k) {
                return Err(fail(v.pos(), steps, format!("unknown key {}", quote(k))));
            }
            if !seen.insert(k) {
                return Err(fail(v.pos(), steps, format!("key {} is given twice", quote(k))));
            }
        }
        Ok(())
    }

    fn string<'a>(&self, n: Node<'a>, steps: &[Step]) -> Result<&'a str, DataError> {
        n.as_str().ok_or_else(|| wrap(data::expected(n, "a string"), steps))
    }

    fn of_kind<'a>(&self, n: Node<'a>, kind: Kind, what: &str, steps: &[Step]) -> Result<Node<'a>, DataError> {
        if n.kind() == kind {
            Ok(n)
        } else {
            Err(wrap(data::expected(n, what), steps))
        }
    }

    fn object_world(&mut self, n: Node<'_>) -> Result<(Prefabs, Vec<Spec>), DataError> {
        self.keys(n, &WORLD_KEYS, &[])?;
        match n.get("format") {
            Some(f) if f.as_str() == Some(FORMAT) => {}
            f => {
                let pos = f.map_or(n.pos(), |f| f.pos());
                return Err(DataError::new(pos, format!("expected \"format\": {}", quote(FORMAT))));
            }
        }
        match n.get("version") {
            Some(v) if v.as_i64() == Some(VERSION) => {}
            Some(v) if v.as_i64().is_some_and(|x| x > VERSION) => {
                let x = v.as_i64().unwrap_or_default();
                return Err(DataError::new(v.pos(), format!("world data of version {x} is newer than this library")));
            }
            v => {
                let pos = v.map_or(n.pos(), |v| v.pos());
                return Err(DataError::new(pos, format!("expected \"version\": {VERSION}")));
            }
        }
        let mut prefabs = Vec::new();
        if let Some(p) = n.get("prefabs") {
            let p = self.of_kind(p, Kind::Object, "an object", &key(&[], "prefabs"))?;
            for (name, v) in p.entries() {
                let steps = key(&key(&[], "prefabs"), name);
                if name.is_empty() {
                    return Err(fail(v.pos(), &steps, "a prefab name cannot be empty"));
                }
                let loc = self.loc(v.pos(), &steps);
                let mut ids = BTreeSet::new();
                let spec = self.object_spec(v, &steps, true, &mut ids)?;
                prefabs.push((name.to_string(), spec, loc));
            }
        }
        let mut roots = Vec::new();
        if let Some(es) = n.get("entities") {
            let es = self.of_kind(es, Kind::Array, "an array", &key(&[], "entities"))?;
            let mut ids = BTreeSet::new();
            for (i, e) in es.items().enumerate() {
                roots.push(self.object_spec(e, &index(&[], "entities", i), false, &mut ids)?);
            }
        }
        Ok((prefabs, roots))
    }

    fn object_edits(&mut self, n: Node<'_>, steps: &[Step], instance: bool) -> Result<Edits, DataError> {
        let mut edits = Edits::default();
        if let Some(cs) = n.get("components") {
            let st = key(steps, "components");
            let cs = self.of_kind(cs, Kind::Object, "an object", &st)?;
            for (name, c) in cs.entries() {
                let id = self.component(name, c.pos(), &st)?;
                self.comp(id, c, &key(&st, name), &mut edits)?;
            }
        }
        if let Some(rs) = n.get("remove") {
            let st = key(steps, "remove");
            if !instance {
                let msg = "remove needs an entity made from a prefab (one with \"prefab\")";
                return Err(fail(rs.pos(), steps, msg));
            }
            let rs = self.of_kind(rs, Kind::Array, "an array", &st)?;
            for (i, r) in rs.items().enumerate() {
                let rst = index(steps, "remove", i);
                let name = self.string(r, &rst)?;
                self.remove(name, r.pos(), &rst, &mut edits)?;
            }
        }
        Ok(edits)
    }

    fn object_spec(
        &mut self,
        n: Node<'_>,
        steps: &[Step],
        prefab: bool,
        ids: &mut BTreeSet<usize>,
    ) -> Result<Spec, DataError> {
        let n = self.of_kind(n, Kind::Object, "an object", steps)?;
        self.keys(n, if prefab { &PREFAB_KEYS } else { &ENTITY_KEYS }, steps)?;
        let mut sp = Spec::default();
        if let Some(x) = n.get("id") {
            sp.id = Some(self.id(x.as_i64(), x.pos(), &key(steps, "id"), ids)?);
        }
        if let Some(x) = n.get("name") {
            sp.name = Some(self.string(x, &key(steps, "name"))?.to_string());
        }
        if let Some(x) = n.get("prefab") {
            let st = key(steps, "prefab");
            let name = self.string(x, &st)?;
            if name.is_empty() {
                return Err(fail(x.pos(), &st, "a prefab name cannot be empty"));
            }
            sp.from = Some(name.to_string());
            sp.from_loc = self.loc(x.pos(), &st);
        }
        let instance = sp.from.is_some();
        let edits = self.object_edits(n, steps, instance)?;
        (sp.comps, sp.removes) = self.finish_edits(edits)?;
        if let Some(ats) = n.get("at") {
            if !instance {
                return Err(fail(ats.pos(), steps, "at needs an entity made from a prefab (one with \"prefab\")"));
            }
            let st = key(steps, "at");
            let ats = self.of_kind(ats, Kind::Object, "an object", &st)?;
            for (path, a) in ats.entries() {
                let ast = key(&st, path);
                sp.ats.push(self.object_at(path, a, &st, &ast, ids)?);
            }
        }
        if let Some(cs) = n.get("children") {
            let cs = self.of_kind(cs, Kind::Array, "an array", &key(steps, "children"))?;
            for (i, c) in cs.items().enumerate() {
                sp.children.push(self.object_spec(c, &index(steps, "children", i), false, ids)?);
            }
        }
        Ok(sp)
    }

    fn object_at(
        &mut self,
        path: &str,
        a: Node<'_>,
        parent: &[Step],
        steps: &[Step],
        ids: &mut BTreeSet<usize>,
    ) -> Result<At, DataError> {
        let segs = parse_path(path).ok_or_else(|| {
            fail(a.pos(), parent, format!("bad child path {} (names joined by /, or [index])", quote(path)))
        })?;
        let a = self.of_kind(a, Kind::Object, "an object", steps)?;
        self.keys(a, &AT_KEYS, steps)?;
        let mut at = At { path: segs, ..At::default() };
        at.loc = self.loc(a.pos(), steps);
        if let Some(r) = a.get("removed") {
            at.removed = r.as_bool().ok_or_else(|| wrap(data::expected(r, "a bool"), &key(steps, "removed")))?;
            if at.removed && a.len() > 1 {
                return Err(fail(a.pos(), steps, "a removed child has nothing under it"));
            }
        }
        if let Some(x) = a.get("id") {
            at.id = Some(self.id(x.as_i64(), x.pos(), &key(steps, "id"), ids)?);
        }
        if let Some(x) = a.get("name") {
            at.rename = Some(self.string(x, &key(steps, "name"))?.to_string());
        }
        let edits = self.object_edits(a, steps, true)?;
        (at.comps, at.removes) = self.finish_edits(edits)?;
        if let Some(cs) = a.get("children") {
            let cs = self.of_kind(cs, Kind::Array, "an array", &key(steps, "children"))?;
            for (i, c) in cs.items().enumerate() {
                at.children.push(self.object_spec(c, &index(steps, "children", i), false, ids)?);
            }
        }
        Ok(at)
    }

    // ---------------------------------------------------------- XML shape

    /// Checks an element's attributes against `known`.
    fn attrs(&self, el: Node<'_>, known: &[&str], steps: &[Step]) -> Result<(), DataError> {
        for (a, _) in el.attrs() {
            if !known.contains(&a) {
                let pos = el.attr_pos(a).unwrap_or(el.pos());
                return Err(fail(pos, steps, format!("unknown attribute {}", quote(a))));
            }
        }
        Ok(())
    }

    fn attr_pos(el: Node<'_>, a: &str) -> Pos {
        el.attr_pos(a).unwrap_or(el.pos())
    }

    fn xml_id(&self, el: Node<'_>, steps: &[Step], ids: &mut BTreeSet<usize>) -> Result<Option<usize>, DataError> {
        let Some(t) = el.attr("id") else { return Ok(None) };
        let n = t.trim().parse::<i64>().ok();
        self.id(n, Self::attr_pos(el, "id"), &key(steps, "id"), ids).map(Some)
    }

    /// The child elements of `el` with their index among same-named siblings; text other than whitespace is an
    /// error, comments and instructions are skipped.
    fn elements<'a>(&self, el: Node<'a>, steps: &[Step]) -> Result<Vec<(Node<'a>, usize)>, DataError> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut out = Vec::new();
        for c in el.items() {
            match c.kind() {
                Kind::Element => {
                    let name = c.name().unwrap_or("");
                    let k = counts.entry(name).or_default();
                    out.push((c, *k));
                    *k += 1;
                }
                Kind::String if c.as_str().is_some_and(|t| t.trim().is_empty()) => {}
                Kind::String | Kind::CData => return Err(fail(c.pos(), steps, "unexpected text")),
                _ => {}
            }
        }
        Ok(out)
    }

    fn xml_world(&mut self, el: Node<'_>) -> Result<(Prefabs, Vec<Spec>), DataError> {
        let name = el.name().unwrap_or("");
        if name != "world" {
            return Err(DataError::new(el.pos(), format!("expected a <world> element, found <{name}>")));
        }
        self.attrs(el, &["format", "version"], &[])?;
        if el.attr("format") != Some(FORMAT) {
            return Err(DataError::new(Self::attr_pos(el, "format"), format!("expected format={}", quote(FORMAT))));
        }
        match el.attr("version").map(|v| v.trim().parse::<i64>()) {
            Some(Ok(VERSION)) => {}
            Some(Ok(x)) if x > VERSION => {
                let pos = Self::attr_pos(el, "version");
                return Err(DataError::new(pos, format!("world data of version {x} is newer than this library")));
            }
            _ => {
                let pos = Self::attr_pos(el, "version");
                return Err(DataError::new(pos, format!("expected version=\"{VERSION}\"")));
            }
        }
        let mut prefabs = Vec::new();
        let mut roots = Vec::new();
        let mut ids = BTreeSet::new();
        for (c, i) in self.elements(el, &[])? {
            let cname = c.name().unwrap_or("");
            let steps = index(&[], cname, i);
            match cname {
                "prefab" => {
                    let Some(pname) = c.attr("name") else {
                        return Err(fail(c.pos(), &steps, "missing attribute \"name\""));
                    };
                    if pname.is_empty() {
                        return Err(fail(Self::attr_pos(c, "name"), &steps, "a prefab name cannot be empty"));
                    }
                    let loc = self.loc(c.pos(), &steps);
                    let mut local = BTreeSet::new();
                    let spec = self.xml_spec(c, &steps, true, &mut local)?;
                    prefabs.push((pname.to_string(), spec, loc));
                }
                "entity" => roots.push(self.xml_spec(c, &steps, false, &mut ids)?),
                _ => return Err(fail(c.pos(), &[], format!("unknown element <{cname}>"))),
            }
        }
        Ok((prefabs, roots))
    }

    /// Reads the components, removals and child entities under `el`; returns its `at` elements.
    #[allow(clippy::too_many_arguments)]
    fn xml_content<'a>(
        &mut self,
        el: Node<'a>,
        steps: &[Step],
        instance: bool,
        ids: &mut BTreeSet<usize>,
        edits: &mut Edits,
        children: &mut Vec<Spec>,
        in_at: bool,
    ) -> Result<Vec<(Node<'a>, Vec<Step>)>, DataError> {
        let mut ats = Vec::new();
        for (c, i) in self.elements(el, steps)? {
            let cname = c.name().unwrap_or("");
            let st = index(steps, cname, i);
            match cname {
                "entity" => children.push(self.xml_spec(c, &st, false, ids)?),
                "remove" => {
                    if !instance {
                        let msg = "remove needs an entity made from a prefab (one with a prefab attribute)";
                        return Err(fail(c.pos(), steps, msg));
                    }
                    self.attrs(c, &["component"], &st)?;
                    let Some(name) = c.attr("component") else {
                        return Err(fail(c.pos(), &st, "missing attribute \"component\""));
                    };
                    self.remove(name, Self::attr_pos(c, "component"), &st, edits)?;
                }
                "at" => {
                    if in_at || !instance {
                        let msg = "at goes directly under an entity made from a prefab (one with a prefab attribute)";
                        return Err(fail(c.pos(), steps, msg));
                    }
                    ats.push((c, st));
                }
                "component" => {
                    self.attrs(c, &["name"], &st)?;
                    let Some(name) = c.attr("name") else {
                        return Err(fail(c.pos(), &st, "missing attribute \"name\""));
                    };
                    let inner = self.elements(c, &st)?;
                    let [(only, _)] = inner[..] else {
                        return Err(fail(c.pos(), &st, format!("a component element holds one <{name}> element")));
                    };
                    if only.name() != Some(name) {
                        return Err(fail(only.pos(), &st, format!("a component element holds one <{name}> element")));
                    }
                    let id = self.component(name, Self::attr_pos(c, "name"), &st)?;
                    self.comp(id, only, &key(steps, name), edits)?;
                }
                _ => {
                    let id = self.component(cname, c.pos(), steps)?;
                    self.comp(id, c, &key(steps, cname), edits)?;
                }
            }
        }
        Ok(ats)
    }

    fn xml_spec(
        &mut self,
        el: Node<'_>,
        steps: &[Step],
        prefab: bool,
        ids: &mut BTreeSet<usize>,
    ) -> Result<Spec, DataError> {
        self.attrs(el, &["id", "name", "prefab"], steps)?;
        let mut sp = Spec { id: self.xml_id(el, steps, ids)?, ..Spec::default() };
        if !prefab {
            sp.name = el.attr("name").map(str::to_string);
        }
        if let Some(f) = el.attr("prefab") {
            let st = key(steps, "prefab");
            if f.is_empty() {
                return Err(fail(Self::attr_pos(el, "prefab"), &st, "a prefab name cannot be empty"));
            }
            sp.from = Some(f.to_string());
            sp.from_loc = self.loc(Self::attr_pos(el, "prefab"), &st);
        }
        let instance = sp.from.is_some();
        let mut edits = Edits::default();
        let mut children = Vec::new();
        let ats = self.xml_content(el, steps, instance, ids, &mut edits, &mut children, false)?;
        (sp.comps, sp.removes) = self.finish_edits(edits)?;
        for (a, st) in ats {
            sp.ats.push(self.xml_at(a, &st, ids)?);
        }
        sp.children = children;
        Ok(sp)
    }

    fn xml_at(&mut self, a: Node<'_>, steps: &[Step], ids: &mut BTreeSet<usize>) -> Result<At, DataError> {
        self.attrs(a, &["path", "id", "name", "removed"], steps)?;
        let Some(path) = a.attr("path") else {
            return Err(fail(a.pos(), steps, "missing attribute \"path\""));
        };
        let segs = parse_path(path).ok_or_else(|| {
            let msg = format!("bad child path {} (names joined by /, or [index])", quote(path));
            fail(Self::attr_pos(a, "path"), steps, msg)
        })?;
        let mut at = At { path: segs, ..At::default() };
        at.loc = self.loc(a.pos(), steps);
        if let Some(r) = a.attr("removed") {
            at.removed = match r.trim() {
                "true" => true,
                "false" => false,
                _ => return Err(fail(Self::attr_pos(a, "removed"), &key(steps, "removed"), "expected true or false")),
            };
        }
        if at.removed && (a.attr("id").is_some() || a.attr("name").is_some() || !self.elements(a, steps)?.is_empty()) {
            return Err(fail(a.pos(), steps, "a removed child has nothing under it"));
        }
        at.id = self.xml_id(a, steps, ids)?;
        at.rename = a.attr("name").map(str::to_string);
        let mut edits = Edits::default();
        let mut children = Vec::new();
        self.xml_content(a, steps, true, ids, &mut edits, &mut children, true)?;
        (at.comps, at.removes) = self.finish_edits(edits)?;
        at.children = children;
        Ok(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_build_paths() {
        let e = wrap(DataError::new(Pos::start(), "x"), &index(&[], "entities", 2));
        assert_eq!(e.path, "entities[2]");
        let e = wrap(DataError::new(Pos::start(), "x"), &key(&key(&[], "at"), "Gun/Barrel"));
        assert_eq!(e.path, "at[\"Gun/Barrel\"]");
    }
}

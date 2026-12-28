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

    /// An entity's own keys (`id`, `name`, `prefab`, `components`, `remove`); `at` and `children` follow.
    fn spec_head(&self, sp: &Spec, prefab: bool) -> DataValue {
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
        DataValue::Object(o)
    }

    /// An `at` edit's own keys; `children` follow.
    fn at_head(&self, at: &At) -> DataValue {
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
        DataValue::Object(o)
    }

    /// The object shape, built a node at a time with an explicit stack (the same nodes, in the same order, as
    /// one `Document::from_value` of the whole tree).
    fn world_doc(&self, flat: bool) -> Document {
        enum Task<'a> {
            Spec(&'a Spec, NodeId, Option<&'a str>, bool),
            Ats(&'a [At], NodeId),
            At(&'a At, NodeId),
            List(&'a [Spec], NodeId, &'static str),
            Prefabs(&'a [(String, Spec)], NodeId),
        }
        const NO_BIGNUMS: &str = "a world document holds no bignums";
        let (prefabs, specs) = self.saved_specs(flat);
        let head = DataValue::Object(vec![
            ("format".to_string(), s(FORMAT)),
            ("version".to_string(), DataValue::Int(VERSION)),
        ]);
        let mut doc = Document::from_value(&head).expect(NO_BIGNUMS);
        let root = doc.root();
        let mut stack = vec![Task::List(&specs, root, "entities")];
        if !prefabs.is_empty() {
            stack.push(Task::Prefabs(&prefabs, root));
        }
        while let Some(task) = stack.pop() {
            match task {
                Task::Spec(sp, parent, key, prefab) => {
                    let n = doc.add_value(parent, key, &self.spec_head(sp, prefab)).expect(NO_BIGNUMS);
                    if !sp.children.is_empty() {
                        stack.push(Task::List(&sp.children, n, "children"));
                    }
                    if !sp.ats.is_empty() {
                        stack.push(Task::Ats(&sp.ats, n));
                    }
                }
                Task::Ats(ats, owner) => {
                    let n = doc.add_value(owner, Some("at"), &DataValue::Object(Vec::new())).expect(NO_BIGNUMS);
                    stack.extend(ats.iter().rev().map(|a| Task::At(a, n)));
                }
                Task::At(at, parent) => {
                    let n = doc.add_value(parent, Some(&path_text(&at.path)), &self.at_head(at)).expect(NO_BIGNUMS);
                    if !at.removed && !at.children.is_empty() {
                        stack.push(Task::List(&at.children, n, "children"));
                    }
                }
                Task::List(list, owner, key) => {
                    let n = doc.add_value(owner, Some(key), &DataValue::Array(Vec::new())).expect(NO_BIGNUMS);
                    stack.extend(list.iter().rev().map(|sp| Task::Spec(sp, n, None, false)));
                }
                Task::Prefabs(list, owner) => {
                    let n = doc.add_value(owner, Some("prefabs"), &DataValue::Object(Vec::new())).expect(NO_BIGNUMS);
                    stack.extend(list.iter().rev().map(|(name, sp)| Task::Spec(sp, n, Some(name.as_str()), true)));
                }
            }
        }
        doc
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
        self.world_doc(false)
    }

    /// [`World::to_data`] with every instance written in full and no prefabs.
    pub fn to_data_flat(&self) -> Document {
        self.world_doc(true)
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

    /// An entity's element with its attributes and component and removal elements; `at` and child entity
    /// elements follow.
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
        let name = if title.is_some() { "prefab" } else { "entity" };
        DataValue::Element { name: name.into(), attrs, children }
    }

    /// An `at` element with its attributes and edits; its child entity elements follow.
    fn at_element(&self, at: &At) -> DataValue {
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
        }
        DataValue::Element { name: "at".into(), attrs: a, children: kids }
    }

    /// The element shape, built a node at a time with an explicit stack.
    fn world_element(&self, flat: bool) -> Result<Document, DataError> {
        enum Task<'a> {
            Spec(&'a Spec, Option<&'a str>, NodeId),
            At(&'a At, NodeId),
        }
        let (prefabs, specs) = self.saved_specs(flat);
        let attrs = vec![("format".to_string(), FORMAT.to_string()), ("version".to_string(), VERSION.to_string())];
        let mut doc = Document::from_value(&DataValue::Element { name: "world".into(), attrs, children: Vec::new() })?;
        let root = doc.root();
        let mut stack: Vec<Task> = specs.iter().rev().map(|sp| Task::Spec(sp, None, root)).collect();
        stack.extend(prefabs.iter().rev().map(|(name, sp)| Task::Spec(sp, Some(name.as_str()), root)));
        while let Some(task) = stack.pop() {
            match task {
                Task::Spec(sp, title, parent) => {
                    let n = doc.add_value(parent, None, &self.spec_element(sp, title))?;
                    stack.extend(sp.children.iter().rev().map(|c| Task::Spec(c, None, n)));
                    stack.extend(sp.ats.iter().rev().map(|a| Task::At(a, n)));
                }
                Task::At(at, parent) => {
                    let n = doc.add_value(parent, None, &self.at_element(at))?;
                    if !at.removed {
                        stack.extend(at.children.iter().rev().map(|c| Task::Spec(c, None, n)));
                    }
                }
            }
        }
        Ok(doc)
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
            #[cfg(feature = "html")]
            Format::Html => Err(DataError::plain("a world cannot be written as HTML")),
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
    /// Reading walks the document with its own stack, so a hierarchy of any depth loads, including documents made in
    /// code (which no read limit has checked); the time and memory taken grow with the document's size.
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
        let mut rd = Reader { world: self, opts: *opts, locs: Vec::new(), paths: Vec::new() };
        let (prefabs, roots) = match n.kind() {
            Kind::Object => rd.object_world(n)?,
            Kind::Element => rd.xml_world(n)?,
            _ => return Err(data::expected(n, "a world object or a <world> element")),
        };
        let Reader { locs, paths, .. } = rd;
        self.load_specs(prefabs, roots, &crate::Runner::default()).map_err(|e| text_error(&locs, &paths, e))
    }

    /// Reads a world from JSON (see [`World::load_data`]), with [`MapOptions::strict`]: an unknown field is an
    /// error too. The JSON is read with [`World::read_options`], so a hierarchy of any depth loads.
    pub fn load_json(&mut self, text: &str) -> Result<Vec<Entity>, DataError> {
        let d = Document::read_json(text.as_bytes(), &World::read_options())?;
        self.load_data(&d, d.root(), &MapOptions::strict())
    }

    /// The read options [`World::load_json`] uses: the defaults with no depth limit. Every entity nests two
    /// levels deeper than its parent in the object shape (one in XML), so the default limit of 256 levels stops
    /// at a hierarchy about 127 entities deep; reading and loading a world never recurse, so lifting it is safe
    /// (the other limits still apply). Pass these, or your own, to [`World::load_data_file`] for deep worlds.
    ///
    /// ```
    /// use brightkiln::data::{Limits, ReadOptions};
    /// use brightkiln::ecs::World;
    ///
    /// let opts = World::read_options();
    /// assert_eq!(opts.limits.max_depth, Limits::none().max_depth);
    /// assert_eq!(opts.limits.max_string, ReadOptions::default().limits.max_string);
    /// ```
    pub fn read_options() -> ReadOptions {
        let limits = data::Limits { max_depth: data::Limits::none().max_depth, ..data::Limits::default() };
        ReadOptions { limits, ..ReadOptions::default() }
    }

    /// Reads a world from a file in `format` (see [`World::load_data`]), with [`MapOptions::strict`] and the
    /// read options given: a deep hierarchy needs a higher depth limit than the default (see
    /// [`World::read_options`]).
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
            #[cfg(feature = "html")]
            Format::Html => return Err(DataError::plain("a world cannot be read from HTML")),
        };
        self.load_data(&d, d.root(), &MapOptions::strict())
    }
}

/// A `WorldTextError` from loading specs read from data, with its place and path back.
fn text_error(locs: &[(Pos, P)], paths: &[(P, Step)], e: WorldTextError) -> DataError {
    let mut msg = e.message;
    if let Some(n) = msg.strip_prefix('#').and_then(|r| r.strip_suffix(" is not defined")) {
        msg = format!("no entity {n} in this document");
    }
    match e.line.checked_sub(1).and_then(|i| locs.get(i)) {
        Some(&(pos, p)) => wrap(paths, DataError::new(pos, msg), p),
        None => DataError::plain(msg),
    }
}

#[derive(Clone, Debug)]
enum Step {
    Key(String),
    Index(usize),
}

/// A path into the document: 0 is the top, `n` is entry `n - 1` of the reader's path table (its parent path and
/// last step), so a path one step longer costs one entry however deep it is.
type P = u32;

/// `e` with the path `p` put before its own.
fn wrap(paths: &[(P, Step)], mut e: DataError, mut p: P) -> DataError {
    while p != 0 {
        let (up, st) = &paths[p as usize - 1];
        e = match st {
            Step::Key(k) => e.in_key(k),
            Step::Index(i) => e.in_index(*i),
        };
        p = *up;
    }
    e
}

/// Components and removals of one entity or `at`, checked as world text checks them.
#[derive(Default)]
struct Edits {
    comps: Vec<Comp>,
    removes: Removes,
    removed_at: Vec<(ComponentId, Pos, P)>,
}

struct Reader<'w> {
    world: &'w World,
    opts: MapOptions,
    /// Places of things loading can fail on: a `Loc` (k, 0) is entry k - 1.
    locs: Vec<(Pos, P)>,
    paths: Vec<(P, Step)>,
}

/// An entity object being read: its `at` entries (`ats`, the `at` object's path), then its children.
struct OSpec<'a> {
    n: Node<'a>,
    p: P,
    sp: Spec,
    ats: Vec<(&'a str, Node<'a>)>,
    at_path: P,
    next: usize,
    kids: Option<Node<'a>>,
}

/// An `at` object being read: its children.
struct OAt<'a> {
    p: P,
    at: At,
    kids: Option<Node<'a>>,
    next: usize,
}

enum OFrame<'a> {
    Spec(OSpec<'a>),
    At(OAt<'a>),
}

/// An `<entity>` or `<at>` element being read: its content elements in order (child entities read as they come),
/// then, for an entity, its `<at>` elements.
struct XFrame<'a> {
    p: P,
    instance: bool,
    in_at: bool,
    items: Vec<(Node<'a>, usize)>,
    next: usize,
    edits: Edits,
    children: Vec<Spec>,
    ats: Vec<(Node<'a>, P)>,
    content_done: bool,
    next_at: usize,
    what: XWhat,
}

enum XWhat {
    Spec(Spec),
    At(At),
}

impl Reader<'_> {
    fn key(&mut self, p: P, k: &str) -> P {
        self.paths.push((p, Step::Key(k.to_string())));
        self.paths.len() as P
    }

    fn index(&mut self, p: P, k: &str, i: usize) -> P {
        let q = self.key(p, k);
        self.paths.push((q, Step::Index(i)));
        self.paths.len() as P
    }

    fn wrap(&self, e: DataError, p: P) -> DataError {
        wrap(&self.paths, e, p)
    }

    fn fail(&self, pos: Pos, p: P, msg: impl Into<String>) -> DataError {
        self.wrap(DataError::new(pos, msg), p)
    }

    fn loc(&mut self, pos: Pos, p: P) -> Loc {
        self.locs.push((pos, p));
        (self.locs.len(), 0)
    }

    fn component(&self, name: &str, pos: Pos, p: P) -> Result<ComponentId, DataError> {
        self.world.component_named(name).ok_or_else(|| self.fail(pos, p, format!("unknown component {name}")))
    }

    fn id(&self, text: Option<i64>, pos: Pos, p: P, ids: &mut BTreeSet<usize>) -> Result<usize, DataError> {
        let n = match text {
            Some(n) if (1..=u32::MAX as i64).contains(&n) => n as usize,
            _ => return Err(self.fail(pos, p, "an id is a whole number from 1 to 4294967295")),
        };
        if !ids.insert(n) {
            return Err(self.fail(pos, p, format!("id {n} is used twice")));
        }
        Ok(n)
    }

    fn comp(&mut self, id: ComponentId, node: Node<'_>, p: P, edits: &mut Edits) -> Result<(), DataError> {
        let name = self.world.comp_name(id);
        if edits.comps.iter().any(|c| c.id == id) {
            return Err(self.fail(node.pos(), p, format!("component {name} is given twice")));
        }
        let reads = self.world.read_component_fields(id, node, &self.opts).map_err(|e| self.wrap(e, p))?;
        let info = self.world.component_info(id).map(|i| i.fields().to_vec()).unwrap_or_default();
        let mut fields = Vec::with_capacity(reads.len());
        for (f, read, pos) in reads {
            let (slot, loc) = match read {
                FieldRead::Value(v) => (Slot::Value(v), (0, 0)),
                FieldRead::Entity(None) => (Slot::Ref(None), (0, 0)),
                FieldRead::Entity(Some(n)) => {
                    let fname = info.get(f).map_or("", |d| d.name.as_str());
                    let q = self.key(p, fname);
                    (Slot::Ref(Some(n as usize)), self.loc(pos, q))
                }
            };
            fields.push((f, slot, loc));
        }
        edits.comps.push(Comp { id, fields });
        Ok(())
    }

    fn remove(&mut self, name: &str, pos: Pos, p: P, edits: &mut Edits) -> Result<(), DataError> {
        let id = self.component(name, pos, p)?;
        if edits.removes.iter().any(|r| r.0 == id) {
            return Err(self.fail(pos, p, format!("component {name} is removed twice")));
        }
        let loc = self.loc(pos, p);
        edits.removes.push((id, loc));
        edits.removed_at.push((id, pos, p));
        Ok(())
    }

    fn finish_edits(&self, edits: Edits) -> Result<(Vec<Comp>, Removes), DataError> {
        for &(id, pos, p) in &edits.removed_at {
            if edits.comps.iter().any(|c| c.id == id) {
                let name = self.world.comp_name(id);
                return Err(self.fail(pos, p, format!("component {name} is both given and removed")));
            }
        }
        Ok((edits.comps, edits.removes))
    }

    // ---------------------------------------------------------- object shape

    fn keys(&self, n: Node<'_>, known: &[&str], p: P) -> Result<(), DataError> {
        let mut seen = BTreeSet::new();
        for (k, v) in n.entries() {
            if !known.contains(&k) {
                return Err(self.fail(v.pos(), p, format!("unknown key {}", quote(k))));
            }
            if !seen.insert(k) {
                return Err(self.fail(v.pos(), p, format!("key {} is given twice", quote(k))));
            }
        }
        Ok(())
    }

    fn string<'a>(&self, n: Node<'a>, p: P) -> Result<&'a str, DataError> {
        n.as_str().ok_or_else(|| self.wrap(data::expected(n, "a string"), p))
    }

    fn of_kind<'a>(&self, n: Node<'a>, kind: Kind, what: &str, p: P) -> Result<Node<'a>, DataError> {
        if n.kind() == kind {
            Ok(n)
        } else {
            Err(self.wrap(data::expected(n, what), p))
        }
    }

    fn object_world(&mut self, n: Node<'_>) -> Result<(Prefabs, Vec<Spec>), DataError> {
        self.keys(n, &WORLD_KEYS, 0)?;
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
        if let Some(pn) = n.get("prefabs") {
            let pp = self.key(0, "prefabs");
            let pn = self.of_kind(pn, Kind::Object, "an object", pp)?;
            for (name, v) in pn.entries() {
                let p = self.key(pp, name);
                if name.is_empty() {
                    return Err(self.fail(v.pos(), p, "a prefab name cannot be empty"));
                }
                let loc = self.loc(v.pos(), p);
                let mut ids = BTreeSet::new();
                let spec = self.object_tree(v, p, true, &mut ids)?;
                prefabs.push((name.to_string(), spec, loc));
            }
        }
        let mut roots = Vec::new();
        if let Some(es) = n.get("entities") {
            let ep = self.key(0, "entities");
            let es = self.of_kind(es, Kind::Array, "an array", ep)?;
            let mut ids = BTreeSet::new();
            for (i, e) in es.items().enumerate() {
                let p = self.index(0, "entities", i);
                roots.push(self.object_tree(e, p, false, &mut ids)?);
            }
        }
        Ok((prefabs, roots))
    }

    fn object_edits(&mut self, n: Node<'_>, p: P, instance: bool) -> Result<Edits, DataError> {
        let mut edits = Edits::default();
        if let Some(cs) = n.get("components") {
            let st = self.key(p, "components");
            let cs = self.of_kind(cs, Kind::Object, "an object", st)?;
            for (name, c) in cs.entries() {
                let id = self.component(name, c.pos(), st)?;
                let q = self.key(st, name);
                self.comp(id, c, q, &mut edits)?;
            }
        }
        if let Some(rs) = n.get("remove") {
            let st = self.key(p, "remove");
            if !instance {
                let msg = "remove needs an entity made from a prefab (one with \"prefab\")";
                return Err(self.fail(rs.pos(), p, msg));
            }
            let rs = self.of_kind(rs, Kind::Array, "an array", st)?;
            for (i, r) in rs.items().enumerate() {
                let rst = self.index(p, "remove", i);
                let name = self.string(r, rst)?;
                self.remove(name, r.pos(), rst, &mut edits)?;
            }
        }
        Ok(edits)
    }

    /// Reads an entity object up to its `at` entries and children.
    fn object_spec<'a>(
        &mut self,
        n: Node<'a>,
        p: P,
        prefab: bool,
        ids: &mut BTreeSet<usize>,
    ) -> Result<OSpec<'a>, DataError> {
        let n = self.of_kind(n, Kind::Object, "an object", p)?;
        self.keys(n, if prefab { &PREFAB_KEYS } else { &ENTITY_KEYS }, p)?;
        let mut sp = Spec::new();
        if let Some(x) = n.get("id") {
            let q = self.key(p, "id");
            sp.id = Some(self.id(x.as_i64(), x.pos(), q, ids)?);
        }
        if let Some(x) = n.get("name") {
            let q = self.key(p, "name");
            sp.name = Some(self.string(x, q)?.to_string());
        }
        if let Some(x) = n.get("prefab") {
            let st = self.key(p, "prefab");
            let name = self.string(x, st)?;
            if name.is_empty() {
                return Err(self.fail(x.pos(), st, "a prefab name cannot be empty"));
            }
            sp.from = Some(name.to_string());
            sp.from_loc = self.loc(x.pos(), st);
        }
        let instance = sp.from.is_some();
        let edits = self.object_edits(n, p, instance)?;
        (sp.comps, sp.removes) = self.finish_edits(edits)?;
        let mut ats = Vec::new();
        let mut at_path = 0;
        if let Some(an) = n.get("at") {
            if !instance {
                return Err(self.fail(an.pos(), p, "at needs an entity made from a prefab (one with \"prefab\")"));
            }
            at_path = self.key(p, "at");
            let an = self.of_kind(an, Kind::Object, "an object", at_path)?;
            ats = an.entries().collect();
        }
        Ok(OSpec { n, p, sp, ats, at_path, next: 0, kids: None })
    }

    /// Reads an `at` object up to its children.
    fn object_at<'a>(
        &mut self,
        path: &str,
        a: Node<'a>,
        parent: P,
        p: P,
        ids: &mut BTreeSet<usize>,
    ) -> Result<OAt<'a>, DataError> {
        let segs = parse_path(path).ok_or_else(|| {
            self.fail(a.pos(), parent, format!("bad child path {} (names joined by /, or [index])", quote(path)))
        })?;
        let a = self.of_kind(a, Kind::Object, "an object", p)?;
        self.keys(a, &AT_KEYS, p)?;
        let mut at = At::new(segs);
        at.loc = self.loc(a.pos(), p);
        if let Some(r) = a.get("removed") {
            let q = self.key(p, "removed");
            at.removed = r.as_bool().ok_or_else(|| self.wrap(data::expected(r, "a bool"), q))?;
            if at.removed && a.len() > 1 {
                return Err(self.fail(a.pos(), p, "a removed child has nothing under it"));
            }
        }
        if let Some(x) = a.get("id") {
            let q = self.key(p, "id");
            at.id = Some(self.id(x.as_i64(), x.pos(), q, ids)?);
        }
        if let Some(x) = a.get("name") {
            let q = self.key(p, "name");
            at.rename = Some(self.string(x, q)?.to_string());
        }
        let edits = self.object_edits(a, p, true)?;
        (at.comps, at.removes) = self.finish_edits(edits)?;
        let mut kids = None;
        if let Some(cs) = a.get("children") {
            let q = self.key(p, "children");
            kids = Some(self.of_kind(cs, Kind::Array, "an array", q)?);
        }
        Ok(OAt { p, at, kids, next: 0 })
    }

    /// Reads the entity object `n` and everything under it, in document order, with an explicit stack.
    fn object_tree(&mut self, n: Node<'_>, p: P, prefab: bool, ids: &mut BTreeSet<usize>) -> Result<Spec, DataError> {
        let mut stack = vec![OFrame::Spec(self.object_spec(n, p, prefab, ids)?)];
        loop {
            let open = match stack.last_mut().expect("a frame") {
                OFrame::Spec(f) => {
                    if f.next < f.ats.len() {
                        let (path, a) = f.ats[f.next];
                        f.next += 1;
                        let at_path = f.at_path;
                        let q = self.key(at_path, path);
                        let at = self.object_at(path, a, at_path, q, ids)?;
                        stack.push(OFrame::At(at));
                        continue;
                    }
                    if f.next == f.ats.len() {
                        f.next += 1;
                        if let Some(cs) = f.n.get("children") {
                            let q = self.key(f.p, "children");
                            f.kids = Some(self.of_kind(cs, Kind::Array, "an array", q)?);
                        }
                    }
                    let k = f.next - f.ats.len() - 1;
                    match f.kids.and_then(|cs| cs.at(k)) {
                        Some(c) => {
                            f.next += 1;
                            Some((c, f.p, k))
                        }
                        None => None,
                    }
                }
                OFrame::At(f) => match f.kids.and_then(|cs| cs.at(f.next)) {
                    Some(c) => {
                        f.next += 1;
                        Some((c, f.p, f.next - 1))
                    }
                    None => None,
                },
            };
            if let Some((c, parent, k)) = open {
                let q = self.index(parent, "children", k);
                let f = self.object_spec(c, q, false, ids)?;
                stack.push(OFrame::Spec(f));
                continue;
            }
            match stack.pop().expect("a frame") {
                OFrame::At(f) => match stack.last_mut() {
                    Some(OFrame::Spec(parent)) => parent.sp.ats.push(f.at),
                    _ => unreachable!("an at edit is read under an entity"),
                },
                OFrame::Spec(f) => match stack.last_mut() {
                    None => return Ok(f.sp),
                    Some(OFrame::Spec(parent)) => parent.sp.children.push(f.sp),
                    Some(OFrame::At(parent)) => parent.at.children.push(f.sp),
                },
            }
        }
    }

    // ---------------------------------------------------------- XML shape

    /// Checks an element's attributes against `known`.
    fn attrs(&self, el: Node<'_>, known: &[&str], p: P) -> Result<(), DataError> {
        for (a, _) in el.attrs() {
            if !known.contains(&a) {
                let pos = el.attr_pos(a).unwrap_or(el.pos());
                return Err(self.fail(pos, p, format!("unknown attribute {}", quote(a))));
            }
        }
        Ok(())
    }

    fn attr_pos(el: Node<'_>, a: &str) -> Pos {
        el.attr_pos(a).unwrap_or(el.pos())
    }

    fn xml_id(&mut self, el: Node<'_>, p: P, ids: &mut BTreeSet<usize>) -> Result<Option<usize>, DataError> {
        let Some(t) = el.attr("id") else { return Ok(None) };
        let n = t.trim().parse::<i64>().ok();
        let q = self.key(p, "id");
        self.id(n, Self::attr_pos(el, "id"), q, ids).map(Some)
    }

    /// The child elements of `el` with their index among same-named siblings; text other than whitespace is an
    /// error, comments and instructions are skipped.
    fn elements<'a>(&self, el: Node<'a>, p: P) -> Result<Vec<(Node<'a>, usize)>, DataError> {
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
                Kind::String | Kind::CData => return Err(self.fail(c.pos(), p, "unexpected text")),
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
        self.attrs(el, &["format", "version"], 0)?;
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
        for (c, i) in self.elements(el, 0)? {
            let cname = c.name().unwrap_or("");
            let p = self.index(0, cname, i);
            match cname {
                "prefab" => {
                    let Some(pname) = c.attr("name") else {
                        return Err(self.fail(c.pos(), p, "missing attribute \"name\""));
                    };
                    if pname.is_empty() {
                        return Err(self.fail(Self::attr_pos(c, "name"), p, "a prefab name cannot be empty"));
                    }
                    let loc = self.loc(c.pos(), p);
                    let mut local = BTreeSet::new();
                    let spec = self.xml_tree(c, p, true, &mut local)?;
                    prefabs.push((pname.to_string(), spec, loc));
                }
                "entity" => roots.push(self.xml_tree(c, p, false, &mut ids)?),
                _ => return Err(self.fail(c.pos(), 0, format!("unknown element <{cname}>"))),
            }
        }
        Ok((prefabs, roots))
    }

    /// Reads an `<entity>` (or `<prefab>`) element's attributes; its content is read by [`Reader::xml_tree`].
    fn xml_spec<'a>(
        &mut self,
        el: Node<'a>,
        p: P,
        prefab: bool,
        ids: &mut BTreeSet<usize>,
    ) -> Result<XFrame<'a>, DataError> {
        self.attrs(el, &["id", "name", "prefab"], p)?;
        let mut sp = Spec::new();
        sp.id = self.xml_id(el, p, ids)?;
        if !prefab {
            sp.name = el.attr("name").map(str::to_string);
        }
        if let Some(f) = el.attr("prefab") {
            let st = self.key(p, "prefab");
            if f.is_empty() {
                return Err(self.fail(Self::attr_pos(el, "prefab"), st, "a prefab name cannot be empty"));
            }
            sp.from = Some(f.to_string());
            sp.from_loc = self.loc(Self::attr_pos(el, "prefab"), st);
        }
        let instance = sp.from.is_some();
        let items = self.elements(el, p)?;
        Ok(XFrame::new(p, instance, false, items, XWhat::Spec(sp)))
    }

    /// Reads an `<at>` element's attributes; its content is read by [`Reader::xml_tree`].
    fn xml_at<'a>(&mut self, a: Node<'a>, p: P, ids: &mut BTreeSet<usize>) -> Result<XFrame<'a>, DataError> {
        self.attrs(a, &["path", "id", "name", "removed"], p)?;
        let Some(path) = a.attr("path") else {
            return Err(self.fail(a.pos(), p, "missing attribute \"path\""));
        };
        let segs = parse_path(path).ok_or_else(|| {
            let msg = format!("bad child path {} (names joined by /, or [index])", quote(path));
            self.fail(Self::attr_pos(a, "path"), p, msg)
        })?;
        let mut at = At::new(segs);
        at.loc = self.loc(a.pos(), p);
        if let Some(r) = a.attr("removed") {
            at.removed = match r.trim() {
                "true" => true,
                "false" => false,
                _ => {
                    let q = self.key(p, "removed");
                    return Err(self.fail(Self::attr_pos(a, "removed"), q, "expected true or false"));
                }
            };
        }
        if at.removed && (a.attr("id").is_some() || a.attr("name").is_some() || !self.elements(a, p)?.is_empty()) {
            return Err(self.fail(a.pos(), p, "a removed child has nothing under it"));
        }
        at.id = self.xml_id(a, p, ids)?;
        at.rename = a.attr("name").map(str::to_string);
        let items = self.elements(a, p)?;
        Ok(XFrame::new(p, true, true, items, XWhat::At(at)))
    }

    /// Reads one content element `c` (index `i` among its same-named siblings) of frame `f`; returns a child
    /// `<entity>` to read next.
    fn xml_item<'a>(
        &mut self,
        f: &mut XFrame<'a>,
        c: Node<'a>,
        i: usize,
        ids: &mut BTreeSet<usize>,
    ) -> Result<Option<XFrame<'a>>, DataError> {
        let cname = c.name().unwrap_or("");
        let p = f.p;
        let st = self.index(p, cname, i);
        match cname {
            "entity" => return self.xml_spec(c, st, false, ids).map(Some),
            "remove" => {
                if !f.instance {
                    let msg = "remove needs an entity made from a prefab (one with a prefab attribute)";
                    return Err(self.fail(c.pos(), p, msg));
                }
                self.attrs(c, &["component"], st)?;
                let Some(name) = c.attr("component") else {
                    return Err(self.fail(c.pos(), st, "missing attribute \"component\""));
                };
                self.remove(name, Self::attr_pos(c, "component"), st, &mut f.edits)?;
            }
            "at" => {
                if f.in_at || !f.instance {
                    let msg = "at goes directly under an entity made from a prefab (one with a prefab attribute)";
                    return Err(self.fail(c.pos(), p, msg));
                }
                f.ats.push((c, st));
            }
            "component" => {
                self.attrs(c, &["name"], st)?;
                let Some(name) = c.attr("name") else {
                    return Err(self.fail(c.pos(), st, "missing attribute \"name\""));
                };
                let inner = self.elements(c, st)?;
                let [(only, _)] = inner[..] else {
                    return Err(self.fail(c.pos(), st, format!("a component element holds one <{name}> element")));
                };
                if only.name() != Some(name) {
                    return Err(self.fail(only.pos(), st, format!("a component element holds one <{name}> element")));
                }
                let id = self.component(name, Self::attr_pos(c, "name"), st)?;
                let q = self.key(p, name);
                self.comp(id, only, q, &mut f.edits)?;
            }
            _ => {
                let id = self.component(cname, c.pos(), p)?;
                let q = self.key(p, cname);
                self.comp(id, c, q, &mut f.edits)?;
            }
        }
        Ok(None)
    }

    /// Reads the `<entity>` (or `<prefab>`) element `el` and everything under it, in document order, with an
    /// explicit stack.
    fn xml_tree(&mut self, el: Node<'_>, p: P, prefab: bool, ids: &mut BTreeSet<usize>) -> Result<Spec, DataError> {
        let mut stack = vec![self.xml_spec(el, p, prefab, ids)?];
        loop {
            let f = stack.last_mut().expect("a frame");
            if !f.content_done {
                if f.next < f.items.len() {
                    let (c, i) = f.items[f.next];
                    f.next += 1;
                    if let Some(child) = self.xml_item(f, c, i, ids)? {
                        stack.push(child);
                    }
                    continue;
                }
                f.content_done = true;
                let edits = std::mem::take(&mut f.edits);
                let (comps, removes) = self.finish_edits(edits)?;
                match &mut f.what {
                    XWhat::Spec(sp) => (sp.comps, sp.removes) = (comps, removes),
                    XWhat::At(at) => (at.comps, at.removes) = (comps, removes),
                }
            }
            if matches!(f.what, XWhat::Spec(_)) && f.next_at < f.ats.len() {
                let (a, st) = f.ats[f.next_at];
                f.next_at += 1;
                let child = self.xml_at(a, st, ids)?;
                stack.push(child);
                continue;
            }
            let mut f = stack.pop().expect("a frame");
            let children = std::mem::take(&mut f.children);
            match (f.what, stack.last_mut()) {
                (XWhat::Spec(mut sp), parent) => {
                    sp.children = children;
                    match parent {
                        None => return Ok(sp),
                        Some(parent) => parent.children.push(sp),
                    }
                }
                (XWhat::At(mut at), Some(parent)) => {
                    at.children = children;
                    match &mut parent.what {
                        XWhat::Spec(sp) => sp.ats.push(at),
                        XWhat::At(_) => unreachable!("an at edit is read under an entity"),
                    }
                }
                (XWhat::At(_), None) => unreachable!("an at edit is read under an entity"),
            }
        }
    }
}

impl<'a> XFrame<'a> {
    fn new(p: P, instance: bool, in_at: bool, items: Vec<(Node<'a>, usize)>, what: XWhat) -> XFrame<'a> {
        XFrame {
            p,
            instance,
            in_at,
            items,
            next: 0,
            edits: Edits::default(),
            children: Vec::new(),
            ats: Vec::new(),
            content_done: false,
            next_at: 0,
            what,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_build_paths() {
        let paths = vec![(0, Step::Key("entities".into())), (1, Step::Index(2))];
        let e = wrap(&paths, DataError::new(Pos::start(), "x"), 2);
        assert_eq!(e.path, "entities[2]");
        let paths = vec![(0, Step::Key("at".into())), (1, Step::Key("Gun/Barrel".into()))];
        let e = wrap(&paths, DataError::new(Pos::start(), "x"), 2);
        assert_eq!(e.path, "at[\"Gun/Barrel\"]");
    }
}

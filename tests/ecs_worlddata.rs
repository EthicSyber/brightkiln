//! 0.32 piece 5a2a: the world as data (JSON, binary form, XML).
#![allow(clippy::field_reassign_with_default)]

use brightkiln::data::{Document, Format, MapOptions, ReadOptions, WriteOptions};
use brightkiln::ecs::{Entity, FieldDef, FieldKind, Name, Value, World};
use proptest::prelude::*;

fn world() -> World {
    let mut w = World::new();
    w.register_dynamic(
        "Stats",
        &[
            FieldDef::new("hp", FieldKind::I32),
            FieldDef::new("speed", FieldKind::F32),
            FieldDef::new("target", FieldKind::Entity),
            FieldDef::new("label", FieldKind::Text),
        ],
    )
    .unwrap();
    w.register_dynamic("Tag", &[FieldDef::new("on", FieldKind::Bool)]).unwrap();
    w.register_dynamic(
        "Look",
        &[
            FieldDef::new("at", FieldKind::Vec2),
            FieldDef::new("tint", FieldKind::Color),
            FieldDef::new("mood", FieldKind::Enum(vec!["calm".into(), "angry".into()])),
            FieldDef::new("n", FieldKind::U32),
        ],
    )
    .unwrap();
    w
}

fn named(w: &mut World, name: &str, parent: Option<Entity>) -> Entity {
    let e = w.spawn();
    w.insert(e, Name::new(name));
    if let Some(p) = parent {
        w.set_parent(e, Some(p), usize::MAX).unwrap();
    }
    e
}

const SHIP: &str = "brightkiln-world 2
prefab #1 \"Ship\"
  Stats hp=10 speed=2 target=#1 label=\"ship\"
  entity #2 \"Gun\"
    Stats hp=3 target=#1
  entity \"Light\"
    Tag on=true
entity #1 \"Player\" from \"Ship\"
  Stats speed=2.5
  - Tag
  at \"Gun\" \"Big gun\"
    Stats hp=5 target=#1
    entity \"Scope\"
  - at \"Light\"
  entity \"Extra\"
    Look at=1.5 -2 tint=#ff8000ff mood=angry n=7
";

fn ship_world() -> World {
    let mut w = world();
    w.load_text(&SHIP.replace("  - Tag\n", "")).unwrap();
    w
}

/// Writes `w` in every shape and reads each back into a fresh world.
fn copies(w: &World) -> Vec<(String, World)> {
    let mut out = Vec::new();
    let mut load = |label: &str, doc: Document| {
        let mut v = world();
        v.load_data(&doc, doc.root(), &MapOptions::strict()).unwrap_or_else(|e| panic!("{label}: {e}"));
        out.push((label.to_string(), v));
    };
    let d = w.to_data();
    let nonfinite = WriteOptions { non_finite: brightkiln::data::NonFinite::Error, ..WriteOptions::compact() };
    if let Ok(json) = d.to_json(d.root(), &nonfinite) {
        load("json", Document::parse_json(&json).unwrap());
        let pretty = d.to_json(d.root(), &WriteOptions::pretty()).unwrap();
        load("json pretty", Document::parse_json(&pretty).unwrap());
    }
    let bin = d.to_binary(d.root(), &WriteOptions::default()).unwrap();
    load("binary", Document::read_binary(&bin, &ReadOptions::default()).unwrap());
    let x = w.to_element().unwrap();
    for (label, opts) in [("xml", WriteOptions::compact()), ("xml pretty", WriteOptions::pretty())] {
        let text = x.to_xml(x.root(), &opts).unwrap();
        load(label, Document::parse_xml(&text).unwrap_or_else(|e| panic!("{label}: {e}\n{text}")));
    }
    out
}

fn check_round_trip(w: &World) {
    let text = w.to_text();
    let d = w.to_data();
    for (label, v) in copies(w) {
        assert_eq!(v.to_text(), text, "{label}");
        assert_eq!(v.to_text_flat(), w.to_text_flat(), "{label}");
        let e = v.to_data();
        assert!(e.same(e.root(), &d, d.root()), "{label}");
    }
}

const SHIP_JSON: &str = r##"{"format":"brightkiln-world","version":1,"prefabs":{"Ship":{"id":1,"components":{"Stats":{"hp":10,"speed":2.0,"target":1,"label":"ship"}},"children":[{"id":2,"name":"Gun","components":{"Stats":{"hp":3,"target":1}}},{"name":"Light","components":{"Tag":{"on":true}}}]}},"entities":[{"name":"Player","prefab":"Ship","components":{"Stats":{"speed":2.5}},"at":{"Gun":{"name":"Big gun","components":{"Stats":{"hp":5}},"children":[{"name":"Scope"}]},"Light":{"removed":true}},"children":[{"name":"Extra","components":{"Look":{"at":[1.5,-2.0],"tint":"#ff8000ff","mood":"angry","n":7}}}]}]}"##;

const SHIP_XML: &str = r##"<world format="brightkiln-world" version="1"><prefab name="Ship" id="1"><Stats hp="10" speed="2.0" target="1" label="ship"/><entity id="2" name="Gun"><Stats hp="3" target="1"/></entity><entity name="Light"><Tag on="true"/></entity></prefab><entity name="Player" prefab="Ship"><Stats speed="2.5"/><at path="Gun" name="Big gun"><Stats hp="5"/><entity name="Scope"/></at><at path="Light" removed="true"/><entity name="Extra"><Look tint="#ff8000ff" mood="angry" n="7"><at x="1.5" y="-2.0"/></Look></entity></entity></world>"##;

#[test]
fn shapes_are_as_documented() {
    let w = ship_world();
    assert_eq!(w.to_json(&WriteOptions::compact()).unwrap(), SHIP_JSON);
    let x = w.to_element().unwrap();
    assert_eq!(x.to_xml(x.root(), &WriteOptions::compact()).unwrap(), SHIP_XML);
    // Flat: no prefabs, the instance in full.
    let flat = w.to_data_flat();
    let root = flat.node(flat.root()).unwrap();
    assert!(root.get("prefabs").is_none());
    assert!(root.get("entities").unwrap().at(0).unwrap().get("prefab").is_none());
    let fx = w.to_element_flat().unwrap();
    assert!(!fx.to_xml(fx.root(), &WriteOptions::compact()).unwrap().contains("<prefab"));
    let mut v = world();
    v.load_data(&flat, flat.root(), &MapOptions::strict()).unwrap();
    assert_eq!(v.to_text(), w.to_text_flat());
    // An empty world.
    assert_eq!(
        world().to_json(&WriteOptions::compact()).unwrap(),
        r#"{"format":"brightkiln-world","version":1,"entities":[]}"#
    );
}

#[test]
fn ship_round_trips_in_every_shape() {
    check_round_trip(&ship_world());
}

#[test]
fn files_in_every_format() {
    let w = ship_world();
    let dir = std::env::temp_dir().join(format!("bk_worlddata_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (f, ext) in [(Format::Json, "json"), (Format::Xml, "xml"), (Format::Binary, "bin")] {
        let path = dir.join(format!("w.{ext}"));
        w.save_data(&path, f, &WriteOptions::pretty()).unwrap();
        let mut v = world();
        let roots = v.load_data_file(&path, f, &ReadOptions::default()).unwrap();
        assert_eq!(roots.len(), 1);
        assert_eq!(v.to_text(), w.to_text(), "{ext}");
    }
    let path = dir.join("w.csv");
    assert_eq!(
        w.save_data(&path, Format::Csv, &WriteOptions::default()).unwrap_err().to_string(),
        "a world cannot be written as CSV"
    );
    let mut v = world();
    let e = v.load_data_file(&path, Format::Csv, &ReadOptions::default()).unwrap_err();
    assert_eq!(e.to_string(), "a world cannot be read from CSV");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn loading_adds_after_existing_roots_and_redefines_prefabs() {
    let mut w = ship_world();
    let json = w.to_json(&WriteOptions::compact()).unwrap();
    let first = w.roots();
    let made = w.load_json(&json).unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(w.roots().len(), first.len() + 1);
    assert_eq!(w.prefab_of(made[0]).as_deref(), Some("Ship"));
    // A redefinition through data updates live instances where they hold the old value.
    let stats = w.component_named("Stats").unwrap();
    let doc = r#"{"format": "brightkiln-world", "version": 1,
        "prefabs": {"Ship": {"components": {"Stats": {"hp": 99}}}}}"#;
    assert!(w.load_json(doc).unwrap().is_empty());
    assert_eq!(w.get_field(made[0], stats, 0).unwrap(), Value::I32(99));
    assert_eq!(w.get_field(made[0], stats, 1).unwrap(), Value::F32(2.5), "the override stays");
}

fn load_err(json: &str) -> String {
    let mut w = world();
    let before = w.to_text();
    let e = w.load_json(json).unwrap_err().to_string();
    assert_eq!(w.to_text(), before, "an error changes nothing");
    e
}

const HEAD: &str = r#"{"format": "brightkiln-world", "version": 1, "#;

#[test]
fn json_errors_have_places_and_paths() {
    let p = r#""prefabs": {"P": {"children": [{"name": "A"}]}},"#;
    let t = r#""prefabs": {"P": {"components": {"Tag": {}}}},"#;
    let cases: Vec<(String, &str)> = vec![
        (r#"{"format": "x", "version": 1}"#.into(), r#"line 1, column 12: expected "format": "brightkiln-world""#),
        (
            r#"{"format": "brightkiln-world", "version": 2}"#.into(),
            "line 1, column 43: world data of version 2 is newer than this library",
        ),
        (r#"{"format": "brightkiln-world"}"#.into(), r#"line 1, column 1: expected "version": 1"#),
        (format!(r#"{HEAD}"entites": []}}"#), r#"line 1, column 57: unknown key "entites""#),
        (
            format!(r#"{HEAD}"entities": [{{"componets": {{}}}}]}}"#),
            r#"line 1, column 73: entities[0]: unknown key "componets""#,
        ),
        (
            format!(r#"{HEAD}"entities": [{{"components": {{"Nope": {{}}}}}}]}}"#),
            "line 1, column 83: entities[0].components: unknown component Nope",
        ),
        (
            format!(r#"{HEAD}"entities": [{{"components": {{"Stats": {{"hp": "x"}}}}}}]}}"#),
            "line 1, column 91: entities[0].components.Stats.hp: expected an integer, found a string",
        ),
        (
            format!(r#"{HEAD}"entities": [{{"components": {{"Stats": {{"hpp": 1}}}}}}]}}"#),
            r#"line 1, column 92: entities[0].components.Stats: unknown field "hpp""#,
        ),
        (
            format!(r#"{HEAD}"entities": [{{"components": {{"Stats": {{"target": 7}}}}}}]}}"#),
            "line 1, column 95: entities[0].components.Stats.target: no entity 7 in this document",
        ),
        (
            format!(r#"{HEAD}"entities": [{{"id": 1}}, {{"id": 1}}]}}"#),
            "line 1, column 77: entities[1].id: id 1 is used twice",
        ),
        (
            format!(r#"{HEAD}"entities": [{{"id": 0}}]}}"#),
            "line 1, column 66: entities[0].id: an id is a whole number from 1 to 4294967295",
        ),
        (
            format!(r#"{HEAD}"entities": [{{"prefab": "Ship"}}]}}"#),
            r#"line 1, column 70: entities[0].prefab: no prefab "Ship""#,
        ),
        (
            format!(r#"{HEAD}"entities": [{{"remove": ["Tag"]}}]}}"#),
            r#"line 1, column 70: entities[0]: remove needs an entity made from a prefab (one with "prefab")"#,
        ),
        (
            format!(r#"{HEAD}"entities": [{{"at": {{"A": {{}}}}}}]}}"#),
            r#"line 1, column 66: entities[0]: at needs an entity made from a prefab (one with "prefab")"#,
        ),
        (
            format!(r#"{HEAD}{p} "entities": [{{"prefab": "P", "at": {{"B": {{}}}}}}]}}"#),
            r#"line 1, column 136: entities[0].at.B: the prefab has no child "B""#,
        ),
        (
            format!(r#"{HEAD}{p} "entities": [{{"prefab": "P", "at": {{"A": {{"removed": true, "name": "x"}}}}}}]}}"#),
            "line 1, column 136: entities[0].at.A: a removed child has nothing under it",
        ),
        (
            format!(r#"{HEAD}{t} "entities": [{{"prefab": "P", "remove": ["Tag", "Tag"]}}]}}"#),
            "line 1, column 140: entities[0].remove[1]: component Tag is removed twice",
        ),
        (
            format!(r#"{HEAD}{t} "entities": [{{"prefab": "P", "components": {{"Tag": {{}}}}, "remove": ["Tag"]}}]}}"#),
            "line 1, column 160: entities[0].remove[0]: component Tag is both given and removed",
        ),
        (
            format!(r#"{HEAD}"prefabs": {{"P": {{"prefab": "P"}}}}}}"#),
            r#"line 1, column 74: prefabs.P.prefab: prefab "P" uses itself"#,
        ),
        (
            format!(r#"{HEAD}"prefabs": {{"P": {{"name": "x"}}}}}}"#),
            r#"line 1, column 72: prefabs.P: unknown key "name""#,
        ),
        (
            format!(r#"{HEAD}"prefabs": {{"P": {{"components": {{"Stats": {{"target": 3}}}}}}}}}}"#),
            "line 1, column 99: prefabs.P.components.Stats.target: no entity 3 in this document",
        ),
        (
            format!(r#"{HEAD}{p} "entities": [{{"prefab": "P", "at": {{"A/": {{}}}}}}]}}"#),
            r#"line 1, column 137: entities[0].at: bad child path "A/" (names joined by /, or [index])"#,
        ),
        (
            format!(r#"{HEAD}"entities": [{{"components": {{"Look": {{"mood": "sad"}}}}}}]}}"#),
            r#"line 1, column 92: entities[0].components.Look.mood: "sad" is not one of: calm, angry"#,
        ),
        (
            format!(r#"{HEAD}"prefabs": {{"": {{}}}}}}"#),
            "line 1, column 62: prefabs[\"\"]: a prefab name cannot be empty",
        ),
        (format!(r#"{HEAD}"entities": {{}}}}"#), "line 1, column 58: entities: expected an array, found an object"),
        ("[1]".into(), "line 1, column 1: expected a world object or a <world> element, found an array"),
    ];
    let mut bad = Vec::new();
    for (json, want) in cases {
        let got = load_err(&json);
        if got != want {
            bad.push(format!("{json}\n  got:  {got}\n  want: {want}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn unknown_fields_follow_the_options() {
    let json = format!(r#"{HEAD}"entities": [{{"components": {{"Stats": {{"hp": 4, "mana": 1}}}}}}]}}"#);
    let doc = Document::parse_json(&json).unwrap();
    let mut w = world();
    let roots = w.load_data(&doc, doc.root(), &MapOptions::default()).unwrap();
    let stats = w.component_named("Stats").unwrap();
    assert_eq!(w.get_field(roots[0], stats, 0).unwrap(), Value::I32(4));
    let e = w.load_data(&doc, doc.root(), &MapOptions::strict()).unwrap_err();
    assert_eq!(e.to_string(), r#"line 1, column 102: entities[0].components.Stats: unknown field "mana""#);
    // The world's own keys are checked whatever the options.
    let doc = Document::parse_json(&format!(r#"{HEAD}"entities": [{{"kids": []}}]}}"#)).unwrap();
    assert!(w.load_data(&doc, doc.root(), &MapOptions::default()).is_err());
}

fn xml_err(xml: &str) -> String {
    let doc = Document::parse_xml(xml).unwrap();
    let mut w = world();
    let e = w.load_data(&doc, doc.root(), &MapOptions::strict()).unwrap_err().to_string();
    assert!(w.roots().is_empty());
    e
}

#[test]
fn xml_errors_have_places_and_paths() {
    let w = r#"<world format="brightkiln-world" version="1">"#;
    let cases: Vec<(String, &str)> = vec![
        ("<w/>".into(), "line 1, column 1: expected a <world> element, found <w>"),
        (r#"<world version="1"/>"#.into(), r#"line 1, column 1: expected format="brightkiln-world""#),
        (
            r#"<world format="brightkiln-world" version="3"/>"#.into(),
            "line 1, column 34: world data of version 3 is newer than this library",
        ),
        (format!(r#"{w}<thing/></world>"#), "line 1, column 46: unknown element <thing>"),
        (format!(r#"{w}hello</world>"#), "line 1, column 46: unexpected text"),
        (format!(r#"{w}<entity size="2"/></world>"#), r#"line 1, column 54: entity[0]: unknown attribute "size""#),
        (
            format!(r#"{w}<entity/><entity><Nope/></entity></world>"#),
            "line 1, column 63: entity[1]: unknown component Nope",
        ),
        (
            format!(r#"{w}<entity><Stats hp="x"/></entity></world>"#),
            "line 1, column 61: entity[0].Stats.hp: expected an integer, found \"x\"",
        ),
        (
            format!(r#"{w}<entity><Stats><mana>1</mana></Stats></entity></world>"#),
            r#"line 1, column 61: entity[0].Stats: unknown field "mana""#,
        ),
        (
            format!(r#"{w}<entity><remove component="Tag"/></entity></world>"#),
            "line 1, column 54: entity[0]: remove needs an entity made from a prefab (one with a prefab attribute)",
        ),
        (
            format!(r#"{w}<entity id="1"/><entity id="1"/></world>"#),
            "line 1, column 70: entity[1].id: id 1 is used twice",
        ),
        (
            format!(r#"{w}<entity><Stats target="4"/></entity></world>"#),
            "line 1, column 61: entity[0].Stats.target: no entity 4 in this document",
        ),
        (
            format!(
                r#"{w}<prefab name="P"><entity name="A"/></prefab><entity prefab="P"><at path="A" removed="true"><Tag/></at></entity></world>"#
            ),
            "line 1, column 109: entity[0].at[0]: a removed child has nothing under it",
        ),
        (
            format!(r#"{w}<entity><component name="Tag"><Look/></component></entity></world>"#),
            "line 1, column 76: entity[0].component[0]: a component element holds one <Tag> element",
        ),
    ];
    let mut bad = Vec::new();
    for (xml, want) in cases {
        let got = xml_err(&xml);
        if got != want {
            bad.push(format!("{xml}\n  got:  {got}\n  want: {want}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn reserved_component_names_and_special_values() {
    let mut w = world();
    let ent = w.register_dynamic("entity", &[FieldDef::new("x", FieldKind::I32)]).unwrap();
    let stats = w.component_named("Stats").unwrap();
    let look = w.component_named("Look").unwrap();
    let e = named(&mut w, "a \"q\" <&> é", None);
    w.add_id(e, ent).unwrap();
    w.set_field(e, ent, 0, &Value::I32(-3)).unwrap();
    w.add_id(e, stats).unwrap();
    w.set_field(e, stats, 1, &Value::F32(f32::NAN)).unwrap();
    w.set_field(e, stats, 3, &Value::Text("line\nnext\t\"x\" <y> & z".into())).unwrap();
    w.add_id(e, look).unwrap();
    w.set_field(e, look, 0, &Value::Vec2(brightkiln::collide::Vec2::new(-0.0, f32::INFINITY))).unwrap();
    let x = w.to_element().unwrap();
    let xml = x.to_xml(x.root(), &WriteOptions::compact()).unwrap();
    assert!(xml.contains(r#"<component name="entity"><entity x="-3"/></component>"#), "{xml}");
    assert!(xml.contains(r#"target="""#), "{xml}");
    let d = w.to_data();
    let back = |doc: &Document| {
        let mut v = world();
        v.register_dynamic("entity", &[FieldDef::new("x", FieldKind::I32)]).unwrap();
        v.load_data(doc, doc.root(), &MapOptions::strict()).unwrap();
        let e = v.to_data();
        assert!(e.same(e.root(), &d, d.root()), "{}", e.to_json(e.root(), &WriteOptions::pretty()).unwrap());
    };
    back(&Document::parse_xml(&xml).unwrap());
    back(&Document::parse_xml(&x.to_xml(x.root(), &WriteOptions::pretty()).unwrap()).unwrap());
    let bin = d.to_binary(d.root(), &WriteOptions::default()).unwrap();
    back(&Document::read_binary(&bin, &ReadOptions::default()).unwrap());
    // JSON cannot hold NaN unless asked to write null.
    assert!(w.to_json(&WriteOptions::compact()).is_err());
    // A character XML cannot hold.
    w.set_field(e, stats, 3, &Value::Text("\u{1}".into())).unwrap();
    assert!(w.to_element().and_then(|x| x.to_xml(x.root(), &WriteOptions::compact())).is_err());
}

#[test]
fn entity_fields_holding_no_entity_override_the_prefab() {
    let mut w = ship_world();
    let stats = w.component_named("Stats").unwrap();
    let a = w.instantiate("Ship", None).unwrap();
    w.set_field(a, stats, 2, &Value::Entity(Entity::default())).unwrap();
    assert!(w.to_text().contains("target=none"));
    check_round_trip(&w);
}

// ---- random worlds with prefabs round trip through every shape ----

#[derive(Clone, Debug)]
enum Edit {
    Hp(usize, i32),
    Speed(usize, f32),
    Target(usize, usize),
    Remove(usize),
    AddTag(usize),
    Look(usize, f32, u8),
    Destroy(usize),
    Extra(usize),
    Rename(usize, u8),
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (0..20usize, -5..5i32).prop_map(|(a, b)| Edit::Hp(a, b)),
        (0..20usize, prop_oneof![Just(-0.0f32), Just(0.5f32), Just(f32::NAN), -10.0..10.0f32])
            .prop_map(|(a, b)| Edit::Speed(a, b)),
        (0..20usize, 0..20usize).prop_map(|(a, b)| Edit::Target(a, b)),
        (0..20usize).prop_map(Edit::Remove),
        (0..20usize).prop_map(Edit::AddTag),
        (0..20usize, -1e6..1e6f32, any::<u8>()).prop_map(|(a, b, c)| Edit::Look(a, b, c)),
        (0..20usize).prop_map(Edit::Destroy),
        (0..20usize).prop_map(Edit::Extra),
        (0..20usize, 0..4u8).prop_map(|(a, b)| Edit::Rename(a, b)),
    ]
}

fn everything(w: &World) -> Vec<Entity> {
    let mut out = Vec::new();
    let mut stack: Vec<Entity> = w.roots().into_iter().rev().collect();
    while let Some(e) = stack.pop() {
        out.push(e);
        stack.extend(w.children(e).into_iter().rev());
    }
    out
}

fn apply(w: &mut World, ed: &Edit) {
    let (stats, tag, look) =
        (w.component_named("Stats").unwrap(), w.component_named("Tag").unwrap(), w.component_named("Look").unwrap());
    let all = everything(w);
    if all.is_empty() {
        return;
    }
    let pick = |i: usize| all[i % all.len()];
    match *ed {
        Edit::Hp(i, v) => {
            let _ = w.add_id(pick(i), stats);
            w.set_field(pick(i), stats, 0, &Value::I32(v)).unwrap();
        }
        Edit::Speed(i, v) => {
            let _ = w.add_id(pick(i), stats);
            w.set_field(pick(i), stats, 1, &Value::F32(v)).unwrap();
        }
        Edit::Target(i, j) => {
            let _ = w.add_id(pick(i), stats);
            w.set_field(pick(i), stats, 2, &Value::Entity(pick(j))).unwrap();
        }
        Edit::Remove(i) => {
            let _ = w.remove_id(pick(i), stats);
        }
        Edit::AddTag(i) => {
            let _ = w.add_id(pick(i), tag);
        }
        Edit::Look(i, x, c) => {
            let _ = w.add_id(pick(i), look);
            w.set_field(pick(i), look, 0, &Value::Vec2(brightkiln::collide::Vec2::new(x, -x / 3.0))).unwrap();
            w.set_field(pick(i), look, 1, &Value::Color(brightkiln::Color::new(c, 255 - c, c / 2, 255))).unwrap();
            w.set_field(pick(i), look, 2, &Value::Enum(u32::from(c % 2))).unwrap();
            w.set_field(pick(i), look, 3, &Value::U32(u32::from(c) * 1000)).unwrap();
        }
        Edit::Destroy(i) => {
            if all.len() > 3 {
                w.destroy(pick(i));
            }
        }
        Edit::Extra(i) => {
            named(w, "X", Some(pick(i)));
        }
        Edit::Rename(i, k) => match k {
            0 => {
                w.remove::<Name>(pick(i));
            }
            _ => {
                w.insert(pick(i), Name::new(["", "A", "B/C", "[1]"][k as usize]));
            }
        },
    }
}

fn round_trip(shape: Vec<u8>, instances: usize, edits: Vec<Edit>, variant: bool) {
    let mut w = world();
    let stats = w.component_named("Stats").unwrap();
    let root = w.spawn();
    w.add_id(root, stats).unwrap();
    let mut nodes = vec![root];
    for (i, b) in shape.iter().enumerate() {
        let parent = nodes[*b as usize % nodes.len()];
        let c = named(&mut w, ["A", "B", "A"][i % 3], Some(parent));
        if b % 2 == 0 {
            w.add_id(c, stats).unwrap();
            w.set_field(c, stats, 2, &Value::Entity(nodes[*b as usize % nodes.len()])).unwrap();
        }
        nodes.push(c);
    }
    w.define_prefab("P", root).unwrap();
    for _ in 0..instances {
        w.instantiate("P", None).unwrap();
    }
    let half = edits.len() / 2;
    for ed in &edits[..half] {
        apply(&mut w, ed);
    }
    if variant {
        if let Some(&r) = w.roots().iter().find(|&&r| w.prefab_of(r).is_some()) {
            if w.define_prefab("Q", r).is_ok() {
                w.instantiate("Q", None).unwrap();
            }
        }
    }
    for ed in &edits[half..] {
        apply(&mut w, ed);
    }
    check_round_trip(&w);
}

proptest! {
    #[test]
    fn random_prefab_worlds_round_trip_in_every_shape(
        shape in proptest::collection::vec(any::<u8>(), 0..6),
        instances in 0..4usize,
        edits in proptest::collection::vec(edit(), 0..12),
        variant in any::<bool>(),
    ) {
        round_trip(shape, instances, edits, variant);
    }
}

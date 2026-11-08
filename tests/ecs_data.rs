//! 0.32 piece 3b2: ECS components as data documents.

use brightkiln::collide::Vec2;
use brightkiln::data::{self, Document, MapOptions, Unknown, WriteOptions};
use brightkiln::ecs::{ComponentId, EcsError, Entity, EntityMap, FieldDef, FieldKind, Transform2D, Value, World};
use brightkiln::Color;
use proptest::prelude::*;

fn kinds() -> Vec<FieldDef> {
    vec![
        FieldDef::new("on", FieldKind::Bool),
        FieldDef::new("hp", FieldKind::I32),
        FieldDef::new("gold", FieldKind::U32),
        FieldDef::new("speed", FieldKind::F32),
        FieldDef::new("pos", FieldKind::Vec2),
        FieldDef::new("tint", FieldKind::Color),
        FieldDef::new("target", FieldKind::Entity),
        FieldDef::new("mood", FieldKind::Enum(vec!["calm".into(), "angry".into(), "sleepy".into()])),
        FieldDef::new("label", FieldKind::Text),
    ]
}

fn setup() -> (World, ComponentId, Vec<Entity>) {
    let mut w = World::new();
    let id = w.register_dynamic("Stats", &kinds()).unwrap();
    let es = (0..3).map(|_| w.spawn()).collect();
    (w, id, es)
}

fn json(w: &mut World, e: Entity, id: ComponentId, text: &str, map: &EntityMap, o: &MapOptions) -> Result<(), String> {
    let doc = Document::parse_json(text).unwrap();
    w.component_from_data(e, id, doc.node(doc.root()).unwrap(), map, o).map_err(|e| e.to_string())
}

#[test]
fn writes_every_kind() {
    let (mut w, id, es) = setup();
    w.add_id(es[0], id).unwrap();
    let set = |w: &mut World, f: usize, v: Value| w.set_field(es[0], id, f, &v).unwrap();
    set(&mut w, 0, Value::Bool(true));
    set(&mut w, 1, Value::I32(-5));
    set(&mut w, 2, Value::U32(4_000_000_000));
    set(&mut w, 3, Value::F32(0.1));
    set(&mut w, 4, Value::Vec2(Vec2 { x: 1.0, y: -2.5 }));
    set(&mut w, 5, Value::Color(Color::new(255, 0, 16, 128)));
    set(&mut w, 6, Value::Entity(es[2]));
    set(&mut w, 7, Value::Enum(2));
    set(&mut w, 8, Value::Text("hi \"there\"".into()));
    let mut map = EntityMap::new();
    assert_eq!(map.insert(es[2]), 1);
    assert_eq!(map.insert(es[2]), 1);
    let v = w.component_to_data(es[0], id, &map).unwrap();
    let text = data::to_json(&v, &WriteOptions::compact()).unwrap();
    assert_eq!(
        text,
        concat!(
            r##"{"on":true,"hp":-5,"gold":4000000000,"speed":0.1,"pos":[1.0,-2.5],"tint":"#ff001080","##,
            r#""target":1,"mood":"sleepy","label":"hi \"there\""}"#
        )
    );
    // Not in the map, then dead: null.
    let v = w.component_to_data(es[0], id, &EntityMap::new()).unwrap();
    assert!(data::to_json(&v, &WriteOptions::compact()).unwrap().contains(r#""target":null"#));
    w.destroy(es[2]);
    let v = w.component_to_data(es[0], id, &map).unwrap();
    assert!(data::to_json(&v, &WriteOptions::compact()).unwrap().contains(r#""target":null"#));
    // Errors.
    assert_eq!(w.component_to_data(es[1], id, &map), Err(EcsError::Missing));
    assert_eq!(w.component_to_data(es[2], id, &map), Err(EcsError::DeadEntity));
    assert_eq!(w.component_to_data(es[0], ComponentId(999), &map), Err(EcsError::UnknownComponent));
}

#[test]
fn reads_add_and_keep() {
    let (mut w, id, es) = setup();
    let mut map = EntityMap::new();
    assert!(map.bind(7, es[1]));
    assert!(!map.bind(7, es[2]) && !map.bind(8, es[1]) && !map.bind(0, es[2]));
    let o = MapOptions::default();
    json(&mut w, es[0], id, r#"{"hp": 12, "target": 7, "mood": "angry"}"#, &map, &o).unwrap();
    assert!(w.has_id(es[0], id));
    assert_eq!(w.get_field(es[0], id, 1).unwrap(), Value::I32(12));
    assert_eq!(w.get_field(es[0], id, 6).unwrap(), Value::Entity(es[1]));
    assert_eq!(w.get_field(es[0], id, 7).unwrap(), Value::Enum(1));
    assert_eq!(w.get_field(es[0], id, 8).unwrap(), Value::Text(String::new()));
    // Missing fields keep their values; null clears an entity.
    json(&mut w, es[0], id, r#"{"label": "x", "target": null}"#, &map, &o).unwrap();
    assert_eq!(w.get_field(es[0], id, 1).unwrap(), Value::I32(12));
    assert_eq!(w.get_field(es[0], id, 6).unwrap(), Value::Entity(Entity::default()));
    assert_eq!(w.get_field(es[0], id, 8).unwrap(), Value::Text("x".into()));
    // Next free number.
    assert_eq!(map.insert(es[0]), 8);
    assert_eq!(map.entries(), vec![(7, es[1]), (8, es[0])]);
    assert_eq!(map.local(es[2]), None);
    assert_eq!(map.entity(8), Some(es[0]));
}

#[test]
fn read_errors_change_nothing() {
    let (mut w, id, es) = setup();
    let map = EntityMap::new();
    let o = MapOptions::default();
    let cases = [
        (r#"{"hp": 3000000000}"#, "line 1, column 8: hp: out of range for i32: 3000000000"),
        (r#"{"gold": -1}"#, "line 1, column 10: gold: out of range for u32: -1"),
        (r#"{"speed": 1e39}"#, "line 1, column 11: speed: out of range for f32: 1e39"),
        (r#"{"pos": [1]}"#, "line 1, column 9: pos: expected 2 items, found 1"),
        (
            r#"{"tint": "red"}"#,
            r##"line 1, column 10: tint: expected a color ("#rrggbbaa" or [r, g, b, a]), found "red""##,
        ),
        (r#"{"mood": "happy"}"#, r#"line 1, column 10: mood: "happy" is not one of: calm, angry, sleepy"#),
        (r#"{"mood": 1}"#, "line 1, column 10: mood: expected a string, found an int"),
        (r#"{"target": 7}"#, "line 1, column 12: target: no entity 7 in this document"),
        (r#"{"on": "yes"}"#, "line 1, column 8: on: expected a bool, found a string"),
        (r#"[1]"#, "line 1, column 1: expected an object, found an array"),
    ];
    for (text, want) in cases {
        let full = format!(r#"{{"label": "z", {}"#, &text[1..]);
        let full = if text.starts_with('[') { text.to_string() } else { full };
        let err = json(&mut w, es[0], id, &full, &map, &o).unwrap_err();
        // The label entry shifts columns; compare the message after the position.
        let tail = |s: &str| s.split_once(": ").map(|x| x.1.to_string()).unwrap_or_default();
        assert_eq!(tail(&err), tail(want), "{full}");
        assert!(!w.has_id(es[0], id), "{full}");
        assert_eq!(json(&mut w, es[0], id, text, &map, &o).unwrap_err(), want);
    }
    let strict = MapOptions { unknown_fields: Unknown::Error, ..o };
    assert_eq!(
        json(&mut w, es[0], id, r#"{"hpp": 1}"#, &map, &strict).unwrap_err(),
        r#"line 1, column 9: unknown field "hpp""#
    );
    json(&mut w, es[0], id, r#"{"hpp": 1}"#, &map, &o).unwrap();
    assert_eq!(
        json(&mut w, es[0], ComponentId(999), "{}", &map, &o).unwrap_err(),
        "line 1, column 1: no component 999"
    );
    w.destroy(es[2]);
    assert_eq!(json(&mut w, es[2], id, "{}", &map, &o).unwrap_err(), "line 1, column 1: the entity is not alive");
    // from_text reads strings.
    json(&mut w, es[1], id, r#"{"hp": " 4 ", "on": "true"}"#, &map, &MapOptions::lenient()).unwrap();
    assert_eq!(w.get_field(es[1], id, 1).unwrap(), Value::I32(4));
}

#[test]
fn rust_components_and_xml() {
    let mut w = World::new();
    let id = w.component_id::<Transform2D>().unwrap();
    let e = w.spawn();
    let doc = Document::parse_xml(
        r#"<Transform2D angle="45"><pos x="1" y="2"/><scale>3</scale><scale>4</scale></Transform2D>"#,
    )
    .unwrap();
    let el = doc.node(doc.xml_element().unwrap()).unwrap();
    w.component_from_data(e, id, el, &EntityMap::new(), &MapOptions::default()).unwrap();
    let t = w.get::<Transform2D>(e).unwrap();
    assert_eq!((t.pos, t.angle, t.scale), (Vec2 { x: 1.0, y: 2.0 }, 45.0, Vec2 { x: 3.0, y: 4.0 }));
    let v = w.component_to_data(e, id, &EntityMap::new()).unwrap();
    assert_eq!(
        data::to_json(&v, &WriteOptions::compact()).unwrap(),
        r#"{"pos":[1.0,2.0],"angle":45.0,"scale":[3.0,4.0]}"#
    );
    let text = data::to_xml(&v, "Transform2D", &WriteOptions::compact()).unwrap();
    let e2 = w.spawn();
    let doc = Document::parse_xml(&text).unwrap();
    w.component_from_data(
        e2,
        id,
        doc.node(doc.xml_element().unwrap()).unwrap(),
        &EntityMap::new(),
        &MapOptions::default(),
    )
    .unwrap();
    assert_eq!(w.get::<Transform2D>(e2).unwrap().scale, Vec2 { x: 3.0, y: 4.0 });
}

// ---- round trips through every format --------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Vals {
    on: bool,
    hp: i32,
    gold: u32,
    speed: f32,
    pos: (f32, f32),
    tint: [u8; 4],
    target: Option<usize>,
    mood: u32,
    label: String,
}

fn finite32() -> impl Strategy<Value = f32> {
    any::<f32>().prop_filter("finite", |x| x.is_finite())
}

fn vals() -> impl Strategy<Value = Vals> {
    (
        (any::<bool>(), any::<i32>(), any::<u32>(), finite32(), finite32(), finite32()),
        (any::<[u8; 4]>(), proptest::option::of(0usize..3), 0u32..3, "[ -~\u{e9}\u{4e2d}\t\n]{0,10}"),
    )
        .prop_map(|((on, hp, gold, speed, x, y), (tint, target, mood, label))| Vals {
            on,
            hp,
            gold,
            speed,
            pos: (x, y),
            tint,
            target,
            mood,
            label,
        })
}

fn check_vals(v: Vals) {
    let (mut w, id, es) = setup();
    let mut map = EntityMap::new();
    for &e in &es {
        map.insert(e);
    }
    let a = w.spawn();
    w.add_id(a, id).unwrap();
    let fields = [
        Value::Bool(v.on),
        Value::I32(v.hp),
        Value::U32(v.gold),
        Value::F32(v.speed),
        Value::Vec2(Vec2 { x: v.pos.0, y: v.pos.1 }),
        Value::Color(Color::new(v.tint[0], v.tint[1], v.tint[2], v.tint[3])),
        Value::Entity(v.target.map_or(Entity::default(), |i| es[i])),
        Value::Enum(v.mood),
        Value::Text(v.label.clone()),
    ];
    for (f, x) in fields.iter().enumerate() {
        w.set_field(a, id, f, x).unwrap();
    }
    let value = w.component_to_data(a, id, &map).unwrap();
    let docs = [
        Document::parse_json(&data::to_json(&value, &WriteOptions::pretty()).unwrap()).unwrap(),
        Document::from_value(&value).unwrap(),
        Document::read_binary(&data::to_binary(&value, &WriteOptions::default()).unwrap(), &Default::default())
            .unwrap(),
        Document::parse_xml(&data::to_xml(&value, "Stats", &WriteOptions::pretty()).unwrap()).unwrap(),
    ];
    for (i, doc) in docs.iter().enumerate() {
        let node = if i == 3 { doc.xml_element().unwrap() } else { doc.root() };
        let b = w.spawn();
        w.component_from_data(b, id, doc.node(node).unwrap(), &map, &MapOptions::default()).unwrap();
        for (f, x) in fields.iter().enumerate() {
            let got = w.get_field(b, id, f).unwrap();
            match (x, &got) {
                (Value::F32(p), Value::F32(q)) => assert_eq!(p.to_bits(), q.to_bits()),
                (Value::Vec2(p), Value::Vec2(q)) => {
                    assert_eq!((p.x.to_bits(), p.y.to_bits()), (q.x.to_bits(), q.y.to_bits()))
                }
                _ => assert_eq!(x, &got, "format {i}, field {f}"),
            }
        }
    }
}

proptest! {
    #[test]
    fn components_round_trip(v in vals()) {
        check_vals(v);
    }
}

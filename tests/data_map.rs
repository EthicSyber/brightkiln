//! 0.32 piece 3b1: mapping between documents and Rust types.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use brightkiln::collide::Vec2;
use brightkiln::data::{
    self, BinaryWriter, Bytes, CsvOptions, DataError, DocBuilder, Document, Duplicates, Event, FromData, JsonWriter,
    MapOptions, Pos, ReadOptions, ToData, Unknown, Value, WriteOptions, XmlWriter,
};
use brightkiln::{bk_data_enum, bk_data_struct, Color};
use proptest::prelude::*;

fn json<T: FromData>(text: &str) -> Result<T, String> {
    data::from_json(text, &MapOptions::default()).map_err(|e| e.to_string())
}

fn lenient<T: FromData>(text: &str) -> Result<T, String> {
    data::from_json(text, &MapOptions::lenient()).map_err(|e| e.to_string())
}

fn out<T: ToData + ?Sized>(v: &T) -> String {
    data::to_json(v, &WriteOptions::compact()).unwrap()
}

#[derive(Debug, PartialEq, Clone)]
struct Item {
    name: String,
    count: u32,
}
bk_data_struct!(Item { name, count = 1 });

#[derive(Debug, PartialEq, Clone)]
struct Player {
    name: String,
    hp: i32,
    pos: Vec2,
    tint: Color,
    items: Vec<Item>,
    nick: Option<String>,
    level: Level,
    cache: Vec<u8>,
}
bk_data_struct!(Player { name, hp = 100, pos as "position", tint = Color::new(255, 255, 255, 255), items = Vec::new(),
    nick, level = Level::Easy, skip cache = vec![9] });

#[derive(Debug, PartialEq, Clone, Copy)]
enum Level {
    Easy,
    Hard,
    Nightmare,
}
bk_data_enum!(Level { Easy as "easy", Hard as "hard", Nightmare });

#[derive(Debug, PartialEq)]
struct Odd {
    max_hp: i32,
    r#type: String,
}
bk_data_struct!(Odd { max_hp as "max hp", r#type as "type" });

#[test]
fn integers() {
    assert_eq!(json::<u8>("255"), Ok(255));
    assert_eq!(json::<u8>("300"), Err("line 1, column 1: out of range for u8: 300".into()));
    assert_eq!(json::<i8>("-129"), Err("line 1, column 1: out of range for i8: -129".into()));
    assert_eq!(json::<u32>("-1"), Err("line 1, column 1: out of range for u32: -1".into()));
    assert_eq!(json::<u64>("18446744073709551615"), Ok(u64::MAX));
    assert_eq!(
        json::<u64>("18446744073709551616"),
        Err("line 1, column 1: out of range for u64: 18446744073709551616".into())
    );
    assert_eq!(json::<i128>("-170141183460469231731687303715884105728"), Ok(i128::MIN));
    assert_eq!(json::<u128>("340282366920938463463374607431768211455"), Ok(u128::MAX));
    assert_eq!(json::<i64>("2.0"), Err("line 1, column 1: expected an integer, found a float".into()));
    assert_eq!(json::<i64>("1e400"), Err("line 1, column 1: expected an integer, found a bignum".into()));
    assert_eq!(json::<i64>("\"5\""), Err("line 1, column 1: expected an integer, found a string".into()));
    assert_eq!(lenient::<i64>("\" 5 \""), Ok(5));
    assert_eq!(lenient::<u64>("\"18446744073709551615\""), Ok(u64::MAX));
    assert_eq!(lenient::<i64>("\"5x\""), Err("line 1, column 1: expected an integer, found \"5x\"".into()));
    assert_eq!(out(&u64::MAX), "18446744073709551615");
    assert_eq!(out(&i128::MIN), "-170141183460469231731687303715884105728");
    assert_eq!(out(&-7i8), "-7");
    let big = data::to_binary(&u128::MAX, &WriteOptions::default()).unwrap();
    assert_eq!(data::from_binary::<u128>(&big, &MapOptions::default()).unwrap(), u128::MAX);
}

#[test]
fn floats() {
    assert_eq!(out(&0.1f32), "0.1");
    assert_eq!(out(&[1.5f32, -0.0, 3.0]), "[1.5,-0.0,3.0]");
    assert_eq!(json::<f32>("2"), Ok(2.0));
    assert_eq!(json::<f64>("123456789012345678901234567890"), Ok(1.2345678901234568e29));
    assert_eq!(json::<f32>("1e39"), Err("line 1, column 1: out of range for f32: 1e39".into()));
    assert_eq!(json::<f64>("1e400"), Err("line 1, column 1: out of range for f64: 1e400".into()));
    assert_eq!(json::<f64>("true"), Err("line 1, column 1: expected a number, found a bool".into()));
    assert_eq!(lenient::<f64>("\"2.5\""), Ok(2.5));
    assert_eq!(lenient::<f64>("\"two\""), Err("line 1, column 1: expected a number, found \"two\"".into()));
    // Non-finite values only travel in the binary form.
    let b = data::to_binary(&[f32::INFINITY, f32::NAN], &WriteOptions::default()).unwrap();
    let v: [f32; 2] = data::from_binary(&b, &MapOptions::default()).unwrap();
    assert!(v[0] == f32::INFINITY && v[1].is_nan());
}

fn f32_round_trips(x: f32) {
    let text = out(&x);
    let back: f32 = json(&text).unwrap();
    assert_eq!(back.to_bits(), x.to_bits(), "{x:?} written as {text}");
}

#[test]
fn f32_text_round_trip_sampled() {
    // About 4.3 million f32 bit patterns spread over the whole range, plus the edges.
    let mut bits: u32 = 0;
    loop {
        let x = f32::from_bits(bits);
        if x.is_finite() {
            f32_round_trips(x);
        }
        match bits.checked_add(997) {
            Some(b) => bits = b,
            None => break,
        }
    }
    for x in [f32::MIN_POSITIVE, f32::MAX, f32::MIN, f32::EPSILON, 1e-45, -1e-45, 16777217.0, 0.3] {
        f32_round_trips(x);
    }
}

#[test]
fn scalars_and_text() {
    assert_eq!(json::<bool>("true"), Ok(true));
    assert_eq!(lenient::<bool>("\"false\""), Ok(false));
    assert_eq!(lenient::<bool>("\"no\""), Err("line 1, column 1: expected a bool, found \"no\"".into()));
    assert_eq!(json::<char>("\"é\""), Ok('é'));
    assert_eq!(json::<char>("\"ab\""), Err("line 1, column 1: expected a single character, found \"ab\"".into()));
    assert_eq!(json::<String>("1"), Err("line 1, column 1: expected a string, found an int".into()));
    assert_eq!(lenient::<Vec<String>>("[1, 2.5, true, 1e400, \"x\"]").unwrap(), ["1", "2.5", "true", "1e400", "x"]);
    assert_eq!(json::<()>("null"), Ok(()));
    assert_eq!(json::<()>("{}"), Err("line 1, column 1: expected null, found an object".into()));
    assert_eq!(out(&()), "null");
    assert_eq!(out("é\n"), r#""é\n""#);
}

#[test]
fn options_and_containers() {
    assert_eq!(json::<Option<i32>>("null"), Ok(None));
    assert_eq!(json::<Option<i32>>("4"), Ok(Some(4)));
    assert_eq!(json::<Option<i32>>("\"\""), Err("line 1, column 1: expected an integer, found a string".into()));
    assert_eq!(lenient::<Option<i32>>("\"\""), Ok(None));
    assert_eq!(out(&[Some(1), None]), "[1,null]");
    assert_eq!(json::<Box<u8>>("3"), Ok(Box::new(3)));
    assert_eq!(json::<VecDeque<u8>>("[1,2]"), Ok(VecDeque::from([1, 2])));
    assert_eq!(json::<Vec<u8>>("{}"), Err("line 1, column 1: expected an array, found an object".into()));
    assert_eq!(json::<[u8; 3]>("[1,2]"), Err("line 1, column 1: expected 3 items, found 2".into()));
    assert_eq!(json::<[u8; 1]>("[1,2]"), Err("line 1, column 1: expected 1 item, found 2".into()));
    assert_eq!(json::<(u8, String, bool)>("[1, \"a\", false]"), Ok((1, "a".into(), false)));
    assert_eq!(json::<(u8, String)>("[1, 2]"), Err("line 1, column 5: [1]: expected a string, found an int".into()));
    assert_eq!(json::<(u8,)>("[1, 2]"), Err("line 1, column 1: expected 1 item, found 2".into()));
    assert_eq!(out(&(1u8, "a", [true])), r#"[1,"a",[true]]"#);
    assert_eq!(json::<BTreeSet<u8>>("[3,1]"), Ok(BTreeSet::from([1, 3])));
    assert_eq!(json::<BTreeSet<u8>>("[3,1,3]"), Err("line 1, column 6: [2]: repeated item".into()));
    assert_eq!(out(&BTreeSet::from([3, 1])), "[1,3]");
    let m: BTreeMap<u32, String> = json(r#"{"10": "a", "2": "b"}"#).unwrap();
    assert_eq!(out(&m), r#"{"2":"b","10":"a"}"#);
    assert_eq!(
        json::<BTreeMap<u32, u8>>(r#"{"x": 1}"#),
        Err("line 1, column 7: expected an integer key, found \"x\"".into())
    );
    assert_eq!(
        json::<BTreeMap<String, u8>>(r#"{"a b": {}}"#),
        Err(r#"line 1, column 9: ["a b"]: expected an integer, found an object"#.into())
    );
    let ro = ReadOptions { duplicates: Duplicates::Keep, ..Default::default() };
    let doc = Document::read_json(br#"{"a": 1, "a": 2}"#, &ro).unwrap();
    let e = doc.map::<BTreeMap<String, u8>>(doc.root(), &MapOptions::default()).unwrap_err();
    assert_eq!(e.to_string(), "line 1, column 15: repeated key \"a\"");
    let deep: Vec<Vec<BTreeMap<String, Vec<u8>>>> = json(r#"[[{"k": [1]}], [{"k": [2, 3]}]]"#).unwrap();
    assert_eq!(deep[1][0]["k"], [2, 3]);
    let e = json::<Vec<Vec<BTreeMap<String, Vec<u8>>>>>(r#"[[{"k": [1]}], [{"k": [2, -3]}]]"#).unwrap_err();
    assert_eq!(e, "line 1, column 27: [1][0].k[1]: out of range for u8: -3");
}

#[test]
fn bytes_values_vec2_color() {
    assert_eq!(json::<Bytes>("\"AP8=\""), Ok(Bytes(vec![0, 255])));
    assert_eq!(json::<Bytes>("\"AP8\""), Err("line 1, column 1: not valid base64".into()));
    assert_eq!(json::<Bytes>("[0]"), Err("line 1, column 1: expected bytes or a base64 string, found an array".into()));
    let b = Bytes(vec![1, 2, 3]);
    assert_eq!(out(&b), "\"AQID\"");
    let bin = data::to_binary(&b, &WriteOptions::default()).unwrap();
    assert_eq!(data::from_binary::<Bytes>(&bin, &MapOptions::default()).unwrap(), b);
    assert_eq!(out(&vec![1u8, 2]), "[1,2]");
    let v: Value = json(r#"{"a": [1, "x"]}"#).unwrap();
    assert_eq!(out(&v), r#"{"a":[1,"x"]}"#);
    assert_eq!(json::<Vec2>("[1, 2.5]"), Ok(Vec2 { x: 1.0, y: 2.5 }));
    assert_eq!(json::<Vec2>(r#"{"y": 2, "x": 1}"#), Ok(Vec2 { x: 1.0, y: 2.0 }));
    assert_eq!(json::<Vec2>(r#"{"x": 1}"#), Err("line 1, column 1: missing field \"y\"".into()));
    assert_eq!(json::<Vec2>("[1]"), Err("line 1, column 1: expected 2 items, found 1".into()));
    assert_eq!(json::<Vec2>("1"), Err("line 1, column 1: expected a vec2 ([x, y]), found an int".into()));
    assert_eq!(out(&Vec2 { x: 0.1, y: -2.0 }), "[0.1,-2.0]");
    let c = Color::new(255, 128, 0, 64);
    assert_eq!(out(&c), "\"#ff800040\"");
    assert_eq!(json::<Color>("\"#FF800040\""), Ok(c));
    assert_eq!(json::<Color>("\"#ff8000\""), Ok(Color::new(255, 128, 0, 255)));
    assert_eq!(json::<Color>("[255, 128, 0, 64]"), Ok(c));
    assert_eq!(json::<Color>("[1, 2, 3]"), Ok(Color::new(1, 2, 3, 255)));
    assert_eq!(json::<Color>("[1, 2]"), Err("line 1, column 1: expected 3 or 4 items, found 2".into()));
    assert_eq!(json::<Color>("[1, 2, 256]"), Err("line 1, column 8: [2]: out of range for u8: 256".into()));
    assert_eq!(
        json::<Color>("\"red\""),
        Err(r##"line 1, column 1: expected a color ("#rrggbbaa" or [r, g, b, a]), found "red""##.into())
    );
}

#[test]
fn structs_and_enums() {
    let p: Player =
        json(r#"{"name": "Ada", "position": [1, 2], "items": [{"name": "key"}], "level": "Nightmare"}"#).unwrap();
    let want = Player {
        name: "Ada".into(),
        hp: 100,
        pos: Vec2 { x: 1.0, y: 2.0 },
        tint: Color::new(255, 255, 255, 255),
        items: vec![Item { name: "key".into(), count: 1 }],
        nick: None,
        level: Level::Nightmare,
        cache: vec![9],
    };
    assert_eq!(p, want);
    let text = out(&p);
    assert_eq!(
        text,
        r##"{"name":"Ada","hp":100,"position":[1.0,2.0],"tint":"#ffffffff","items":[{"name":"key","count":1}],"nick":null,"level":"Nightmare"}"##
    );
    assert_eq!(json::<Player>(&text), Ok(want.clone()));
    let bin = data::to_binary(&want, &WriteOptions::default()).unwrap();
    assert_eq!(data::from_binary::<Player>(&bin, &MapOptions::default()).unwrap(), want);

    assert_eq!(json::<Player>(r#"{"position": [0, 0]}"#), Err("line 1, column 1: missing field \"name\"".into()));
    let e = json::<Vec<Player>>("[{\"name\": \"a\", \"position\": [0, 0]},\n {\"name\": \"b\", \"position\": [0, 0], \"items\": [{\"name\": \"x\", \"count\": -1}]}]");
    assert_eq!(e, Err("line 2, column 69: [1].items[0].count: out of range for u32: -1".into()));
    assert_eq!(json::<Item>("[]"), Err("line 1, column 1: expected an object, found an array".into()));
    assert_eq!(json::<Item>(r#"{"name": "a", "x": 1}"#), Ok(Item { name: "a".into(), count: 1 }));
    let strict = data::from_json::<Item>(r#"{"name": "a", "x": 1}"#, &MapOptions::strict());
    assert_eq!(strict.unwrap_err().to_string(), "line 1, column 20: unknown field \"x\"");
    let o = MapOptions { unknown_fields: Unknown::Error, ..Default::default() };
    assert!(data::from_json::<Item>(r#"{"name": "a", "count": 2}"#, &o).is_ok());

    assert_eq!(json::<Level>("\"hard\""), Ok(Level::Hard));
    assert_eq!(
        json::<Level>("\"Hard\""),
        Err(r#"line 1, column 1: "Hard" is not one of: easy, hard, Nightmare"#.into())
    );
    assert_eq!(json::<Level>("1"), Err("line 1, column 1: expected a string, found an int".into()));
    assert_eq!(out(&[Level::Easy, Level::Nightmare]), r#"["easy","Nightmare"]"#);
}

#[test]
fn odd_keys_in_paths() {
    let e = json::<Odd>(r#"{"max hp": "x", "type": "t"}"#).unwrap_err();
    assert_eq!(e, r#"line 1, column 12: ["max hp"]: expected an integer, found a string"#);
    let o: Odd = json(r#"{"max hp": 3, "type": "t"}"#).unwrap();
    assert_eq!(o, Odd { max_hp: 3, r#type: "t".into() });
    assert_eq!(out(&o), r#"{"max hp":3,"type":"t"}"#);
    let e = json::<BTreeMap<String, Odd>>(r#"{"a-1": {"max hp": 1}}"#).unwrap_err();
    assert_eq!(e, "line 1, column 9: a-1: missing field \"type\"");
}

#[test]
fn csv_rows_lenient() {
    let ro = ReadOptions { csv: CsvOptions { header: true, ..CsvOptions::default() }, ..Default::default() };
    let doc = Document::read_csv(b"name,count\nkey,3\ngem,\n", &ro).unwrap();
    let e = doc.map::<Vec<Item>>(doc.root(), &MapOptions::default()).unwrap_err();
    assert_eq!(e.to_string(), "line 2, column 5: [0].count: expected an integer, found a string");
    let e = doc.map::<Vec<Item>>(doc.root(), &MapOptions::lenient()).unwrap_err();
    assert_eq!(e.to_string(), "line 3, column 5: [1].count: expected an integer, found \"\"");
    #[derive(Debug, PartialEq)]
    struct Row {
        name: String,
        count: Option<u32>,
    }
    bk_data_struct!(Row { name, count });
    let rows: Vec<Row> = doc.map(doc.root(), &MapOptions::lenient()).unwrap();
    assert_eq!(rows, [Row { name: "key".into(), count: Some(3) }, Row { name: "gem".into(), count: None }]);
}

#[test]
fn error_paths_and_display() {
    let e = DataError::new(Pos::default(), "bad").in_key("hp").in_index(2).in_key("players");
    assert_eq!(e.path, "players[2].hp");
    assert_eq!(e.to_string(), "players[2].hp: bad");
    let e = DataError::new(Pos { line: 0, column: 0, offset: 12 }, "bad").in_index(0).in_index(1);
    assert_eq!(e.to_string(), "byte 12: [1][0]: bad");
    let e = DataError::new(Pos::default(), "bad").in_key("").in_key("a.b").in_key("_x-1");
    assert_eq!(e.path, r#"_x-1["a.b"][""]"#);
    let bin = data::to_binary(&vec![1i64, 300], &WriteOptions::default()).unwrap();
    let e = data::from_binary::<Vec<u8>>(&bin, &MapOptions::default()).unwrap_err();
    assert!(e.to_string().starts_with("byte ") && e.to_string().ends_with(": [1]: out of range for u8: 300"));
    let doc = Document::parse_json("1").unwrap();
    let id = doc.root();
    assert_eq!(
        Document::new()
            .map::<u8>(brightkiln::data::NodeId::from_raw(9).unwrap(), &MapOptions::default())
            .unwrap_err()
            .to_string(),
        "no such node"
    );
    assert_eq!(doc.map::<u8>(id, &MapOptions::default()), Ok(1));
}

#[test]
fn write_value_matches_tree_writers() {
    let doc = Document::parse_xml("<!DOCTYPE r><r a=\"1\">t<!--c--><![CDATA[x]]><?p d?><e/></r>").unwrap();
    let xml_value = doc.to_value(doc.root()).unwrap();
    let mut w = XmlWriter::new(Vec::new(), &WriteOptions::pretty()).unwrap();
    w.write_value(&xml_value).unwrap();
    assert_eq!(
        String::from_utf8(w.finish().unwrap()).unwrap(),
        doc.to_xml(doc.root(), &WriteOptions::pretty()).unwrap()
    );

    let items = vec![Item { name: "a".into(), count: 2 }, Item { name: "b".into(), count: 3 }];
    let mut w = JsonWriter::new(Vec::new(), &WriteOptions::compact()).unwrap();
    w.write(&Event::StartArray).unwrap();
    for it in &items {
        w.write_value(&it.to_data()).unwrap();
    }
    w.write(&Event::EndArray).unwrap();
    assert_eq!(String::from_utf8(w.finish().unwrap()).unwrap(), out(&items));

    let mut w = BinaryWriter::new(Vec::new(), &WriteOptions::default()).unwrap();
    w.write_value(&Value::BigNum("x".into())).unwrap_err();
    let mut w = JsonWriter::new(Vec::new(), &WriteOptions::compact()).unwrap();
    w.write_value(&Value::Int(1)).unwrap();
    assert_eq!(
        w.write_value(&Value::Int(2)).unwrap_err().to_string(),
        "the root value is complete; nothing more can be written"
    );
}

fn rebuild(doc: &Document) -> Document {
    let mut b = DocBuilder::new(&ReadOptions::default());
    let mut got = None;
    for (e, p) in doc.events(doc.root()).unwrap() {
        assert!(got.is_none());
        got = b.push(e, p).unwrap();
    }
    b.finish().unwrap();
    got.expect("a complete value")
}

#[test]
fn doc_builder() {
    let text = r#"{"a": [1, {"b": null}], "c": "x", "d": 1e400}"#;
    let doc = Document::parse_json(text).unwrap();
    let back = rebuild(&doc);
    assert!(back.same(back.root(), &doc, doc.root()));
    for id in 1..=doc.node_count() as u32 {
        let id = brightkiln::data::NodeId::from_raw(id).unwrap();
        assert_eq!(back.node(id).unwrap().pos(), doc.node(id).unwrap().pos());
    }
    let xml = Document::parse_xml("<!DOCTYPE r><r a=\"1\">t<!--c--><![CDATA[x]]><?p d?><e/></r>").unwrap();
    let back = rebuild(&xml);
    assert!(back.same(back.root(), &xml, xml.root()));

    let mut b = DocBuilder::new(&ReadOptions::default());
    assert!(b.push(Event::Int(1), Pos::default()).unwrap().is_some());
    assert!(b.push(Event::StartArray, Pos::default()).unwrap().is_none());
    assert_eq!(b.depth(), 1);
    assert_eq!(b.finish().unwrap_err().to_string(), "1 container is still open");
    let d = b.push(Event::EndArray, Pos::default()).unwrap().unwrap();
    assert_eq!(d.kind(d.root()), Some(brightkiln::data::Kind::Array));

    let mut b = DocBuilder::new(&ReadOptions::default());
    let at = Pos { line: 4, column: 2, offset: 30 };
    let e = b.push(Event::Key("k".into()), at).unwrap_err();
    assert_eq!(e.to_string(), "line 4, column 2: a key can only be written inside an object");
    assert_eq!(b.push(Event::Null, at).unwrap_err(), e);

    let mut b = DocBuilder::new(&ReadOptions::default());
    let bad = Event::StartElement { name: "1x".into(), attrs: vec![] };
    assert_eq!(b.push(bad, Pos::default()).unwrap_err().to_string(), "\"1x\" is not a valid XML name");

    let mut ro = ReadOptions::default();
    ro.limits.max_depth = 2;
    let mut b = DocBuilder::new(&ro);
    b.push(Event::StartArray, Pos::default()).unwrap();
    b.push(Event::StartArray, Pos::default()).unwrap();
    let e = b.push(Event::StartArray, Pos::default()).unwrap_err();
    assert_eq!(e.to_string(), "nesting is deeper than the limit of 2");

    let mut b = DocBuilder::new(&ReadOptions::default());
    b.push(Event::StartObject, Pos::default()).unwrap();
    b.push(Event::Key("a".into()), Pos::default()).unwrap();
    b.push(Event::Int(1), Pos::default()).unwrap();
    b.push(Event::Key("a".into()), Pos { line: 1, column: 9, offset: 8 }).unwrap();
    let e = b.push(Event::Int(2), Pos::default()).unwrap_err();
    assert_eq!(e.to_string(), "line 1, column 9: duplicate key \"a\"");
}

fn arb_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<f64>().prop_filter("finite", |f| f.is_finite()).prop_map(Value::Float),
        "[a-z\u{e9}\u{1F600} \"\\\\]{0,6}".prop_map(Value::String),
    ];
    leaf.prop_recursive(5, 48, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
            prop::collection::vec(("[a-c]{1,2}", inner), 0..5).prop_map(|entries| {
                let mut seen = BTreeSet::new();
                Value::Object(entries.into_iter().filter(|(k, _)| seen.insert(k.clone())).collect())
            }),
        ]
    })
}

fn check_value_paths(v: Value) {
    let doc = Document::from_value(&v).unwrap();
    let mut w = JsonWriter::new(Vec::new(), &WriteOptions::compact()).unwrap();
    w.write_value(&v).unwrap();
    assert_eq!(
        String::from_utf8(w.finish().unwrap()).unwrap(),
        doc.to_json(doc.root(), &WriteOptions::compact()).unwrap()
    );
    let back = rebuild(&doc);
    assert!(back.same(back.root(), &doc, doc.root()));
    let mapped: Value = doc.map(doc.root(), &MapOptions::default()).unwrap();
    assert!(mapped.identical(&v));
}

#[derive(Debug, PartialEq, Clone)]
struct Rec {
    a: i64,
    b: Option<f32>,
    c: Vec<(u16, String)>,
    d: BTreeMap<i32, bool>,
    e: Bytes,
}
bk_data_struct!(Rec { a, b, c, d, e as "bytes" });

fn arb_rec() -> impl Strategy<Value = Rec> {
    (
        any::<i64>(),
        prop::option::of(any::<f32>().prop_filter("finite", |f| f.is_finite())),
        prop::collection::vec((any::<u16>(), "[a-z\u{e9}]{0,4}"), 0..4),
        prop::collection::btree_map(any::<i32>(), any::<bool>(), 0..4),
        prop::collection::vec(any::<u8>(), 0..9).prop_map(Bytes),
    )
        .prop_map(|(a, b, c, d, e)| Rec { a, b, c, d, e })
}

fn check_rec(r: Rec) {
    let text = out(&r);
    let back: Rec = json(&text).unwrap();
    assert_eq!(back.b.map(f32::to_bits), r.b.map(f32::to_bits));
    assert_eq!(back, r);
    let bin = data::to_binary(&r, &WriteOptions::default()).unwrap();
    assert_eq!(data::from_binary::<Rec>(&bin, &MapOptions::default()).unwrap(), r);
    let doc = Document::from_data(&r).unwrap();
    let xml_safe = doc.to_binary(doc.root(), &WriteOptions::compact()).unwrap();
    assert!(!xml_safe.is_empty());
}

proptest! {
    #[test]
    fn values_stream_build_and_map(v in arb_value()) {
        check_value_paths(v);
    }

    #[test]
    fn records_round_trip(r in arb_rec()) {
        check_rec(r);
    }

    #[test]
    fn any_f32_round_trips(bits in any::<u32>()) {
        let x = f32::from_bits(bits);
        if x.is_finite() {
            f32_round_trips(x);
        }
    }
}

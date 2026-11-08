//! 0.32 piece 3b2: XML elements read in place by the mapping, and the XML/CSV shortcuts.

use std::collections::BTreeMap;

use brightkiln::collide::Vec2;
use brightkiln::data::{self, Bytes, CsvOptions, Document, MapOptions, Unknown, Value, WriteOptions};
use brightkiln::{bk_data_enum, bk_data_struct, Color};
use proptest::prelude::*;

#[derive(Debug, Clone, PartialEq)]
struct Item {
    name: String,
    count: u32,
}
bk_data_struct!(Item { name, count = 1 });

#[derive(Debug, Clone, PartialEq)]
enum Class {
    Mage,
    Knight,
}
bk_data_enum!(Class { Mage as "mage", Knight as "knight" });

#[derive(Debug, Clone, PartialEq)]
struct Player {
    name: String,
    hp: i32,
    class: Class,
    pos: Vec2,
    tint: Color,
    title: Option<String>,
    items: Vec<Item>,
    tags: Vec<String>,
}
bk_data_struct!(Player { name, hp, class, pos, tint, title, items as "item", tags as "tag" });

fn xml<T: data::FromData>(text: &str) -> Result<T, String> {
    data::from_xml(text, &MapOptions::default()).map_err(|e| e.to_string())
}

fn strict<T: data::FromData>(text: &str) -> Result<T, String> {
    let o = MapOptions { unknown_fields: Unknown::Error, ..MapOptions::default() };
    data::from_xml(text, &o).map_err(|e| e.to_string())
}

const ADA: &str = r##"<player name="Ada" hp=" 90 " class="mage">
  <pos><x>1</x><y>-2.5</y></pos>
  <tint>#ff000080</tint>
  <item name="key"/>
  <item><name>coin</name><count>12</count></item>
  <tag>brave</tag>
  <tag><![CDATA[a<b]]></tag>
</player>"##;

#[test]
fn struct_reads_in_place() {
    let p: Player = xml(ADA).unwrap();
    assert_eq!(
        p,
        Player {
            name: "Ada".into(),
            hp: 90,
            class: Class::Mage,
            pos: Vec2 { x: 1.0, y: -2.5 },
            tint: Color::new(255, 0, 0, 128),
            title: None,
            items: vec![Item { name: "key".into(), count: 1 }, Item { name: "coin".into(), count: 12 }],
            tags: vec!["brave".into(), "a<b".into()],
        }
    );
    // Vec2 from attributes too, and an empty title element reads as None.
    let p: Player =
        xml(r##"<p name="B" hp="1" class="knight" tint="#000000"><pos x="3" y="4"/><title/></p>"##).unwrap();
    assert_eq!(p.pos, Vec2 { x: 3.0, y: 4.0 });
    assert_eq!(p.title, None);
    assert!(p.items.is_empty() && p.tags.is_empty());
    assert_eq!(p.tint, Color::new(0, 0, 0, 255));
}

#[test]
fn errors_name_place_and_path() {
    let e = xml::<Player>(r#"<p name="B" hp="x" class="mage" tint="&#35;000000"><pos x="0" y="0"/></p>"#).unwrap_err();
    assert_eq!(e, r#"line 1, column 13: hp: expected an integer, found "x""#);
    let e = xml::<Player>("<p hp=\"1\" class=\"mage\" tint=\"#000000\">\n  <pos x=\"0\" y=\"0\"/>\n</p>").unwrap_err();
    assert_eq!(e, r#"line 1, column 1: missing field "name""#);
    let text = "<p name=\"B\" hp=\"1\" class=\"rogue\" tint=\"#000000\"><pos x=\"0\" y=\"0\"/></p>";
    assert_eq!(xml::<Player>(text).unwrap_err(), r#"line 1, column 20: class: "rogue" is not one of: mage, knight"#);
    let text = "<p name=\"B\" hp=\"1\" class=\"mage\" tint=\"#000000\">\n<pos x=\"0\" y=\"0\"/>\n<item name=\"a\"/>\n\
                <item name=\"b\" count=\"-1\"/></p>";
    assert_eq!(xml::<Player>(text).unwrap_err(), "line 4, column 16: item[1].count: out of range for u32: -1");
    // A single-value field given twice, and a field given both ways.
    let e = xml::<Item>("<i><name>a</name>\n<name>b</name></i>").unwrap_err();
    assert_eq!(e, "line 2, column 1: name: expected one <name> element, found 2");
    let e = xml::<Item>("<i name=\"a\"><name>b</name></i>").unwrap_err();
    assert_eq!(e, r#"line 1, column 13: name: "name" is both an attribute and a child element"#);
    // A text-only element for a struct, and an element where a number goes.
    assert_eq!(xml::<Item>("<i>hello</i>").unwrap_err(), "line 1, column 1: expected an object, found a string");
    let e = xml::<Item>("<i name=\"a\"><count unit=\"x\">3</count></i>").unwrap_err();
    assert_eq!(e, "line 1, column 13: count: expected an integer, found an element");
    assert_eq!(xml::<Item>("<?x y?>").unwrap_err(), "line 1, column 8: the document has no root element");
}

#[test]
fn unknown_fields() {
    let ok = r#"<i xmlns="urn:x" xmlns:q="urn:q" name="a"><!-- note --></i>"#;
    assert_eq!(strict::<Item>(ok).unwrap(), Item { name: "a".into(), count: 1 });
    assert_eq!(strict::<Item>(r#"<i name="a" size="3"/>"#).unwrap_err(), r#"line 1, column 13: unknown field "size""#);
    assert_eq!(
        strict::<Item>("<i name=\"a\">\n  <size/></i>").unwrap_err(),
        r#"line 2, column 3: unknown field "size""#
    );
    assert_eq!(
        strict::<Item>(r#"<i name="a">loose</i>"#).unwrap_err(),
        r##"line 1, column 13: unknown field "#text""##
    );
    // Ignored by default.
    assert_eq!(xml::<Item>(r#"<i name="a" size="3">loose<size/></i>"#).unwrap().count, 1);
}

#[derive(Debug, PartialEq)]
struct Note {
    lang: Option<String>,
    body: String,
}
bk_data_struct!(Note { lang, body as "#text" });

#[test]
fn own_text_and_maps() {
    assert_eq!(xml::<Note>(r#"<n lang="en">Hi <![CDATA[&]]> there</n>"#).unwrap().body, "Hi & there");
    assert_eq!(xml::<Note>("<n>plain</n>").unwrap(), Note { lang: None, body: "plain".into() });
    assert_eq!(xml::<Note>("<n/>").unwrap(), Note { lang: None, body: String::new() });
    assert_eq!(xml::<u16>("<n> 42 </n>").unwrap(), 42);
    let m: BTreeMap<String, i32> = xml(r#"<m a="1"><b>2</b><c> 3</c></m>"#).unwrap();
    assert_eq!(m.into_iter().collect::<Vec<_>>(), vec![("a".into(), 1), ("b".into(), 2), ("c".into(), 3)]);
    let m: BTreeMap<String, Vec<u8>> = xml(r#"<m><b>2</b><b>4</b></m>"#).unwrap();
    assert_eq!(m["b"], vec![2, 4]);
    let m: BTreeMap<u32, String> = xml(r#"<m/>"#).unwrap();
    assert!(m.is_empty());
    assert_eq!(
        xml::<BTreeMap<u8, u8>>(r#"<m a="1"/>"#).unwrap_err(),
        r#"line 1, column 4: expected an integer key, found "a""#
    );
}

#[test]
fn to_element_and_to_xml() {
    let p: Player = xml(ADA).unwrap();
    let text = data::to_xml(&p, "player", &WriteOptions::pretty()).unwrap();
    assert_eq!(xml::<Player>(&text).unwrap(), p);
    let compact = data::to_xml(&Item { name: "a&b".into(), count: 2 }, "item", &WriteOptions::compact()).unwrap();
    assert_eq!(compact, r#"<item name="a&amp;b" count="2"/>"#);
    let v = Value::Object(vec![("x".into(), Value::Float(f64::NAN)), ("y".into(), Value::Float(f64::NEG_INFINITY))]);
    assert_eq!(data::to_xml(&v, "v", &WriteOptions::compact()).unwrap(), r#"<v x="NaN" y="-inf"/>"#);
    let back: BTreeMap<String, f64> = xml(r#"<v x="NaN" y="-inf"/>"#).unwrap();
    assert!(back["x"].is_nan() && back["y"] == f64::NEG_INFINITY);
    assert_eq!(data::to_xml(&7, "n", &WriteOptions::compact()).unwrap(), "<n>7</n>");
    let e = data::to_xml(&vec![1, 2], "n", &WriteOptions::compact()).unwrap_err().to_string();
    assert_eq!(e, "an array cannot be written as one element (wrap it in a struct)");
    let bad = Value::Object(vec![("max hp".into(), Value::Int(1))]);
    assert_eq!(data::to_element("x", &bad).unwrap_err().to_string(), r#""max hp" is not a valid XML name"#);
    let nested = Value::Object(vec![("a".into(), Value::Array(vec![Value::Array(vec![])]))]);
    assert!(data::to_element("x", &nested).is_err());
}

#[test]
fn positions_come_from_attributes() {
    let doc = Document::parse_xml("<i\n   name=\"a\"\n   count=\"z\"/>").unwrap();
    let el = doc.node(doc.xml_element().unwrap()).unwrap();
    let e = doc.map::<Item>(el.id(), &MapOptions::default()).unwrap_err().to_string();
    assert_eq!(e, r#"line 3, column 4: count: expected an integer, found "z""#);
}

#[test]
fn csv_shortcuts() {
    #[derive(Debug, PartialEq)]
    struct Row {
        name: String,
        score: f32,
        ok: bool,
        note: Option<String>,
    }
    bk_data_struct!(Row { name, score, ok, note });
    let header = CsvOptions { header: true, ..CsvOptions::default() };
    let rows: Vec<Row> =
        data::from_csv("name,score,ok,note\nAda,9.5,true,\nBo,7,false,x\n", &header, &MapOptions::default()).unwrap();
    assert_eq!(rows[1], Row { name: "Bo".into(), score: 7.0, ok: false, note: Some("x".into()) });
    let out = data::to_csv(&rows, &WriteOptions::default()).unwrap();
    let again: Vec<Row> = data::from_csv(&out, &header, &MapOptions::default()).unwrap();
    assert_eq!(again, rows);
    let e =
        data::from_csv::<Vec<Row>>("name,score,ok,note\nAda,x,true,\n", &header, &MapOptions::default()).unwrap_err();
    assert_eq!(e.to_string(), r#"line 2, column 5: [0].score: expected a number, found "x""#);
    let pairs: Vec<(String, i64)> =
        data::from_csv("a,1\nb,2\n", &CsvOptions::default(), &MapOptions::default()).unwrap();
    assert_eq!(pairs, vec![("a".into(), 1), ("b".into(), 2)]);
}

// ---- round trips -------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Inner {
    id: i64,
    label: Option<String>,
    on: bool,
}
bk_data_struct!(Inner { id, label, on });

#[derive(Debug, Clone)]
struct Outer {
    big: i128,
    f: f64,
    g: f32,
    text: String,
    blob: Bytes,
    at: Vec2,
    tint: Color,
    pair: [u8; 2],
    nums: Vec<i32>,
    inner: Option<Inner>,
    list: Vec<Inner>,
    words: Vec<String>,
    scores: BTreeMap<String, u16>,
}
bk_data_struct!(Outer { big, f, g, text, blob, at, tint, pair, nums, inner, list, words, scores });

fn same(a: &Outer, b: &Outer) -> bool {
    let inner = |x: &Inner, y: &Inner| x.id == y.id && x.label == y.label && x.on == y.on;
    a.big == b.big
        && a.f.to_bits() == b.f.to_bits()
        && a.g.to_bits() == b.g.to_bits()
        && a.text == b.text
        && a.blob == b.blob
        && a.at.x.to_bits() == b.at.x.to_bits()
        && a.at.y.to_bits() == b.at.y.to_bits()
        && a.tint == b.tint
        && a.pair == b.pair
        && a.nums == b.nums
        && match (&a.inner, &b.inner) {
            (Some(x), Some(y)) => inner(x, y),
            (None, None) => true,
            _ => false,
        }
        && a.list.len() == b.list.len()
        && a.list.iter().zip(&b.list).all(|(x, y)| inner(x, y))
        && a.words == b.words
        && a.scores == b.scores
}

/// XML text: printable characters and the whitespace XML keeps (escaped as needed).
fn text() -> impl Strategy<Value = String> {
    "[ -~\u{e9}\u{4e2d}\t\n]{0,12}"
}

fn word() -> impl Strategy<Value = String> {
    "[!-~\u{e9}]([ -~]{0,6}[!-~])?"
}

fn finite32() -> impl Strategy<Value = f32> {
    any::<f32>().prop_filter("finite", |x| x.is_finite())
}

fn inner() -> impl Strategy<Value = Inner> {
    (any::<i64>(), proptest::option::of(word()), any::<bool>()).prop_map(|(id, label, on)| Inner { id, label, on })
}

fn outer() -> impl Strategy<Value = Outer> {
    (
        (any::<i128>(), any::<f64>().prop_filter("finite", |x| x.is_finite()), finite32(), text()),
        (proptest::collection::vec(any::<u8>(), 0..8), finite32(), finite32(), any::<[u8; 4]>(), any::<[u8; 2]>()),
        (proptest::collection::vec(any::<i32>(), 0..4), proptest::option::of(inner())),
        (proptest::collection::vec(inner(), 0..3), proptest::collection::vec(word(), 0..3)),
        proptest::collection::btree_map("[a-z][a-z0-9_.-]{0,5}", any::<u16>(), 0..4),
    )
        .prop_map(|((big, f, g, text), (blob, x, y, c, pair), (nums, inner), (list, words), scores)| Outer {
            big,
            f,
            g,
            text,
            blob: Bytes(blob),
            at: Vec2 { x, y },
            tint: Color::new(c[0], c[1], c[2], c[3]),
            pair,
            nums,
            inner,
            list,
            words,
            scores,
        })
}

fn check_round_trip(v: Outer) {
    for opts in [WriteOptions::compact(), WriteOptions::pretty()] {
        let text = data::to_xml(&v, "outer", &opts).unwrap();
        let back: Outer = data::from_xml(&text, &MapOptions::default()).unwrap();
        assert!(same(&v, &back), "{text}\n{v:?}\n{back:?}");
        let strict = MapOptions { unknown_fields: Unknown::Error, ..MapOptions::default() };
        assert!(data::from_xml::<Outer>(&text, &strict).is_ok());
    }
}

proptest! {
    #[test]
    fn xml_round_trip(v in outer()) {
        check_round_trip(v);
    }
}

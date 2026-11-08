//! Streaming writers and the Events adapter: the same output as the tree writers for the same events, every
//! order error, format rules, JSON Lines, CSV columns, binary runs of values, reading from streams in any piece
//! size, and random event sequences that never panic.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::data::{
    BinaryReader, BinaryWriter, CsvOptions, CsvReader, CsvWriter, Document, Duplicates, Event, Events, JsonReader,
    JsonWriter, NonFinite, ReadOptions, Value, WriteOptions, XmlReader, XmlWriter,
};
use proptest::prelude::*;

fn opts_set() -> Vec<WriteOptions> {
    vec![
        WriteOptions::compact(),
        WriteOptions::pretty(),
        WriteOptions { tabs: true, ascii_only: true, ..WriteOptions::default() },
        WriteOptions { indent: 3, xml_declaration: true, non_finite: NonFinite::Null, ..WriteOptions::default() },
    ]
}

fn json_stream(doc: &Document, o: &WriteOptions) -> Result<String, String> {
    let mut w = JsonWriter::new(Vec::new(), o).map_err(|e| e.to_string())?;
    for (e, p) in doc.events(doc.root()).unwrap() {
        w.write_at(&e, p).map_err(|e| e.to_string())?;
    }
    Ok(String::from_utf8(w.finish().map_err(|e| e.to_string())?).unwrap())
}

fn xml_stream(doc: &Document, o: &WriteOptions) -> Result<String, String> {
    let mut w = XmlWriter::new(Vec::new(), o).map_err(|e| e.to_string())?;
    w.write_node(doc, doc.root()).map_err(|e| e.to_string())?;
    Ok(String::from_utf8(w.finish().map_err(|e| e.to_string())?).unwrap())
}

fn csv_stream(doc: &Document, o: &WriteOptions) -> Result<String, String> {
    let mut w = CsvWriter::new(Vec::new(), o).map_err(|e| e.to_string())?;
    w.write_node(doc, doc.root()).map_err(|e| e.to_string())?;
    Ok(String::from_utf8(w.finish().map_err(|e| e.to_string())?).unwrap())
}

fn bin_stream(doc: &Document, o: &WriteOptions) -> Vec<u8> {
    let mut w = BinaryWriter::new(Vec::new(), o).unwrap();
    w.write_node(doc, doc.root()).unwrap();
    w.finish().unwrap()
}

fn json_events(events: &[Event]) -> Result<String, String> {
    let mut w = JsonWriter::new(Vec::new(), &WriteOptions::compact()).map_err(|e| e.to_string())?;
    for e in events {
        w.write(e).map_err(|e| e.to_string())?;
    }
    Ok(String::from_utf8(w.finish().map_err(|e| e.to_string())?).unwrap())
}

#[test]
fn json_matches_the_tree_writer() {
    let samples = [
        r#"{"a": [1, 2.5, -0.0, 1e400, "x\n\u00e9", {}, []], "b": {"c": null, "d": [true, false]}, "e": "✓"}"#,
        "[]",
        "{}",
        "7",
        r#"[[[[1]]], {"k": {"k": {"k": []}}}]"#,
    ];
    for s in samples {
        let doc = Document::parse_json(s).unwrap();
        for o in opts_set() {
            assert_eq!(json_stream(&doc, &o).unwrap(), doc.to_json(doc.root(), &o).unwrap(), "{s} {o:?}");
        }
    }
    let doc = Document::from_value(&Value::Array(vec![Value::Bytes(vec![1, 2, 3]), Value::Float(f64::NAN)])).unwrap();
    let null = WriteOptions { non_finite: NonFinite::Null, ..WriteOptions::default() };
    assert_eq!(json_stream(&doc, &null).unwrap(), doc.to_json(doc.root(), &null).unwrap());
    assert_eq!(
        json_stream(&doc, &WriteOptions::default()).unwrap_err(),
        "JSON cannot hold NaN or infinity (NonFinite::Null writes null)"
    );
}

#[test]
fn json_lines_and_options() {
    let mut w = JsonWriter::lines(Vec::new(), &WriteOptions::default()).unwrap();
    for e in [Event::Int(1), Event::StartObject, Event::Key("a".into()), Event::Null, Event::EndObject, Event::Null] {
        w.write(&e).unwrap();
    }
    let text = w.finish().unwrap();
    assert_eq!(text, b"1\n{\"a\":null}\nnull\n");
    let back = Document::read_json(&text, &ReadOptions { multiple: true, ..ReadOptions::default() }).unwrap();
    assert_eq!(back.to_json(back.root(), &WriteOptions::compact()).unwrap(), r#"[1,{"a":null},null]"#);
    assert!(JsonWriter::lines(Vec::new(), &WriteOptions::default()).unwrap().finish().unwrap().is_empty());
    let sorted = WriteOptions { sort_keys: true, ..WriteOptions::default() };
    assert_eq!(
        JsonWriter::new(Vec::new(), &sorted).err().unwrap().to_string(),
        "a streaming writer cannot sort keys (sort them before writing)"
    );
    assert_eq!(
        JsonWriter::lines(Vec::new(), &WriteOptions::pretty()).err().unwrap().to_string(),
        "JSON Lines are written compact (indent 0, no tabs)"
    );
}

#[test]
fn order_errors() {
    use Event::*;
    let k = || Key("k".into());
    let cases: Vec<(Vec<Event>, &str)> = vec![
        (vec![], "nothing was written"),
        (vec![StartArray], "1 container is still open"),
        (vec![StartArray, StartObject], "2 containers are still open"),
        (vec![Int(1), Int(2)], "the root value is complete; nothing more can be written"),
        (vec![k()], "a key can only be written inside an object"),
        (vec![StartArray, k()], "a key can only be written inside an object"),
        (vec![StartObject, k(), k()], "the last key needs a value before the next key"),
        (vec![StartObject, Int(1)], "an object value needs a key first"),
        (vec![StartObject, k(), EndObject], "the last key needs a value before the object ends"),
        (vec![StartObject, EndArray], "EndArray does not close an array"),
        (vec![StartArray, EndObject], "EndObject does not close an object"),
        (vec![EndElement], "EndElement does not close an element"),
        (vec![StartArray, Comment("c".into())], "a comment node cannot be written as JSON"),
        (
            vec![StartElement { name: "a".into(), attrs: vec![] }],
            "an XML element cannot be written as JSON (to_plain turns it into an object)",
        ),
        (vec![BigNum("12x".into())], "not a valid number: \"12x\""),
    ];
    for (events, msg) in &cases {
        assert_eq!(json_events(events).unwrap_err(), *msg, "{events:?}");
    }
    // After an error, every call gives it again; nothing more is written.
    let mut w = JsonWriter::new(Vec::new(), &WriteOptions::default()).unwrap();
    w.write(&Event::StartArray).unwrap();
    let e = w.write(&Event::EndObject).unwrap_err();
    assert_eq!(w.write(&Event::EndArray).unwrap_err(), e);
    assert_eq!(w.depth(), 1);
    assert_eq!(w.finish().unwrap_err(), e);
}

#[test]
fn xml_matches_the_tree_writer() {
    let samples = [
        "<!DOCTYPE r><!--top--><r a=\"1\" b=\"x&amp;y\"><x/><y>t</y><!--c--><?p d?><z><w/></z></r><?after?>",
        "<r>text <b>bold</b> more<![CDATA[<raw>]]></r>",
        "<r><e/><e></e><e> </e></r>",
        "<p>é ✓ &lt;</p>",
    ];
    for s in samples {
        let doc = Document::parse_xml(s).unwrap();
        for o in opts_set() {
            assert_eq!(xml_stream(&doc, &o), doc.to_xml(doc.root(), &o).map_err(|e| e.to_string()), "{s} {o:?}");
            let e = doc.xml_element().unwrap();
            let mut w = XmlWriter::new(Vec::new(), &o).unwrap();
            w.write_node(&doc, e).unwrap();
            let text = String::from_utf8(w.finish().unwrap()).unwrap();
            assert_eq!(text, doc.to_xml(e, &o).unwrap());
        }
    }
    // Scalars inside elements are text.
    let v = Value::Element { name: "n".into(), attrs: vec![], children: vec![Value::Int(3), Value::Bool(true)] };
    let doc = Document::from_value(&v).unwrap();
    assert_eq!(xml_stream(&doc, &WriteOptions::compact()).unwrap(), "<n>3true</n>");
}

fn xml_events(events: &[Event], o: &WriteOptions) -> Result<String, String> {
    let mut w = XmlWriter::new(Vec::new(), o).map_err(|e| e.to_string())?;
    for e in events {
        w.write(e).map_err(|e| e.to_string())?;
    }
    Ok(String::from_utf8(w.finish().map_err(|e| e.to_string())?).unwrap())
}

#[test]
fn xml_rules() {
    use Event::*;
    let el = |n: &str| StartElement { name: n.into(), attrs: vec![] };
    let pretty = WriteOptions::pretty();
    let compact = WriteOptions::compact();
    // Text first: no indenting; an element first: indenting, and text after it is refused.
    assert_eq!(
        xml_events(&[el("a"), String("t".into()), el("b"), EndElement, EndElement], &pretty).unwrap(),
        "<a>t<b/></a>"
    );
    assert_eq!(
        xml_events(&[el("a"), el("b"), EndElement, String("t".into())], &pretty).unwrap_err(),
        "text after indented children (write compact, or start the element with its text)"
    );
    assert_eq!(
        xml_events(&[el("a"), el("b"), EndElement, String("t".into()), EndElement], &compact).unwrap(),
        "<a><b/>t</a>"
    );
    let cases: Vec<(Vec<Event>, &str)> = vec![
        (vec![StartObject], "an object cannot be written as XML (from_plain turns it into elements)"),
        (vec![StartArray, EndArray], "an XML document needs exactly one root element"),
        (vec![StartArray, el("a"), EndElement, el("b")], "an XML document needs exactly one root element"),
        (vec![StartArray, el("a"), EndElement, Doctype("a".into())], "a DOCTYPE must come before the root element"),
        (
            vec![StartArray, Int(1)],
            "an XML document holds only elements, comments, instructions and a DOCTYPE at the top",
        ),
        (
            vec![el("a"), StartArray],
            "an array or object cannot be written inside an XML element (from_plain turns objects into elements)",
        ),
        (vec![el("a"), Doctype("x".into())], "a DOCTYPE can only be at the top of a document"),
        (vec![el("1")], "\"1\" is not a valid XML name"),
        (
            vec![StartElement { name: "a".into(), attrs: vec![("b".into(), "1".into()), ("b".into(), "2".into())] }],
            "duplicate attribute \"b\"",
        ),
        (vec![Instruction { target: "xml".into(), data: "".into() }], "\"xml\" is not a valid instruction target"),
        (vec![Comment("a--b".into())], "a comment cannot hold \"--\" or end with \"-\""),
        (vec![el("a"), Float(f64::NAN)], "XML cannot hold NaN or infinity (NonFinite::Null writes nothing)"),
    ];
    for (events, msg) in &cases {
        assert_eq!(xml_events(events, &compact).unwrap_err(), *msg, "{events:?}");
    }
}

#[test]
fn csv_matches_the_tree_writer() {
    let tables = [
        r##"[[1, "a,b", null, true], ["", " x", "007", 2.5], ["#c", "q\"q"]]"##,
        r#"[{"name": "ship", "hp": 7, "tags": "a"}, {"hp": 1, "name": "rock"}, {"name": "007"}]"#,
        r#"[{"k": 1, "k": 2}, {"k": 3}]"#,
        "[]",
    ];
    for t in tables {
        let doc =
            Document::read_json(t.as_bytes(), &ReadOptions { duplicates: Duplicates::Keep, ..Default::default() })
                .unwrap();
        for csv in [
            CsvOptions::default(),
            CsvOptions { separator: ';', quote_all: true, ..CsvOptions::default() },
            CsvOptions { line_ending: brightkiln::data::LineEnding::CrLf, comment: Some('#'), ..CsvOptions::default() },
        ] {
            for sort_keys in [false, true] {
                let o = WriteOptions { csv, sort_keys, ..WriteOptions::default() };
                assert_eq!(csv_stream(&doc, &o), doc.to_csv(doc.root(), &o).map_err(|e| e.to_string()), "{t}");
            }
        }
    }
}

fn csv_json(t: &str) -> Result<String, String> {
    csv_stream(&Document::parse_json(t).unwrap(), &WriteOptions::default())
}

#[test]
fn csv_rules() {
    assert_eq!(
        csv_json(r#"[{"a": 1}, {"b": 2}]"#).unwrap_err(),
        "row 2: key \"b\" is not a column (give every column up front with CsvWriter::columns)"
    );
    assert_eq!(csv_json(r#"[[1], {"a": 1}]"#).unwrap_err(), "the rows must be all arrays or all objects");
    assert_eq!(csv_json("{}").unwrap_err(), "CSV is written from an array of rows (arrays or objects)");
    assert_eq!(csv_json("[1]").unwrap_err(), "row 1: a row must be an array or object");
    assert_eq!(csv_json("[[1], [[2]]]").unwrap_err(), "row 2: a field cannot hold an array or object");
    assert_eq!(csv_json("[[1], []]").unwrap_err(), "row 2: a row with no fields cannot be written");
    assert_eq!(csv_json("[{}]").unwrap_err(), "objects with no keys give no columns to write");
    assert!(csv_json("[[null]]").unwrap_err().starts_with("row 1: a single empty field writes a blank line"));
    // Columns up front: a header even with no rows, later keys in any order, missing ones empty.
    let mut w = CsvWriter::new(Vec::new(), &WriteOptions::default()).unwrap();
    w.columns(&["b", "a", "a"]).unwrap();
    w.write(&Event::StartArray).unwrap();
    w.write(&Event::EndArray).unwrap();
    assert_eq!(w.finish().unwrap(), b"b,a,a\n");
    let mut w = CsvWriter::new(Vec::new(), &WriteOptions::default()).unwrap();
    w.write(&Event::StartArray).unwrap();
    w.write(&Event::StartArray).unwrap();
    assert_eq!(w.columns(&["a"]).unwrap_err().to_string(), "the columns must be given once, before the first row");
    let bad = WriteOptions { csv: CsvOptions { separator: '"', ..CsvOptions::default() }, ..WriteOptions::default() };
    assert_eq!(CsvWriter::new(Vec::new(), &bad).err().unwrap().to_string(), "the CSV separator and quote must differ");
}

fn every_kind() -> Document {
    let xml = Document::parse_xml("<!DOCTYPE r><r a=\"1\">t<!--c--><![CDATA[x]]><?p d?><e/></r>").unwrap();
    let json =
        Document::parse_json(r#"{"a": [1, -40, 300, 2.5, 1e400, "s", "long long long long long long long"]}"#).unwrap();
    let mut v = json.to_value(json.root()).unwrap();
    if let Value::Object(e) = &mut v {
        e.push(("x".into(), xml.to_value(xml.root()).unwrap()));
        e.push(("b".into(), Value::Bytes(vec![0, 255])));
        e.push(("a".into(), Value::Float(-0.0)));
    }
    Document::from_value(&v).unwrap()
}

#[test]
fn binary_matches_the_tree_writer() {
    let doc = every_kind();
    let text = Document::parse_json(r#"{"p": [1, {"q": "r"}]}"#).unwrap();
    for checksum in [false, true] {
        for binary_positions in [false, true] {
            let o = WriteOptions { checksum, binary_positions, ..WriteOptions::default() };
            for d in [&doc, &text] {
                assert_eq!(bin_stream(d, &o), d.to_binary(d.root(), &o).unwrap());
            }
        }
    }
    // Several values: a log read back as an array; empty is an empty array.
    let mut w = BinaryWriter::multiple(Vec::new(), &WriteOptions::default()).unwrap();
    w.write_node(&text, text.root()).unwrap();
    w.write(&Event::String("end".into())).unwrap();
    let back = Document::read_binary(&w.finish().unwrap(), &ReadOptions::default()).unwrap();
    assert_eq!(back.to_json(back.root(), &WriteOptions::compact()).unwrap(), r#"[{"p":[1,{"q":"r"}]},"end"]"#);
    let empty = BinaryWriter::multiple(Vec::new(), &WriteOptions::default()).unwrap().finish().unwrap();
    assert_eq!(Document::read_binary(&empty, &ReadOptions::default()).unwrap().node_count(), 1);
    // Events made in code are held to the tree's rules.
    let mut w = BinaryWriter::new(Vec::new(), &WriteOptions::default()).unwrap();
    let bad = Event::StartElement { name: "a b".into(), attrs: vec![] };
    assert_eq!(w.write(&bad).unwrap_err().to_string(), "\"a b\" is not a valid XML name");
}

/// A reader that hands out one byte at a time.
struct Trickle(std::io::Cursor<Vec<u8>>);

impl std::io::Read for Trickle {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(1);
        self.0.read(&mut buf[..n])
    }
}

#[test]
fn events_adapter_and_conversion() {
    let doc = every_kind();
    let json = doc.to_json(doc.node(doc.root()).unwrap().get("a").unwrap().id(), &WriteOptions::pretty()).unwrap();
    let bytes = json.clone().into_bytes();
    // JSON from a trickling stream, straight into the binary writer: the same bytes as the tree's.
    let parsed = Document::parse_json(&json).unwrap();
    let mut w = BinaryWriter::new(Vec::new(), &WriteOptions::default()).unwrap();
    let mut events =
        Events::new(Trickle(std::io::Cursor::new(bytes.clone())), JsonReader::new(&ReadOptions::default()));
    for item in &mut events {
        let (e, _) = item.unwrap();
        w.write(&e).unwrap();
    }
    assert_eq!(events.bytes_read(), bytes.len() as u64);
    assert_eq!(w.finish().unwrap(), parsed.to_binary(parsed.root(), &WriteOptions::default()).unwrap());
    // Binary back to events, into JSON text.
    let bin = doc.to_binary(doc.root(), &WriteOptions::default()).unwrap();
    let n: usize = Events::new(std::io::Cursor::new(bin), BinaryReader::new(&ReadOptions::default())).count();
    assert_eq!(n, doc.events(doc.root()).unwrap().count());
    // XML events convert to the shared Event and write back the same text.
    let text = "<r a=\"1\">t<b/><!--c--></r>";
    let mut w = XmlWriter::new(Vec::new(), &WriteOptions::compact()).unwrap();
    for item in Events::new(text.as_bytes(), XmlReader::new(&ReadOptions::default())) {
        w.write(&item.unwrap().0.into_event()).unwrap();
    }
    assert_eq!(w.finish().unwrap(), text.as_bytes());
    // CSV events, and an error ends the iteration.
    let n = Events::new(&b"a,b\n1,2\n"[..], CsvReader::new(&ReadOptions::default())).count();
    assert_eq!(n, 6);
    let mut bad = Events::new(&b"[1,]"[..], JsonReader::new(&ReadOptions::default()));
    assert!(bad.by_ref().any(|r| r.is_err()));
    assert!(bad.next().is_none());
}

fn arb_event() -> impl Strategy<Value = Event> {
    prop_oneof![
        Just(Event::StartArray),
        Just(Event::EndArray),
        Just(Event::StartObject),
        Just(Event::EndObject),
        Just(Event::EndElement),
        "[a-c]{0,2}".prop_map(Event::Key),
        "[a-c]{1,2}".prop_map(|n| Event::StartElement { name: n, attrs: vec![] }),
        any::<i64>().prop_map(Event::Int),
        any::<f64>().prop_map(Event::Float),
        ".{0,4}".prop_map(Event::String),
        Just(Event::Null),
        Just(Event::Comment("c".into())),
        Just(Event::Doctype("d".into())),
        Just(Event::Bytes(vec![1])),
    ]
}

fn check_random_events(events: &[Event]) {
    let o = WriteOptions::pretty();
    let mut j = JsonWriter::new(Vec::new(), &o).unwrap();
    let mut x = XmlWriter::new(Vec::new(), &o).unwrap();
    let mut c = CsvWriter::new(Vec::new(), &o).unwrap();
    let mut b = BinaryWriter::new(Vec::new(), &o).unwrap();
    for e in events {
        let _ = (j.write(e), x.write(e), c.write(e), b.write(e));
    }
    // Whatever the binary writer accepted and finished reads back to a tree that writes the same bytes.
    if let Ok(bytes) = b.finish() {
        let doc =
            Document::read_binary(&bytes, &ReadOptions { duplicates: Duplicates::Keep, ..Default::default() }).unwrap();
        assert_eq!(doc.to_binary(doc.root(), &o).unwrap(), bytes);
    }
    if let Ok(text) = j.finish() {
        let opts = ReadOptions { duplicates: Duplicates::Keep, ..Default::default() };
        Document::read_json(&text, &opts).unwrap();
    }
    let _ = (x.finish(), c.finish());
}

fn check_json_tree(text: &str) {
    let opts = ReadOptions { duplicates: Duplicates::Keep, ..Default::default() };
    let doc = Document::read_json(text.as_bytes(), &opts).unwrap();
    for o in opts_set() {
        assert_eq!(json_stream(&doc, &o), doc.to_json(doc.root(), &o).map_err(|e| e.to_string()));
    }
}

fn arb_json() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        Just("null".to_string()),
        any::<i64>().prop_map(|i| i.to_string()),
        any::<f64>().prop_filter("finite", |f| f.is_finite()).prop_map(|f| format!("{f:?}")),
        "[a-z ]{0,5}".prop_map(|s| format!("\"{s}\"")),
    ];
    leaf.prop_recursive(5, 50, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(|v| format!("[{}]", v.join(","))),
            prop::collection::vec(("[a-c]{1,2}", inner), 0..5).prop_map(|v| {
                let items: Vec<String> = v.into_iter().map(|(k, x)| format!("\"{k}\":{x}")).collect();
                format!("{{{}}}", items.join(","))
            }),
        ]
    })
}

proptest! {
    #[test]
    fn random_events_never_panic(events in prop::collection::vec(arb_event(), 0..30)) {
        check_random_events(&events);
    }

    #[test]
    fn random_json_trees_stream_the_same(text in arb_json()) {
        check_json_tree(&text);
    }
}

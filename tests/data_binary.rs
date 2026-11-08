//! The binary form: exact round trips of every node kind, the byte layout, every error with its byte offset,
//! limits against hostile input, checksums and truncation, positions, several values, piecewise reading equal to
//! whole reading, files, and subtree events.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::data::{
    BinaryReader, Document, Duplicates, Event, Kind, Limits, ReadOptions, Step, Value, WriteOptions, XmlEvent,
};
use proptest::prelude::*;

fn keep() -> ReadOptions {
    ReadOptions { duplicates: Duplicates::Keep, ..ReadOptions::default() }
}

fn bin(doc: &Document) -> Vec<u8> {
    doc.to_binary(doc.root(), &WriteOptions::default()).unwrap()
}

fn err(bytes: &[u8]) -> String {
    Document::read_binary(bytes, &ReadOptions::default()).unwrap_err().to_string()
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn with_crc(mut bytes: Vec<u8>) -> Vec<u8> {
    let c = crc32(&bytes);
    bytes.extend_from_slice(&c.to_le_bytes());
    bytes
}

type Events = Result<Vec<String>, String>;

fn events(data: &[u8], size: usize, opts: &ReadOptions) -> Events {
    let mut r = BinaryReader::new(opts);
    let mut pieces = data.chunks(size.max(1));
    let mut out = Vec::new();
    loop {
        match r.next().map_err(|e| e.to_string())? {
            Step::Event(e, p) => {
                out.push(format!("{e:?} {} {} {} {:?}", p.line, p.column, p.offset, r.attr_positions()))
            }
            Step::NeedMore => match pieces.next() {
                Some(p) => r.feed(p).map_err(|e| e.to_string())?,
                None => r.finish(),
            },
            Step::End => return Ok(out),
        }
    }
}

fn el(name: &str, attrs: &[(&str, &str)], children: Vec<Value>) -> Value {
    Value::Element {
        name: name.into(),
        attrs: attrs.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        children,
    }
}

fn every_kind() -> Value {
    Value::Object(vec![
        ("null".into(), Value::Null),
        ("bools".into(), Value::Array(vec![Value::Bool(true), Value::Bool(false)])),
        (
            "ints".into(),
            Value::Array([-33, -32, 0, 95, 96, 300, -300, i64::MAX, i64::MIN].iter().map(|&i| Value::Int(i)).collect()),
        ),
        (
            "floats".into(),
            Value::Array(
                [0.0, -0.0, 1.5, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, f64::from_bits(0x7FF0_0000_0000_0123)]
                    .iter()
                    .map(|&f| Value::Float(f))
                    .collect(),
            ),
        ),
        ("big".into(), Value::BigNum("123456789012345678901234567890".into())),
        ("huge".into(), Value::BigNum("1e400".into())),
        ("short".into(), Value::String("é ✓".into())),
        ("long".into(), Value::String("x".repeat(300))),
        ("empty".into(), Value::String(String::new())),
        ("bytes".into(), Value::Bytes(vec![0, 1, 255, 0x1F])),
        ("dup".into(), Value::Int(1)),
        ("dup".into(), Value::Int(2)),
        ("nested".into(), Value::Array(vec![Value::Array(vec![]), Value::Object(vec![])])),
        (
            "xml".into(),
            Value::Array(vec![
                Value::Doctype("html".into()),
                Value::Comment(" note ".into()),
                el(
                    "svg:g",
                    &[("id", "a"), ("xmlns:svg", "urn:x")],
                    vec![
                        Value::String("text ".into()),
                        Value::CData("<raw>".into()),
                        Value::Instruction { target: "pi".into(), data: "d".into() },
                        el("e", &[], vec![]),
                    ],
                ),
            ]),
        ),
    ])
}

#[test]
fn every_kind_round_trips_exactly() {
    let doc = Document::from_value(&every_kind()).unwrap();
    for checksum in [false, true] {
        for binary_positions in [false, true] {
            let w = WriteOptions { checksum, binary_positions, ..WriteOptions::default() };
            let bytes = doc.to_binary(doc.root(), &w).unwrap();
            let back = Document::read_binary(&bytes, &keep()).unwrap();
            assert!(back.same(back.root(), &doc, doc.root()));
            assert_eq!(back.to_binary(back.root(), &w).unwrap(), bytes);
        }
    }
    let back = Document::read_binary(&bin(&doc), &keep()).unwrap();
    let floats = back.node(back.root()).unwrap().get("floats").unwrap();
    assert_eq!(floats.at(1).unwrap().as_f64().unwrap().to_bits(), (-0.0f64).to_bits());
    assert_eq!(floats.at(6).unwrap().as_f64().unwrap().to_bits(), 0x7FF0_0000_0000_0123);
    assert_eq!(back.node(back.root()).unwrap().get("bytes").unwrap().kind(), Kind::Bytes);
    // Repeated keys follow ReadOptions::duplicates, as in JSON.
    let e = err(&bin(&doc));
    assert!(e.starts_with("byte ") && e.ends_with(": duplicate key \"dup\""), "{e}");
}

#[test]
fn small_ints_and_string_table() {
    let doc = Document::parse_json("[-33, -32, 95, 96]").unwrap();
    let w = WriteOptions { checksum: false, ..WriteOptions::default() };
    let b = doc.to_binary(doc.root(), &w).unwrap();
    assert_eq!(&b[6..], [0x0A, 0x04, 65, 0x80, 0xFF, 0x04, 0xC0, 0x01, 0x1F]);
    // A string over 255 bytes never joins the table; a short one is referenced after its first use.
    let long = "k".repeat(256);
    let v = Value::Array(vec![
        Value::Object(vec![(long.clone(), Value::Null), ("s".into(), Value::Null)]),
        Value::Object(vec![(long.clone(), Value::Null), ("s".into(), Value::Null)]),
    ]);
    let doc = Document::from_value(&v).unwrap();
    let b = doc.to_binary(doc.root(), &w).unwrap();
    assert_eq!(b.len(), 6 + 1 + (1 + 260 + 4 + 1) + (1 + 260 + 2 + 1) + 1);
    let back = Document::read_binary(&b, &ReadOptions::default()).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
    // More distinct keys than the table holds: later ones stay inline, and everything still reads back.
    let keys: Vec<(String, Value)> = (0..70_000).map(|i| (format!("k{i}"), Value::Int(i))).collect();
    let mut both = keys.clone();
    both.extend(keys.iter().rev().cloned());
    let v = Value::Array(vec![Value::Object(keys.clone()), Value::Object(keys)]);
    let doc = Document::from_value(&v).unwrap();
    let back = Document::read_binary(&bin(&doc), &ReadOptions::default()).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
}

#[test]
fn errors_with_byte_offsets() {
    let mut cases: Vec<(Vec<u8>, &str)> = vec![
        (b"".to_vec(), "not brightkiln binary data"),
        (b"XKDT\x01\x00\x01".to_vec(), "not brightkiln binary data"),
        (b"BK".to_vec(), "byte 2: unexpected end of input"),
        (b"BKDT\x00\x00\x01".to_vec(), "byte 4: unsupported binary format version 0"),
        (b"BKDT\x02\x00\x01".to_vec(), "byte 4: binary data of format 2 is newer than this library"),
        (b"BKDT\x01\x08\x01".to_vec(), "byte 5: unknown binary flags 0x08"),
        (b"BKDT\x01\x00\x20".to_vec(), "byte 6: unknown tag 0x20"),
        (b"BKDT\x01\x00\x00".to_vec(), "byte 6: unknown tag 0x00"),
        (b"BKDT\x01\x00\x1F".to_vec(), "byte 6: an end marker outside a container"),
        (b"BKDT\x01\x00\x01\x01".to_vec(), "byte 7: unexpected data after the value"),
        (b"BKDT\x01\x00\x0A".to_vec(), "byte 7: unexpected end of input"),
        (b"BKDT\x01\x00\x09\x05".to_vec(), "byte 7: a string table reference is out of range"),
        (b"BKDT\x01\x00\x0B\x03".to_vec(), "byte 7: a string table reference is out of range"),
        (b"BKDT\x01\x00\x07\x02a\xFF".to_vec(), "byte 9: invalid UTF-8"),
        (b"BKDT\x01\x00\x06\x03abc".to_vec(), "byte 6: a bignum is not number text"),
        (b"BKDT\x01\x00\x0B\x01\x01k\x1F".to_vec(), "byte 10: expected an object value, found an end marker"),
        (b"BKDT\x01\x00\x0B\x01\x01k\x81\x02\x82\x00".to_vec(), "byte 11: duplicate key \"k\""),
        (b"BKDT\x01\x00\x0C\x00\x01e\x01\x00\x01a".to_vec(), "byte 14: unexpected end of input"),
        (b"BKDT\x01\x00\x0C\x00\x011\x00".to_vec(), "byte 6: \"1\" is not a valid XML name"),
        (b"BKDT\x01\x00\x0C\x00\x01e\x01\x00\x01 \x00".to_vec(), "byte 11: \" \" is not a valid XML name"),
        (b"BKDT\x01\x00\x0C\x00\x01e\x02\x00\x01a\x00\x02\x00".to_vec(), "byte 15: duplicate attribute \"a\""),
        (b"BKDT\x01\x00\x10\x00\x03XmL\x00".to_vec(), "byte 6: \"XmL\" is not a valid instruction target"),
        (b"BKDT\x01\x04\x01\x00\x00\x00\x00".to_vec(), "byte 7: the checksum does not match"),
        (b"BKDT\x01\x04\x01\x00\x00".to_vec(), "byte 9: unexpected end of input"),
        (b"BKDT\x01\x02\x01\x80\x80\x80\x80\x10\x00\x00".to_vec(), "byte 7: a position is out of range"),
    ];
    let mut long = b"BKDT\x01\x00\x04".to_vec();
    long.extend([0xFF; 10]);
    long.push(1);
    cases.push((long, "byte 7: a varint is longer than 10 bytes"));
    let mut wide = b"BKDT\x01\x00\x04".to_vec();
    wide.extend([0xFF; 9]);
    wide.push(2);
    cases.push((wide, "byte 7: a varint does not fit in 64 bits"));
    for (bytes, msg) in &cases {
        assert_eq!(err(bytes), *msg, "{bytes:?}");
        for size in 1..4 {
            if msg.contains("duplicate") {
                break;
            }
            assert_eq!(events(bytes, size, &ReadOptions::default()).unwrap_err(), *msg, "{bytes:?} in pieces");
        }
    }
    // A good file with a checksum: every changed byte and every cut is found.
    let doc = Document::from_value(&every_kind()).unwrap();
    let good = bin(&doc);
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0x01;
        assert!(Document::read_binary(&bad, &keep()).is_err(), "byte {i} changed");
        let cut = Document::read_binary(&good[..i], &keep()).unwrap_err().to_string();
        let expect = if i == 0 {
            "not brightkiln binary data".to_string()
        } else {
            format!("byte {i}: unexpected end of input")
        };
        assert_eq!(cut, expect);
    }
}

#[test]
fn limits() {
    let mut deep = b"BKDT\x01\x00".to_vec();
    deep.extend([0x0A; 300]);
    assert_eq!(err(&deep), "byte 262: nesting is deeper than the limit of 256");
    // Deep trees read and write without recursion when the limit is lifted.
    let none = ReadOptions { limits: Limits::none(), ..ReadOptions::default() };
    let mut deep = b"BKDT\x01\x00".to_vec();
    deep.extend(std::iter::repeat_n(0x0A, 100_000));
    deep.extend(std::iter::repeat_n(0x1F, 100_000));
    let doc = Document::read_binary(&deep, &none).unwrap();
    let w = WriteOptions { checksum: false, ..WriteOptions::default() };
    assert_eq!(doc.to_binary(doc.root(), &w).unwrap(), deep);
    assert_eq!(doc.events(doc.root()).unwrap().count(), 200_000);
    // A hostile length fails at once, before anything is allocated.
    let huge = b"BKDT\x01\x00\x07\x80\x80\x80\x80\x80\x20".to_vec();
    assert_eq!(err(&huge), "byte 7: a string is longer than the limit of 67108864 bytes");
    assert_eq!(Document::read_binary(&huge, &none).unwrap_err().to_string(), "byte 13: unexpected end of input");
    let bytes = b"BKDT\x01\x00\x08\x80\x80\x80\x80\x80\x20".to_vec();
    assert_eq!(err(&bytes), "byte 7: a byte string is longer than the limit of 67108864 bytes");
    let few = ReadOptions { limits: Limits { max_nodes: 3, ..Limits::default() }, ..ReadOptions::default() };
    let doc = Document::parse_json("[1, 2, 3]").unwrap();
    assert_eq!(
        Document::read_binary(&bin(&doc), &few).unwrap_err().to_string(),
        "byte 9: the document has more nodes than the limit of 3"
    );
    let attrs = b"BKDT\x01\x00\x0C\x00\x01e\x80\x80\x80\x80\x10".to_vec();
    assert_eq!(
        Document::read_binary(&attrs, &few).unwrap_err().to_string(),
        "byte 6: the document has more nodes than the limit of 3"
    );
    let small = ReadOptions { limits: Limits { max_input: 5, ..Limits::default() }, ..ReadOptions::default() };
    assert_eq!(
        Document::read_binary(b"BKDT\x01\x00\x01", &small).unwrap_err().to_string(),
        "the input is larger than the limit of 5 bytes"
    );
}

#[test]
fn several_values() {
    let doc = Document::read_binary(b"BKDT\x01\x01\x81\x01\x0A\x1F", &ReadOptions::default()).unwrap();
    assert_eq!(doc.to_json(doc.root(), &WriteOptions::compact()).unwrap(), "[-31,null,[]]");
    let doc = Document::read_binary(b"BKDT\x01\x01", &ReadOptions::default()).unwrap();
    assert_eq!(doc.to_json(doc.root(), &WriteOptions::compact()).unwrap(), "[]");
    let data = with_crc(b"BKDT\x01\x05\x81\x01".to_vec());
    for size in 1..6 {
        assert_eq!(events(&data, size, &ReadOptions::default()), events(&data, usize::MAX, &ReadOptions::default()));
    }
    let doc = Document::read_binary(&data, &ReadOptions::default()).unwrap();
    assert_eq!(doc.to_json(doc.root(), &WriteOptions::compact()).unwrap(), "[-31,null]");
    let empty = with_crc(b"BKDT\x01\x05".to_vec());
    assert_eq!(Document::read_binary(&empty, &ReadOptions::default()).unwrap().node_count(), 1);
    let mut bad = data.clone();
    bad[7] = 0x02;
    assert_eq!(err(&bad), "byte 8: the checksum does not match");
    // With several values and a checksum, a cut shows as a checksum that does not match.
    assert_eq!(err(&data[..data.len() - 1]), "byte 7: the checksum does not match");
    let mut r = BinaryReader::new(&ReadOptions::default());
    r.feed(&data).unwrap();
    assert!(matches!(r.next().unwrap(), Step::Event(Event::Int(-31), _)));
    assert!(r.is_multiple() && r.has_checksum() && !r.has_positions());
}

#[test]
fn positions() {
    let json = "{\n  \"a\": [1, \"two\"],\n  \"b\": {\"c\": null}\n}";
    let doc = Document::parse_json(json).unwrap();
    let w = WriteOptions { binary_positions: true, ..WriteOptions::default() };
    let back = Document::read_binary(&doc.to_binary(doc.root(), &w).unwrap(), &ReadOptions::default()).unwrap();
    let a: Vec<_> = doc.events(doc.root()).unwrap().collect();
    let b: Vec<_> = back.events(back.root()).unwrap().collect();
    assert_eq!(a, b);
    // Without positions, nodes carry line 0 and their byte offset in the binary data.
    let back = Document::read_binary(&bin(&doc), &ReadOptions::default()).unwrap();
    let root = back.node(back.root()).unwrap();
    assert_eq!((root.pos().line, root.pos().offset), (0, 6));
    assert_eq!(root.get("a").unwrap().pos().offset, 10);
    // XML attribute positions survive too.
    let xml = Document::parse_xml("<a x=\"1\"\n   y=\"2\">t<!--c--></a>").unwrap();
    let back = Document::read_binary(&xml.to_binary(xml.root(), &w).unwrap(), &ReadOptions::default()).unwrap();
    assert!(back.same(back.root(), &xml, xml.root()));
    let (e1, e2) = (xml.xml_element().unwrap(), back.xml_element().unwrap());
    assert_eq!(xml.node(e1).unwrap().attr_pos("y"), back.node(e2).unwrap().attr_pos("y"));
    assert_eq!(back.node(e2).unwrap().attr_pos("y").unwrap().line, 2);
    // Errors about nodes read from binary point at their bytes.
    let doc = Document::read_binary(&bin(&Document::parse_json("[1e400]").unwrap()), &ReadOptions::default()).unwrap();
    assert!(doc.to_xml(doc.root(), &WriteOptions::compact()).is_err());
}

#[test]
fn pieces_equal_whole() {
    let samples = [
        Document::from_value(&every_kind()).unwrap(),
        Document::parse_json(r#"{"a": [1, 2, {"b": "c"}], "d": "e"}"#).unwrap(),
        Document::parse_xml("<r a=\"1\" b=\"2\"><x/>text<![CDATA[c]]><?p d?></r>").unwrap(),
    ];
    for doc in &samples {
        for binary_positions in [false, true] {
            let w = WriteOptions { binary_positions, ..WriteOptions::default() };
            let data = doc.to_binary(doc.root(), &w).unwrap();
            let whole = events(&data, usize::MAX, &keep());
            assert!(whole.is_ok());
            for size in 1..10 {
                assert_eq!(events(&data, size, &keep()), whole);
                let cut = &data[..data.len() * size / 10];
                assert_eq!(events(cut, size, &keep()), events(cut, usize::MAX, &keep()));
            }
        }
    }
}

#[test]
fn files_streams_and_reader_calls() {
    let dir = std::env::temp_dir().join(format!("bk_data_binary_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("doc.bkd");
    let doc = Document::from_value(&every_kind()).unwrap();
    doc.save_binary(&path, &WriteOptions::default()).unwrap();
    let back = Document::load_binary(&path, &keep()).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
    assert_eq!(std::fs::read(&path).unwrap(), bin(&doc));
    let back = Document::read_binary_from(std::io::Cursor::new(bin(&doc)), &keep()).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
    let mut sink = Vec::new();
    doc.write_binary(doc.root(), &mut sink, &WriteOptions::default()).unwrap();
    assert_eq!(sink, bin(&doc));
    // A subtree writes on its own.
    let xml = doc.node(doc.root()).unwrap().get("xml").unwrap().id();
    let sub = Document::read_binary(&doc.to_binary(xml, &WriteOptions::default()).unwrap(), &keep()).unwrap();
    assert!(sub.same(sub.root(), &doc, xml));
    assert!(Document::load_binary(dir.join("missing.bkd"), &keep())
        .unwrap_err()
        .to_string()
        .starts_with("could not open"));
    std::fs::remove_dir_all(&dir).unwrap();
    // Reader calls: feeding after finish, sticky errors, depth and position.
    let mut r = BinaryReader::new(&ReadOptions::default());
    r.feed(b"BKDT\x01\x00\x0A\x0A").unwrap();
    assert_eq!(
        r.next().unwrap(),
        Step::Event(Event::StartArray, brightkiln::data::Pos { line: 0, column: 0, offset: 6 })
    );
    assert!(matches!(r.next().unwrap(), Step::Event(Event::StartArray, _)));
    assert_eq!((r.depth(), r.position().offset), (2, 8));
    assert_eq!(r.next().unwrap(), Step::NeedMore);
    r.finish();
    assert!(r.feed(b"\x1F").is_err());
    let e = r.next().unwrap_err();
    assert_eq!(r.next().unwrap_err(), e);
}

#[test]
fn subtree_events_and_xml_events() {
    let doc = Document::parse_xml("<a k=\"v\">t<b/><!--c--></a>").unwrap();
    let ev: Vec<Event> = doc.events(doc.xml_element().unwrap()).unwrap().map(|(e, _)| e).collect();
    assert_eq!(
        ev,
        [
            Event::StartElement { name: "a".into(), attrs: vec![("k".into(), "v".into())] },
            Event::String("t".into()),
            Event::StartElement { name: "b".into(), attrs: vec![] },
            Event::EndElement,
            Event::Comment("c".into()),
            Event::EndElement,
        ]
    );
    assert_eq!(XmlEvent::Text("x".into()).into_event(), Event::String("x".into()));
    assert_eq!(XmlEvent::End { name: "a".into() }.into_event(), Event::EndElement);
    let removed = {
        let mut d = Document::parse_json("[1, 2]").unwrap();
        let id = d.node(d.root()).unwrap().at(0).unwrap().id();
        d.remove(id).unwrap();
        assert!(d.events(id).is_err());
        d
    };
    let back = Document::read_binary(&bin(&removed), &ReadOptions::default()).unwrap();
    assert_eq!(back.to_json(back.root(), &WriteOptions::compact()).unwrap(), "[2]");
}

fn arb_text() -> impl Strategy<Value = String> {
    prop_oneof![Just(String::new()), "[a-c]{1,3}", ".{0,40}", "x{30,40}", "[a-z]{250,260}"]
}

fn arb_name() -> impl Strategy<Value = String> {
    prop_oneof!["[a-z][a-z0-9]{0,2}", "[a-z]:[a-z]{1,2}", "k{250,260}"].prop_filter("not xml", |n| n != "xml")
}

fn arb_attrs() -> impl Strategy<Value = Vec<(String, String)>> {
    prop::collection::btree_map(arb_name(), arb_text(), 0..4).prop_map(|m| m.into_iter().collect())
}

fn arb_key() -> impl Strategy<Value = String> {
    prop_oneof!["[a-d]{1,2}", ".{0,8}", "k{250,260}"]
}

fn arb_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        (-40i64..100).prop_map(Value::Int),
        any::<u64>().prop_map(|b| Value::Float(f64::from_bits(b))),
        prop_oneof![Just("1e400"), Just("-99999999999999999999"), Just("2.5e-999")]
            .prop_map(|t| Value::BigNum(t.to_string())),
        arb_text().prop_map(Value::String),
        prop::collection::vec(any::<u8>(), 0..40).prop_map(Value::Bytes),
        arb_text().prop_map(Value::Comment),
        arb_text().prop_map(Value::CData),
        arb_text().prop_map(Value::Doctype),
        (arb_name(), arb_text()).prop_map(|(target, data)| Value::Instruction { target, data }),
    ];
    leaf.prop_recursive(5, 60, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::vec((arb_key(), inner.clone()), 0..6).prop_map(Value::Object),
            (arb_name(), arb_attrs(), prop::collection::vec(inner, 0..5))
                .prop_map(|(name, attrs, children)| Value::Element { name, attrs, children }),
        ]
    })
}

fn check_round_trip(v: &Value, checksum: bool, binary_positions: bool, size: usize) {
    let doc = Document::from_value(v).unwrap();
    let w = WriteOptions { checksum, binary_positions, ..WriteOptions::default() };
    let bytes = doc.to_binary(doc.root(), &w).unwrap();
    let back = Document::read_binary(&bytes, &keep()).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
    assert_eq!(back.to_binary(back.root(), &w).unwrap(), bytes);
    assert_eq!(events(&bytes, size, &keep()), events(&bytes, usize::MAX, &keep()));
}

fn check_damaged(v: &Value, at: usize, flip: u8, cut: usize, size: usize) {
    let doc = Document::from_value(v).unwrap();
    let mut bytes = doc.to_binary(doc.root(), &WriteOptions { checksum: false, ..WriteOptions::default() }).unwrap();
    let i = at % bytes.len();
    bytes[i] ^= flip;
    bytes.truncate(bytes.len() - cut % bytes.len());
    let whole = events(&bytes, usize::MAX, &keep());
    assert_eq!(events(&bytes, size, &keep()), whole);
    let _ = Document::read_binary(&bytes, &keep());
}

fn check_random(data: &[u8], size: usize) {
    let mut bytes = b"BKDT\x01".to_vec();
    bytes.extend_from_slice(data);
    let whole = events(&bytes, usize::MAX, &keep());
    assert_eq!(events(&bytes, size, &keep()), whole);
    if let Ok(doc) = Document::read_binary(&bytes, &keep()) {
        let w = WriteOptions { checksum: false, ..WriteOptions::default() };
        let again = Document::read_binary(&doc.to_binary(doc.root(), &w).unwrap(), &keep()).unwrap();
        assert!(again.same(again.root(), &doc, doc.root()));
    }
}

proptest! {
    #[test]
    fn random_trees_round_trip(v in arb_value(), checksum: bool, positions: bool, size in 1usize..9) {
        check_round_trip(&v, checksum, positions, size);
    }

    #[test]
    fn damaged_data_reads_the_same_in_pieces(
        v in arb_value(), at: usize, flip in 1u8.., cut: usize, size in 1usize..9
    ) {
        check_damaged(&v, at, flip, cut, size);
    }

    #[test]
    fn random_bytes_never_panic(data in prop::collection::vec(any::<u8>(), 0..200), size in 1usize..9) {
        check_random(&data, size);
    }
}

//! JSON and the value tree: exact numbers, every error with its line and column, limits against hostile input,
//! chunked reading equal to whole reading, writer output, tree editing, and round trips of random trees.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::data::{
    base64_decode, base64_encode, Document, Duplicates, Event, JsonReader, Kind, Limits, NonFinite, ReadOptions, Step,
    Value, WriteOptions,
};
use proptest::prelude::*;

fn err(text: &str) -> String {
    Document::parse_json(text).unwrap_err().to_string()
}

fn compact(doc: &Document) -> String {
    doc.to_json(doc.root(), &WriteOptions::compact()).unwrap()
}

fn root_value(text: &str) -> Value {
    let doc = Document::parse_json(text).unwrap();
    doc.to_value(doc.root()).unwrap()
}

/// Every event with its line and column, feeding `text` in pieces of `size` bytes.
fn events(text: &[u8], size: usize, opts: &ReadOptions) -> Result<Vec<(Event, u32, u32)>, String> {
    let mut r = JsonReader::new(opts);
    let mut pieces = text.chunks(size.max(1));
    let mut out = Vec::new();
    loop {
        match r.next().map_err(|e| e.to_string())? {
            Step::Event(e, p) => out.push((e, p.line, p.column)),
            Step::NeedMore => match pieces.next() {
                Some(p) => r.feed(p).map_err(|e| e.to_string())?,
                None => r.finish(),
            },
            Step::End => return Ok(out),
        }
    }
}

#[test]
fn numbers_keep_their_exactness() {
    assert_eq!(root_value("0"), Value::Int(0));
    assert_eq!(root_value("-9223372036854775808"), Value::Int(i64::MIN));
    assert_eq!(root_value("9223372036854775807"), Value::Int(i64::MAX));
    assert_eq!(root_value("9223372036854775808"), Value::BigNum("9223372036854775808".into()));
    assert_eq!(root_value("-123456789012345678901234567890"), Value::BigNum("-123456789012345678901234567890".into()));
    assert_eq!(root_value("1.0"), Value::Float(1.0));
    assert_eq!(root_value("1e2"), Value::Float(100.0));
    assert_eq!(root_value("2.5E-3"), Value::Float(0.0025));
    assert!(root_value("-0").identical(&Value::Float(-0.0)));
    assert!(root_value("-0.0").identical(&Value::Float(-0.0)));
    assert_eq!(root_value("0e-400"), Value::Float(0.0));
    assert_eq!(root_value("1e400"), Value::BigNum("1e400".into()));
    assert_eq!(root_value("-1e-400"), Value::BigNum("-1e-400".into()));
    assert_eq!(root_value("4.9e-324"), Value::Float(4.9e-324));
    let doc = Document::parse_json("[1e400, 12345678901234567890]").unwrap();
    let a = doc.node(doc.root()).unwrap();
    assert_eq!(a.at(0).unwrap().as_f64(), Some(f64::INFINITY));
    assert_eq!(a.at(1).unwrap().as_bignum(), Some("12345678901234567890"));
    assert_eq!(a.at(1).unwrap().as_i64(), None);
    assert_eq!(compact(&doc), "[1e400,12345678901234567890]");
    for (text, written) in [("-0", "-0.0"), ("1.0", "1.0"), ("1E2", "100.0"), ("1e300", "1e300"), ("0.1", "0.1")] {
        assert_eq!(compact(&Document::parse_json(text).unwrap()), written, "{text}");
    }
}

#[test]
fn bad_numbers_and_words() {
    for (text, msg) in [
        ("01", "line 1, column 1: not a valid number: 01"),
        ("1.", "line 1, column 1: not a valid number: 1."),
        ("[.5]", "line 1, column 2: expected a value, found '.'"),
        ("-", "line 1, column 1: not a valid number: -"),
        ("1e", "line 1, column 1: not a valid number: 1e"),
        ("+1", "line 1, column 1: expected a value, found '+'"),
        ("[1-2]", "line 1, column 2: not a valid number: 1-2"),
        ("NaN", "line 1, column 1: expected a value, found 'NaN'"),
        ("[Infinity]", "line 1, column 2: expected a value, found 'Infinity'"),
        ("tru", "line 1, column 1: expected a value, found 'tru'"),
        ("[truex]", "line 1, column 2: expected a value, found 'truex'"),
        ("[1x]", "line 1, column 3: expected ',' or ']', found 'x'"),
    ] {
        assert_eq!(err(text), msg, "{text}");
    }
}

#[test]
fn strings_and_escapes() {
    let v = root_value(r#""a\"b\\c\/d\b\f\n\r\t\u00e9\ud83d\ude00\u0000""#);
    assert_eq!(v, Value::String("a\"b\\c/d\u{8}\u{c}\n\r\té😀\u{0}".into()));
    assert_eq!(root_value("\"é😀\""), Value::String("é😀".into()));
    for (text, msg) in [
        (r#""\ud83d""#, "line 1, column 2: unpaired surrogate \\uD83D"),
        (r#""ab\ude00""#, "line 1, column 4: unpaired surrogate \\uDE00"),
        (r#""\ud83d\u0041""#, "line 1, column 2: unpaired surrogate \\uD83D"),
        (r#""\u12""#, "line 1, column 2: \\u needs four hex digits"),
        (r#""\q""#, "line 1, column 2: unknown escape"),
        ("\"a\tb\"", "line 1, column 3: a control character in a string must be escaped"),
        ("\"abc", "line 1, column 1: this string has no closing quote"),
        ("[\"é\", 'x']", "line 1, column 7: expected a value, found '''"),
    ] {
        assert_eq!(err(text), msg, "{text}");
    }
    let bad = Document::read_json(b"[\"ok\", \"a\xffb\"]", &ReadOptions::default()).unwrap_err();
    assert_eq!(bad.to_string(), "line 1, column 10: this text is not valid UTF-8");
    assert_eq!(bad.offset, 9);
}

#[test]
fn structure_errors_have_line_and_column() {
    for (text, msg) in [
        ("{\n  \"a\": 1,\n  \"b\" 2\n}", "line 3, column 7: expected ':', found '2'"),
        ("[1, 2,]", "line 1, column 7: a trailing comma is not allowed"),
        ("{\"a\": 1,}", "line 1, column 9: a trailing comma is not allowed"),
        ("{\"a\": 1]", "line 1, column 8: expected ',' or '}', found ']'"),
        ("[1}", "line 1, column 3: expected ',' or ']', found '}'"),
        ("{a: 1}", "line 1, column 2: expected a key in double quotes, found 'a'"),
        ("{\"a\": }", "line 1, column 7: expected a value, found '}'"),
        ("", "line 1, column 1: unexpected end of input"),
        ("   \n  ", "line 2, column 3: unexpected end of input"),
        ("[1,\n", "line 2, column 1: unexpected end of input"),
        ("1 2", "line 1, column 3: unexpected text after the value"),
        ("{} []", "line 1, column 4: unexpected text after the value"),
        ("[\u{1}]", "line 1, column 2: expected a value, found U+0001"),
        ("[\"é\" x]", "line 1, column 6: expected ',' or ']', found 'x'"),
    ] {
        assert_eq!(err(text), msg, "{text:?}");
    }
    let e = Document::parse_json("{\n  \"a\": 1,\n  \"b\" 2\n}").unwrap_err();
    assert_eq!((e.line, e.column, e.offset), (3, 7, 18));
    assert_eq!(e.pos().offset, 18);
}

#[test]
fn bom_whitespace_and_positions() {
    let doc = Document::read_json(b"\xEF\xBB\xBF {\"a\":\r\n\t[true]}", &ReadOptions::default()).unwrap();
    let a = doc.node(doc.root()).unwrap().get("a").unwrap();
    assert_eq!((a.pos().line, a.pos().column, a.pos().offset), (2, 2, 12));
    assert_eq!(a.at(0).unwrap().as_bool(), Some(true));
    let r = doc.node(doc.root()).unwrap();
    assert_eq!((r.pos().line, r.pos().column), (1, 2));
    // A byte order mark is skipped only at the very start.
    assert_eq!(err("[1,\u{feff}2]"), "line 1, column 4: expected a value, found '\u{feff}'");
}

#[test]
fn limits() {
    let deep = "[".repeat(300);
    assert_eq!(err(&deep), "line 1, column 257: nesting is deeper than the limit of 256");
    let ok = format!("{}{}", "[".repeat(256), "]".repeat(256));
    assert!(Document::parse_json(&ok).is_ok());
    let opts = |limits| ReadOptions { limits, ..ReadOptions::default() };
    let small = opts(Limits { max_string: 4, ..Limits::default() });
    assert!(Document::read_json(b"[\"abcd\", 1234]", &small).is_ok());
    let e = Document::read_json(b"[\"abcde\"]", &small).unwrap_err();
    assert_eq!(e.to_string(), "line 1, column 2: a string is longer than the limit of 4 bytes");
    let e = Document::read_json(b"[12345]", &small).unwrap_err();
    assert_eq!(e.to_string(), "line 1, column 2: a number is longer than the limit of 4 bytes");
    let nodes = opts(Limits { max_nodes: 3, ..Limits::default() });
    assert!(Document::read_json(b"[1, 2]", &nodes).is_ok());
    let e = Document::read_json(b"[1, 2, 3]", &nodes).unwrap_err();
    assert_eq!(e.to_string(), "line 1, column 8: the document has more nodes than the limit of 3");
    let input = opts(Limits { max_input: 5, ..Limits::default() });
    assert!(Document::read_json(b"[1,2]", &input).is_ok());
    let e = Document::read_json(b"[1, 2]", &input).unwrap_err();
    assert_eq!(e.to_string(), "the input is larger than the limit of 5 bytes");
    // An over-long string is refused while it is still arriving, without waiting for its end.
    let mut r = JsonReader::new(&small);
    r.feed(b"\"abcdefgh").unwrap();
    assert!(r.next().is_err());
    // After an error the reader keeps returning it.
    assert_eq!(r.next().unwrap_err().to_string(), "line 1, column 1: a string is longer than the limit of 4 bytes");
    assert!(r.feed(b"x").is_err());
}

#[test]
fn deep_trees_without_limits_never_recurse() {
    let n = 100_000;
    let text = format!("{}{}", "[".repeat(n), "]".repeat(n));
    let opts = ReadOptions { limits: Limits::none(), ..ReadOptions::default() };
    let doc = Document::read_json(text.as_bytes(), &opts).unwrap();
    assert_eq!(doc.node_count(), n);
    assert_eq!(compact(&doc), text);
    assert!(doc.same(doc.root(), &doc.clone(), doc.root()));
    assert!(doc.to_value(doc.root()).is_none(), "too deep for a Value");
    let mut doc = doc;
    let first = doc.node(doc.root()).unwrap().at(0).unwrap().id();
    doc.remove(first).unwrap();
    assert_eq!(doc.node_count(), 1);
}

#[test]
fn duplicate_keys() {
    let text = "{\"a\": 1, \"b\": 2,\n \"a\": [3]}";
    assert_eq!(err(text), "line 2, column 2: duplicate key \"a\"");
    let read = |duplicates| Document::read_json(text.as_bytes(), &ReadOptions { duplicates, ..ReadOptions::default() });
    let keep = read(Duplicates::Keep).unwrap();
    let r = keep.node(keep.root()).unwrap();
    assert_eq!(r.len(), 3);
    assert_eq!(r.get("a").unwrap().as_i64(), Some(1));
    assert_eq!(r.get_all("a").count(), 2);
    assert_eq!(compact(&keep), "{\"a\":1,\"b\":2,\"a\":[3]}");
    let last = read(Duplicates::Last).unwrap();
    assert_eq!(compact(&last), "{\"a\":[3],\"b\":2}");
    assert_eq!(last.node_count(), 4);
    // Big objects (with a key index) behave the same.
    let mut big: String = (0..40).map(|i| format!("\"k{i}\": {i}, ")).collect();
    big = format!("{{{big}\"k7\": true}}");
    assert!(Document::parse_json(&big).unwrap_err().to_string().contains("duplicate key \"k7\""));
    let last = Document::read_json(big.as_bytes(), &ReadOptions { duplicates: Duplicates::Last, ..Default::default() })
        .unwrap();
    let r = last.node(last.root()).unwrap();
    assert_eq!(r.get("k7").unwrap().as_bool(), Some(true));
    assert_eq!(r.key_at(7), Some("k7"));
    assert_eq!(r.get("k39").unwrap().as_i64(), Some(39));
}

#[test]
fn multiple_values() {
    let opts = ReadOptions { multiple: true, ..ReadOptions::default() };
    let doc = Document::read_json(b"{\"a\":1}\n[2]\n3 \"x\"\n", &opts).unwrap();
    assert_eq!(compact(&doc), "[{\"a\":1},[2],3,\"x\"]");
    let empty = Document::read_json(b"  \n", &opts).unwrap();
    assert_eq!(compact(&empty), "[]");
    let e = Document::read_json(b"1\n[", &opts).unwrap_err();
    assert_eq!(e.to_string(), "line 2, column 2: unexpected end of input");
}

#[test]
fn writer_output() {
    let doc = Document::parse_json(r#"{"z": [1, {"y": null, "x": []}], "a": "é\u0001", "f": false}"#).unwrap();
    assert_eq!(compact(&doc), r#"{"z":[1,{"y":null,"x":[]}],"a":"é\u0001","f":false}"#);
    let pretty = doc.to_json(doc.root(), &WriteOptions::pretty()).unwrap();
    assert_eq!(
        pretty,
        "{\n  \"z\": [\n    1,\n    {\n      \"y\": null,\n      \"x\": []\n    }\n  ],\n  \"a\": \"é\\u0001\",\n  \"f\": false\n}"
    );
    let tabs = WriteOptions { tabs: true, sort_keys: true, ascii_only: true, ..WriteOptions::default() };
    assert_eq!(
        doc.to_json(doc.root(), &tabs).unwrap(),
        "{\n\t\"a\": \"\\u00e9\\u0001\",\n\t\"f\": false,\n\t\"z\": [\n\t\t1,\n\t\t{\n\t\t\t\"x\": [],\n\t\t\t\"y\": null\n\t\t}\n\t]\n}"
    );
    let emoji = Document::from_value(&Value::String("😀\n\"\\".into())).unwrap();
    let ascii = WriteOptions { ascii_only: true, ..WriteOptions::default() };
    assert_eq!(emoji.to_json(emoji.root(), &ascii).unwrap(), r#""\ud83d\ude00\n\"\\""#);
    // A node anywhere in the tree can be written on its own.
    let z = doc.node(doc.root()).unwrap().get("z").unwrap().id();
    assert_eq!(doc.to_json(z, &WriteOptions::compact()).unwrap(), r#"[1,{"y":null,"x":[]}]"#);
    let mut out = Vec::new();
    doc.write_json(z, &mut out, &WriteOptions::compact()).unwrap();
    assert_eq!(out, br#"[1,{"y":null,"x":[]}]"#);
}

#[test]
fn non_finite_floats_and_bytes() {
    let doc =
        Document::from_value(&Value::Array(vec![Value::Float(f64::NAN), Value::Float(f64::NEG_INFINITY)])).unwrap();
    let e = doc.to_json(doc.root(), &WriteOptions::compact()).unwrap_err();
    assert_eq!(e.to_string(), "JSON cannot hold NaN or infinity (NonFinite::Null writes null)");
    let null = WriteOptions { non_finite: NonFinite::Null, ..WriteOptions::default() };
    assert_eq!(doc.to_json(doc.root(), &null).unwrap(), "[null,null]");
    let doc = Document::from_value(&Value::Bytes(vec![0xff, 0x00, 0x41, 0x42])).unwrap();
    assert_eq!(doc.kind(doc.root()), Some(Kind::Bytes));
    assert_eq!(compact(&doc), "\"/wBBQg==\"");
    let back = Document::parse_json(&compact(&doc)).unwrap();
    assert_eq!(back.kind(back.root()), Some(Kind::String), "bytes come back as a string");
    let text = back.node(back.root()).unwrap().as_str().unwrap().to_string();
    assert_eq!(base64_decode(&text).unwrap(), vec![0xff, 0x00, 0x41, 0x42]);
}

#[test]
fn base64_is_strict() {
    for (bytes, text) in [(&b""[..], ""), (b"f", "Zg=="), (b"fo", "Zm8="), (b"foo", "Zm9v"), (b"foob", "Zm9vYg==")] {
        assert_eq!(base64_encode(bytes), text);
        assert_eq!(base64_decode(text).unwrap(), bytes);
    }
    for bad in ["Zg=", "Zg===", "Z===", "Zh==", "Zm9=", "Zg==Zg==", "Zm 9v", "Zm9v!", "=Zm9"] {
        assert_eq!(base64_decode(bad).unwrap_err().to_string(), "not valid base64", "{bad}");
    }
}

#[test]
fn editing_the_tree() {
    let mut doc = Document::new();
    assert_eq!(doc.kind(doc.root()), Some(Kind::Null));
    doc.set(doc.root(), Value::Object(vec![])).unwrap();
    let list = doc.insert(doc.root(), "list", Value::Array(vec![])).unwrap();
    let one = doc.push(list, 1).unwrap();
    doc.push(list, "two").unwrap();
    doc.push(list, Some(2.5f64)).unwrap();
    doc.push(list, Option::<i32>::None).unwrap();
    assert_eq!(compact(&doc), r#"{"list":[1,"two",2.5,null]}"#);
    // insert replaces the first entry's value in place, keeping its id; append adds a repeated key.
    let hp = doc.insert(doc.root(), "hp", 10).unwrap();
    assert_eq!(doc.insert(doc.root(), "hp", 20).unwrap(), hp);
    doc.append(doc.root(), "hp", 30).unwrap();
    assert_eq!(compact(&doc), r#"{"list":[1,"two",2.5,null],"hp":20,"hp":30}"#);
    assert_eq!(doc.parent(one), Some(list));
    assert_eq!(doc.parent(doc.root()), None);
    // Removed and replaced nodes are gone for good; ids are not reused.
    doc.remove(one).unwrap();
    assert!(!doc.contains(one));
    assert_eq!(doc.remove(one).unwrap_err().to_string(), "no such node");
    assert_eq!(doc.push(one, 1).unwrap_err().to_string(), "no such node");
    let count = doc.node_count();
    doc.set(list, Value::Array(vec![Value::Int(7)])).unwrap();
    assert_eq!(doc.node_count(), count - 2);
    let seven = doc.node(list).unwrap().at(0).unwrap().id();
    assert!(seven.get() > hp.get());
    assert_eq!(doc.push(hp, 1).unwrap_err().to_string(), "that node is not an array");
    assert_eq!(doc.insert(list, "k", 1).unwrap_err().to_string(), "that node is not an object");
    assert_eq!(doc.remove(doc.root()).unwrap_err().to_string(), "the root cannot be removed");
    let e = doc.push(list, Value::BigNum("12x".into())).unwrap_err();
    assert_eq!(e.to_string(), "not a valid number: \"12x\"");
    doc.push(list, Value::BigNum("1e999".into())).unwrap();
    assert_eq!(compact(&doc), r#"{"list":[7,1e999],"hp":20,"hp":30}"#);
    assert_eq!(doc.node(seven).unwrap().pos().line, 0, "made in code");
}

#[test]
fn big_objects_stay_correct_through_edits() {
    let mut doc = Document::new();
    doc.set(doc.root(), Value::Object(vec![])).unwrap();
    let ids: Vec<_> = (0..200).map(|i| doc.insert(doc.root(), &format!("k{i}"), i).unwrap()).collect();
    for i in (0..200).step_by(3) {
        doc.remove(ids[i]).unwrap();
    }
    let r = doc.node(doc.root()).unwrap();
    for i in 0..200 {
        let got = r.get(&format!("k{i}")).map(|n| n.as_i64().unwrap());
        assert_eq!(got, if i % 3 == 0 { None } else { Some(i as i64) }, "k{i}");
    }
    let keys: Vec<_> = r.entries().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys.len(), 133);
    assert_eq!(keys[0], "k1");
    assert_eq!(r.items().count(), 133);
}

#[test]
fn files_and_streams() {
    let dir = std::env::temp_dir().join(format!("bk_data_json_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("level.json");
    let doc = Document::parse_json(r#"{"name": "Level 1", "tiles": [[1, 0], [0, 1]]}"#).unwrap();
    doc.save_json(&path, &WriteOptions::pretty()).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.ends_with("]\n}\n"));
    let back = Document::load_json(&path, &ReadOptions::default()).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
    let e = Document::load_json(dir.join("missing.json"), &ReadOptions::default()).unwrap_err();
    assert!(e.to_string().starts_with("could not open "), "{e}");
    // A large stream, read through io::Read in pieces.
    let big: String = format!("[{}0]", "123456789, \"text\", ".repeat(50_000));
    let doc = Document::read_json_from(std::io::Cursor::new(big.as_bytes()), &ReadOptions::default()).unwrap();
    assert_eq!(doc.node(doc.root()).unwrap().len(), 100_001);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn events_and_positions() {
    let got = events(b"{\"a\": [1, -2.5, true],\n\"b\": null}", 1, &ReadOptions::default()).unwrap();
    let want = [
        (Event::StartObject, 1, 1),
        (Event::Key("a".into()), 1, 2),
        (Event::StartArray, 1, 7),
        (Event::Int(1), 1, 8),
        (Event::Float(-2.5), 1, 11),
        (Event::Bool(true), 1, 17),
        (Event::EndArray, 1, 21),
        (Event::Key("b".into()), 2, 1),
        (Event::Null, 2, 6),
        (Event::EndObject, 2, 10),
    ];
    assert_eq!(got, want);
}

fn arb_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<f64>().prop_filter("finite", |f| f.is_finite()).prop_map(Value::Float),
        "-?[1-9][0-9]{19,30}".prop_map(Value::BigNum),
        any::<String>().prop_map(Value::String),
    ];
    leaf.prop_recursive(4, 40, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::vec(("[a-c]{0,2}|.{0,4}", inner), 0..6).prop_map(Value::Object),
        ]
    })
}

fn same_events(text: &[u8], size: usize) -> Result<(), TestCaseError> {
    let opts = ReadOptions { duplicates: Duplicates::Keep, ..ReadOptions::default() };
    let whole = events(text, usize::MAX, &opts);
    let pieces = events(text, size, &opts);
    prop_assert_eq!(whole, pieces);
    Ok(())
}

fn round_trip(v: &Value, opts: &WriteOptions, size: usize) -> Result<(), TestCaseError> {
    let doc = Document::from_value(v).unwrap();
    let text = doc.to_json(doc.root(), opts).unwrap();
    let keep = ReadOptions { duplicates: Duplicates::Keep, ..ReadOptions::default() };
    let back = Document::read_json(text.as_bytes(), &keep).unwrap();
    prop_assert!(back.same(back.root(), &doc, doc.root()), "{}", text);
    prop_assert!(back.to_value(back.root()).unwrap().identical(v));
    same_events(text.as_bytes(), size)
}

fn any_bytes_are_safe(bytes: &[u8], size: usize) -> Result<(), TestCaseError> {
    let keep = ReadOptions { duplicates: Duplicates::Keep, ..ReadOptions::default() };
    if let Ok(doc) = Document::read_json(bytes, &keep) {
        let text = doc.to_json(doc.root(), &WriteOptions::compact()).unwrap();
        let back = Document::read_json(text.as_bytes(), &keep).unwrap();
        prop_assert!(back.same(back.root(), &doc, doc.root()));
    }
    same_events(bytes, size)
}

proptest! {
    #[test]
    fn random_trees_round_trip(v in arb_value(), size in 1usize..9, ascii in any::<bool>()) {
        round_trip(&v, &WriteOptions { ascii_only: ascii, ..WriteOptions::compact() }, size)?;
        round_trip(&v, &WriteOptions { ascii_only: ascii, ..WriteOptions::pretty() }, size)?;
    }

    #[test]
    fn floats_round_trip_to_the_bit(f in any::<f64>().prop_filter("finite", |f| f.is_finite())) {
        round_trip(&Value::Float(f), &WriteOptions::compact(), 3)?;
    }

    #[test]
    fn random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..64), size in 1usize..9) {
        any_bytes_are_safe(&bytes, size)?;
    }

    #[test]
    fn mangled_json_never_panics(v in arb_value(), cut in any::<prop::sample::Index>(), b in any::<u8>(), size in 1usize..9) {
        let doc = Document::from_value(&v).unwrap();
        let mut bytes = doc.to_json(doc.root(), &WriteOptions::pretty()).unwrap().into_bytes();
        let i = cut.index(bytes.len() + 1);
        if i < bytes.len() {
            bytes[i] = b;
        } else {
            bytes.push(b);
        }
        any_bytes_are_safe(&bytes, size)?;
        any_bytes_are_safe(&bytes[..i.min(bytes.len())], size)?;
    }
}

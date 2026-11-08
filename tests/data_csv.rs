//! CSV: reading into rows (fields, quoting, line ends, positions, headers, typing, blank and comment lines), every
//! error with its line and column, limits against hostile input, piecewise reading equal to whole reading, the
//! writer (quoting rules, headers, options, refusals), files, and round trips of random tables.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::data::{
    CsvEvent, CsvOptions, CsvReader, Document, Duplicates, Kind, Limits, LineEnding, NonFinite, ReadOptions, Step,
    Value, WriteOptions,
};
use proptest::prelude::*;

fn ro(csv: CsvOptions) -> ReadOptions {
    ReadOptions { csv, ..ReadOptions::default() }
}

fn wo(csv: CsvOptions) -> WriteOptions {
    WriteOptions { csv, ..WriteOptions::default() }
}

fn typed() -> CsvOptions {
    CsvOptions { infer: true, ..CsvOptions::default() }
}

fn rows(text: &str, csv: CsvOptions) -> Value {
    let doc = Document::read_csv(text.as_bytes(), &ro(csv)).unwrap();
    doc.to_value(doc.root()).unwrap()
}

fn err(text: &str, csv: CsvOptions) -> String {
    Document::read_csv(text.as_bytes(), &ro(csv)).unwrap_err().to_string()
}

fn strs(rows: &[&[&str]]) -> Value {
    Value::Array(rows.iter().map(|r| Value::Array(r.iter().map(|&f| f.into()).collect())).collect())
}

fn obj(entries: &[(&str, Value)]) -> Value {
    Value::Object(entries.iter().map(|(k, v)| (k.to_string(), v.clone())).collect())
}

fn write(v: &Value, csv: CsvOptions) -> Result<String, String> {
    let doc = Document::from_value(v).unwrap();
    doc.to_csv(doc.root(), &wo(csv)).map_err(|e| e.to_string())
}

type Events = Result<Vec<(CsvEvent, u32, u32, u64)>, String>;

/// Every event with its line, column and offset, feeding `text` in pieces of `size` bytes.
fn events(text: &[u8], size: usize, opts: &ReadOptions) -> Events {
    let mut r = CsvReader::new(opts);
    let mut pieces = text.chunks(size.max(1));
    let mut out = Vec::new();
    loop {
        match r.next().map_err(|e| e.to_string())? {
            Step::Event(e, p) => out.push((e, p.line, p.column, p.offset)),
            Step::NeedMore => match pieces.next() {
                Some(p) => r.feed(p).map_err(|e| e.to_string())?,
                None => r.finish(),
            },
            Step::End => return Ok(out),
        }
    }
}

#[test]
fn fields_quotes_and_line_ends() {
    assert_eq!(rows("a,b,c\n1,2,3\n", CsvOptions::default()), strs(&[&["a", "b", "c"], &["1", "2", "3"]]));
    // No final line end; empty fields at either end; quotes with separators, line ends and doubled quotes.
    let text = ",x,\n\"q, \"\"r\"\"\",\"two\nlines\",\"\"";
    assert_eq!(rows(text, CsvOptions::default()), strs(&[&["", "x", ""], &["q, \"r\"", "two\nlines", ""]]));
    // \r\n and lone \r end rows; inside quotes they are kept as written.
    assert_eq!(rows("a\r\nb\rc\n", CsvOptions::default()), strs(&[&["a"], &["b"], &["c"]]));
    assert_eq!(rows("\"x\r\ny\"\r\n", CsvOptions::default()), strs(&[&["x\r\ny"]]));
    // A leading byte order mark is skipped; a later one is text.
    assert_eq!(rows("\u{feff}a,\u{feff}b", CsvOptions::default()), strs(&[&["a", "\u{feff}b"]]));
    // Nothing at all, or only blank lines, is no rows.
    assert_eq!(rows("", CsvOptions::default()), Value::Array(vec![]));
    assert_eq!(rows("\n\r\n\r", CsvOptions::default()), Value::Array(vec![]));
    // Other separators and quotes, including non-ASCII ones.
    let semi = CsvOptions { separator: ';', quote: '\'', ..CsvOptions::default() };
    assert_eq!(rows("a;'b;''c'\n", semi), strs(&[&["a", "b;'c"]]));
    let tab = CsvOptions { separator: '\t', ..CsvOptions::default() };
    assert_eq!(rows("a b\tc\n", tab), strs(&[&["a b", "c"]]));
    let bar = CsvOptions { separator: '¦', quote: '«', ..CsvOptions::default() };
    assert_eq!(rows("é¦«x¦y«\n", bar), strs(&[&["é", "x¦y"]]));
    // Spaces are kept; a space before an opening quote makes the field unquoted text, which then is an error.
    assert_eq!(rows(" a , b ", CsvOptions::default()), strs(&[&[" a ", " b "]]));
}

#[test]
fn positions() {
    let ev = events("ab,\"c\nd\",é\r\nx,\r\r\n,y".as_bytes(), usize::MAX, &ReadOptions::default()).unwrap();
    let f = |t: &str, q: bool| CsvEvent::Field { text: t.into(), quoted: q };
    assert_eq!(
        ev,
        vec![
            (f("ab", false), 1, 1, 0),
            (f("c\nd", true), 1, 4, 3),
            (f("é", false), 2, 4, 9),
            (CsvEvent::EndRow, 2, 5, 11),
            (f("x", false), 3, 1, 13),
            (f("", false), 3, 3, 15),
            (CsvEvent::EndRow, 3, 3, 15),
            (f("", false), 5, 1, 18),
            (f("y", false), 5, 2, 19),
            (CsvEvent::EndRow, 5, 3, 20),
        ]
    );
    // Nodes keep where their field (or row) starts.
    let doc = Document::parse_csv("a,b\n\"c\",d").unwrap();
    let r1 = doc.node(doc.root()).unwrap().at(1).unwrap();
    assert_eq!((r1.pos().line, r1.pos().column), (2, 1));
    assert_eq!((r1.at(1).unwrap().pos().line, r1.at(1).unwrap().pos().column), (2, 5));
    // The BOM moves offsets, not columns.
    let ev = events("\u{feff}a".as_bytes(), 1, &ReadOptions::default()).unwrap();
    assert_eq!((ev[0].1, ev[0].2, ev[0].3), (1, 1, 3));
}

#[test]
fn headers_and_ragged_rows() {
    let h = CsvOptions { header: true, ..CsvOptions::default() };
    let v = rows("name,hp\nSlime,12\nBat,3\n", h);
    assert_eq!(
        v,
        Value::Array(vec![
            obj(&[("name", "Slime".into()), ("hp", "12".into())]),
            obj(&[("name", "Bat".into()), ("hp", "3".into())]),
        ])
    );
    // A header and no rows is no rows.
    assert_eq!(rows("a,b\n", h), Value::Array(vec![]));
    assert_eq!(err("a,b\n1\n", h), "line 2, column 1: this row has 1 field, but the header has 2");
    assert_eq!(
        err("a,b\n1,2\n1,2,3", CsvOptions::default()),
        "line 3, column 1: this row has 3 fields, but the first row has 2"
    );
    // Ragged: arrays keep their own length; with a header, missing fields are left out and extras keyed by column.
    let rag = CsvOptions { ragged: true, ..CsvOptions::default() };
    assert_eq!(rows("a\nb,c\n", rag), strs(&[&["a"], &["b", "c"]]));
    let hr = CsvOptions { header: true, ragged: true, ..CsvOptions::default() };
    assert_eq!(
        rows("a,b\n1\n1,2,3,4\n", hr),
        Value::Array(vec![
            obj(&[("a", "1".into())]),
            obj(&[("a", "1".into()), ("b", "2".into()), ("3", "3".into()), ("4", "4".into())]),
        ])
    );
    // Repeated column names follow ReadOptions::duplicates.
    assert_eq!(err("a,b,a\n1,2,3", h), "line 1, column 5: duplicate column name \"a\"");
    let keep = ReadOptions { duplicates: Duplicates::Keep, ..ro(h) };
    let doc = Document::read_csv(b"a,b,a\n1,2,3", &keep).unwrap();
    let row = doc.node(doc.root()).unwrap().at(0).unwrap();
    let all: Vec<_> = row.get_all("a").map(|n| n.as_str().unwrap()).collect();
    assert_eq!(all, ["1", "3"]);
    let last = ReadOptions { duplicates: Duplicates::Last, ..ro(h) };
    let doc = Document::read_csv(b"a,b,a\n1,2,3", &last).unwrap();
    assert_eq!(doc.to_value(doc.root()).unwrap(), Value::Array(vec![obj(&[("a", "3".into()), ("b", "2".into())])]));
    // An extra column whose number is also a header name is a repeated key.
    let e = Document::read_csv(b"3,x\n1,2,9", &ro(hr)).unwrap_err().to_string();
    assert_eq!(e, "line 2, column 5: duplicate key \"3\"");
}

#[test]
fn typing() {
    let cases: &[(&str, Value)] = &[
        ("", Value::Null),
        ("\"\"", "".into()),
        ("12", 12.into()),
        ("\"12\"", "12".into()),
        ("-7", (-7).into()),
        ("2.5", 2.5.into()),
        ("1e3", 1000.0.into()),
        ("-0", Value::Float(-0.0)),
        ("true", true.into()),
        ("false", false.into()),
        ("9223372036854775808", Value::BigNum("9223372036854775808".into())),
        ("1e400", Value::BigNum("1e400".into())),
        ("007", "007".into()),
        ("+5", "+5".into()),
        ("1.", "1.".into()),
        (".5", ".5".into()),
        ("NaN", "NaN".into()),
        ("inf", "inf".into()),
        ("True", "True".into()),
        ("null", "null".into()),
        (" 1", " 1".into()),
    ];
    for (text, want) in cases {
        let got = rows(&format!("{text},x\n"), typed());
        let Value::Array(r) = got else { panic!() };
        let Value::Array(f) = &r[0] else { panic!() };
        assert!(f[0].identical(want), "{text}: {:?}", f[0]);
    }
    // Without infer every field is a string, empty included.
    assert_eq!(rows("12,,true", CsvOptions::default()), strs(&[&["12", "", "true"]]));
    // Header names are never typed.
    let h = CsvOptions { header: true, infer: true, ..CsvOptions::default() };
    assert_eq!(rows("1,true\n2,\n", h), Value::Array(vec![obj(&[("1", 2.into()), ("true", Value::Null)])]));
}

#[test]
fn blank_and_comment_lines() {
    let text = "a,b\n\n#c,d\n\"#e\",f\n  \n";
    assert_eq!(
        rows(text, CsvOptions { ragged: true, ..CsvOptions::default() }),
        strs(&[&["a", "b"], &["#c", "d"], &["#e", "f"], &["  "]])
    );
    let c = CsvOptions { comment: Some('#'), ragged: true, ..CsvOptions::default() };
    assert_eq!(rows(text, c), strs(&[&["a", "b"], &["#e", "f"], &["  "]]));
    // A comment character later in a row is text.
    assert_eq!(rows("a,#b\n# all of this\r\n", c), strs(&[&["a", "#b"]]));
    // Blank lines kept: a row of one empty field (null when typed).
    let keep = CsvOptions { skip_blank: false, ..CsvOptions::default() };
    assert_eq!(rows("a\n\nb\r\n\r\n", keep), strs(&[&["a"], &[""], &["b"], &[""]]));
    let keep_typed = CsvOptions { skip_blank: false, infer: true, ..CsvOptions::default() };
    assert_eq!(
        rows("1\n\n", keep_typed),
        Value::Array(vec![Value::Array(vec![1.into()]), Value::Array(vec![Value::Null])])
    );
    // A comment line is skipped even with blank lines kept, and so is a comment before the header.
    let both = CsvOptions { skip_blank: false, comment: Some(';'), header: true, ..CsvOptions::default() };
    assert_eq!(rows(";note\nx\n1\n", both), Value::Array(vec![obj(&[("x", "1".into())])]));
}

#[test]
fn errors() {
    let d = CsvOptions::default();
    let cases: &[(&[u8], &str)] = &[
        (b"ab\"c", "line 1, column 3: a quote inside an unquoted field (quote the whole field and double the quote)"),
        (
            b"x\n \"a\"",
            "line 2, column 2: a quote inside an unquoted field (quote the whole field and double the quote)",
        ),
        (b"\"ab\"c", "line 1, column 5: expected a separator or a line end after the closing quote, found 'c'"),
        (b"\"ab\" ,", "line 1, column 5: expected a separator or a line end after the closing quote, found ' '"),
        (b"a\n\"b\nc", "line 2, column 1: a quoted field is not closed"),
        (b"\"", "line 1, column 1: a quoted field is not closed"),
        (b"a,\xff", "line 1, column 3: invalid UTF-8"),
        (b"\"a\xe2\x82\"", "line 1, column 3: invalid UTF-8"),
        (b"a\xe2\x82", "line 1, column 2: invalid UTF-8"),
        (b"\xef\xbb", "line 1, column 1: invalid UTF-8"),
        (b"a,b\nc", "line 2, column 1: this row has 1 field, but the first row has 2"),
    ];
    for (text, want) in cases {
        let got = Document::read_csv(text, &ro(d)).unwrap_err().to_string();
        assert_eq!(&got, want, "{:?}", String::from_utf8_lossy(text));
    }
    let bad = [
        (CsvOptions { separator: '\n', ..d }, "the CSV separator cannot be a line end"),
        (CsvOptions { quote: '\r', ..d }, "the CSV quote cannot be a line end"),
        (CsvOptions { quote: ',', ..d }, "the CSV separator and quote must differ"),
        (
            CsvOptions { comment: Some(','), ..d },
            "the CSV comment character must differ from the separator and quote and not be a line end",
        ),
    ];
    for (o, want) in bad {
        assert_eq!(err("a", o), want);
        assert_eq!(write(&strs(&[&["a"]]), o).unwrap_err(), want);
    }
    // After an error, every call gives it again.
    let mut r = CsvReader::new(&ReadOptions::default());
    r.feed(b"\"a\"b").unwrap();
    let e = r.next().unwrap_err();
    assert_eq!(r.next().unwrap_err(), e);
    assert_eq!(r.feed(b"x").unwrap_err(), e);
}

#[test]
fn limits() {
    let small = |l: Limits| ReadOptions { limits: l, ..ReadOptions::default() };
    let l = Limits { max_string: 4, ..Limits::default() };
    assert!(Document::read_csv(b"abcd,\"wxyz\"", &small(l)).is_ok());
    let e = Document::read_csv(b"ok\n\"wx\"\"yz\"", &small(l)).unwrap_err().to_string();
    assert_eq!(e, "line 2, column 1: a field is longer than the limit of 4 bytes");
    let l = Limits { max_nodes: 7, ..Limits::default() };
    assert!(Document::read_csv(b"a,b\nc,d", &small(l)).is_ok());
    let e = Document::read_csv(b"a,b\nc,d\ne,f", &small(l)).unwrap_err().to_string();
    assert_eq!(e, "line 3, column 1: the document has more nodes than the limit of 7");
    let l = Limits { max_input: 5, ..Limits::default() };
    let e = Document::read_csv(b"a,b,c", &small(l));
    assert!(e.is_ok());
    let e = Document::read_csv(b"a,b,cd", &small(l)).unwrap_err().to_string();
    assert_eq!(e, "the input is larger than the limit of 5 bytes");
    // Big quoted fields and long comment lines fed a byte at a time stay linear (this would take minutes if not).
    let mut text = b"\"".to_vec();
    text.extend(std::iter::repeat_n(b'x', 1 << 20));
    text.extend_from_slice(b"\"\n#");
    text.extend(std::iter::repeat_n(b'y', 1 << 20));
    let c = ReadOptions { csv: CsvOptions { comment: Some('#'), ..CsvOptions::default() }, ..ReadOptions::default() };
    let ev = events(&text, 1, &c).unwrap();
    assert_eq!(ev.len(), 2);
    // Many small rows.
    let big: String = (0..100_000).map(|i| format!("{i},{}\n", i * 2)).collect();
    let doc = Document::read_csv(big.as_bytes(), &ro(typed())).unwrap();
    assert_eq!(doc.node(doc.root()).unwrap().len(), 100_000);
    assert_eq!(doc.node(doc.root()).unwrap().at(99_999).unwrap().at(1).unwrap().as_i64(), Some(199_998));
}

const SAMPLES: &[&str] = &[
    "a,b,c\n1,2,3\n",
    ",x,\n\"q, \"\"r\"\"\",\"two\nlines\",\"\"",
    "a\r\nb\rc\n\r\n\"x\r\ny\"\r",
    "\u{feff}é,ü\n€,𝄞\n",
    "#c\na,b\n\n#d\n\"#e\",f",
    "\"ab\"c",
    "a\"b",
    "\"open",
    "a,b\n1,2,3",
    "a,b,a\n1,2,3",
];

#[test]
fn piecewise_equals_whole() {
    let mut texts: Vec<Vec<u8>> = SAMPLES.iter().map(|s| s.as_bytes().to_vec()).collect();
    texts.push(b"a,\xff".to_vec());
    texts.push(b"a\xe2\x82".to_vec());
    texts.push(b"a\xe2\x82,b".to_vec());
    texts.push(vec![0xEF, 0xBB]);
    texts.push(vec![0xEF, 0xBB, 0xBF]);
    let opts = [
        ReadOptions::default(),
        ro(CsvOptions { comment: Some('#'), skip_blank: false, ..CsvOptions::default() }),
        ro(CsvOptions { separator: '€', quote: 'ü', ..CsvOptions::default() }),
    ];
    for o in &opts {
        for t in &texts {
            let whole = events(t, usize::MAX, o);
            for size in 1..8 {
                assert_eq!(events(t, size, o), whole, "{:?} in pieces of {size}", String::from_utf8_lossy(t));
            }
            // The tree reads the same way.
            let a = Document::read_csv(t, o).map(|d| d.to_value(d.root()));
            let b = Document::read_csv_from(std::io::Cursor::new(t.clone()), o).map(|d| d.to_value(d.root()));
            assert_eq!(a, b);
        }
    }
}

#[test]
fn writer() {
    let d = CsvOptions::default();
    let v = Value::Array(vec![Value::Array(vec![
        "plain".into(),
        "a,b".into(),
        "say \"hi\"".into(),
        "two\nlines".into(),
        "cr\r".into(),
        " pad".into(),
        "pad\t".into(),
        "".into(),
        Value::Null,
        "12".into(),
        "true".into(),
        "007".into(),
        12.into(),
        2.5.into(),
        1.0.into(),
        Value::Float(-0.0),
        Value::BigNum("1e400".into()),
        false.into(),
        Value::Bytes(vec![1, 2, 3]),
    ])]);
    let want = "plain,\"a,b\",\"say \"\"hi\"\"\",\"two\nlines\",\"cr\r\",\" pad\",\"pad\t\",\"\",,\"12\",\"true\",007,\
                12,2.5,1.0,-0.0,1e400,false,AQID\n";
    assert_eq!(write(&v, d).unwrap(), want);
    // quote_all quotes strings only; null and numbers stay bare so typing reads them back.
    let all = CsvOptions { quote_all: true, ..d };
    let v2 = Value::Array(vec![Value::Array(vec!["x".into(), 1.into(), Value::Null, true.into()])]);
    assert_eq!(write(&v2, all).unwrap(), "\"x\",1,,true\n");
    // Line endings, separators, quotes.
    let crlf = CsvOptions { line_ending: LineEnding::CrLf, separator: ';', quote: '\'', ..d };
    assert_eq!(write(&strs(&[&["a;b", "it's"], &["c", "d"]]), crlf).unwrap(), "'a;b';'it''s'\r\nc;d\r\n");
    // The comment character and a BOM are quoted only at the start of a row.
    let c = CsvOptions { comment: Some('#'), ..d };
    assert_eq!(write(&strs(&[&["#a", "#b"]]), c).unwrap(), "\"#a\",#b\n");
    assert_eq!(write(&strs(&[&["\u{feff}a", "\u{feff}b"]]), d).unwrap(), "\"\u{feff}a\",\u{feff}b\n");
    // Objects: a header of every key in first-seen order, missing fields empty, repeats taking more columns.
    let objs = Value::Array(vec![
        obj(&[("name", "Slime".into()), ("hp", 12.into())]),
        obj(&[("hp", 3.into()), ("boss", true.into()), ("hp", 4.into())]),
    ]);
    assert_eq!(write(&objs, d).unwrap(), "name,hp,boss,hp\nSlime,12,,\n,3,true,4\n");
    let sorted = WriteOptions { sort_keys: true, ..wo(d) };
    let doc = Document::from_value(&objs).unwrap();
    assert_eq!(doc.to_csv(doc.root(), &sorted).unwrap(), "boss,hp,hp,name\n,12,,Slime\ntrue,3,4,\n");
    // Header names that need quotes; "12" as a name needs none (names are never typed).
    assert_eq!(write(&Value::Array(vec![obj(&[("", 1.into()), ("12", 2.into())])]), d).unwrap(), "\"\",12\n1,2\n");
    // An empty array writes nothing.
    assert_eq!(write(&Value::Array(vec![]), d).unwrap(), "");
    // Refusals.
    let refused: &[(Value, CsvOptions, &str)] = &[
        (Value::Object(vec![]), d, "CSV is written from an array of rows (arrays or objects)"),
        (Value::Array(vec![1.into()]), d, "row 1: a row must be an array or object"),
        (Value::Array(vec![Value::Array(vec![]), obj(&[])]), d, "the rows must be all arrays or all objects"),
        (Value::Array(vec![Value::Array(vec![])]), d, "row 1: a row with no fields cannot be written"),
        (Value::Array(vec![obj(&[])]), d, "objects with no keys give no columns to write"),
        (strs(&[&["a"], &[]]).clone(), d, "row 2: a row with no fields cannot be written"),
        (
            Value::Array(vec![Value::Array(vec![Value::Array(vec![])])]),
            d,
            "row 1: a field cannot hold an array or object",
        ),
        (
            Value::Array(vec![Value::Array(vec![1.into()]), Value::Array(vec![Value::Null])]),
            d,
            "row 2: a single empty field writes a blank line, which reading skips (turn skip_blank off to keep it)",
        ),
        (
            Value::Array(vec![Value::Array(vec![f64::NAN.into()])]),
            d,
            "row 1: CSV cannot hold NaN or infinity (NonFinite::Null writes an empty field)",
        ),
        (
            Value::Array(vec![Value::Array(vec![Value::Comment("x".into())])]),
            d,
            "row 1: a comment node cannot be written as CSV",
        ),
    ];
    for (v, o, want) in refused {
        assert_eq!(&write(v, *o).unwrap_err(), want);
    }
    // With blank lines kept, a single null is a blank line, and reads back.
    let keep = CsvOptions { skip_blank: false, infer: true, ..d };
    let v = Value::Array(vec![Value::Array(vec![1.into()]), Value::Array(vec![Value::Null])]);
    let text = write(&v, keep).unwrap();
    assert_eq!(text, "1\n\n");
    assert_eq!(rows(&text, keep), v);
    let nf = WriteOptions { non_finite: NonFinite::Null, ..wo(d) };
    let doc = Document::from_value(&Value::Array(vec![Value::Array(vec![f64::INFINITY.into(), 1.into()])])).unwrap();
    assert_eq!(doc.to_csv(doc.root(), &nf).unwrap(), ",1\n");
    let ascii = WriteOptions { ascii_only: true, ..wo(d) };
    let doc = Document::from_value(&strs(&[&["é"]])).unwrap();
    assert_eq!(
        doc.to_csv(doc.root(), &ascii).unwrap_err().to_string(),
        "row 1: CSV has no escapes for non-ASCII text (ascii_only)"
    );
    // An XML element is refused as a field; an element as the whole node is not rows.
    let doc = Document::parse_xml("<a/>").unwrap();
    let e = doc.to_csv(doc.xml_element().unwrap(), &wo(d)).unwrap_err().to_string();
    assert_eq!(e, "CSV is written from an array of rows (arrays or objects)");
    let doc = Document::parse_json("[[1]]").unwrap();
    let kind = doc.node(doc.root()).unwrap().at(0).unwrap().kind();
    assert_eq!(kind, Kind::Array);
}

#[test]
fn files_and_streams() {
    let dir = std::env::temp_dir().join(format!("bk_data_csv_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.csv");
    let v =
        Value::Array(vec![obj(&[("a", 1.into()), ("b", "x,y".into())]), obj(&[("a", Value::Null), ("b", "".into())])]);
    let doc = Document::from_value(&v).unwrap();
    let o = CsvOptions { header: true, infer: true, line_ending: LineEnding::CrLf, ..CsvOptions::default() };
    doc.save_csv(&path, &wo(o)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "a,b\r\n1,\"x,y\"\r\n,\"\"\r\n");
    let back = Document::load_csv(&path, &ro(o)).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
    let mut sink = Vec::new();
    doc.write_csv(doc.root(), &mut sink, &wo(o)).unwrap();
    assert_eq!(sink, std::fs::read(&path).unwrap());
    // A big table streams out in pieces and back.
    let big = Value::Array((0..20_000).map(|i| Value::Array(vec![i.into(), format!("row {i}").into()])).collect());
    let doc = Document::from_value(&big).unwrap();
    let mut sink = Vec::new();
    doc.write_csv(doc.root(), &mut sink, &wo(typed())).unwrap();
    let back = Document::read_csv_from(std::io::Cursor::new(sink), &ro(typed())).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
    let e = Document::load_csv(dir.join("missing.csv"), &ReadOptions::default()).unwrap_err().to_string();
    assert!(e.starts_with("could not open "), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn editing_then_writing() {
    let mut doc =
        Document::read_csv(b"a,b\n1,2\n", &ro(CsvOptions { header: true, infer: true, ..CsvOptions::default() }))
            .unwrap();
    let row = doc.node(doc.root()).unwrap().at(0).unwrap().id();
    doc.insert(row, "c", "new").unwrap();
    let b = doc.node(row).unwrap().get("b").unwrap().id();
    doc.set(b, 2.5).unwrap();
    assert_eq!(doc.to_csv(doc.root(), &WriteOptions::default()).unwrap(), "a,b,c\n1,2.5,new\n");
    // Rows read from CSV write as JSON too.
    assert_eq!(doc.to_json(doc.root(), &WriteOptions::compact()).unwrap(), r#"[{"a":1,"b":2.5,"c":"new"}]"#);
}

// ---- round trips of random tables ----

fn arb_text() -> impl Strategy<Value = String> {
    let pieces = prop_oneof![
        4 => "[a-z0-9 ]{0,6}",
        1 => Just(",".to_string()),
        1 => Just(";".to_string()),
        1 => Just("\"".to_string()),
        1 => Just("'".to_string()),
        1 => Just("\n".to_string()),
        1 => Just("\r".to_string()),
        1 => Just("\r\n".to_string()),
        1 => Just("#".to_string()),
        1 => Just("\t".to_string()),
        1 => Just("\u{feff}".to_string()),
        1 => Just("é𝄞".to_string()),
        1 => Just("12".to_string()),
        1 => Just("-0.5e3".to_string()),
        1 => Just("true".to_string()),
        1 => Just("".to_string()),
    ];
    proptest::collection::vec(pieces, 0..4).prop_map(|v| v.concat())
}

fn arb_scalar() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<f64>().prop_filter("finite", |f| f.is_finite()).prop_map(Value::Float),
        "[1-9][0-9]{19,30}".prop_map(Value::BigNum),
        arb_text().prop_map(Value::String),
    ]
}

fn arb_csv() -> impl Strategy<Value = CsvOptions> {
    (
        prop_oneof![Just(','), Just(';'), Just('\t'), Just('é')],
        prop_oneof![Just('"'), Just('\'')],
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        proptest::option::of(Just('#')),
    )
        .prop_map(|(separator, quote, crlf, quote_all, skip_blank, comment)| CsvOptions {
            separator,
            quote,
            line_ending: if crlf { LineEnding::CrLf } else { LineEnding::Lf },
            quote_all,
            skip_blank,
            comment,
            ..CsvOptions::default()
        })
}

fn round_trip(v: &Value, csv: CsvOptions, size: usize) -> Result<(), TestCaseError> {
    let doc = Document::from_value(v).unwrap();
    let text = match doc.to_csv(doc.root(), &wo(csv)) {
        Ok(t) => t,
        Err(e) => {
            // The one refusal a random table can meet: a one-field null row while blank lines are skipped.
            prop_assert!(csv.skip_blank && e.message.contains("blank line"), "{e}");
            return Ok(());
        }
    };
    let back = Document::read_csv(text.as_bytes(), &ro(csv));
    let back = back.map_err(|e| TestCaseError::fail(format!("{e} in {text:?}")))?;
    prop_assert!(back.same(back.root(), &doc, doc.root()), "{text:?} read back as {:?}", back.to_value(back.root()));
    let whole = events(text.as_bytes(), usize::MAX, &ro(csv));
    prop_assert_eq!(events(text.as_bytes(), size, &ro(csv)), whole);
    Ok(())
}

fn string_table(width: usize, cells: Vec<String>, csv: CsvOptions, size: usize) -> Result<(), TestCaseError> {
    let rows: Vec<Value> =
        cells.chunks(width).map(|r| Value::Array(r.iter().map(|s| s.as_str().into()).collect())).collect();
    let rows = rows.into_iter().filter(|r| matches!(r, Value::Array(a) if a.len() == width)).collect();
    round_trip(&Value::Array(rows), csv, size)
}

fn typed_table(width: usize, cells: Vec<Value>, csv: CsvOptions, size: usize) -> Result<(), TestCaseError> {
    let rows: Vec<Value> = cells.chunks_exact(width).map(|r| Value::Array(r.to_vec())).collect();
    round_trip(&Value::Array(rows), CsvOptions { infer: true, ..csv }, size)
}

fn object_table(keys: Vec<String>, cells: Vec<Value>, csv: CsvOptions, size: usize) -> Result<(), TestCaseError> {
    let rows: Vec<Value> = cells
        .chunks_exact(keys.len())
        .map(|r| Value::Object(keys.iter().cloned().zip(r.iter().cloned()).collect()))
        .collect();
    let csv = CsvOptions { infer: true, header: true, ..csv };
    let doc = Document::from_value(&Value::Array(rows.clone())).unwrap();
    let text = match doc.to_csv(doc.root(), &wo(csv)) {
        Ok(t) => t,
        Err(_) => return round_trip(&Value::Array(rows), csv, size),
    };
    let opts = ReadOptions { duplicates: Duplicates::Keep, ..ro(csv) };
    let back =
        Document::read_csv(text.as_bytes(), &opts).map_err(|e| TestCaseError::fail(format!("{e} in {text:?}")))?;
    if rows.is_empty() {
        prop_assert_eq!(back.node(back.root()).unwrap().len(), 0);
    } else {
        prop_assert!(back.same(back.root(), &doc, doc.root()), "{text:?}");
    }
    Ok(())
}

fn random_bytes(data: Vec<u8>, flags: u8, size: usize) -> Result<(), TestCaseError> {
    let csv = CsvOptions {
        header: flags & 1 != 0,
        infer: flags & 2 != 0,
        ragged: flags & 4 != 0,
        skip_blank: flags & 8 != 0,
        comment: (flags & 16 != 0).then_some('#'),
        ..CsvOptions::default()
    };
    let opts = ReadOptions { duplicates: Duplicates::Keep, ..ro(csv) };
    prop_assert_eq!(events(&data, size, &opts), events(&data, usize::MAX, &opts));
    if let Ok(doc) = Document::read_csv(&data, &opts) {
        if !csv.ragged {
            if let Ok(text) = doc.to_csv(doc.root(), &wo(csv)) {
                let back = Document::read_csv(text.as_bytes(), &opts).unwrap();
                prop_assert!(back.same(back.root(), &doc, doc.root()), "{text:?}");
            }
        }
    }
    Ok(())
}

proptest! {
    #[test]
    fn random_string_tables_round_trip(
        width in 1usize..5,
        cells in proptest::collection::vec(arb_text(), 0..24),
        csv in arb_csv(),
        size in 1usize..9,
    ) {
        string_table(width, cells, csv, size)?;
    }

    #[test]
    fn random_typed_tables_round_trip(
        width in 1usize..5,
        cells in proptest::collection::vec(arb_scalar(), 0..24),
        csv in arb_csv(),
        size in 1usize..9,
    ) {
        typed_table(width, cells, csv, size)?;
    }

    #[test]
    fn random_object_tables_round_trip(
        keys in proptest::collection::vec(prop_oneof![Just("a".to_string()), Just("b".to_string()), arb_text()], 1..4),
        cells in proptest::collection::vec(arb_scalar(), 0..16),
        csv in arb_csv(),
        size in 1usize..9,
    ) {
        object_table(keys, cells, csv, size)?;
    }

    #[test]
    fn random_bytes_read_the_same_in_pieces(
        data in proptest::collection::vec(
            prop_oneof![Just(b','), Just(b'"'), Just(b'\n'), Just(b'\r'), Just(b'#'), Just(b'1'), Just(b'a'), any::<u8>()],
            0..48,
        ),
        flags in any::<u8>(),
        size in 1usize..9,
    ) {
        random_bytes(data, flags, size)?;
    }
}

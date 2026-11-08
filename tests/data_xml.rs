//! XML: reading into the tree (structure, positions, entities, options), every error with its line and column,
//! limits against hostile input, piecewise reading equal to whole reading, the writer, namespaces, plain-object
//! mapping, tree editing, and round trips of random element trees.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::data::{
    Document, Kind, Limits, NonFinite, ReadOptions, Step, Value, WriteOptions, XmlEvent, XmlOptions, XmlReader,
};
use proptest::prelude::*;

fn err(text: &str) -> String {
    Document::parse_xml(text).unwrap_err().to_string()
}

fn xml_opts(xml: XmlOptions) -> ReadOptions {
    ReadOptions { xml, ..ReadOptions::default() }
}

fn compact(doc: &Document) -> String {
    doc.to_xml(doc.root(), &WriteOptions::compact()).unwrap()
}

fn el(name: &str, attrs: &[(&str, &str)], children: Vec<Value>) -> Value {
    Value::Element {
        name: name.into(),
        attrs: attrs.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        children,
    }
}

/// Every event with its line and column, feeding `text` in pieces of `size` bytes.
fn events(text: &[u8], size: usize, opts: &ReadOptions) -> Result<Vec<(XmlEvent, u32, u32)>, String> {
    let mut r = XmlReader::new(opts);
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
fn reads_structure_and_positions() {
    let text = "\u{FEFF}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE level [\n  <!ENTITY x \"y\">\n]>\n\
                <!-- top -->\n<level name=\"one\"\n       size='3'>\n  <?build fast?>\n  <hp>100</hp>\n  \
                <note><![CDATA[a < b]]> &amp; &#233;&#xE9;</note>\n</level>\n<?after x?>\n";
    let doc = Document::parse_xml(text).unwrap();
    let top = doc.node(doc.root()).unwrap();
    let kinds: Vec<Kind> = top.items().map(|n| n.kind()).collect();
    assert_eq!(kinds, [Kind::Doctype, Kind::Comment, Kind::Element, Kind::Instruction]);
    assert_eq!(top.at(0).unwrap().text(), Some("level [\n  <!ENTITY x \"y\">\n]"));
    assert_eq!(top.at(1).unwrap().text(), Some(" top "));
    assert_eq!(top.at(3).unwrap().name(), Some("after"));
    assert_eq!(top.at(3).unwrap().text(), Some("x"));
    let level = doc.node(doc.xml_element().unwrap()).unwrap();
    assert_eq!(level.kind().name(), "element");
    assert_eq!((level.pos().line, level.pos().column), (6, 1));
    assert_eq!(level.attrs().collect::<Vec<_>>(), [("name", "one"), ("size", "3")]);
    let size_pos = level.attr_pos("size").unwrap();
    assert_eq!((size_pos.line, size_pos.column), (7, 8));
    // Whitespace text between elements is kept by default.
    let kids: Vec<Kind> = level.items().map(|n| n.kind()).collect();
    assert_eq!(
        kids,
        [Kind::String, Kind::Instruction, Kind::String, Kind::Element, Kind::String, Kind::Element, Kind::String]
    );
    assert_eq!(level.at(0).unwrap().as_str(), Some("\n  "));
    let note = level.at(5).unwrap();
    assert_eq!(note.at(0).unwrap().kind(), Kind::CData);
    assert_eq!(note.at(0).unwrap().text(), Some("a < b"));
    assert_eq!(note.at(1).unwrap().as_str(), Some(" & éé"));
    assert_eq!((note.at(1).unwrap().pos().line, note.at(1).unwrap().pos().column), (10, 26));
}

#[test]
fn line_ends_and_attribute_whitespace() {
    let doc = Document::parse_xml("<a x=\"1\r\n2\t3&#10;4\">p\r\nq\rr</a>").unwrap();
    let a = doc.node(doc.xml_element().unwrap()).unwrap();
    assert_eq!(a.attr("x"), Some("1 2 3\n4"));
    assert_eq!(a.at(0).unwrap().as_str(), Some("p\nq\nr"));
    // Values made in code survive a round trip exactly: line ends and tabs in attributes are escaped.
    let v = el("a", &[("x", "1\n2\t3\r4 \"q\" <&>")], vec!["t\r\nu > ]]".into()]);
    let doc = Document::from_value(&v).unwrap();
    let text = compact(&doc);
    assert_eq!(text, "<a x=\"1&#10;2&#9;3&#13;4 &quot;q&quot; &lt;&amp;>\">t&#13;\nu &gt; ]]</a>");
    let back = Document::parse_xml(&text).unwrap();
    assert!(back.same(back.xml_element().unwrap(), &doc, doc.root()));
}

#[test]
fn read_options() {
    let text = "<a> x <!-- c --> y <![CDATA[ z ]]> <?p d?>\n  <b/>  </a>";
    let all = Document::parse_xml(text).unwrap();
    assert_eq!(all.node(all.xml_element().unwrap()).unwrap().len(), 9);
    let lean = XmlOptions { comments: false, cdata: false, instructions: false, ..XmlOptions::default() };
    let doc = Document::read_xml(text.as_bytes(), &xml_opts(lean)).unwrap();
    let a = doc.node(doc.xml_element().unwrap()).unwrap();
    // The comment, CDATA section and instruction no longer split the text: one run, then <b/>, then whitespace.
    assert_eq!(a.len(), 3);
    assert_eq!(a.at(0).unwrap().as_str(), Some(" x  y  z  \n  "));
    let no_ws = XmlOptions { whitespace: false, ..lean };
    let doc = Document::read_xml(text.as_bytes(), &xml_opts(no_ws)).unwrap();
    assert_eq!(doc.node(doc.xml_element().unwrap()).unwrap().len(), 2);
    let trim = XmlOptions { trim: true, ..lean };
    let doc = Document::read_xml(text.as_bytes(), &xml_opts(trim)).unwrap();
    let a = doc.node(doc.xml_element().unwrap()).unwrap();
    assert_eq!(a.len(), 2);
    assert_eq!(a.at(0).unwrap().as_str(), Some("x  y  z"));
    // Dropped comments between elements leave no trace.
    let doc = Document::read_xml(b"<!-- a --><r><!-- b --></r>", &xml_opts(lean)).unwrap();
    assert_eq!(compact(&doc), "<r/>");
}

#[test]
fn entities_are_never_expanded() {
    let bomb = "<!DOCTYPE lolz [\n <!ENTITY lol \"lol\">\n <!ENTITY lol2 \"&lol;&lol;&lol;&lol;&lol;\">\n]>\n\
                <lolz>&lol2;</lolz>";
    assert_eq!(err(bomb), "line 5, column 7: undefined entity &lol2;");
    let external = "<!DOCTYPE a [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><a>&x;</a>";
    assert_eq!(err(external), "line 1, column 58: undefined entity &x;");
    // The DOCTYPE itself is kept as text.
    let doc = Document::parse_xml("<!DOCTYPE a [<!ENTITY x \"]>\"> <!-- ]> -->]><a/>").unwrap();
    assert_eq!(doc.node(doc.root()).unwrap().at(0).unwrap().text(), Some("a [<!ENTITY x \"]>\"> <!-- ]> -->]"));
}

#[test]
fn limits() {
    let deep = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
    assert_eq!(err(&deep(257)), "line 1, column 769: nesting is deeper than the limit of 256");
    Document::parse_xml(&deep(256)).unwrap();
    // No recursion anywhere: a very deep tree reads, writes, compares and is removed.
    let none = ReadOptions { limits: Limits::none(), ..ReadOptions::default() };
    let text = deep(100_000);
    let doc = Document::read_xml(text.as_bytes(), &none).unwrap();
    assert_eq!(doc.node_count(), 100_001);
    assert!(doc.to_plain(doc.xml_element().unwrap(), false).is_none());
    let back = doc.to_xml(doc.root(), &WriteOptions::compact()).unwrap();
    let doc2 = Document::read_xml(back.as_bytes(), &none).unwrap();
    assert!(doc2.same(doc2.root(), &doc, doc.root()));
    let mut doc2 = doc2;
    doc2.remove(doc2.xml_element().unwrap()).unwrap();
    assert_eq!(doc2.node_count(), 1);
    let small = |limits: Limits| ReadOptions { limits, ..ReadOptions::default() };
    let s = Limits { max_string: 8, ..Limits::default() };
    Document::read_xml(b"<a>12345678</a>", &small(s)).unwrap();
    assert_eq!(
        Document::read_xml(b"<a>123456789</a>", &small(s)).unwrap_err().to_string(),
        "line 1, column 4: text is longer than the limit of 8 bytes"
    );
    // Separate CDATA sections count on their own.
    Document::read_xml(b"<a>1234<![CDATA[5678]]>9</a>", &small(s)).unwrap();
    let merged =
        ReadOptions { limits: s, xml: XmlOptions { cdata: false, ..XmlOptions::default() }, ..ReadOptions::default() };
    assert_eq!(
        Document::read_xml(b"<a>1234<![CDATA[5]]>6789</a>", &merged).unwrap_err().to_string(),
        "line 1, column 4: text is longer than the limit of 8 bytes"
    );
    assert_eq!(
        Document::read_xml(b"<a xxxxxxxxx='1'/>", &small(s)).unwrap_err().to_string(),
        "line 1, column 1: a tag is longer than the limit of 8 bytes"
    );
    // Attributes count as nodes.
    let n = Limits { max_nodes: 4, ..Limits::default() };
    Document::read_xml(b"<a x='1' y='2'/>", &small(n)).unwrap();
    assert_eq!(
        Document::read_xml(b"<a x='1' y='2' z='3'/>", &small(n)).unwrap_err().to_string(),
        "line 1, column 1: the document has more nodes than the limit of 4"
    );
    let i = Limits { max_input: 5, ..Limits::default() };
    assert_eq!(
        Document::read_xml(b"<abc/>", &small(i)).unwrap_err().to_string(),
        "the input is larger than the limit of 5 bytes"
    );
    // Many attributes: duplicates are still found quickly.
    let many: String = (0..5000).map(|k| format!(" a{k}='{k}'")).collect();
    Document::parse_xml(&format!("<e{many}/>")).unwrap();
    assert_eq!(
        err(&format!("<e{many} a4999='x'/>")),
        format!("line 1, column {}: duplicate attribute \"a4999\"", 3 + many.chars().count() + 1)
    );
}

const SAMPLES: &[&str] = &[
    "<a/>",
    "\u{FEFF}<?xml version='1.0' encoding='utf-8' standalone='yes'?>\n<!-- é -->\
     <a x=\"1\" y='&lt;&#x20AC;'>t&amp;u<b/>\
     <![CDATA[ c ]]>\r\n<?p q r?></a>\n<!-- end -->",
    "<!DOCTYPE r [ <!ENTITY e \"]>\"> <!-- > ] --> ]>\n<r>é€😀 text</r>",
    "<m:a xmlns:m='urn:m' m:k='v'><m:b xmlns:m='urn:n'/></m:a>",
    "<a>\n  <b>\n</a>",
    "<a x='1' x='2'/>",
    "<a>&nope;</a>",
    "<a><!-- -- --></a>",
    "<a>]]></a>",
    "<a/><b/>",
    "<a></a>tail",
    "<a>\u{1}</a>",
    "<a>\u{e9}\u{80}</a>",
    "<?xml version='1.0' encoding='latin1'?><a/>",
    "<a><![CDATA[unterminated",
    "<!DOCTYPE a [ 'unterminated",
    "<a x='unterminated",
    "<p:a/>",
];

#[test]
fn piecewise_equals_whole() {
    let mut texts: Vec<Vec<u8>> = SAMPLES.iter().map(|s| s.as_bytes().to_vec()).collect();
    texts.push(b"<a>\xff</a>".to_vec());
    texts.push(b"<a>\xe2\x82</a>".to_vec());
    texts.push(vec![0xEF, 0xBB]);
    let lean = XmlOptions {
        comments: false,
        cdata: false,
        instructions: false,
        whitespace: false,
        trim: true,
        ..Default::default()
    };
    for opts in [ReadOptions::default(), xml_opts(lean)] {
        for t in &texts {
            let whole = events(t, usize::MAX, &opts);
            for size in 1..8 {
                assert_eq!(events(t, size, &opts), whole, "{:?} in pieces of {size}", String::from_utf8_lossy(t));
            }
        }
    }
    let got = events(SAMPLES[1].as_bytes(), 3, &ReadOptions::default()).unwrap();
    assert!(matches!(&got[1].0, XmlEvent::Start { name, .. } if name == "a"));
    assert_eq!(got.len(), 10);
}

#[test]
fn errors_with_positions() {
    let cases: &[(&str, &str)] = &[
        ("", r#"line 1, column 1: the document has no root element"#),
        ("   ", r#"line 1, column 4: the document has no root element"#),
        ("text", r#"line 1, column 1: text is not allowed outside the root element"#),
        ("<a>", r#"line 1, column 4: unexpected end of input"#),
        ("<a></b>", r#"line 1, column 4: expected </a>, found </b>"#),
        ("</a>", r#"line 1, column 1: unexpected end tag </a>"#),
        ("<a></a><b/>", r#"line 1, column 8: a document has only one root element"#),
        ("<a/>junk", r#"line 1, column 5: text is not allowed outside the root element"#),
        ("<a x='1' x='2'/>", r#"line 1, column 10: duplicate attribute "x""#),
        ("<a x=1/>", r#"line 1, column 6: expected a quoted attribute value, found '1'"#),
        ("<a x='1'y='2'/>", r#"line 1, column 9: expected whitespace, '>' or '/>', found 'y'"#),
        ("<a x='<'/>", r#"line 1, column 7: '<' is not allowed in an attribute value"#),
        ("<a>&foo;</a>", r#"line 1, column 4: undefined entity &foo;"#),
        ("<a>&amp</a>", r#"line 1, column 4: an '&' must start an entity like &amp; or &#38;"#),
        ("<a>&#0;</a>", r#"line 1, column 4: &#0; is not a character allowed in XML"#),
        ("<a>&#x110000;</a>", r#"line 1, column 4: &#x110000; is not a character allowed in XML"#),
        ("<a>]]></a>", r#"line 1, column 4: "]]>" is not allowed in text"#),
        ("<a><!-- a -- b --></a>", r#"line 1, column 11: "--" is not allowed inside a comment"#),
        ("<a><!-- a ---></a>", r#"line 1, column 11: "--" is not allowed inside a comment"#),
        ("<![CDATA[x]]><a/>", r#"line 1, column 1: a CDATA section is only allowed inside an element"#),
        ("<a><?xml x?></a>", r#"line 1, column 4: an XML declaration is only allowed at the very start"#),
        ("<a><?1x?></a>", r#"line 1, column 6: expected an instruction target, found '1'"#),
        ("<a/><!DOCTYPE a>", r#"line 1, column 5: a DOCTYPE must come before the root element"#),
        ("<!DOCTYPE a><!DOCTYPE a><a/>", r#"line 1, column 13: only one DOCTYPE is allowed"#),
        ("<!DOCTYPEa><a/>", r#"line 1, column 10: expected whitespace after DOCTYPE, found 'a'"#),
        ("<a><!x></a>", r#"line 1, column 4: expected a comment, a CDATA section or a DOCTYPE after '<!'"#),
        ("<a>\u{1}</a>", r#"line 1, column 4: U+0001 is not allowed in XML"#),
        ("<p:a/>", r#"line 1, column 2: undeclared namespace prefix "p""#),
        ("<a p:x='1'/>", r#"line 1, column 4: undeclared namespace prefix "p""#),
        ("<a xmlns:p=''/>", r#"line 1, column 4: the namespace prefix "p" cannot be bound to an empty name"#),
        ("<a:b:c/>", r#"line 1, column 2: "a:b:c" is not a valid namespaced name"#),
        ("<?xml version='2.0'?><a/>", r#"line 1, column 7: unsupported XML version "2.0""#),
        ("<?xml version='1.0' encoding='latin1'?><a/>", r#"line 1, column 21: only UTF-8 is supported, not "latin1""#),
        (
            "<?xml encoding='utf-8'?><a/>",
            r#"line 1, column 7: the XML declaration must give version, encoding, standalone in order"#,
        ),
        ("<a>\n  <b>\n</a>", r#"line 3, column 1: expected </b>, found </a>"#),
        ("<a\n  x='1'\n  x='2'/>", r#"line 3, column 3: duplicate attribute "x""#),
        ("<a><b></a>", r#"line 1, column 7: expected </b>, found </a>"#),
        ("<a><!--", r#"line 1, column 8: unexpected end of input"#),
        ("<!DOCTYPE a [ <!ENTITY e 'x'> ]><a>&e;</a>", r#"line 1, column 36: undefined entity &e;"#),
        ("<1a/>", r#"line 1, column 2: expected an element name, found '1'"#),
        ("< a/>", r#"line 1, column 2: expected an element name, found ' '"#),
        ("<a/ >", r#"line 1, column 4: expected '>' after '/', found ' '"#),
        (" <?xml version='1.0'?><a/>", r#"line 1, column 2: an XML declaration is only allowed at the very start"#),
    ];
    for (text, want) in cases {
        assert_eq!(err(text), *want, "{text:?}");
    }
}

#[test]
fn writer() {
    let doc = Document::parse_xml("<?p x?><!--c--><a><b/>\n<c>x<d/>y</c><e><f/><!--g--></e></a>").unwrap();
    assert_eq!(compact(&doc), "<?p x?><!--c--><a><b/>\n<c>x<d/>y</c><e><f/><!--g--></e></a>");
    let no_ws = xml_opts(XmlOptions { whitespace: false, ..XmlOptions::default() });
    let doc = Document::read_xml(compact(&doc).as_bytes(), &no_ws).unwrap();
    let pretty = WriteOptions { xml_declaration: true, ..WriteOptions::pretty() };
    let text = doc.to_xml(doc.root(), &pretty).unwrap();
    assert_eq!(
        text,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<?p x?>\n<!--c-->\n<a>\n  <b/>\n  <c>x<d/>y</c>\n  \
         <e>\n    <f/>\n    \
         <!--g-->\n  </e>\n</a>"
    );
    let tabs = WriteOptions { tabs: true, ..WriteOptions::default() };
    assert_eq!(doc.to_xml(doc.xml_element().unwrap(), &tabs).unwrap().lines().nth(3), Some("\t<e>"));
    let back = Document::read_xml(text.as_bytes(), &no_ws).unwrap();
    assert!(back.same(back.root(), &doc, doc.root()));
    // Scalars inside elements are written as text; bytes as base64; null as nothing.
    let v = el(
        "n",
        &[],
        vec![Value::Int(-3), " ".into(), Value::Float(2.5), Value::Null, Value::Bool(true), Value::Bytes(vec![1, 2])],
    );
    let doc = Document::from_value(&v).unwrap();
    assert_eq!(compact(&doc), "<n>-3 2.5trueAQI=</n>");
    let ascii = WriteOptions { ascii_only: true, ..WriteOptions::default() };
    let doc = Document::from_value(&el("a", &[("t", "é😀")], vec!["€".into()])).unwrap();
    assert_eq!(doc.to_xml(doc.root(), &ascii).unwrap(), "<a t=\"&#xE9;&#x1F600;\">&#x20AC;</a>");
    // Errors.
    let write_err = |v: &Value, o: &WriteOptions| {
        let doc = Document::from_value(v).unwrap();
        doc.to_xml(doc.root(), o).unwrap_err().to_string()
    };
    let c = WriteOptions::compact();
    assert_eq!(
        write_err(&el("a", &[], vec![Value::Comment("x--y".into())]), &c),
        "a comment cannot hold \"--\" or end with \"-\""
    );
    assert_eq!(
        write_err(&el("a", &[], vec![Value::Comment("x-".into())]), &c),
        "a comment cannot hold \"--\" or end with \"-\""
    );
    assert_eq!(write_err(&el("a", &[], vec![Value::CData("]]>".into())]), &c), "a CDATA section cannot hold \"]]>\"");
    assert_eq!(
        write_err(&el("a", &[], vec![Value::Array(vec![])]), &c),
        "an array or object cannot be written inside an XML element (from_plain turns objects into elements)"
    );
    assert_eq!(
        write_err(&Value::Object(vec![]), &c),
        "an object cannot be written as XML (from_plain turns it into elements)"
    );
    assert_eq!(
        write_err(&Value::Array(vec![el("a", &[], vec![]), el("b", &[], vec![])]), &c),
        "an XML document needs exactly one root element"
    );
    assert_eq!(
        write_err(&Value::Array(vec!["x".into(), el("b", &[], vec![])]), &c),
        "an XML document holds only elements, comments, instructions and a DOCTYPE at the top"
    );
    assert_eq!(
        write_err(&Value::Array(vec![el("b", &[], vec![]), Value::Doctype("b".into())]), &c),
        "a DOCTYPE must come before the root element"
    );
    assert_eq!(
        write_err(&el("a", &[], vec![Value::Float(f64::NAN)]), &c),
        "XML cannot hold NaN or infinity (NonFinite::Null writes nothing)"
    );
    let null = WriteOptions { non_finite: NonFinite::Null, ..WriteOptions::default() };
    let doc = Document::from_value(&el("a", &[], vec![Value::Float(f64::INFINITY)])).unwrap();
    assert_eq!(doc.to_xml(doc.root(), &null).unwrap(), "<a></a>");
    assert_eq!(write_err(&el("a", &[], vec!["\u{1}".into()]), &c), "U+0001 cannot be written in XML text");
    assert_eq!(
        write_err(&el("a", &[], vec![Value::Comment("é".into())]), &ascii),
        "a comment cannot be written as ASCII only"
    );
    assert_eq!(write_err(&el("é", &[], vec![]), &ascii), "the name \"é\" cannot be written as ASCII only");
    // XML nodes cannot be written as JSON.
    let doc = Document::parse_xml("<a/>").unwrap();
    assert_eq!(
        doc.to_json(doc.xml_element().unwrap(), &c).unwrap_err().to_string(),
        "an XML element cannot be written as JSON (to_plain turns it into an object)"
    );
    let doc = Document::from_value(&Value::Comment("x".into())).unwrap();
    assert_eq!(doc.to_json(doc.root(), &c).unwrap_err().to_string(), "a comment node cannot be written as JSON");
}

#[test]
fn files_and_streams() {
    let dir = std::env::temp_dir().join(format!("bk_data_xml_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("level.xml");
    let doc = Document::parse_xml("<level><row>1 2</row></level>").unwrap();
    doc.save_xml(&path, &WriteOptions::pretty()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "<level>\n  <row>1 2</row>\n</level>\n");
    let back = Document::load_xml(&path, &ReadOptions::default()).unwrap();
    let no_ws = xml_opts(XmlOptions { whitespace: false, ..XmlOptions::default() });
    let lean = Document::read_xml_from(std::fs::File::open(&path).unwrap(), &no_ws).unwrap();
    assert!(lean.same(lean.root(), &doc, doc.root()));
    assert_eq!(back.node(back.xml_element().unwrap()).unwrap().len(), 3);
    let mut sink = Vec::new();
    doc.write_xml(doc.root(), &mut sink, &WriteOptions::compact()).unwrap();
    assert_eq!(sink, b"<level><row>1 2</row></level>");
    assert!(Document::load_xml(dir.join("missing.xml"), &ReadOptions::default())
        .unwrap_err()
        .to_string()
        .starts_with("could not open"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn namespaces() {
    let text = "<r xmlns='urn:d' xmlns:p='urn:p'><p:a p:x='1' y='2'><b xmlns=''/><p:c xmlns:p='urn:q'/></p:a>\
                <xml:z xml:lang='en'/></r>";
    let doc = Document::parse_xml(text).unwrap();
    let r = doc.xml_element().unwrap();
    let id = |path: &[usize]| {
        let mut n = doc.node(r).unwrap();
        for &i in path {
            n = n.at(i).unwrap();
        }
        n.id()
    };
    assert_eq!(doc.namespace(r), Some("urn:d"));
    assert_eq!(doc.namespace(id(&[0])), Some("urn:p"));
    assert_eq!(doc.attr_namespace(id(&[0]), "p:x"), Some("urn:p"));
    assert_eq!(doc.attr_namespace(id(&[0]), "y"), None);
    assert_eq!(doc.namespace(id(&[0, 0])), None);
    assert_eq!(doc.namespace(id(&[0, 1])), Some("urn:q"));
    assert_eq!(doc.namespace(id(&[1])), Some("http://www.w3.org/XML/1998/namespace"));
    assert_eq!(doc.attr_namespace(r, "xmlns:p"), Some("http://www.w3.org/2000/xmlns/"));
    assert_eq!(err("<a><p:b/></a>"), "line 1, column 5: undeclared namespace prefix \"p\"");
    assert_eq!(err("<a p:x='1'/>"), "line 1, column 4: undeclared namespace prefix \"p\"");
    let off = xml_opts(XmlOptions { namespaces: false, ..XmlOptions::default() });
    let doc = Document::read_xml(b"<p:a q:x='1' a:b:c='2'/>", &off).unwrap();
    assert_eq!(doc.namespace(doc.xml_element().unwrap()), None);
}

#[test]
fn plain_objects() {
    let doc = Document::parse_xml(
        "<level id=\"3\" name=\"One\"><size>12</size><spawn x=\"1.5\" y=\"-2\"/><spawn x=\"0\" y=\"007\"/>\
         <title>The <b>start</b>!</title><empty/><flag>true</flag>\n</level>",
    )
    .unwrap();
    let level = doc.xml_element().unwrap();
    let typed = doc.to_plain(level, true).unwrap();
    let spawn = |x: Value, y: Value| Value::Object(vec![("@x".into(), x), ("@y".into(), y)]);
    let want = Value::Object(vec![
        ("@id".into(), Value::Int(3)),
        ("@name".into(), "One".into()),
        ("size".into(), Value::Int(12)),
        (
            "spawn".into(),
            Value::Array(vec![spawn(Value::Float(1.5), Value::Int(-2)), spawn(Value::Int(0), "007".into())]),
        ),
        ("title".into(), Value::Object(vec![("#text".into(), "The !".into()), ("b".into(), "start".into())])),
        ("empty".into(), Value::Null),
        ("flag".into(), Value::Bool(true)),
    ]);
    assert!(typed.identical(&want), "{typed:?}");
    let strings = doc.to_plain(level, false).unwrap();
    let Value::Object(entries) = &strings else { panic!() };
    assert_eq!(entries[0], ("@id".to_string(), Value::String("3".into())));
    // And back: plain values to elements.
    let v = Value::from_plain("level", &want).unwrap();
    let doc2 = Document::from_value(&v).unwrap();
    assert_eq!(
        compact(&doc2),
        "<level id=\"3\" name=\"One\"><size>12</size><spawn x=\"1.5\" y=\"-2\"/><spawn x=\"0\" y=\"007\"/>\
         <title>The !<b>start</b></title><empty/><flag>true</flag></level>"
    );
    assert_eq!(
        Value::from_plain("a", &Value::Array(vec![])).unwrap_err().to_string(),
        "\"a\": from_plain needs an object or a single value, not an array"
    );
    let nested = Value::Object(vec![("k".into(), Value::Array(vec![Value::Array(vec![])]))]);
    assert_eq!(
        Value::from_plain("a", &nested).unwrap_err().to_string(),
        "\"k\": an array in an array cannot be written as elements"
    );
    assert_eq!(Value::from_plain("1a", &Value::Null).unwrap_err().to_string(), "\"1a\" is not a valid XML name");
    let attr_arr = Value::Object(vec![("@k".into(), Value::Array(vec![]))]);
    assert_eq!(
        Value::from_plain("a", &attr_arr).unwrap_err().to_string(),
        "an attribute or #text must be a plain value, not an array or object"
    );
}

#[test]
fn editing_elements() {
    let mut doc = Document::parse_xml("<a x='1'>t</a>").unwrap();
    let a = doc.xml_element().unwrap();
    doc.set_attr(a, "y", "2").unwrap();
    doc.set_attr(a, "x", "3").unwrap();
    assert_eq!(doc.set_attr(a, "1y", "2").unwrap_err().to_string(), "\"1y\" is not a valid XML name");
    assert!(doc.remove_attr(a, "y").unwrap());
    assert!(!doc.remove_attr(a, "y").unwrap());
    let b = doc.push(a, el("b", &[], vec![])).unwrap();
    doc.push(a, "u").unwrap();
    doc.push(a, "").unwrap();
    doc.push(a, "v").unwrap();
    doc.push(b, "w").unwrap();
    assert_eq!(compact(&doc), "<a x=\"3\">t<b>w</b>uv</a>");
    assert_eq!(doc.node(a).unwrap().len(), 5);
    doc.normalize_text(doc.root()).unwrap();
    assert_eq!(doc.node(a).unwrap().len(), 3);
    assert_eq!(doc.node(a).unwrap().at(2).unwrap().as_str(), Some("uv"));
    doc.remove(b).unwrap();
    assert_eq!(compact(&doc), "<a x=\"3\">tuv</a>");
    assert_eq!(doc.set_attr(doc.root(), "k", "v").unwrap_err().to_string(), "that node is not an element");
    assert_eq!(doc.insert(a, "k", 1).unwrap_err().to_string(), "that node is not an object");
    assert_eq!(
        Document::from_value(&el("a", &[("x", "1"), ("x", "2")], vec![])).unwrap_err().to_string(),
        "duplicate attribute \"x\""
    );
    assert_eq!(
        Document::from_value(&Value::Instruction { target: "xml".into(), data: String::new() })
            .unwrap_err()
            .to_string(),
        "\"xml\" is not a valid instruction target"
    );
    let v = doc.to_value(doc.root()).unwrap();
    assert!(v.identical(&Value::Array(vec![el("a", &[("x", "3")], vec!["t".into(), "uv".into()])])));
    assert_eq!(Kind::CData.name(), "cdata");
}

fn arb_name() -> impl Strategy<Value = String> {
    prop_oneof![Just("a".to_string()), Just("b".to_string()), Just("é-x.1".to_string()), "[a-z][a-z0-9_]{0,5}"]
}

fn arb_text() -> impl Strategy<Value = String> {
    "[a-z <>&\"'\\]\\n\\r\\té€😀]{0,8}[a-z]"
}

fn arb_attrs() -> impl Strategy<Value = Vec<(String, String)>> {
    prop::collection::vec(("[a-z]{1,3}", arb_text()), 0..3).prop_map(|v| {
        let mut seen = std::collections::HashSet::new();
        v.into_iter().filter(|(n, _)| seen.insert(n.clone())).collect::<Vec<_>>()
    })
}

fn arb_element() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        arb_text().prop_map(Value::String),
        "[a-z <>&é]{0,6}".prop_map(Value::Comment),
        "[a-z <>&\\]é]{0,6}"
            .prop_filter("a CDATA section cannot hold ]]>", |t| !t.contains("]]>"))
            .prop_map(Value::CData),
        ("[a-z][a-z0-9]{0,3}", "([a-z<>&][a-z <>&]{0,5})?")
            .prop_filter("not xml", |(t, _)| !t.eq_ignore_ascii_case("xml"))
            .prop_map(|(target, data)| Value::Instruction { target, data }),
    ];
    let element = (arb_name(), arb_attrs()).prop_map(|(name, attrs)| Value::Element { name, attrs, children: vec![] });
    let child = prop_oneof![leaf, element];
    child.prop_recursive(4, 40, 5, |inner| {
        (arb_name(), arb_attrs(), prop::collection::vec(inner, 0..5))
            .prop_map(|(name, attrs, children)| Value::Element { name, attrs, children })
    })
}

fn round_trip(v: Value, size: usize) -> Result<(), TestCaseError> {
    let root = match v {
        e @ Value::Element { .. } => e,
        other => el("r", &[], vec![other]),
    };
    let mut doc = Document::from_value(&Value::Array(vec![Value::Comment("c".into()), root])).unwrap();
    doc.normalize_text(doc.root()).unwrap();
    for (opts, read) in [
        (WriteOptions::compact(), ReadOptions::default()),
        (WriteOptions { ascii_only: true, ..WriteOptions::compact() }, ReadOptions::default()),
        (WriteOptions::pretty(), xml_opts(XmlOptions { whitespace: false, ..XmlOptions::default() })),
    ] {
        let text = match doc.to_xml(doc.root(), &opts) {
            Ok(t) => t,
            Err(e) if opts.ascii_only && e.to_string().contains("ASCII only") => continue,
            Err(e) => return Err(TestCaseError::fail(e.to_string())),
        };
        let back =
            Document::read_xml(text.as_bytes(), &read).map_err(|e| TestCaseError::fail(format!("{e}: {text}")))?;
        prop_assert!(back.same(back.root(), &doc, doc.root()), "{}", text);
        prop_assert_eq!(events(text.as_bytes(), size, &read), events(text.as_bytes(), usize::MAX, &read));
    }
    Ok(())
}

fn check_pieces(bytes: &[u8], size: usize) -> Result<(), TestCaseError> {
    let opts = ReadOptions::default();
    prop_assert_eq!(events(bytes, size, &opts), events(bytes, usize::MAX, &opts));
    Ok(())
}

proptest! {
    #[test]
    fn random_element_trees_round_trip(v in arb_element(), size in 1usize..9) {
        round_trip(v, size)?;
    }

    #[test]
    fn random_bytes_read_the_same_in_pieces(bytes in prop::collection::vec(prop_oneof![
        Just(b'<'), Just(b'>'), Just(b'/'), Just(b'!'), Just(b'-'), Just(b'?'), Just(b'&'), Just(b';'),
        Just(b'a'), Just(b'b'), Just(b'='), Just(b'\''), Just(b' '), Just(b'['), Just(b']'), Just(0xC3), Just(0xA9),
    ], 0..40), size in 1usize..6) {
        check_pieces(&bytes, size)?;
    }
}

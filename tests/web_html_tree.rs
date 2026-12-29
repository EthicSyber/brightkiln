//! HTML's tree: web-platform-tests' tree construction tests, the round trip through text and the binary form, fragments,
//! writing, limits, and the time hostile pages take.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{
    BinaryReader, DocBuilder, Document, Event, Format as As, HtmlEvent, HtmlNamespace, HtmlOptions, HtmlQuirks,
    HtmlReader, Kind, Limits, Node, NodeId, ReadOptions, Step, Value, WriteOptions, XmlWriter,
};
use brightkiln::web::encoding::Encoding;
use std::fmt::Write as _;

fn fixture(gz: &[u8]) -> Document {
    Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &ReadOptions::default()).unwrap()
}

/// The name, public and system identifiers of a DOCTYPE.
fn doctype(text: &str) -> (String, String, String) {
    let mut r = HtmlReader::new(&ReadOptions::default());
    r.feed(format!("<!DOCTYPE {text}>").as_bytes()).unwrap();
    r.finish();
    let Step::Event(HtmlEvent::Doctype { name, public, system, .. }, _) = r.next().unwrap() else { panic!("{text}") };
    (name.unwrap_or_default(), public.unwrap_or_default(), system.unwrap_or_default())
}

/// The tree as the tests have it: a line for each node and attribute, `| ` and two spaces for each level before it.
fn dump(doc: &Document) -> String {
    fn space(uri: Option<&str>) -> &'static str {
        match uri {
            Some("http://www.w3.org/2000/svg") => "svg ",
            Some("http://www.w3.org/1998/Math/MathML") => "math ",
            Some("http://www.w3.org/1999/xlink") => "xlink ",
            Some("http://www.w3.org/XML/1998/namespace") => "xml ",
            Some("http://www.w3.org/2000/xmlns/") => "xmlns ",
            _ => "",
        }
    }
    fn walk(doc: &Document, n: Node, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        let text = n.text().unwrap_or("");
        match n.kind() {
            Kind::Element => {
                let name = n.name().unwrap();
                writeln!(out, "| {pad}<{}{name}>", space(doc.namespace(n.id()))).unwrap();
                let mut attrs: Vec<String> = n
                    .attrs()
                    .map(|(name, value)| {
                        let space = space(doc.attr_namespace(n.id(), name));
                        let local = if space.is_empty() { name } else { name.split(':').next_back().unwrap() };
                        format!("| {pad}  {space}{local}=\"{value}\"")
                    })
                    .collect();
                attrs.sort_by_cached_key(|a| a.encode_utf16().collect::<Vec<u16>>());
                attrs.iter().for_each(|a| writeln!(out, "{a}").unwrap());
                let template = name == "template" && n.html_namespace() == Some(HtmlNamespace::Html);
                if template {
                    writeln!(out, "| {pad}  content").unwrap();
                }
                n.items().for_each(|c| walk(doc, c, depth + 1 + usize::from(template), out));
            }
            Kind::String => writeln!(out, "| {pad}\"{text}\"").unwrap(),
            Kind::Comment => writeln!(out, "| {pad}<!-- {text} -->").unwrap(),
            Kind::Instruction => writeln!(out, "| {pad}<?{} {text}?>", n.name().unwrap()).unwrap(),
            Kind::Doctype => {
                let (name, public, system) = doctype(text);
                let ids = if (&*public, &*system) == ("", "") {
                    String::new()
                } else {
                    format!(" \"{public}\" \"{system}\"")
                };
                writeln!(out, "| {pad}<!DOCTYPE {name}{ids}>").unwrap();
            }
            other => panic!("{other:?}"),
        }
    }
    let mut out = String::new();
    doc.node(doc.root()).unwrap().items().for_each(|n| walk(doc, n, 0, &mut out));
    out.truncate(out.trim_end_matches('\n').len());
    out
}

#[derive(Clone)]
struct Case {
    file: String,
    input: String,
    context: String,
    scripting: bool,
    tree: String,
}

/// The suite's tests, each once for every way it is to be read.
fn suite() -> Vec<Case> {
    let doc = fixture(include_bytes!("assets/web/html_trees.json.gz"));
    let mut out = Vec::new();
    for (file, cases) in doc.node(doc.root()).unwrap().entries() {
        for case in cases.items() {
            let text = |i| case.at(i).unwrap().as_str().unwrap().to_string();
            for scripting in [false, true] {
                let only = text(3);
                if only.is_empty() || (only == "on") == scripting {
                    out.push(Case {
                        file: file.to_string(),
                        input: text(0),
                        context: text(2),
                        scripting,
                        tree: text(4),
                    });
                }
            }
        }
    }
    out
}

fn options(scripting: bool) -> ReadOptions {
    ReadOptions { html: HtmlOptions { scripting, ..HtmlOptions::default() }, ..ReadOptions::default() }
}

fn read(case: &Case) -> Document {
    let opts = options(case.scripting);
    if case.context.is_empty() {
        Document::read_html(case.input.as_bytes(), &opts).unwrap()
    } else {
        Document::read_html_fragment(&case.input, &case.context, &opts).unwrap()
    }
}

#[test]
fn wpt_tree_construction_tests_pass() {
    let (mut failed, mut count, mut left_out) = (0, 0, 0);
    for case in suite() {
        let doc = read(&case);
        // A browser copies the chosen option into a select's button when it shows it. The page itself has it empty.
        if case.input.contains("<selectedcontent></button><option>") {
            left_out += 1;
            continue;
        }
        let got = dump(&doc);
        count += 1;
        if got != case.tree {
            failed += 1;
            if failed <= 5 {
                println!("{} {:?} in {:?}\nwanted\n{}\ngot\n{got}\n", case.file, case.input, case.context, case.tree);
            }
        }
    }
    println!("{count} runs, {failed} failed");
    assert_eq!((failed, left_out), (0, 8));
}

/// Why a tree cannot be written so that reading gives it again: HTML has no way to say it, or the standard's rules for writing
/// leave it out.
fn lost(doc: &Document, context: &str) -> Option<&'static str> {
    const RAW: [&str; 8] = ["style", "script", "xmp", "iframe", "noembed", "noframes", "noscript", "plaintext"];
    let mut found = RAW.contains(&context).then_some("a fragment for an element that has no escapes");
    let mut stack = vec![(doc.node(doc.root()).unwrap(), Vec::<&str>::new())];
    while let Some((node, above)) = stack.pop() {
        let parent = above.last().copied().unwrap_or("");
        let text = node.text().unwrap_or("");
        let why = match node.kind() {
            Kind::String if text.contains('\r') => Some("a carriage return"),
            Kind::String if ["pre", "textarea", "listing"].contains(&parent) && text.starts_with('\n') => {
                Some("a line end that starts a pre, a textarea or a listing")
            }
            Kind::String if parent == "script" && text.contains("<!--<script") => {
                Some("a script in a comment in a script")
            }
            Kind::Element if node.html_namespace() == Some(HtmlNamespace::Html) => match node.name().unwrap() {
                "plaintext" => Some("a plaintext, which has no end"),
                name @ ("a" | "nobr" | "form") if above.contains(&name) => Some("an a, nobr or form in another"),
                "p" | "table" if parent == "p" => Some("a p or a table in a p"),
                _ => None,
            },
            _ => None,
        };
        found = found.or(why);
        let mut above = above;
        above.push(node.name().unwrap_or(""));
        stack.extend(node.items().map(|n| (n, above.clone())));
    }
    found
}

/// Written and read again, every tree of the suite is the same, but for what HTML has no way to write.
#[test]
fn round_trips() {
    let (mut count, mut failed) = (0, 0);
    let mut exceptions = std::collections::BTreeMap::<&str, (usize, usize)>::new();
    for case in suite() {
        let doc = read(&case);
        let want = dump(&doc);
        let binary = doc.to_binary(doc.root(), &WriteOptions::default()).unwrap();
        assert_eq!(dump(&Document::read_binary(&binary, &ReadOptions::default()).unwrap()), want);

        let opts = WriteOptions { html_scripting: case.scripting, ..WriteOptions::default() };
        let text = doc.to_html(doc.root(), &opts).unwrap();
        let again = read(&Case { input: text.clone(), ..case.clone() });
        assert_eq!(again.html_quirks(), doc.html_quirks(), "{text}");
        let same = dump(&again) == want;
        count += 1;
        match lost(&doc, &case.context) {
            Some(why) => {
                let (all, differ) = exceptions.entry(why).or_default();
                *all += 1;
                *differ += usize::from(!same);
            }
            None if !same => {
                failed += 1;
                println!("in {:?}\n{text:?}\n{want}\n---- read again\n{}\n", case.context, dump(&again));
            }
            None => {}
        }
    }
    println!("{count} trees, {failed} differ without a reason; with one (how many trees, how many of them differ):");
    exceptions.iter().for_each(|(why, n)| println!("{why}: {n:?}"));
    assert_eq!(failed, 0);
    assert!(exceptions.values().all(|n| n.1 > 0) && exceptions.values().map(|n| n.0).sum::<usize>() * 10 < count);
}

/// The first element of this name, in document order.
fn find(doc: &Document, name: &str) -> NodeId {
    let mut stack = vec![doc.node(doc.root()).unwrap()];
    while let Some(n) = stack.pop() {
        if n.name() == Some(name) {
            return n.id();
        }
        stack.extend(n.items().collect::<Vec<_>>().into_iter().rev());
    }
    panic!("no {name}");
}

fn parse(html: &str) -> Document {
    Document::parse_html(html).unwrap()
}

fn html(doc: &Document) -> String {
    doc.to_html(doc.root(), &WriteOptions::default()).unwrap()
}

/// A tree written as XML and read again has the same elements in the same namespaces, or is refused.
#[test]
fn trees_are_written_as_xhtml_or_refused() {
    /// An element's namespace, name and attributes.
    type Element = (Option<String>, String, Vec<(String, String)>);
    fn elements(doc: &Document) -> Vec<Element> {
        let mut out = Vec::new();
        let mut stack = vec![doc.node(doc.root()).unwrap()];
        while let Some(n) = stack.pop() {
            if n.kind() == Kind::Element {
                let attrs = n.attrs().filter(|a| !a.0.starts_with("xmlns"));
                let mut attrs: Vec<_> = attrs.map(|(k, v)| (k.to_string(), v.to_string())).collect();
                attrs.sort();
                out.push((doc.namespace(n.id()).map(str::to_string), n.name().unwrap().to_string(), attrs));
            }
            stack.extend(n.items().collect::<Vec<_>>().into_iter().rev());
        }
        out
    }
    let (mut written, mut refused) = (0, 0);
    for case in suite().iter().filter(|c| c.context.is_empty()) {
        let doc = read(case);
        match doc.to_xml(doc.root(), &WriteOptions::default()) {
            Ok(xml) => {
                let again = Document::parse_xml(&xml).unwrap_or_else(|e| panic!("{e} in {xml}"));
                assert_eq!(elements(&again), elements(&doc), "{xml}");
                written += 1;
            }
            Err(_) => refused += 1,
        }
    }
    println!("{written} written, {refused} refused");
    assert!(written > refused * 5);
}

/// web-platform-tests' html/syntax/serializing-html-fragments: serializing.html, serializing-lt-gt.html, template.html,
/// processing-instructions.html, initial-linefeed-pre.html and escaping.html.
#[test]
fn html_is_written_as_web_platform_tests_have_it() {
    for (inside, want) in [
        ("<a></a>", None),
        ("<a b=c></a>", Some("<a b=\"c\"></a>")),
        ("<a b='&'></a>", Some("<a b=\"&amp;\"></a>")),
        ("<a b='&nbsp;'></a>", Some("<a b=\"&nbsp;\"></a>")),
        ("<a b='\"'></a>", Some("<a b=\"&quot;\"></a>")),
        ("<a b='<>'></a>", Some("<a b=\"&lt;&gt;\"></a>")),
        ("<a href=\"javascript:&quot;&lt;>&quot;\"></a>", Some("<a href=\"javascript:&quot;&lt;&gt;&quot;\"></a>")),
        ("<svg xlink:href=\"a\" xml:lang=\"b\" xmlns:svg=\"test\"></svg>", None),
        ("a &amp; &nbsp; &lt; &gt;", None),
        ("&quot;", Some("\"")),
        ("<style><&></style>", None),
        ("<script type=\"test\"><&></script>", None),
        ("<xmp><&></xmp>", None),
        ("<iframe><&></iframe>", None),
        ("<noembed><&></noembed>", None),
        ("<noframes><&></noframes>", None),
        ("<!--data-->", None),
        ("<a><b><c></c></b><d>e</d><f><g>h</g></f></a>", None),
        (
            "<template><table><td></table></template>",
            Some("<template><table><tbody><tr><td></td></tr></tbody></table></template>"),
        ),
        ("<?target?>", Some("<?target ?>")),
        ("<?target data?>", None),
        ("<pre>\nx</pre>", Some("<pre>x</pre>")),
        ("<pre>\n\nx</pre>", Some("<pre>\nx</pre>")),
        ("<textarea>\n\nx</textarea>", Some("<textarea>\nx</textarea>")),
        ("<listing>\n\nx</listing>", Some("<listing>\nx</listing>")),
        ("<br><a>test</a><img><b></b><wbr>", None),
    ] {
        let doc = parse(&format!("<body><span>{inside}</span>"));
        let span = find(&doc, "span");
        let want = want.unwrap_or(inside);
        assert_eq!(doc.inner_html(span).unwrap(), want);
        assert_eq!(doc.to_html(span, &WriteOptions::default()).unwrap(), format!("<span>{want}</span>"));
    }
    for name in
        "area base basefont bgsound br col embed frame hr img input keygen link meta param source track wbr".split(' ')
    {
        // one that has something in it, as only a script or an edit makes
        let mut doc = parse("<span></span>");
        let span = find(&doc, "span");
        let element = Value::HtmlElement {
            namespace: HtmlNamespace::Html,
            name: name.to_string(),
            attrs: Vec::new(),
            children: vec!["text".into()],
        };
        doc.set(span, element).unwrap();
        assert_eq!(doc.to_html(span, &WriteOptions::default()).unwrap(), format!("<{name}>"));
        assert_eq!(doc.inner_html(span).unwrap(), "");
    }
    // a noscript holds markup when scripts are off, and text when they are on
    for scripting in [false, true] {
        let doc = Document::read_html(b"<body><noscript><&></noscript>", &options(scripting)).unwrap();
        let opts = WriteOptions { html_scripting: scripting, ..WriteOptions::default() };
        let want = if scripting { "<noscript><&></noscript>" } else { "<noscript>&lt;&amp;&gt;</noscript>" };
        assert_eq!(doc.to_html(find(&doc, "noscript"), &opts).unwrap(), want);
    }
}

#[test]
fn ascii_only_writes_references_where_html_has_them() {
    let ascii = WriteOptions { ascii_only: true, ..WriteOptions::default() };
    let doc = parse("<p title=é>日本 😀");
    let text = doc.to_html(find(&doc, "p"), &ascii).unwrap();
    assert_eq!(text, "<p title=\"&#xE9;\">&#x65E5;&#x672C; &#x1F600;</p>");
    assert_eq!(dump(&parse(&text)), dump(&doc));
    for html in ["<!--é-->", "<script>é</script>", "<é>", "<p é>", "<!doctype é>"] {
        let doc = parse(html);
        assert_eq!(doc.to_html(doc.root(), &ascii).is_err(), html != "<é>", "{html}");
    }
}

/// The `<meta>` beyond the first 1024 bytes makes a browser start again.
#[test]
fn a_late_meta_changes_the_encoding() {
    let page = |before: usize, meta: &str| {
        let mut b = format!("<!DOCTYPE html><!--{}-->{meta}<title>", " ".repeat(before)).into_bytes();
        b.extend([0xE9, 0xD0]);
        b
    };
    let read = |bytes: &[u8]| {
        let (doc, report) = Document::read_html_report(bytes, &options(false)).unwrap();
        (report.encoding, doc.inner_html(find(&doc, "title")).unwrap(), report.decode_errors)
    };
    for before in [0, 2000, 200_000] {
        let is = |meta, encoding, text: &str, errors| {
            assert_eq!(read(&page(before, meta)), (encoding, text.to_string(), errors), "{meta} after {before}");
        };
        is("<meta charset=koi8-r>", Encoding::Koi8R, "Ип", 0);
        is("<meta http-equiv=content-type content='text/html; charset=koi8-r'>", Encoding::Koi8R, "Ип", 0);
        is("<meta charset=utf-16le>", Encoding::Utf8, "\u{FFFD}\u{FFFD}", 2);
        is("<meta charset=x-user-defined>", Encoding::Windows1252, "éÐ", 0);
        is("<meta charset=nonsense><meta charset=koi8-r>", Encoding::Koi8R, "Ип", 0);
    }
    // only a declaration that is an element counts, and only one the page's sender does not overrule
    assert_eq!(read(&page(2000, "<script>'<meta charset=koi8-r>'</script>")).0, Encoding::Utf8);
    let html = HtmlOptions { encoding: Some(Encoding::Windows1251), ..HtmlOptions::default() };
    let opts = ReadOptions { html, ..ReadOptions::default() };
    let (_, report) = Document::read_html_report(&page(2000, "<meta charset=koi8-r>"), &opts).unwrap();
    assert_eq!(report.encoding, Encoding::Windows1251);
}

#[test]
fn a_page_is_the_same_from_a_file_and_a_stream() {
    struct Slow<'a>(&'a [u8]);
    impl std::io::Read for Slow<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.len().min(7).min(buf.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }
    let opts = ReadOptions::default();
    let text = "<!DOCTYPE html><title>é</title><p>日本<svg viewbox=1><![CDATA[<x>]]></svg>".repeat(50);
    let doc = Document::read_html(text.as_bytes(), &opts).unwrap();
    assert_eq!(dump(&Document::read_html_from(Slow(text.as_bytes()), &opts).unwrap()), dump(&doc));

    let dir = std::env::temp_dir().join(format!("brightkiln-html-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.html");
    doc.save_html(&path, &WriteOptions::default()).unwrap();
    assert!(std::fs::read(&path).unwrap().starts_with(b"\xEF\xBB\xBF<!DOCTYPE html><html>"));
    assert_eq!(dump(&Document::load_html(&path, &opts).unwrap()), dump(&doc));
    assert_eq!(dump(&Document::load_on(As::Html, &path, &opts, &brightkiln::Runner::default()).unwrap()), dump(&doc));
    for (page, start) in
        [("<meta charset=utf-8>é", "<html>"), ("<p>e", "<html>"), ("<meta charset=koi8-r><p>é", "\u{FEFF}<html>")]
    {
        parse(page).save_html(&path, &WriteOptions::default()).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().starts_with(start), "{page}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_part_of_a_page_is_replaced_as_in_its_place() {
    let opts = ReadOptions::default();
    let mut doc = parse("<!DOCTYPE html><form><p>a</p></form><table><tr></table><svg></svg><textarea></textarea>");
    let set = |doc: &mut Document, name: &str, html: &str| {
        let id = find(doc, name);
        doc.set_inner_html(id, html, &opts).unwrap();
        doc.inner_html(id).unwrap()
    };
    assert_eq!(set(&mut doc, "tr", "x<td>1<p>2"), "x<td>1<p>2</p></td>");
    assert_eq!(set(&mut doc, "p", "<form><b>c"), "<b>c</b>", "a form is not put in a form");
    assert_eq!(set(&mut doc, "svg", "<g viewbox=1 /><circle>"), "<g viewBox=\"1\"></g><circle></circle>");
    assert_eq!(set(&mut doc, "textarea", "<b>&amp;"), "&lt;b&gt;&amp;");
    assert_eq!(set(&mut doc, "p", ""), "");
    let before = html(&doc);
    let shallow = ReadOptions { limits: Limits { max_depth: 5, ..Limits::default() }, ..ReadOptions::default() };
    let p = find(&doc, "p");
    assert!(doc.set_inner_html(p, "<b><i><u><s><a><b>", &shallow).is_err());
    let text = doc.push(p, "text").unwrap();
    assert!(doc.set_inner_html(text, "x", &opts).is_err());
    doc.remove(text).unwrap();
    assert!(doc.set_inner_html(text, "x", &opts).is_err());
    assert_eq!(html(&doc), before);
    let mut xml = Document::parse_xml("<a/>").unwrap();
    let a = find(&xml, "a");
    assert!(xml.set_inner_html(a, "x", &opts).is_err());
    assert!(Document::read_html_fragment("x", "a b", &opts).is_err());
}

#[test]
fn errors_name_what_is_wrong_and_where() {
    let html = HtmlOptions { max_errors: 100, ..HtmlOptions::default() };
    let opts = ReadOptions { html, ..ReadOptions::default() };
    let errors = |page: &str| {
        let (_, report) = Document::read_html_report(page.as_bytes(), &opts).unwrap();
        report
            .errors
            .iter()
            .map(|e| format!("{}:{} {}", e.pos.line, e.pos.column, e.code))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for (page, want) in [
        ("<!DOCTYPE html><title>a</title><p>b<p>c<ul><li>d<li>e</ul><table><tr><td>f</table>", ""),
        ("<p>", "1:1 missing-doctype"),
        ("<!DOCTYPE html PUBLIC '-//W3C//DTD HTML 3.2//EN'>", "1:1 obsolete-doctype"),
        ("<!DOCTYPE html><!DOCTYPE html>", "1:16 unexpected-doctype"),
        ("<!DOCTYPE html>\n<p>\n <b>x</p>", "3:6 unclosed-element"),
        ("<!DOCTYPE html><div>", "1:21 unclosed-element"),
        ("<!DOCTYPE html></b>", "1:16 unexpected-end-tag"),
        ("<!DOCTYPE html><table>x", "1:23 misplaced-in-table, 1:24 unclosed-element"),
        ("<!DOCTYPE html><br/><p/>", "1:21 non-void-html-element-start-tag-with-trailing-solidus"),
        ("<!DOCTYPE html><body></body>x", "1:29 unexpected-after-body"),
        ("<!DOCTYPE html><p a a>&bogus;", "1:22 duplicate-attribute, 1:29 unknown-named-character-reference"),
    ] {
        assert_eq!(errors(page), want, "{page}");
    }
    let two = HtmlOptions { max_errors: 2, ..HtmlOptions::default() };
    let (_, report) =
        Document::read_html_report(b"</b></b></b>", &ReadOptions { html: two, ..ReadOptions::default() }).unwrap();
    assert_eq!(report.errors.len(), 2);
    assert_eq!(report.errors[0].code, "missing-doctype");
}

#[test]
fn nodes_know_where_they_come_from() {
    let doc = parse("<p>a\n<b id=x>c</b><p>d");
    let at = |id| (doc.node(id).unwrap().pos().line, doc.node(id).unwrap().pos().column);
    assert_eq!(at(find(&doc, "p")), (1, 1));
    assert_eq!(at(find(&doc, "b")), (2, 1));
    assert_eq!(doc.html_quirks(), HtmlQuirks::Full);
    assert_eq!(doc.node(find(&doc, "b")).unwrap().html_namespace(), Some(HtmlNamespace::Html));
}

/// A page of the depth that is read without being asked for, on a stack that recursion would overflow.
#[test]
fn all_can_be_done_with_the_deepest_page() {
    // (a `Value` is recursive, so its depth is limited)
    let doc = Document::parse_html(&"<div>".repeat(4094)).unwrap();
    assert!(doc.to_value(doc.root()).is_none());
    std::thread::Builder::new().stack_size(128 << 10).spawn(the_deepest_page).unwrap().join().unwrap();
}

fn the_deepest_page() {
    let page = format!("{}<b>x</b>", "<div>".repeat(4093));
    let (read, write) = (ReadOptions::default(), WriteOptions::default());
    let mut doc = Document::parse_html(&page).unwrap();
    let all = doc.root();
    let html = doc.to_html(all, &write).unwrap();
    assert!(Document::parse_html(&html).unwrap().same(all, &doc, all));
    assert_eq!(doc.clone().node(all).unwrap().text_content(), "x");

    // The binary form, events, and XML, whose limit stays where it is
    let bytes = doc.to_binary(all, &write).unwrap();
    assert!(Document::read_binary(&bytes, &read).unwrap().same(all, &doc, all));
    let mut builder = DocBuilder::new(&read);
    let built = doc.events(all).unwrap().find_map(|(e, pos)| builder.push(e, pos).unwrap());
    assert!(built.unwrap().same(all, &doc, all));
    let xml = doc.to_xml(all, &write).unwrap();
    assert!(Document::parse_xml(&xml).unwrap_err().message.ends_with("the limit of 256"));
    assert!(Document::read_xml(xml.as_bytes(), &limited(Limits::none())).is_ok());

    // Selectors, from the top and from the bottom
    let b = find(&doc, "b");
    let node = doc.node(b).unwrap();
    assert!(node.matches("html div div > b:not(p b)").unwrap());
    assert_eq!(node.closest("body").unwrap().unwrap().name(), Some("body"));
    for (selector, count) in [
        ("div div b", 1),
        ("div:has(b)", 4093),
        ("div:nth-child(1 of div):not(p div)", 4093),
        (":lang(fr), :dir(rtl), :read-write, :disabled, :checked", 0),
    ] {
        assert_eq!(doc.query_all(selector).unwrap().len(), count, "{selector}");
    }

    // Changes, and what is deeper than any page that is read
    let body = find(&doc, "body");
    let inner = doc.inner_html(body).unwrap();
    doc.set_inner_html(b, &inner, &read).unwrap();
    assert_eq!(doc.query_all("div").unwrap().len(), 2 * 4093);
    assert_eq!(doc.to_html(all, &write).unwrap().len(), html.len() + inner.len() - 1);
    doc.normalize_text(all).unwrap();
    let mut other = Document::new();
    other.graft(other.root(), &doc, body).unwrap();
    assert!(other.same(other.root(), &doc, body));
    doc.remove(body).unwrap();
    assert!(doc.query("div").unwrap().is_none());
}

fn limited(limits: Limits) -> ReadOptions {
    ReadOptions { limits, ..ReadOptions::default() }
}

#[test]
fn limits_stop_a_tree() {
    let deep = |n: usize| "<div>".repeat(n);
    let read = |html: &str, limits| Document::read_html(html.as_bytes(), &limited(limits));
    // html and body are two levels, and each div one
    assert!(read(&deep(4094), Limits::default()).is_ok());
    let error = read(&deep(4095), Limits::default()).unwrap_err();
    assert!(error.message.ends_with("the limit of 4096"), "{error}");
    assert!(read(&deep(300), Limits { max_depth: 255, ..Limits::default() }).is_err());
    for (n, ok) in [(8, true), (9, false)] {
        assert_eq!(read(&deep(n), Limits { max_depth: 10, ..Limits::default() }).is_ok(), ok, "{n}");
    }
    assert!(read(&deep(100_000), Limits::none()).is_ok());
    assert!(read("<p>aaaaaaaaaa", Limits { max_string: 5, ..Limits::default() }).is_err());
    assert!(read("<p>aaaaaaaaaa", Limits { max_input: 5, ..Limits::default() }).is_err());
    // text that comes in pieces is one string, and so is text a table moves out of itself
    assert!(read("<table>aaa<tr>aaa<tr>aaa", Limits { max_string: 8, ..Limits::default() }).is_err());
    assert!(read("<p><p><p><p>", Limits { max_nodes: 5, ..Limits::default() }).is_err());
    assert!(read("<p><p><p><p>", Limits { max_nodes: 50, ..Limits::default() }).is_ok());
    // tags left open that every paragraph repeats: a small page, and a tree of any size
    let many: String = (0..200).map(|i| format!("<p><font size={i}>")).collect::<String>() + &"<p>x".repeat(5000);
    let error = read(&many, Limits::default()).unwrap_err();
    assert!(error.message.contains("for a page of its size"), "{error}");
    let long = format!("<p>{}", format!("<b title='{}'>", "x".repeat(100_000)).repeat(1)) + &"<p>x".repeat(20_000);
    assert!(read(&long, Limits::default()).is_err());
}

/// Twice the page takes about twice the time and memory, whatever it is.
#[test]
fn hostile_pages_take_time_in_step_with_their_size() {
    type Make = fn(usize) -> String;
    let shapes: [(&str, Make); 21] = [
        ("paragraphs", |n| "<p>x".repeat(n)),
        ("links in links", |n| "<a>x".repeat(n)),
        ("links in tables in links", |n| "<a><table><td>".repeat(40) + &"</table><a>".repeat(n)),
        ("bold over paragraphs", |n| "<b><p></b>x</p>".repeat(n)),
        ("open tags of each paragraph", |n| "<p><b><i><u><s>x".repeat(n)),
        ("end tags of nothing", |n| "<div>".repeat(200) + &"</x>".repeat(n)),
        ("end tags of formatting", |n| "<b>".repeat(3) + &"<div>".repeat(200) + &"</b>".repeat(n)),
        ("end tags that make elements", |n| "</p></br>".repeat(n)),
        ("text out of a table", |n| "<table>".to_string() + &"x<tr>".repeat(n)),
        ("elements out of a table", |n| "<table>".to_string() + &"<b></b><tr>".repeat(n)),
        ("tables", |n| "<table><td>x</table>".repeat(n)),
        ("cells", |n| "<table>".to_string() + &"<td>x".repeat(n)),
        ("attributes of html", |n| (0..n).map(|i| format!("<html a{i}=1>")).collect()),
        ("attributes of body", |n| (0..n).map(|i| format!("<body a{i}=1>")).collect()),
        ("attributes of a", |n| format!("<a {}>", (0..n).map(|i| format!("a{i}=1 ")).collect::<String>())),
        ("options", |n| "<select>".to_string() + &"<option>x<optgroup>".repeat(n)),
        ("svg", |n| "<svg><title><p></p></title></svg>".repeat(n)),
        ("math", |n| "<math><mi>x</mi><b></b></math>".repeat(n)),
        ("templates", |n| "<template><td>x</template>".repeat(n)),
        ("lists", |n| "<ul>".repeat(100) + &"<li><b>x".repeat(n)),
        ("nothings", |n| "a\0<!---->".repeat(n)),
    ];
    for (name, make) in shapes {
        let time = |n| {
            let html = make(n);
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let doc = Document::parse_html(&html).unwrap_or_else(|e| panic!("{name}: {e}"));
                    let _ = doc.to_html(doc.root(), &WriteOptions::default()).unwrap();
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let (small, large) = (time(2000), time(16_000));
        println!("{name}: {small:?}, then {large:?}");
        assert!(large < small * 8 * 4 + std::time::Duration::from_millis(20), "{name}: {small:?}, then {large:?}");
    }
}

/// HTML elements in the other ways a tree can go: a value, the binary form's stream, and writing XML a piece at a time.
#[test]
fn html_elements_stream_and_map() {
    let doc = parse("<!DOCTYPE html><p id=a>x<svg viewbox=1 xlink:href=b><circle/></svg><math></math>");
    let value = doc.to_value(doc.root()).unwrap();
    assert_eq!(dump(&Document::from_value(&value).unwrap()), dump(&doc));

    let mut reader = BinaryReader::new(&ReadOptions::default());
    reader.feed(&doc.to_binary(doc.root(), &WriteOptions::default()).unwrap()).unwrap();
    reader.finish();
    let mut xml = XmlWriter::new(Vec::new(), &WriteOptions::default()).unwrap();
    let mut names = Vec::new();
    while let Step::Event(event, _) = reader.next().unwrap() {
        if let Event::StartHtmlElement { namespace, name, .. } = &event {
            names.push(format!("{namespace:?} {name}"));
        }
        xml.write(&event).unwrap();
    }
    assert_eq!(names.join(", "), "Html html, Html head, Html body, Html p, Svg svg, Svg circle, MathMl math");
    let xml = String::from_utf8(xml.finish().unwrap()).unwrap();
    assert_eq!(xml, doc.to_xml(doc.root(), &WriteOptions::default()).unwrap());
    let again = Document::parse_xml(&xml).unwrap();
    assert_eq!(again.namespace(find(&again, "circle")), Some(HtmlNamespace::Svg.uri()));
}

/// What HTML allows in names and declarations, and XML does not.
#[test]
fn names_that_xml_forbids_are_refused() {
    for (page, ok) in [
        ("<fb:like xmlns:fb=u>", true),
        ("<fb:like>", false),
        ("<div xmlns:fb=u><fb:like></fb:like></div><p fb:x>", false),
        ("<a<b>", false),
        ("<p a\"b>", false),
        ("<p a:b:c xmlns:a=u>", false),
        ("<p xml:a:b>", false),
        ("<p xml:a>", true),
        ("<p xmlns=nonsense>", true),
        ("<p xmlns:a>", false),
        ("<p xmlns:a=u><b xmlns:a=''>", false),
        ("<p xmlns:xml=u>", false),
        ("<p xmlns:xml='http://www.w3.org/XML/1998/namespace'>", true),
        ("<p xmlns:xmlns=u>", false),
        ("<xmlns:a xmlns:a=u>", false),
        ("<svg xlink:href=a>", true),
        ("<svg xmlns:xlink='http://www.w3.org/1999/xlink' xlink:href=a>", true),
        ("<!-- a--b -->", false),
        ("<!DOCTYPE a<b>", false),
    ] {
        let doc = parse(page);
        let xml = doc.to_xml(doc.root(), &WriteOptions::default());
        assert_eq!(xml.is_ok(), ok, "{page}: {xml:?}");
        if let Ok(xml) = xml {
            Document::parse_xml(&xml).unwrap_or_else(|e| panic!("{page}: {e} in {xml}"));
        }
    }
}

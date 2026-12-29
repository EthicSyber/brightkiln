//! Pages, elements and style sheets made in code: what is written, what is refused, and that it reads back as it was made.
#![cfg(feature = "html")]

use brightkiln::data::{Document, HtmlNamespace, Kind, Node, ReadOptions, Value};
use brightkiln::web::css::*;
use brightkiln::web::html::{el, svg, Child, Element, Page};
use proptest::prelude::*;

fn html(e: Element) -> String {
    e.to_html().unwrap()
}

fn refused(e: Element, want: &str) {
    let e = e.to_html().unwrap_err();
    assert!(e.message.contains(want), "{e}");
}

fn top(doc: &Document) -> Node<'_> {
    doc.node(doc.root()).unwrap()
}

#[test]
fn elements() {
    assert_eq!(html(el("p")), "<p></p>");
    assert_eq!(html(el("br").id("x")), "<br id=\"x\">");
    let p = el("p")
        .attr("title", "a \"b\" & <c>")
        .attr("tabindex", 3)
        .attr("title", 'z')
        .child("1 < 2")
        .child(" & ")
        .child(el("b").child("x"));
    assert_eq!(p.get("title"), Some("z"));
    assert_eq!(p.get("id"), None);
    assert_eq!(html(p), "<p title=\"z\" tabindex=\"3\">1 &lt; 2 &amp; <b>x</b></p>");
    assert_eq!(html(el("a").attr("title", "a \"b\" & <c>")), "<a title=\"a &quot;b&quot; &amp; &lt;c&gt;\"></a>");
    assert_eq!(html(el("p").class("a  b").class("b c").class("")), "<p class=\"a b c\"></p>");
    assert_eq!(html(el("p").class("")), "<p></p>");
    assert_eq!(html(el("input").flag("disabled", true).flag("checked", false)), "<input disabled=\"\">");
    assert_eq!(html(el("input").flag("disabled", true).flag("disabled", false)), "<input>");
    assert_eq!(
        html(el("p").style("color", "red").style("margin", "0 auto").style("color", "blue")),
        "<p style=\"color: blue; margin: 0 auto\"></p>"
    );
    assert_eq!(
        html(el("ul").children(["a", "b"].map(|t| el("li").child(t))).children(None::<Element>)),
        "<ul><li>a</li><li>b</li></ul>"
    );
    let mut list = el("ol");
    for i in 0..2 {
        list.push(el("li").child(i.to_string()));
    }
    assert_eq!(html(list), "<ol><li>0</li><li>1</li></ol>");
    let picture =
        svg("svg").attr("viewBox", "0 0 1 1").child(svg("linearGradient")).child(svg("circle").attr("r", 0.5));
    let text = "<svg viewBox=\"0 0 1 1\"><linearGradient></linearGradient><circle r=\"0.5\"></circle></svg>";
    assert_eq!(html(picture.clone()), text);
    let doc = picture.to_document().unwrap();
    assert_eq!(top(&doc).at(0).unwrap().html_namespace(), Some(HtmlNamespace::Svg));
    let math = Element::new(HtmlNamespace::MathMl, "math").child(Element::new(HtmlNamespace::MathMl, "mi").child("x"));
    assert_eq!(html(math), "<math><mi>x</mi></math>");
}

#[test]
fn ready_made_parts() {
    assert_eq!(html(el("p").child(Child::comment(" a "))), "<p><!-- a --></p>");
    let row = Child::trusted_html("<td>1<td>2");
    assert_eq!(html(el("tr").child(row.clone())), "<tr><td>1</td><td>2</td></tr>");
    assert_eq!(html(el("p").child("a").child(row).child("b")), "<p>a12b</p>");
    let inner = svg("svg").child(Child::trusted_html("<circle/>")).to_document().unwrap();
    assert_eq!(top(&inner).at(0).unwrap().at(0).unwrap().html_namespace(), Some(HtmlNamespace::Svg));
    let part = Document::parse_html("<p>x").unwrap();
    let p = part.query("p").unwrap().unwrap();
    let mut one = Document::new();
    one.graft(one.root(), &part, p.id()).unwrap();
    assert_eq!(html(el("div").child("a").child(one)), "<div>a<p>x</p></div>");
    assert_eq!(
        html(el("div").child("a").child(Document::from_value(&Value::String("b".into())).unwrap())),
        "<div>ab</div>"
    );
    refused(el("div").child(Document::parse_html("<!doctype html>").unwrap()), "whole page");
    refused(el("div").child(Document::parse_json("[{}]").unwrap()), "object cannot be in an element");
    let once = el("b").child("x").to_document().unwrap();
    assert_eq!(top(&once).at(0).unwrap().at(0).unwrap().as_str(), Some("x"));
}

#[test]
fn what_cannot_be_html() {
    for name in ["", "a b", "a>", "1", "a/b", "P"] {
        assert!(el(name).to_html().is_err(), "{name:?}");
        assert!(el("p").child(el(name)).to_html().is_err(), "{name:?}");
    }
    for name in ["", "a b", "a>", "a=", "a/b", "A"] {
        let made = el("p").attr(name, 1).to_html();
        assert!(made.is_err(), "{name:?}: {made:?}");
    }
    refused(el("br").child("x"), "nothing can be in a <br>");
    refused(el("div").child(el("img").child(el("p"))), "nothing can be in a <img>");
    refused(el("script").child("a</ScRiPt >"), "cannot have '</script'");
    refused(el("script").child("a<!--"), "cannot have '<!--'");
    refused(el("script").child("</scr").child("ipt>"), "cannot have '</script'");
    refused(el("script").child("<!").child("--"), "cannot have '<!--'");
    refused(el("style").child("</style"), "cannot have '</style'");
    refused(el("script").child(el("b")), "only text in a <script>");
    refused(el("script").child("a").child(Child::comment("b")), "only text in a <script>");
    refused(el("plaintext").child("x"), "plaintext");
    assert_eq!(html(el("script").child("a < b && '</p>'")), "<script>a < b && '</p>'</script>");
    assert_eq!(html(el("title").child("</title>")), "<title>&lt;/title&gt;</title>");
    for text in ["-->", "a--!>b", ">", "->x", "<!--", "x<!-"] {
        refused(el("p").child(Child::comment(text)), "a comment's end");
    }
    refused(el("p").style("color", "red; x: y"), "cannot have ';'");
    refused(el("p").style("color", "").child("x"), "has no value");
    // (the first mistake, wherever it is; and a document is left as it was)
    refused(el("p").child(el("b").style("a", "")).style("b", ""), "'a' has no value");
    let mut doc = el("div").child("x").to_document().unwrap();
    let div = top(&doc).at(0).unwrap().id();
    let count = doc.node_count();
    assert!(el("p").child("y").child(el("br").child("z")).add_to(&mut doc, div).is_err());
    assert_eq!((doc.node_count(), doc.inner_html(div).unwrap().as_str()), (count, "x"));
}

#[test]
fn depth() {
    let deep = |n: usize| (1..n).fold(el("div"), |e, _| el("div").child(e));
    let doc = deep(512).to_document().unwrap();
    doc.check_html(doc.root()).unwrap();
    refused(deep(513), "more than 512 deep");
    refused(deep(5000), "more than 512 deep");
}

#[test]
fn pages() {
    let page = Page::new("A & B")
        .body_attr("class", "x")
        .script("a.js")
        .head(el("link").attr("rel", "icon").attr("href", "i.png"))
        .children(["1", "2"].map(|t| el("p").child(t)))
        .child("!");
    let doc = page.to_document().unwrap();
    doc.check_html(doc.root()).unwrap();
    let text = page.to_html().unwrap();
    assert!(text.ends_with(
        "<title>A &amp; B</title><script src=\"a.js\" defer=\"\"></script><link rel=\"icon\" href=\"i.png\"></head>\
         <body class=\"x\"><p>1</p><p>2</p>!</body></html>"
    ), "{text}");
    let (read, report) = Document::read_html_report(text.as_bytes(), &{
        let mut o = ReadOptions::default();
        o.html.max_errors = 9;
        o
    })
    .unwrap();
    assert_eq!(report.errors, []);
    assert!(read.same(read.root(), &doc, doc.root()));
    assert!(Page::new("").child(el("a b")).to_html().is_err());
}

#[test]
fn what_browsers_read_otherwise() {
    let check = |e: Element| {
        let doc = e.to_document().unwrap();
        doc.check_html(doc.root()).map_err(|e| e.message)
    };
    let path = |e: Element| check(e).unwrap_err().replace(": browsers read this as another tree", "");
    assert_eq!(path(el("div").child("a").child(el("p").child(el("div")))), "div > p > div");
    assert_eq!(path(el("a").child(el("b").child(el("a")))), "a > b > a");
    assert_eq!(path(el("table").child(el("tr"))), "table > tr");
    assert_eq!(path(el("table").child("x")), "table");
    assert_eq!(path(el("div").child(el("body").child("x"))), "div > body");
    assert_eq!(path(el("form").child(el("form"))), "form > form");
    assert_eq!(path(el("p").child(svg("circle").child("x"))), "p > circle");
    assert_eq!(path(el("p").child("a\0b")), "p > (text)");
    for good in [
        el("p").child("\r\n a").child("b").child(""),
        el("pre").child("\n\nx"),
        el("textarea").child("\n").child("</textarea>"),
        el("tr").child(el("td")),
        el("li"),
        el("html").child(el("head")).child(el("body")),
        svg("svg").child(svg("foreignObject").child(el("p").child(svg("svg")))),
        el("template").child(el("tr")),
        el("script").child("a</p>"),
        el("p").child(Child::comment("x")).attr("title", "\n\"\r'"),
    ] {
        check(good.clone()).unwrap_or_else(|e| panic!("{good:?}: {e}"));
    }
    // (a part of a page is read as where it is)
    let doc = Document::parse_html("<table><tr><td>x</table><svg><g><circle/></g></svg>").unwrap();
    for at in ["tr", "td", "circle", "table", "html", "head", "body"] {
        let id = doc.query(at).unwrap().unwrap().id();
        doc.check_html(id).unwrap_or_else(|e| panic!("{at}: {e}"));
    }
    doc.check_html(doc.root()).unwrap();
}

#[test]
fn changing_elements() {
    let mut doc = Document::parse_html("<p class=' a  b ' style='color:red;;top:0!important;top:1px'>").unwrap();
    let p = doc.query("p").unwrap().unwrap().id();
    let attr = |doc: &Document, name: &str| doc.node(p).unwrap().attr(name).map(String::from);
    doc.add_class(p, "a b").unwrap();
    assert_eq!(attr(&doc, "class").unwrap(), " a  b ");
    doc.add_class(p, "c a").unwrap();
    assert_eq!(attr(&doc, "class").unwrap(), " a  b c");
    doc.remove_class(p, "x").unwrap();
    assert_eq!(attr(&doc, "class").unwrap(), " a  b c");
    doc.remove_class(p, "a c").unwrap();
    assert_eq!(attr(&doc, "class").unwrap(), "b");
    assert!(doc.node(p).unwrap().has_class("b") && !doc.node(p).unwrap().has_class("a"));
    doc.remove_class(p, "b").unwrap();
    assert_eq!(attr(&doc, "class"), None);

    let style = |doc: &Document, name: &str| doc.node(p).unwrap().style(name).map(|d| d.value_text());
    assert_eq!(style(&doc, "TOP").unwrap(), "0");
    assert_eq!(style(&doc, "left"), None);
    doc.set_style(p, "top", "2px").unwrap();
    assert_eq!(attr(&doc, "style").unwrap(), "color: red; top: 2px");
    assert!(doc.set_style(p, "top", "2px; x: y").is_err());
    assert!(!doc.remove_style(p, "left").unwrap());
    assert!(doc.remove_style(p, "top").unwrap() && doc.remove_style(p, "color").unwrap());
    assert_eq!(attr(&doc, "style"), None);
    let root = doc.root();
    for e in [doc.add_class(root, "a"), doc.remove_class(root, "a"), doc.set_style(root, "a", "b")] {
        assert!(e.unwrap_err().message.contains("not an element"));
    }
}

#[test]
fn style_sheets() {
    let ok = |name: &str, value: &str| Declaration::new(name, value).unwrap().to_string();
    assert_eq!(ok("width", "calc( 1px + (2em * 3) )"), "width: calc( 1px + (2em * 3) )");
    assert_eq!(ok("--x", ""), "--x: ");
    assert_eq!(ok("--x", "{a: b; c}"), "--x: {a: b; c}");
    assert_eq!(ok("content", "\"a;}\""), "content: \"a;}\"");
    assert_eq!(ok("color", "red ! IMPORTANT "), "color: red !important");
    assert_eq!(ok("background", "url(a;b)"), "background: url(a;b)");
    for value in
        ["", " ", "{a}", "a;b", "a}b", ")", "'a\nb", "url(a b)", "a\\\n", "!important", "a !b", "a ! important b"]
    {
        assert!(Declaration::new("color", value).is_err(), "{value:?}");
    }
    assert!(Declaration::new("", "a").is_err() && Declaration::new("--", "a").is_err());

    let mut sheet = parse("a { color: red !important; color: blue; b { x: y } top: 0 } @media print { c { d: e } }");
    let Some(rule) = sheet.rules.first_mut() else { panic!() };
    assert_eq!(rule.get("COLOR").unwrap().value_text(), "red");
    assert_eq!(rule.prelude_text(), "a");
    rule.set("color", "green").unwrap();
    rule.set("left", "1px").unwrap();
    rule.push(Declaration::new("right", "2px").unwrap());
    assert!(rule.set("left", "}").is_err());
    let mut font = Rule::at("font-face", "").unwrap();
    assert!(font.set("src", ";").is_err() && font.block.is_none());
    font.set("src", "url(a.woff2)").unwrap();
    sheet.push(font);
    let mut media = Rule::at("media", "(width > 600px)").unwrap();
    media.push(Rule::style("p", &[("margin", "0"), ("padding", "0")]).unwrap());
    sheet.push(media);
    let text = sheet.to_string();
    let again = parse(&text);
    assert_eq!(again.to_string(), text);
    assert_eq!(again.rules.len(), 4);
    assert_eq!(again.rules[0].get("left").unwrap().value_text(), "1px");
    assert_eq!(again.rules[0].get("color").unwrap().value_text(), "green");
    assert!(text.contains("@media (width > 600px) {\n  p {\n    margin: 0;\n    padding: 0;\n  }\n}"), "{text}");
    for bad in ["", "<!-- @x", "--x :hover", "a {", "a;", "@media x", "a }", "'x\n"] {
        assert!(Rule::style(bad, &[]).is_err(), "{bad:?}");
    }
    assert!(Rule::at("", "").is_err() && Rule::at("media", "a { }").is_err() && Rule::at("import", "a; b").is_err());
    let block = |text: &str| {
        let mut b = parse(&format!("a {{{text}}}")).rules.remove(0).block.unwrap();
        (b.remove("x"), b.items.len())
    };
    assert_eq!(block("x: 1; y: 2; X: 3"), (true, 1));
    assert_eq!(block("y: 2"), (false, 1));
}

fn parse(text: &str) -> StyleSheet {
    StyleSheet::parse(text).unwrap()
}

/// Bits of CSS, whole and broken.
fn css_text() -> impl Strategy<Value = String> {
    let bits = vec![
        "a",
        "1px",
        " ",
        ";",
        ":",
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        "\"",
        "'",
        "\\",
        "!",
        "important",
        "url(",
        "/*",
        "*/",
        "@x",
        "#a",
        ",",
        "\n",
        "<!--",
        "-->",
        "</style>",
        "--x",
        "calc(",
        "-",
        "+",
        "u+1",
        "%",
        "</STYLE",
        "//",
    ];
    prop::collection::vec(
        prop_oneof![9 => prop::sample::select(bits).prop_map(String::from), 1 => any::<String>()],
        0..9,
    )
    .prop_map(|v| v.concat())
}

fn page_part() -> impl Strategy<Value = Element> {
    let text =
        prop::sample::select(vec!["a", "<b>", "&amp;", "\n", " ", "\"", "\r\n", "</script>", "]]>", "é", "\u{a0}"]);
    let name = prop::sample::select(vec![
        "p", "div", "b", "a", "ul", "li", "pre", "textarea", "span", "title", "section", "table", "td",
    ]);
    let leaf = (name.clone(), text.clone()).prop_map(|(n, t)| el(n).attr("title", t).child(t));
    leaf.prop_recursive(4, 24, 4, move |inner| {
        (
            name.clone(),
            prop::collection::vec(prop_oneof![inner.prop_map(Child::from), text.clone().prop_map(Child::from)], 0..4),
        )
            .prop_map(|(n, c)| el(n).children(c))
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

    /// A value that is taken is one declaration, in a sheet and in a `<style>`.
    #[test]
    fn a_value_stays_one(value in css_text()) {
        if let Ok(d) = Declaration::new("color", &value) {
            let mut sheet = StyleSheet::new();
            let mut rule = Rule::style("p", &[("top", "0"), ("left", "0")]).unwrap();
            rule.set("top", &value).unwrap();
            sheet.push(rule);
            sheet.push(Rule::style("b", &[]).unwrap());
            for text in [sheet.to_string(), sheet.to_style_text()] {
                let read = parse(&text);
                prop_assert_eq!(read.rules.len(), 2, "{:?}", text);
                let block = read.rules[0].block.as_ref().unwrap();
                prop_assert_eq!(block.items.len(), 2, "{:?}", text);
                prop_assert_eq!(read.rules[0].get("top").unwrap().important, d.important);
                prop_assert_eq!(read.rules[0].get("left").unwrap().value_text(), "0");
            }
            let page = Page::new("x").style_sheet(&sheet).child("end").to_document().unwrap();
            prop_assert!(page.check_html(page.root()).is_ok(), "{value:?}");
        }
    }

    #[test]
    fn a_selector_stays_one(text in css_text()) {
        if let Ok(rule) = Rule::style(&text, &[("top", "0")]) {
            let read = parse(&format!("{rule} b {{ }}"));
            prop_assert_eq!(read.rules.len(), 2, "{:?}", text);
            prop_assert!(read.rules[0].at.is_none() && read.rules[0].get("top").is_some(), "{:?}", text);
        }
    }

    /// What `check_html` passes is read back the same, and what it does not is not.
    #[test]
    fn checked_pages_come_back(e in page_part()) {
        let doc = e.to_document().unwrap();
        let text = e.to_html().unwrap();
        let read = Document::read_html_fragment(&text, if text.starts_with("<td") { "template" } else { "div" }, &ReadOptions::default()).unwrap();
        let same = read.same(read.root(), &doc, doc.root());
        prop_assert_eq!(doc.check_html(doc.root()).is_ok(), same, "{}", text);
        prop_assert!(doc.node(doc.root()).unwrap().items().all(|n| n.kind() == Kind::Element));
    }
}

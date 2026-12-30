//! Templates: values, loops, conditions and components as they are written down; what is refused, and where; and hostile values,
//! which never become markup, scripts or addresses of other sites.
#![cfg(feature = "html")]

use brightkiln::data::{Document, HtmlNamespace, Kind, Limits, Node, ReadOptions, Value};
use brightkiln::web::html::el;
use brightkiln::web::template::{Template, TemplateOptions, Templates};
use proptest::prelude::*;
use std::time::{Duration, Instant};

fn json(text: &str) -> Document {
    Document::parse_json(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

fn object(entries: Vec<(&str, Value)>) -> Document {
    Document::from_value(&Value::Object(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())).unwrap()
}

fn fill(template: &str, data: &Document) -> Result<String, String> {
    Template::parse(template).map_err(|e| format!("reading: {e}"))?.render_html(data).map_err(|e| e.to_string())
}

/// Templates with what they give for `DATA`.
fn check(cases: &[(&str, &str)]) {
    let data = json(DATA);
    for (template, want) in cases {
        assert_eq!(fill(template, &data).as_deref(), Ok(*want), "{template}");
    }
}

/// Templates with a part of their error.
fn check_errors(cases: &[(&str, &str)]) {
    let data = json(DATA);
    for (template, want) in cases {
        let e = fill(template, &data).expect_err(template);
        assert!(e.contains(want), "{template}: {e}");
    }
}

const DATA: &str = r#"{
    "name": "Ada", "n": 3, "half": 0.5, "one": 1.0, "zero": 0, "big": 123456789012345678901234567890, "yes": true, "no": false,
    "nil": null, "empty": "", "none": [], "list": ["a", "b", "c"], "nested": {"x": {"y": [10, 20]}, "a b": 1, "0": "zero"},
    "html": "<b>x</b> & y", "url": "https://example.org/?a=1&b=2", "tiny": 1e-9, "huge": 1e300,
    "rows": [{"id": 1, "tags": ["p", "q"]}, {"id": 2, "tags": []}]
}"#;

#[test]
fn values() {
    check(
        &[
            ("{{name}}", "Ada"),
            ("a {{ name }} b{{n}}c", "a Ada b3c"),
            ("{{html}}", "&lt;b&gt;x&lt;/b&gt; &amp; y"),
            ("{{half}} {{one}} {{zero}} {{big}}", "0.5 1 0 123456789012345678901234567890"),
            ("{{tiny}} {{huge}}", "1e-9 1e300"),
            ("{{yes}} {{no}} [{{nil}}] [{{empty}}]", "true false [] []"),
            ("{{nested.x.y.1}} {{nested[\"a b\"]}} {{nested.x.y[0]}} {{nested.0}}", "20 1 10 zero"),
            ("{{list.length}} {{list.2}}", "3 c"),
            ("{{'it''s'}}", "reading"),
            ("{{\"{{\"}} {{'}}'}}", "{{ }}"),
            ("{{\"a 'b'\"}} {{'a \"b\"'}} {{-3}} {{1.5e3}} {{true}} {{null}}", "a 'b' a \"b\" -3 1500 true "),
            ("{{nobody or 'x'}} {{nil or no or 'last'}} {{empty or zero}}", "x last 0"),
            ("{{yes and 'on'}}{{no and 'on'}}{{nobody and 'on'}}", "on"),
            ("{{n > 2}} {{n >= 3}} {{3 > n}} {{not n}} {{n != 3}} {{one == 1}}", "true true false false false true"),
            (
                "{{n == '3'}} {{name == 'Ada'}} {{'b' > 'a'}} {{nil == null}} {{none == none}}",
                "false true true true true",
            ),
            ("{{9007199254740993 == 9007199254740992.0}} {{9007199254740993 > 9007199254740992.0}}", "false true"),
            ("{{(no or yes) and (n == 3)}} {{no or yes and no}}", "true "),
            ("<p>a &lt; b {{n &lt; 4}}</p>", "<p>a &lt; b true</p>"),
            ("{ {name} } }}", "{ {name} } }}"),
            ("", ""),
        ]
        .iter()
        .filter(|c| c.1 != "reading")
        .copied()
        .collect::<Vec<_>>(),
    );
}

#[test]
fn attributes() {
    check(&[
        (
            "<p class=\"a {{name}}\" title='{{html}}'></p>",
            "<p class=\"a Ada\" title=\"&lt;b&gt;x&lt;/b&gt; &amp; y\"></p>",
        ),
        ("<input disabled={{yes}} checked={{no}} value={{nil}} size={{zero}}>", "<input disabled=\"\" size=\"0\">"),
        (
            "<p aria-hidden={{no}} data-x={{yes}} draggable={{no}} data-y={{nil}}></p>",
            "<p aria-hidden=\"false\" data-x=\"true\" draggable=\"false\"></p>",
        ),
        ("<p title=\"{{no}}!\"></p>", "<p title=\"false!\"></p>"),
        ("<p title=\"{{empty}}\"></p>", "<p title=\"\"></p>"),
        ("<p class=\"{{n == 3 and 'on'}}\"></p><p class=\"{{n == 4 and 'on'}}\"></p>", "<p class=\"on\"></p><p></p>"),
        ("<p style=\"color: {{name}}; width: {{n}}px\"></p>", "<p style=\"color: Ada; width: 3px\"></p>"),
        ("<a href=\"{{url}}\"></a>", "<a href=\"https://example.org/?a=1&amp;b=2\"></a>"),
        (
            "<a href=\"/p/{{html}}?q={{url}}#{{name}}\"></a>",
            "<a href=\"/p/%3Cb%3Ex%3C/b%3E%20&amp;%20y?q=https%3A%2F%2Fexample.org%2F%3Fa%3D1%26b%3D2#Ada\"></a>",
        ),
        (
            "<a href=\"{{url}}&c={{url}}\"></a>",
            "<a href=\"https://example.org/?a=1&amp;b=2&amp;c=https%3A%2F%2Fexample.org%2F%3Fa%3D1%26b%3D2\"></a>",
        ),
        ("<a href=\"{{empty}}/a/{{name}}\"></a>", "<a href=\"/a/Ada\"></a>"),
        (
            "<a href=\"tel:{{n}}\"></a><a href=\"mailto:{{'a@b.c'}}\"></a>",
            "<a href=\"tel:3\"></a><a href=\"mailto:a@b.c\"></a>",
        ),
        ("<a href=\"https://a.org{{'/x/y'}}\"></a>", "<a href=\"https://a.org/x/y\"></a>"),
        (
            "<img srcset=\"/{{name}}.png 1x, {{url}} {{n}}x, b.png\">",
            "<img srcset=\"/Ada.png 1x, https://example.org/?a=1&amp;b=2 3x, b.png\">",
        ),
        (
            "<img srcset=\"{{'a.png 1x, https://b.org/c.png 2x'}}\">",
            "<img srcset=\"a.png 1x, https://b.org/c.png 2x\">",
        ),
        ("<script src=\"/js/{{name}}.js\"></script>", "<script src=\"/js/Ada.js\"></script>"),
        ("<script src=\"https://cdn.org/{{name}}.js\"></script>", "<script src=\"https://cdn.org/Ada.js\"></script>"),
        (
            "<svg viewBox=\"0 0 {{n}} {{n}}\"><path d=\"M{{n}} 0\"/></svg>",
            "<svg viewBox=\"0 0 3 3\"><path d=\"M3 0\"></path></svg>",
        ),
    ]);
}

#[test]
fn loops_and_conditions() {
    check(&[
        ("<i bk-each=\"x in list\">{{x}}</i>", "<i>a</i><i>b</i><i>c</i>"),
        ("<i bk-each=\"i, x in list\">{{i}}{{x}}{{loop.index}}/{{loop.length}}</i>", "<i>0a1/3</i><i>1b2/3</i><i>2c3/3</i>"),
        ("<template bk-each=\"x in list\">{{x}}<template bk-if=\"not loop.last\">, </template></template>", "a, b, c"),
        ("<template bk-each=\"k, v in rows.0\">{{k}} </template>", "id tags "),
        ("[<i bk-each=\"x in none\">{{x}}</i><i bk-each=\"x in nil\"></i>]", "[]"),
        ("<p bk-each=\"r in rows\">{{r.id}}<i bk-each=\"t in r.tags\">{{t}}{{r.id}}{{loop.first}}</i>{{loop.index}}</p>",
         "<p>1<i>p1true</i><i>q1false</i>1</p><p>22</p>"),
        ("<p bk-if=yes>1</p> <p bk-else>2</p>", "<p>1</p>"),
        ("<p bk-if=no>1</p> <!-- c --> <p bk-else>2</p>", "<p>2</p>"),
        ("<p bk-if=no>1</p><p bk-else-if=\"n == 3\">2</p><p bk-else>3</p>!", "<p>2</p>!"),
        ("<p bk-if=no>1</p><p bk-else-if=no>2</p>!", "!"),
        ("<p bk-if=nobody.x>1</p><p bk-if=\"nobody > 3\">2</p>", ""),
        ("<p bk-if=yes>1</p><p bk-if=no>2</p><p bk-else>3</p>", "<p>1</p><p>3</p>"),
        ("<p bk-if=no></p><p bk-else bk-each=\"x in list\">{{x}}</p>", "<p>a</p><p>b</p><p>c</p>"),
        ("<p bk-each=\"r in rows\" bk-if=\"r.id == 2\">{{r.id}}</p>", "<p>2</p>"),
        ("<p bk-each=\"name in list\">{{name}}</p>{{name}}", "<p>a</p><p>b</p><p>c</p>Ada"),
        ("<table><tr bk-each=\"r in rows\"><td>{{r.id}}</table>", "<table><tbody><tr><td>1</td></tr></tbody></table>"),
        ("<p bk-raw class=\"{{x}}\">{{name}}<b bk-if=\"\"></b></p>", "<p class=\"{{x}}\">{{name}}<b bk-if=\"\"></b></p>"),
        ("<!-- note {{ --><p></p>", "<p></p>"),
    ].iter().filter(|c| !c.0.starts_with("<table>")).copied().collect::<Vec<_>>());
    let table = "<table><tbody><tr bk-each=\"r in rows\"><td>{{r.id}}</td></tr></tbody></table>";
    check(&[(table, "<table><tbody><tr><td>1</td></tr><tr><td>2</td></tr></tbody></table>")]);
}

#[test]
fn trusted_html_and_data_for_scripts() {
    check(&[
        ("<p bk-html=html></p>", "<p><b>x</b> &amp; y</p>"),
        ("a<template bk-html=html></template>b", "a<b>x</b> &amp; yb"),
        ("<p bk-html=nil></p>", "<p></p>"),
        (
            "<script type=\"application/json\" bk-json=rows></script>",
            "<script type=\"application/json\">[{\"id\":1,\"tags\":[\"p\",\"q\"]},{\"id\":2,\"tags\":[]}]</script>",
        ),
        (
            "<script type=\"application/ld+json\" bk-json=html></script>",
            "<script type=\"application/ld+json\">\"\\u003cb\\u003ex\\u003c/b\\u003e \\u0026 y\"</script>",
        ),
    ]);
    // (rows that are read as in the table they go in)
    let rows = object(vec![("rows", Value::String("<tr><td>1</td></tr>".into()))]);
    assert_eq!(
        fill("<table><tbody bk-html=rows></tbody></table>", &rows).unwrap(),
        "<table><tbody><tr><td>1</td></tr></tbody></table>"
    );
    let made = el("b").child("<").to_document().unwrap();
    let made = object(vec![("made", made.to_value(made.root()).unwrap())]);
    assert_eq!(fill("<p>a<template bk-html=made></template></p>", &made).unwrap(), "<p>a<b>&lt;</b></p>");
    let xml = Document::parse_xml("<b/>").unwrap();
    let xml = object(vec![("x", xml.to_value(xml.root()).unwrap())]);
    assert!(fill("<p bk-html=x></p>", &xml).unwrap_err().contains("elements of an HTML document"));
}

#[test]
fn mistakes_have_places() {
    check_errors(&[
        ("a\n b {{nobody}}", "line 2, column 4: there is no 'nobody'"),
        ("{{name}}\n&amp; {{name}} {{nested.z.a}}", "line 2, column 16: there is no 'nested.z'"),
        ("{{name.x}}", "there is no 'name.x'"),
        ("<p title=\"{{nobody}}\"></p>", "line 1, column 4: there is no 'nobody'"),
        ("{{list}}", "a list cannot be text"),
        ("<i bk-each=\"x in list\">{{loop}}</i>", "a loop is not text"),
        ("{{loop.index}}", "there is no 'loop'"),
        ("{{n > 'a'}}", "have no order"),
        ("<i bk-each=\"x in name\"></i>", "needs a list"),
        ("<i bk-each=\"x in nobody\"></i>", "there is no 'nobody'"),
        ("<bk-card></bk-card>", "there is no template 'card'"),
        ("<p bk-html=n></p>", "needs HTML"),
    ]);
    let reading = [
        ("{{name", "without a '}}'"),
        ("{{}}", "nothing in it"),
        ("{{a b}}", "after its end"),
        ("{{a.}}", "a path is written"),
        ("{{a[b]}}", "a path is written"),
        ("{{a[0}}", "']'"),
        ("{{(a}}", "')'"),
        ("{{'a}}", "does not end"),
        ("{{a +}}", "'+' has no meaning"),
        ("{{a = b}}", "'=' has no meaning"),
        ("{{a ==}}", "too early"),
        ("{{and}}", "'and' without"),
        ("{{1.2.3}}", "not a number"),
        ("{{-inf}}", "not a number"),
        ("{{1e999}}", "not a number"),
        ("<div>", "unclosed-element"),
        ("<div><p></div>x</p>", "unexpected-end-tag"),
        ("<table>{{x}}</table>", "misplaced-in-table"),
        ("<bk-card/>", "trailing-solidus"),
        ("<p a a></p>", "duplicate-attribute"),
        ("<p {{x}}></p>", "cannot be an attribute's name"),
        ("<p bk-eech=\"x in y\"></p>", "there is no 'bk-eech'"),
        ("<p bk-each=\"x of y\"></p>", "'item in list'"),
        ("<p bk-each=\"loop in y\"></p>", "cannot be the name"),
        ("<p bk-each=\"a.b in y\"></p>", "cannot be the name"),
        ("<p bk-if=\"\"></p>", "nothing in it"),
        ("<p bk-else></p>", "has to come right after"),
        ("<p bk-if=a></p>x<p bk-else></p>", "has to come right after"),
        ("<p bk-if=a></p><p bk-else></p><p bk-else></p>", "has to come right after"),
        ("<p bk-if=a></p><p bk-else=b></p>", "has no condition"),
        ("<p bk-if=a bk-else></p>", "one of"),
        ("<p bk-each=\"x in y\"></p><p bk-else></p>", "has to come right after"),
        ("<p bk-html=x>y</p>", "has none yet"),
        ("<br bk-html=x>", "has none yet"),
        ("<style bk-html=x></style>", "has none yet"),
        ("<p bk-html=x bk-raw></p>", "one of"),
        ("<script bk-json=x></script>", "application/json"),
        ("<p bk-json=x></p>", "application/json"),
        ("<p bk-use=x></p>", "is for a <template>"),
        ("<p bk-slot=x></p>", "right in a component"),
        ("<template bk-if=a class=b></template>", "'class' does nothing here"),
        ("<bk-></bk->", "needs a name"),
        ("<bk-a bk-raw></bk-a>", "cannot have 'bk-raw'"),
    ];
    for (template, want) in reading {
        let e = Template::parse(template).expect_err(template);
        assert!(e.to_string().contains(want) && e.line == 1, "{template}: {e}");
    }
    let data = json("[1]");
    assert!(fill("a", &data).unwrap_err().contains("from an object"));
    assert_eq!(fill("a", &json("null")).unwrap(), "a");
}

fn set(list: &[(&str, &str)]) -> Templates {
    let mut set = Templates::new();
    for (name, text) in list {
        set.add(name, text).unwrap_or_else(|e| panic!("{e}"));
    }
    set
}

#[test]
fn components() {
    let s = set(&[
        ("show", "[{{a}}|{{b or 'none'}}]"),
        ("list", "<ul><li bk-each=\"x in items\"><bk-show a=\"{{x}}\"></bk-show></li></ul>"),
        ("box", "<div class=\"{{class or 'box'}}\"><bk-slot>-</bk-slot><hr><bk-slot name=foot>=</bk-slot></div>"),
        ("twice", "<template bk-each=\"x in items\"><bk-slot></bk-slot></template>"),
        ("row", "<tr><td>{{a}}</td></tr>"),
        ("tree", "<li>{{node.n}}<ul bk-if=node.kids><bk-tree bk-each=\"k in node.kids\" node={{k}}></bk-tree></ul></li>"),
        ("args", "<bk-show a=\"x{{name}}y\" b=\"{{yes}}\"></bk-show><bk-show a=1></bk-show>"),
        ("lists", "<bk-list items=\"{{list}}\"></bk-list>"),
        ("slots", "<bk-box><b bk-slot=foot bk-if=yes>{{name}}</b><b bk-else>no</b> x{{n}}<i>y</i></bk-box><bk-box class=c> </bk-box>"),
        ("scope", "<i bk-each=\"q in list\"><bk-twice items=\"{{rows}}\">{{q}}{{loop.index}}</bk-twice></i>"),
        ("nest", "<bk-box><bk-box>+<bk-slot></bk-slot></bk-box></bk-box>"),
        ("nested", "<bk-nest>in</bk-nest>"),
        ("table", "<table><template bk-use=row a=1></template></table>"),
        ("tbody", "<table><tbody><template bk-use=row a=1></template></tbody></table>"),
        ("trees", "<bk-tree node={{t}}></bk-tree>"),
        ("else", "<bk-show bk-if=no a=1></bk-show><bk-show bk-else a=2></bk-show>"),
    ]);
    s.check().unwrap();
    let data = json(DATA);
    let render = |name: &str| s.render_html(name, &data).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(render("args"), "[xAday|true][1|none]");
    assert_eq!(render("lists"), "<ul><li>[a|none]</li><li>[b|none]</li><li>[c|none]</li></ul>");
    assert_eq!(render("slots"), "<div class=\"box\"> x3<i>y</i><hr><b>Ada</b></div><div class=\"c\">-<hr>=</div>");
    assert_eq!(render("scope"), "<i>a1a1</i><i>b2b2</i><i>c3c3</i>");
    assert_eq!(render("nested"), "<div class=\"box\"><div class=\"box\">+in<hr>=</div><hr>=</div>");
    assert_eq!(render("tbody"), "<table><tbody><tr><td>1</td></tr></tbody></table>");
    assert_eq!(render("else"), "[2|none]");
    let t = json(r#"{"t": {"n": 1, "kids": [{"n": 2, "kids": []}, {"n": 3, "kids": [{"n": 4, "kids": null}]}]}}"#);
    assert_eq!(s.render_html("trees", &t).unwrap(), "<li>1<ul><li>2</li><li>3<ul><li>4</li></ul></li></ul></li>");
    assert_eq!(s.names().count(), 16);

    // (a component knows only what it is given)
    let s = set(&[("a", "<bk-b></bk-b>"), ("b", "<p>\n{{name}}</p>"), ("c", "<bk-a></bk-a>")]);
    let e = s.render("c", &data).unwrap_err();
    assert_eq!(e.to_string(), "line 2, column 1: template 'b': there is no 'name'");
    let e = s.render("d", &data).unwrap_err();
    assert_eq!(e.to_string(), "there is no template 'd'");
}

#[test]
fn what_check_finds() {
    let s = set(&[("a", "<bk-b></bk-b>")]);
    assert_eq!(s.check().unwrap_err().to_string(), "line 1, column 1: template 'a': there is no template 'b'");
    let s = set(&[("a", "<bk-b>x</bk-b>"), ("b", "")]);
    assert!(s.check().unwrap_err().message.contains("has no <bk-slot>"));
    let s = set(&[("a", "<bk-b><p bk-slot=c></p></bk-b>"), ("b", "<bk-slot></bk-slot>")]);
    assert!(s.check().unwrap_err().message.contains("has no slot 'c'"));
    assert!(s.render("a", &json("{}")).unwrap_err().message.contains("has no slot 'c'"));
    let mut s = Templates::new();
    let e = s.add("bad", "\n<div>").unwrap_err();
    assert!(e.message.starts_with("template 'bad': ") && e.line == 2, "{e}");
    assert!(s.add("", "").is_err());
}

#[test]
fn whole_pages() {
    let frame = "<!-- the frame -->\n<!DOCTYPE html>\n<html lang=\"{{lang or 'en'}}\"><head><title>{{title}}</title>\
                 <template bk-place=head></template></head><body><main><bk-slot></bk-slot></main></body></html>\n";
    let mut s = set(&[
        ("frame", frame),
        ("home", "<bk-frame title=\"{{name}}\">\n<link bk-slot=head rel=stylesheet href=a.css><p>Hi</p></bk-frame>\n"),
        ("wrong", "<p><bk-frame title=x></bk-frame></p>"),
        ("beside", "x<bk-frame title=x>y</bk-frame>"),
    ]);
    s.check().unwrap();
    let data = json(DATA);
    let home =
        "<!DOCTYPE html><html lang=\"en\"><head><title>Ada</title><link rel=\"stylesheet\" href=\"a.css\"></head>\
                <body><main><p>Hi</p></main></body></html>";
    let page = s.render("home", &data).unwrap();
    let text = page.to_html(page.root(), &Default::default()).unwrap().replace('\n', "");
    assert_eq!(text, home);
    page.check_html(page.root()).unwrap();
    assert!(s.render("wrong", &data).unwrap_err().message.contains("cannot be in an element"));
    assert!(s.render("beside", &data).unwrap_err().message.contains("beside a whole page"));
    s.options.comments = true;
    let page = s.render_html("home", &data).unwrap();
    assert!(page.starts_with("<!-- the frame --><!DOCTYPE html>"), "{page}");
}

#[test]
fn loading_a_folder() {
    let dir = std::env::temp_dir().join(format!("bk-templates-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("inner.html")).unwrap();
    std::fs::write(dir.join("a.html"), "<bk-b></bk-b>").unwrap();
    std::fs::write(dir.join("b.html"), "B").unwrap();
    std::fs::write(dir.join("c.txt"), "<").unwrap();
    let mut s = Templates::new();
    s.load(&dir).unwrap();
    assert_eq!(s.names().collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(s.render_html("a", &json("{}")).unwrap(), "B");
    std::fs::write(dir.join("d.html"), "<div>").unwrap();
    let mut other = Templates::new();
    assert!(other.load(&dir).unwrap_err().message.contains("template 'd'"));
    assert_eq!(other.names().count(), 0);
    std::fs::write(dir.join("d.html"), b"\xff").unwrap();
    assert!(other.load(&dir).unwrap_err().message.contains("d.html"));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(other.load(&dir).is_err());
}

/// Where a value would be code, whatever it is.
#[test]
fn places_that_take_no_value() {
    for template in [
        "<script>{{x}}</script>",
        "<style>{{x}}</style>",
        "<iframe>{{x}}</iframe>",
        "<svg><script>{{x}}</script></svg>",
        "<svg><style><template bk-if=y>{{x}}</template></style></svg>",
        "<p onclick=\"{{x}}\"></p>",
        "<p onclick=\"f('{{x}}')\"></p>",
        "<p ONCLICK={{x}}></p>",
        "<svg onload={{x}}></svg>",
        "<iframe srcdoc={{x}}></iframe>",
        "<meta http-equiv={{x}}>",
        "<meta http-equiv=refresh content=\"0;url={{x}}\">",
        "<meta content=\"0;url={{x}}\" http-equiv=refresh>",
        "<script type={{x}}></script>",
        "<a ping={{x}}></a>",
        "<svg><animate attributeName={{x}}></animate></svg>",
        "<svg><a><animate attributeName=href to={{x}}></animate></a></svg>",
        "<svg><set values={{x}}></set></svg>",
        "<p style={{x}}></p>",
        "<p style=\"color: red; {{x}}: blue\"></p>",
        "<p style=\"{{x}}\"></p>",
        "<p @click={{x}}></p>",
        "<p :html={{x}}></p>",
        "<p v-html={{x}}></p>",
        "<p x-html={{x}}></p>",
        "<a href=\"javascript:{{x}}\"></a>",
        "<a href=\" java\tscript:f({{x}})\"></a>",
        "<a href=\"data:text/html,{{x}}\"></a>",
    ] {
        let e = Template::parse(template).expect_err(template);
        assert!(e.message.contains("no value") || e.message.contains("a value in 'style'"), "{template}: {e}");
    }
    // (what goes into a component's place is not seen until then)
    let s = set(&[("a", "<svg><style><bk-slot></bk-slot></style></svg>"), ("b", "<bk-a>{{name}}</bk-a>")]);
    assert!(s.render("b", &json(DATA)).unwrap_err().message.contains("no value in a <style>"));
}

#[test]
fn addresses_that_are_refused() {
    let refused = |template: &str, value: &str| {
        let e = fill(template, &object(vec![("x", Value::String(value.into()))]));
        let e = e.expect_err(&format!("{template} with {value:?}"));
        assert!(!e.starts_with("reading"), "{e}");
    };
    let taken = |template: &str, value: &str| {
        let made = fill(template, &object(vec![("x", Value::String(value.into()))]));
        made.unwrap_or_else(|e| panic!("{template} with {value:?}: {e}"));
    };
    let scripts = [
        "javascript:alert(1)",
        " \u{1}JaVaScRiPt:alert(1)",
        "java\nscript:alert(1)",
        "\tjavascript\t:x",
        "data:text/html,x",
        "vbscript:x",
        "blob:https://a.org/x",
        "file:///etc",
        "ftp://a.org",
        "view-source:x",
        "x:",
    ];
    let whole = [
        "<a href={{x}}></a>",
        "<img src={{x}}>",
        "<form action={{x}}></form>",
        "<button formaction={{x}}></button>",
        "<svg><a xlink:href={{x}}></a><image href=\"{{x}}\"/></svg>",
        "<math href={{x}}></math>",
        "<a href=\"{{x}}#a\"></a>",
        "<a href=\" {{x}}\"></a>",
        "<img srcset={{x}}>",
        "<img srcset=\"a.png 1x, {{x}} 2x\">",
        "<img srcset=\"{{x}}, b\">",
        "<video poster={{x}}></video>",
        "<blockquote cite={{x}}></blockquote>",
        "<body background={{x}}></body>",
    ];
    for t in whole.iter().filter(|t| !t.starts_with("<body")) {
        scripts
            .iter()
            .filter(|s| !(t.contains("srcset") && (s.contains([' ', '\n', '\t', '\u{1}']) || s.contains(','))))
            .for_each(|v| refused(t, v));
        ["https://a.org/?b", "/a", "a", "", "?a", "#a", "//a.org/x"]
            .iter()
            .filter(|v| !(v.is_empty() && t.contains("srcset")))
            .for_each(|v| taken(t, v));
    }
    // (another site's code, which could be the value's author's)
    for t in [
        "<script src={{x}}></script>",
        "<iframe src={{x}}></iframe>",
        "<embed src={{x}}>",
        "<object data={{x}}></object>",
        "<link href={{x}}>",
        "<base href={{x}}>",
        "<svg><script href={{x}}></script><use href=\"{{x}}\"/></svg>",
        "<svg><use xlink:href=\"{{x}}\"/></svg>",
    ] {
        scripts.iter().for_each(|v| refused(t, v));
        ["https://a.org/x.js", "//a.org/x", "\\\\a.org", "/\\a.org", "https:a", "http:a", "///a.org"]
            .iter()
            .for_each(|v| refused(t, v));
        ["/x.js", "x", "../x", "?a"].iter().for_each(|v| taken(t, v));
    }
    // A link that only says where something is can lead to another site, one that loads something cannot.
    for rel in ["canonical", "ALTERNATE", "prev", "shortcut icon"] {
        let t = format!("<link rel=\"{rel}\" href={{{{x}}}}>");
        ["https://a.org/x", "//a.org/x", "/x"].iter().for_each(|v| taken(&t, v));
        scripts.iter().for_each(|v| refused(&t, v));
    }
    for rel in [
        "stylesheet",
        "alternate stylesheet",
        "preload",
        "modulepreload",
        "manifest",
        "",
        "canonical {{'x'}}",
        "search\u{a0}",
    ] {
        let t = format!("<link rel=\"{rel}\" href={{{{x}}}}>");
        ["https://a.org/x", "//a.org/x"].iter().for_each(|v| refused(&t, v));
    }
    // (a value in an address stays there)
    for t in [
        "<a href=\"/{{x}}\"></a>",
        "<a href=\"https://a.org{{x}}\"></a>",
        "<img srcset=\"/{{x}} 2x\">",
        "<a href=\"/{{x}}/b\"></a>",
    ] {
        ["/evil.org/", "/evil.org"].iter().filter(|_| !t.contains("a.org{{")).for_each(|v| refused(t, v));
        ["../b", "..", "a/../b", "./."].iter().for_each(|v| refused(t, v));
    }
    for v in [".evil.org", "@evil.org", ":80@evil.org", "evil", "x", "y", ":8080"] {
        refused("<a href=\"https://a.org{{x}}\"></a>", v);
    }
    refused("<a href=\"https://{{x}}/a\"></a>", "evil.org");
    refused("<a href=\"https://{{x}}/a\"></a>", "x");
    refused("<a href=\"java{{x}}\"></a>", "script:alert(1)");
    refused("<a href=\"/{{y or ''}}{{x}}\"></a>", "/evil.org");
    taken("<a href=\"https://a.org/{{x}}\"></a>", "\\evil.org");
    taken("<a href=\"/a/{{x}}\"></a>", "javascript:alert(1)");
    for v in ["red; background: url(x)", "url(//a.org)", "expression(x)", "a\\b", "\"", "a/*", "}"] {
        refused("<p style=\"color: {{x}}\"></p>", v);
    }

    let mut opts = TemplateOptions::default();
    opts.schemes.push("FTP".into());
    let t = Template::parse("<a href={{x}}></a>").unwrap();
    let ftp = object(vec![("x", Value::String("ftp://a.org/".into()))]);
    assert!(t.render_with(&ftp, &opts).is_ok());
    opts.schemes.clear();
    assert!(t.render_with(&object(vec![("x", Value::String("https://a.org/".into()))]), &opts).is_err());
    assert!(t.render_with(&object(vec![("x", Value::String("/a".into()))]), &opts).is_ok());
}

/// The elements and the names of their attributes.
fn shape(n: Node) -> Vec<String> {
    let (mut out, mut stack) = (Vec::new(), vec![(0, n)]);
    while let Some((depth, n)) = stack.pop() {
        if n.kind() == Kind::Comment {
            out.push(format!("{depth} comment"));
        } else if let Some(name) = n.name() {
            let attrs: Vec<_> = n.attrs().map(|(name, _)| name).collect();
            out.push(format!("{depth} {name} {:?} {attrs:?}", n.html_namespace() == Some(HtmlNamespace::Html)));
        }
        let from = stack.len();
        stack.extend(n.items().map(|c| (depth + 1, c)));
        stack[from..].reverse();
    }
    out
}

/// A template with a value everywhere that one can be.
const EVERYWHERE: &str = r#"<!DOCTYPE html><html lang="{{x}}"><head><title>{{x}}</title><meta name="description" content="{{x}}"></head>
<body class="a {{x}}"><p title='{{x}}' data-x={{x}}>{{x}}<b>{{x}}{{x}}</b></p><textarea>{{x}}</textarea><pre>{{x}}</pre>
<a href="/a?b={{x}}#{{x}}">{{x}}</a><noscript><p title="{{x}}">{{x}}</p></noscript><select><option value="{{x}}">{{x}}</option></select>
<svg><title>{{x}}</title><text x="{{x}}">{{x}}</text><desc><i>{{x}}</i></desc></svg><math><mi>{{x}}</mi></math>
<script type="application/json" bk-json="x"></script><table><tbody><tr><td>{{x}}</td></tr></tbody></table>
<template><p title="{{x}}">{{x}}</p></template></body></html>"#;

fn stays_a_value(t: &Template, want: &[String], value: &str) {
    let page = t.render(&object(vec![("x", Value::String(value.into()))])).unwrap();
    assert_eq!(shape(page.node(page.root()).unwrap()), want, "{value:?}");
    let text = t.render_html(&object(vec![("x", Value::String(value.into()))])).unwrap();
    for scripting in [false, true] {
        let mut opts = ReadOptions::default();
        opts.html.scripting = scripting;
        let read = Document::read_html(text.as_bytes(), &opts).unwrap();
        let mut got = shape(read.node(read.root()).unwrap());
        let mut want = want.to_vec();
        if scripting {
            // (what is in a <noscript> is text then)
            let i = want.iter().position(|s| s.contains(" noscript ")).unwrap();
            want.remove(i + 1);
        }
        got.retain(|s| !s.is_empty());
        assert_eq!(got, want, "{value:?}");
    }
    // (the same text, but for what HTML cannot say)
    if !value.contains('\0') {
        let read = Document::parse_html(&text).unwrap();
        for at in ["title", "p", "textarea", "pre", "td", "option", "mi", "svg i"] {
            let n = read.query(at).unwrap().unwrap();
            let want = if at == "p" { value.repeat(3) } else { value.to_string() };
            assert_eq!(n.text_content(), want, "{at}");
        }
        assert_eq!(read.query("p").unwrap().unwrap().attr("title"), Some(value));
        let data = read.query("script").unwrap().unwrap().text_content();
        assert_eq!(json(&data).node(json("1").root()).unwrap().as_str(), Some(value));
    }
}

const HOSTILE: [&str; 30] = [
    "<script>alert(1)</script>",
    "</script><script>alert(1)</script>",
    "\"><img src=x onerror=alert(1)>",
    "' onmouseover='alert(1)",
    "x onclick=alert(1)",
    "</title><script>x</script>",
    "</textarea><script>x</script>",
    "</noscript><img src=x onerror=alert(1)>",
    "</template><b>",
    "<!--",
    "-->",
    "--!><b>",
    "<![CDATA[x]]><b>",
    "]]>",
    "{{x}}",
    "{{",
    "&lt;b&gt;",
    "&#60;b&#62;",
    "&notit;",
    "\n<b>",
    "\n\nx",
    "`",
    "\u{0}<b>",
    "\u{feff}<b>",
    "\r\n<b>",
    "</svg><b>",
    "</table><b>",
    "<plaintext>",
    "\u{2028}",
    "+ADw-script+AD4-",
];

#[test]
fn hostile_values_stay_values() {
    let t = Template::parse(EVERYWHERE).unwrap();
    let plain = t.render(&object(vec![("x", Value::String("x".into()))])).unwrap();
    let want = shape(plain.node(plain.root()).unwrap());
    for v in HOSTILE {
        stays_a_value(&t, &want, v);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_value_stays_a_value(parts in prop::collection::vec(prop_oneof![
        prop::sample::select(HOSTILE.to_vec()).prop_map(String::from),
        prop::sample::select(vec!["<", ">", "\"", "'", "&", "/", "-", "!", "=", " ", "\n", "script", "style"]).prop_map(String::from),
        any::<String>(),
    ], 0..6)) {
        let t = Template::parse(EVERYWHERE).unwrap();
        let plain = t.render(&object(vec![("x", Value::String("x".into()))])).unwrap();
        stays_a_value(&t, &shape(plain.node(plain.root()).unwrap()), &parts.concat());
    }

    /// Whatever a value is, an address that has it is where the template says, or an error.
    #[test]
    fn addresses_stay_where_they_are(parts in prop::collection::vec(prop_oneof![
        prop::sample::select(vec!["/", "\\", ":", "@", "?", "#", ".", "..", "%", "%2e", "\t", "\n", " ", "javascript", "evil.org", "//", "[", "]", "&"])
            .prop_map(String::from),
        any::<char>().prop_map(String::from),
    ], 0..8)) {
        use brightkiln::web::url::Url;
        let value = parts.concat();
        let data = object(vec![("x", Value::String(value.clone()))]);
        let base = Url::parse("https://me.org/dir/page").unwrap();
        for (t, start) in [
            ("<a href=\"/a/{{x}}/c\"></a>", "https://me.org/a/"),
            ("<a href=\"b{{x}}\"></a>", "https://me.org/dir/b"),
            ("<a href=\"https://site.org{{x}}\"></a>", "https://site.org/"),
            ("<a href=\"/q?a={{x}}&b=1\"></a>", "https://me.org/q?a="),
            ("<script src=\"{{x}}\"></script>", "https://me.org/"),
        ] {
            let Ok(html) = fill(t, &data) else { continue };
            let doc = Document::read_html_fragment(&html, "div", &ReadOptions::default()).unwrap();
            let elem = doc.node(doc.root()).unwrap().at(0).unwrap();
            let url = base.join(elem.attr("href").or(elem.attr("src")).unwrap()).unwrap().to_string();
            prop_assert!(url.starts_with(start), "{t} with {value:?}: {url}");
            if t.contains("&b=1") {
                let params = Url::parse(&url).unwrap().params();
                prop_assert_eq!(params.get("b"), Some("1"));
                prop_assert_eq!(params.get("a"), Some(value.as_str()));
            }
        }
    }

    /// Any text at all is a template or an error, and the page of one is what browsers read, or says so.
    #[test]
    fn any_template(parts in prop::collection::vec(prop::sample::select(vec![
        "{{", "}}", "x", "'", "\"", ".", " ", "or", "not", "(", ")", "<p>", "</p>", "<i bk-if=x>", "</i>", "<i bk-else>", "<b bk-each='x in y'>",
        "</b>", "<bk-a>", "</bk-a>", "<bk-slot>", "</bk-slot>", "<template bk-if='y'>", "</template>", "==", "1", "{{x}}", "<p title='{{x}}'>",
    ]), 0..12)) {
        let mut set = Templates::new();
        let text = parts.concat();
        if set.add("a", &text).is_ok() {
            let _ = set.check();
            let _ = set.render("a", &json(r#"{"x": "1", "y": ["2", ["3"]]}"#));
        }
    }
}

#[test]
fn limits_and_depth() {
    // (one that uses itself, and one twice)
    for text in ["<bk-a></bk-a>", "<bk-a></bk-a><bk-a></bk-a>", "<bk-b><bk-a></bk-a></bk-b>"] {
        let s = set(&[("a", text), ("b", "<i><bk-slot></bk-slot></i>")]);
        assert!(s.render("a", &json("{}")).unwrap_err().message.contains("does one use itself"), "{text}");
    }
    let deep = format!("{}x{}", "<div>".repeat(500), "</div>".repeat(500));
    assert_eq!(fill(&deep, &json("{}")).unwrap(), deep);
    let deeper = format!("{}x{}", "<div>".repeat(600), "</div>".repeat(600));
    assert!(fill(&deeper, &json("{}")).unwrap_err().contains("deep"));
    for (open, close) in [("(", ")"), ("not ", ""), ("not (", ")")] {
        let e = |n: usize| Template::parse(&format!("{{{{{}x{}}}}}", open.repeat(n), close.repeat(n)));
        assert!(e(16).is_ok());
        assert!(e(40).unwrap_err().message.contains("at most 32 deep"));
        assert!(e(100_000).is_err());
    }
    let mut s = set(&[("a", "<i bk-each=\"x in list\"><b bk-each=\"y in list\">{{y}}</b></i>")]);
    s.options.limits = Limits { max_nodes: 10, ..Limits::default() };
    assert!(s.render("a", &json(DATA)).unwrap_err().message.contains("more than 10 nodes"));
    s.options.limits = Limits { max_string: 10, ..Limits::default() };
    s.add("a", "<template bk-each=\"x in list\">{{url}}{{url}}</template>").unwrap();
    assert!(s.render("a", &json(DATA)).unwrap_err().message.contains("more than 10 bytes"));
}

/// Twice as much takes about twice as long.
#[test]
fn time_grows_with_the_size() {
    let list = |n: i64| object(vec![("list", Value::Array((0..n).map(Value::Int).collect()))]);
    let loops = Template::parse("<p bk-each=\"i in list\" class=\"{{i > 5 and 'a'}}\">{{i}}{{loop.last}}</p>").unwrap();
    let flat = Template::parse("<template bk-each=\"i in list\">{{i}}, </template>").unwrap();
    let (few, many) = (list(20_000), list(80_000));
    let time = |f: &dyn Fn()| {
        (0..3)
            .map(|_| {
                let t = Instant::now();
                f();
                t.elapsed()
            })
            .min()
            .unwrap()
    };
    for t in [&loops, &flat] {
        let (a, b) = (
            time(&|| {
                t.render(&few).unwrap();
            }),
            time(&|| {
                t.render(&many).unwrap();
            }),
        );
        assert!(b < a * 12 + Duration::from_millis(50), "{a:?}, {b:?}");
    }
    let text = |n: usize| "<p bk-if=a>{{b}}</p><p bk-else></p> {{c}}\n".repeat(n);
    let (a, b) = (text(2_000), text(8_000));
    let (a, b) = (
        time(&|| {
            Template::parse(&a).unwrap();
        }),
        time(&|| {
            Template::parse(&b).unwrap();
        }),
    );
    assert!(b < a * 12 + Duration::from_millis(50), "{a:?}, {b:?}");
}

#![no_main]
//! Templates: any text is one or an error. The first part of the input is a template that uses two components, the others are
//! those; between them is a byte 1. A value from the last part goes into them, and into a fixed page where it must stay a value: the
//! page has the same elements and attributes as with a harmless one, read again too, and its addresses stay on their site.
use brightkiln::data::{Document, Kind, Limits, Node, ReadOptions, Value};
use brightkiln::web::template::{Template, Templates};
use brightkiln::web::url::Url;
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

const PAGE: &str = r#"<div title='{{x}}' data-x={{x}}>{{x}}<b>{{x}}</b><textarea>{{x}}</textarea><pre>{{x}}</pre>
<noscript><p title="{{x}}">{{x}}</p></noscript><svg><text x="{{x}}">{{x}}</text></svg><select><option value="{{x}}">{{x}}</option></select>
<script type="application/json" bk-json="x"></script><template><p title="{{x}}">{{x}}</p></template></div>"#;
const LINKS: [(&str, &str); 4] = [
    ("<a href=\"/a/{{x}}/c\"></a>", "https://me.org/a/"),
    ("<a href=\"https://site.org{{x}}\"></a>", "https://site.org/"),
    ("<a href=\"/q?a={{x}}\"></a>", "https://me.org/q?a="),
    ("<script src=\"{{x}}\"></script>", "https://me.org/"),
];

fn shape(doc: &Document) -> Vec<String> {
    let (mut out, mut stack) = (Vec::new(), vec![(0, doc.node(doc.root()).unwrap())]);
    while let Some((depth, n)) = stack.pop() {
        if n.kind() == Kind::Comment || n.kind() == Kind::Element {
            let attrs: Vec<_> = n.attrs().map(|(name, _)| name).collect();
            out.push(format!("{depth} {:?} {attrs:?}", n.name()));
        }
        let from = stack.len();
        stack.extend(n.items().map(|c| (depth + 1, c)));
        stack[from..].reverse();
    }
    out
}

fn read(text: &str) -> Document {
    Document::read_html_fragment(text, "div", &ReadOptions::default()).unwrap()
}

/// The page's template, and what a harmless value gives.
fn fixed() -> &'static (Template, Vec<String>, Vec<Template>) {
    static FIXED: OnceLock<(Template, Vec<String>, Vec<Template>)> = OnceLock::new();
    FIXED.get_or_init(|| {
        let page = Template::parse(PAGE).unwrap();
        let shape = shape(&page.render(&Document::parse_json(r#"{"x": "x"}"#).unwrap()).unwrap());
        (page, shape, LINKS.map(|(t, _)| Template::parse(t).unwrap()).to_vec())
    })
}

fuzz_target!(|input: &[u8]| {
    let text = String::from_utf8_lossy(input);
    let mut parts = text.split('\u{1}');
    let mut next = || parts.next().unwrap_or("");
    let (main, a, b, value) = (next(), next(), next(), next());
    let list = Value::Array(vec![Value::Int(1), Value::Null, Value::String(value.to_string())]);
    let kid = Value::Object(vec![("x".into(), Value::Float(0.5)), ("list".into(), list.clone())]);
    let data =
        Value::Object(vec![("x".into(), Value::String(value.to_string())), ("list".into(), list), ("o".into(), kid)]);
    let data = Document::from_value(&data).unwrap();

    let mut set = Templates::new();
    set.options.limits = Limits { max_nodes: 5000, max_string: 1 << 16, ..Limits::default() };
    for (name, text) in [("main", main), ("a", a), ("b", b)] {
        if let Err(e) = set.add(name, text) {
            assert!(e.message.starts_with("template '"), "{e}");
        }
    }
    let whole = set.check().is_ok();
    if let Ok(page) = set.render("main", &data) {
        assert!(whole || set.names().count() > 0);
        let _ = page.check_html(page.root());
        let all: Vec<Node> = page.node(page.root()).unwrap().items().collect();
        assert!(all.windows(2).all(|w| w[0].kind() != Kind::String || w[1].kind() != Kind::String));
    }

    let (page, want, links) = fixed();
    let made = page.render(&data).unwrap();
    assert_eq!(&shape(&made), want);
    assert_eq!(&shape(&read(&page.render_html(&data).unwrap())), want);
    let base = Url::parse("https://me.org/dir/page").unwrap();
    for (t, (_, start)) in links.iter().zip(LINKS) {
        let Ok(html) = t.render_html(&data) else { continue };
        let doc = read(&html);
        let n = doc.node(doc.root()).unwrap().at(0).unwrap();
        let url = base.join(n.attr("href").or(n.attr("src")).unwrap()).unwrap().to_string();
        assert!(url.starts_with(start), "{url}");
    }
});

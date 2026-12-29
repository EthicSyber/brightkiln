//! The sanitizer: web-platform-tests' tests, hostile texts, what its settings do, and the time and depth of what it is given.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{Document, HtmlNamespace, HtmlOptions, Kind, Limits, Node, ReadOptions};
use brightkiln::web::sanitize::{RemovedKind, Sanitizer};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::time::Instant;

fn fixture() -> Document {
    let text = inflate(include_bytes!("assets/web/sanitizer.json.gz"), Format::Gzip).unwrap();
    Document::read_json(&text, &ReadOptions::default()).unwrap()
}

fn fragment(html: &str) -> Document {
    Document::read_html_fragment(html, "div", &ReadOptions::default()).unwrap()
}

/// An element's name as the sanitizer has it.
fn name(n: &Node) -> String {
    let space = match n.html_namespace() {
        Some(HtmlNamespace::Svg) => "svg ",
        Some(HtmlNamespace::MathMl) => "math ",
        _ => "",
    };
    format!("{space}{}", n.name().unwrap())
}

fn elements(doc: &Document) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    let mut work: Vec<Node> = doc.node(doc.root()).unwrap().items().collect();
    while let Some(n) = work.pop() {
        work.extend(n.items());
        if n.kind() == Kind::Element {
            out.push(n);
        }
    }
    out
}

/// The tree as the tests have it.
fn dump(html: &str) -> String {
    fn walk(n: Node, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        match n.kind() {
            Kind::Element => {
                writeln!(out, "| {pad}<{}>", name(&n)).unwrap();
                let mut attrs: Vec<String> = n.attrs().map(|(k, v)| format!("| {pad}  {k}=\"{v}\"\n")).collect();
                attrs.sort();
                out.push_str(&attrs.concat());
                let template = name(&n) == "template";
                if template {
                    writeln!(out, "| {pad}  content").unwrap();
                }
                n.items().for_each(|c| walk(c, depth + 1 + usize::from(template), out));
            }
            Kind::Comment => writeln!(out, "| {pad}<!-- {} -->", n.text().unwrap().trim()).unwrap(),
            _ => writeln!(out, "| {pad}\"{}\"", n.text().unwrap()).unwrap(),
        }
    }
    let doc = fragment(html);
    let mut out = String::new();
    doc.node(doc.root()).unwrap().items().for_each(|n| walk(n, 0, &mut out));
    out.trim_end().to_string()
}

/// A name in the standard's configuration.
fn config_name(n: &Node) -> String {
    let get = |key| n.get(key).and_then(|v| v.as_str().map(String::from));
    let space = match get("namespace").as_deref() {
        Some("http://www.w3.org/2000/svg") => "svg ",
        _ => "",
    };
    n.as_str().map(String::from).or_else(|| get("name").map(|n| format!("{space}{n}"))).unwrap_or_default()
}

/// The sanitizer that a configuration asks for, for this text: the standard has lists of what goes too, which become lists of what
/// is in the text and stays.
fn configured(config: &str, input: &str) -> Sanitizer {
    if config.is_empty() {
        return Sanitizer::new();
    }
    let config = Document::parse_json(config).unwrap();
    let config = config.node(config.root()).unwrap();
    let list = |n: &Node, key: &str| n.get(key).map(|l| l.items().map(|n| config_name(&n)).collect::<Vec<_>>());
    let input = fragment(input);
    let (mut names, mut attrs): (Vec<String>, Vec<String>) = Default::default();
    for n in elements(&input) {
        names.push(name(&n));
        attrs.extend(n.attrs().map(|(k, _)| k.to_string()));
    }
    let gone = list(&config, "removeAttributes").unwrap_or_default();
    let gone: Vec<String> = gone.iter().map(|a| a.to_ascii_lowercase()).collect();
    let kept = list(&config, "attributes");
    let mut s = Sanitizer::nothing();
    // (what it never keeps is an error to ask for; the standard takes it out in silence)
    let attempt = |s: &mut Sanitizer, next: Sanitizer| {
        if next.check().is_ok() {
            *s = next;
        }
    };
    let own: Vec<(String, Option<Vec<String>>, Vec<String>)> = match config.get("elements") {
        Some(l) => l
            .items()
            .map(|n| (config_name(&n), list(&n, "attributes"), list(&n, "removeAttributes").unwrap_or_default()))
            .collect(),
        None => names.iter().map(|n| (n.clone(), None, Vec::new())).collect(),
    };
    for (element, only, less) in own {
        let next = s.clone().allow_element(&element, &[]);
        attempt(&mut s, next);
        for a in only.or(kept.clone()).unwrap_or(attrs.clone()) {
            if !gone.contains(&a) && !less.contains(&a) && s.allows(&element) {
                let next = s.clone().allow_element(&element, &[&a]);
                attempt(&mut s, next);
            }
        }
    }
    for element in list(&config, "removeElements").unwrap_or_default() {
        s = s.remove_element(&element);
    }
    for element in list(&config, "replaceWithChildrenElements").unwrap_or_default() {
        s = s.remove_element(&element);
        let next = s.clone().unwrap_element(&element);
        attempt(&mut s, next);
    }
    s.comments(config.get("comments").and_then(|c| c.as_bool()) == Some(true))
}

/// Where we give something else than the standard, on purpose.
#[rustfmt::skip]
const OTHERWISE: &[(&str, &str)] = &[
    // these are read in ways of their own, and are never kept
    ("<plaintext><p>text</p>", ""),
    ("<plaintext>x</plaintext>y", ""),
    ("<xmp>TEXT</xmp>", ""),
    // an attribute that begins with `on` may be a handler in the browser of tomorrow
    ("<a href=\"https://a.org/\" onclick=\"2+2\" one=\"two\">", "<a href=\"https://a.org/\"></a>"),
    ("<img src=\"https://a.org/test-image\" onclick=\"2+2\" one=\"two\">", "<img src=\"https://a.org/test-image\">"),
    // only schemes on the list, where the standard refuses `javascript:` alone
    ("<a href=\"about:blank\" rel=\"opener\">Click.</a>", "<a>Click.</a>"),
    ("<svg><a xlink:href=\"data:text/html,foobar\"></a></svg>", "<svg><a></a></svg>"),
    // an animation of an address, however it is written
    ("<svg><animateMotion attributeName=\"href\"></svg>", "<svg><animateMotion></animateMotion></svg>"),
    ("<svg><animateMotion attributeName=\"xlink:href\"></svg>", "<svg><animateMotion></animateMotion></svg>"),
    ("<svg><set attributeName=\" href \"></svg>", "<svg><set></set></svg>"),
    // the standard cleans a tree, which can hold what no text can say: a row without its table. We give a text
    ("<table><div><td>", "<div></div>"),
    ("<table>x<tr><td>y", "xy"),
    ("<table><tr><td>y</td></tr>x</table>", "xy"),
    ("<table><tr><td>y</td></tr><div>x</div></table>", "<div>x</div>y"),
    ("a<table><tr><td>y</td></tr>b</table>c", "abyc"),
    ("<table><tbody><tr><td>y</td></tr>x</table>", "xy"),
    ("<table><tr><td>y", "y"),
    ("<table><tr><td>x", "x"),
    ("<table><!-- x --><tr><td>y", "<!-- x -->y"),
    ("<table><col></table>", ""),
    ("<svg><foreignObject><div>x</div></foreignObject></svg>", "<svg></svg><div>x</div>"),
    // names are names, whatever their letters
    ("<div>balabala<dl>test</dl></div>", "<div>balabala</div>"),
    ("<p id=\"test\">Click.</p>", "<p>Click.</p>"),
    ("<p ID=\"test\">Click.</p>", "<p>Click.</p>"),
    // the test has its spaces wrong
    ("<a nothref=\"javascript:alert(1)\"></a>", "<a nothref=\"javascript:alert(1)\"></a>"),
];

#[test]
fn wpt_sanitizer_tests_pass() {
    let doc = fixture();
    let (mut failed, mut used) = (0, HashSet::new());
    for case in doc.node(doc.root()).unwrap().get("cases").unwrap().items() {
        let text = |i| case.at(i).unwrap().as_str().unwrap().to_string();
        let (input, context, config, tree) = (text(0), text(1), text(2), text(3));
        if tree == "TypeError" {
            continue;
        }
        if context == "script" {
            // (the standard gives nothing; so do we, as an error)
            assert!(Sanitizer::new().clean_in(&input, &context).is_err());
            continue;
        }
        let context = if context.is_empty() { "div" } else { &context };
        let got = configured(&config, &input).clean_in(&input, context).unwrap();
        let right = match OTHERWISE.iter().find(|o| o.0 == input) {
            Some(o) => {
                used.insert(o.0);
                got == o.1
            }
            None => dump(&got) == tree,
        };
        if !right {
            failed += 1;
            println!("--- {input}\n{config} in {context}\n{got}\n{}\nnot\n{tree}", dump(&got));
        }
    }
    assert_eq!((failed, used.len()), (0, OTHERWISE.len()));
}

#[test]
fn the_list_is_the_standards() {
    let doc = fixture();
    let root = doc.node(doc.root()).unwrap();
    let words = |n: Node| n.items().map(|a| a.as_str().unwrap().to_string()).collect::<Vec<_>>();
    let everywhere = words(root.get("attributes").unwrap());
    let own: Vec<(String, Vec<String>)> =
        root.get("elements").unwrap().entries().map(|(k, n)| (k.to_string(), words(n))).collect();
    let known: Vec<&String> = own.iter().flat_map(|e| &e.1).chain(&everywhere).collect();
    let s = Sanitizer::new();
    let checked = |element: &str| {
        let (open, name) = match element.split_once(' ') {
            Some((space, name)) => (format!("<{space}>"), name),
            None => (String::new(), element),
        };
        // (those that a fragment only has in a place of theirs)
        let context = match name {
            "caption" | "colgroup" | "tbody" | "thead" | "tfoot" => "table",
            "col" => "colgroup",
            "tr" => "tbody",
            "td" | "th" => "tr",
            "head" | "body" => "html",
            _ => "div",
        };
        (open, name.to_string(), context)
    };
    for (element, attrs) in &own {
        assert!(s.allows(element), "{element}");
        let (open, name, context) = checked(element);
        if context == "html" || name == "html" {
            continue;
        }
        for a in &known {
            let text = format!("{open}<{name} {a}=\"1\">");
            let kept = s.clean_in(&text, context).unwrap().to_lowercase().contains(&format!(" {}=", a.to_lowercase()));
            assert_eq!(kept, attrs.contains(a) || everywhere.contains(a), "{text}");
        }
    }
    for n in ["img", "form", "input", "button", "template", "style", "svg use", "svg image", "svg animate", "svg style"]
    {
        assert!(!s.allows(n), "{n}");
    }
}

/// What no text may leave behind, looked for in what a browser makes of the text.
fn is_safe(html: &str, context: &str) -> Result<(), String> {
    // (a browser has scripts on, `setHTML` and `DOMParser` have them off)
    for scripting in [false, true] {
        let html_options = HtmlOptions { scripting, ..Default::default() };
        let doc =
            Document::read_html_fragment(html, context, &ReadOptions { html: html_options, ..Default::default() })
                .unwrap();
        for n in elements(&doc) {
            let name = n.name().unwrap().to_ascii_lowercase();
            let bad =
                ["script", "style", "iframe", "object", "embed", "base", "link", "meta", "use", "noscript", "xmp"];
            if bad.contains(&name.as_str()) {
                return Err(format!("<{name}> in {html}"));
            }
            for (k, v) in n.attrs() {
                let v: String =
                    v.chars().filter(|c| !c.is_control() && *c != ' ').collect::<String>().to_ascii_lowercase();
                let script =
                    v.contains("javascript:") && ["href", "xlink:href", "src", "action", "formaction"].contains(&k);
                let fetch = k == "style" && (v.contains("url") || v.contains("expression"));
                if k.to_ascii_lowercase().starts_with("on") || script || fetch || k == "srcdoc" {
                    return Err(format!("{k}={v} in {html}"));
                }
            }
        }
    }
    Ok(())
}

/// One that keeps as much as can be had.
fn wide() -> Sanitizer {
    let mut s = Sanitizer::new()
        .allow_attributes(&[
            "id",
            "class",
            "name",
            "src",
            "xlink:href",
            "target",
            "filter",
            "mask",
            "to",
            "values",
            "from",
        ])
        .allow_styles(&["color", "background", "background-image", "width"])
        .data_attributes(true)
        .comments(true);
    for e in "img form input button select option textarea template title audio video source picture details summary label svg-x \
              font center tt big nobr marquee math-x keygen area map image svg\u{20}image svg\u{20}animate svg\u{20}set \
              svg\u{20}filter svg\u{20}feImage svg\u{20}linearGradient svg\u{20}switch svg\u{20}a math\u{20}annotation-xml \
              math\u{20}mglyph math\u{20}malignmark math\u{20}annotation math\u{20}maction"
        .split(' ')
        .filter(|e| !e.is_empty())
    {
        s = s.allow_element(e, &["href", "action", "formaction", "srcset", "attributeName", "encoding", "type", "value"]);
    }
    s.check().unwrap();
    s
}

/// Attacks: known kinds, and texts that become something else when they are written and read again.
#[rustfmt::skip]
const HOSTILE: &[&str] = &[
    "<img src=x onerror=alert(1)//>",
    "<svg/onload=alert(1)>",
    "<a href='jav&#x09;ascript:alert(1)'>x</a>",
    "<a href='\u{1}javascript:alert(1)'>x</a>",
    "<a href='javascript&colon;alert(1)'>x</a>",
    "<a href='java&#3;script:alert(1)'>x</a>",
    "<a href='JaVaScRiPt:alert(1)'>x</a>",
    "<a href='java\nscript:alert(1)'>x</a>",
    "<svg><a xlink:href='javascript:alert(1)'><text y=20>x",
    "<svg><animate xlink:href=#x attributeName=href values=javascript:alert(1) /><a id=x><text y=20>x",
    "<svg><set attributeName=onmouseover to=alert(1)>",
    "<math><a xlink:href=javascript:alert(1)>x",
    "<math href='javascript:alert(1)'>x",
    "<form action=javascript:alert(1)><input type=submit formaction=javascript:alert(1)>",
    "<svg><style><img src=x onerror=alert(1)></style></svg>",
    "<svg></p><style><a id=\"</style><img src=1 onerror=alert(1)>\">",
    "<math><mtext><table><mglyph><style><!--</style><img title=\"--&gt;&lt;img src=1 onerror=alert(1)&gt;\">",
    "<form><math><mtext></form><form><mglyph><style></math><img src onerror=alert(1)>",
    "<math><mi><table><mglyph><svg><mtext><textarea><path id=\"</textarea><img onerror=alert(1) src=1>\">",
    "<math><annotation-xml encoding=\"text/html\"><style><img src=x onerror=alert(1)></style></annotation-xml></math>",
    "<svg><annotation-xml><foreignobject><style><!--</style><p id=\"--><img src=x onerror=alert(1)>\">",
    "<noscript><p title=\"</noscript><img src=x onerror=alert(1)>\">",
    "<noembed><p title=\"</noembed><img src=x onerror=alert(1)>\">",
    "<xmp><p title=\"</xmp><img src=x onerror=alert(1)>\">",
    "<template><script>alert(1)</script><img src=x onerror=alert(1)><template><style>x</style></template></template>",
    "<textarea><img title=\"</textarea><img src=x onerror=alert(1)>\"></textarea>",
    "<title><a title=\"</title><img src=x onerror=alert(1)>\"></title>",
    "<svg><title><a title=\"</title><img src=x onerror=alert(1)>\"></title></svg>",
    "<select><template><style><!--</style><a rel=\"--></style></template></select><img src=x onerror=alert(1)>\">",
    "<svg><![CDATA[><image xlink:href=\"]]><img src=x onerror=alert(1)//\"></svg>",
    "<!--><img src=x onerror=alert(1)>-->",
    "<!--a--!><img src=x onerror=alert(1)>-->",
    "<?x <img src=x onerror=alert(1)>?>",
    "<div style='background: url(https://evil.org/x)'>x",
    "<div style='background-image: u\\72l(https://evil.org/x)'>x",
    "<div style=\"width: expression(alert(1)); color: red\">x",
    "<iframe srcdoc='&lt;script>alert(1)&lt;/script>'></iframe>",
    "<object data=data:text/html,x></object><embed src=x><base href=//evil.org><link rel=stylesheet href=x>",
    "<meta http-equiv=refresh content='0;url=javascript:alert(1)'>",
    "<body onload=alert(1)><html onclick=alert(1)>",
    "<p/onclick=alert(1)/title=x><b\u{c}onclick=alert(1)>",
    "<table><td background=javascript:alert(1)>x",
    "<a><b><a href=x onclick=y><table><a><form><table><form>",
    "<svg><font color=red><p><svg><desc><table><svg><mi>",
    "<svg><use href='data:image/svg+xml,<svg id=x xmlns=http://www.w3.org/2000/svg><script>alert(1)</script></svg>#x'>",
];

#[test]
fn hostile_texts_come_out_safe_and_still() {
    let all = [
        Sanitizer::new(),
        Sanitizer::new().keep_text(true),
        wide(),
        wide().keep_text(true),
        Sanitizer::nothing().keep_text(true),
    ];
    for text in HOSTILE {
        for (i, s) in all.iter().enumerate() {
            for context in
                ["div", "td", "table", "select", "svg svg", "math math", "template", "p", "svg foreignObject"]
            {
                let out = s.clean_in(text, context).unwrap();
                is_safe(&out, context).unwrap_or_else(|e| panic!("{i} {context} {text}: {e}"));
                assert_eq!(s.clean_in(&out, context).unwrap(), out, "{i} {context} {text}");
            }
        }
        assert_eq!(Sanitizer::nothing().clean(text).unwrap().matches('<').count(), 0);
    }
}

#[test]
fn what_is_asked_for_is_kept() {
    let clean = |s: &Sanitizer, text: &str| s.clean(text).unwrap();
    let s = Sanitizer::new().allow_element("IMG", &["SRC", "srcset"]).relative_addresses(false).allow_scheme("tel:");
    assert_eq!(clean(&s, "<img src=/a.png><img src=https://a.org/a.png>"), "<img><img src=\"https://a.org/a.png\">");
    assert_eq!(clean(&s, "<img srcset='https://a.org/1 1x, /2 2x'>"), "<img>");
    assert_eq!(clean(&s, "<img srcset='https://a.org/1 1x, https://a.org/2 2x'>").matches("a.org").count(), 2);
    assert_eq!(clean(&s, "<a href=tel:123>x</a><a href=//a.org>y</a>"), "<a href=\"tel:123\">x</a><a>y</a>");
    assert_eq!(clean(&s.clone().remove_scheme("TEL"), "<a href=tel:123>x"), "<a>x</a>");

    let s = Sanitizer::new().link_rel("nofollow");
    assert_eq!(clean(&s, "<a href=/x rel=opener>x</a><a>y</a>"), "<a href=\"/x\" rel=\"nofollow\">x</a><a>y</a>");
    assert_eq!(clean(&s, "<svg><a href=/x>x"), "<svg><a href=\"/x\" rel=\"nofollow\">x</a></svg>");
    let s = s.allow_element("a", &["rel"]);
    assert_eq!(
        clean(&s, "<a rel=opener>x</a><a rel=me href=y>"),
        "<a rel=\"opener\">x</a><a href=\"y\" rel=\"nofollow\"></a>"
    );

    let s = Sanitizer::new().allow_styles(&["Color", "width", "background", "--x"]);
    for (style, kept) in [
        ("color: RED !important; top: 0", "color: RED !important"),
        ("width: calc(1px + min(2%, 3em))", "width: calc(1px + min(2%, 3em))"),
        ("background: url(x)", ""),
        ("background: URL('x')", ""),
        ("background: image-set('x' 1x)", ""),
        ("color: var(--y); --x: 1", "--x: 1"),
        ("color: rgb(url(x))", ""),
        ("color: re\\64", "color: red"),
        ("color: {}", ""),
    ] {
        let out = clean(&s, &format!("<p style=\"{style}\">x"));
        let want = if kept.is_empty() { "<p>x</p>".to_string() } else { format!("<p style=\"{kept}\">x</p>") };
        assert_eq!(out, want, "{style}");
    }

    let s = Sanitizer::new();
    for (fill, kept) in [
        ("url(#a)", true),
        ("url('#a') red", true),
        ("rgb(1 2 3)", true),
        ("url(https://a.org/#a)", false),
        ("URL( 'https://a.org' )", false),
        ("u\\72l(https://a.org)", false),
        ("image-set(url(#a) 1x, 'b' 2x)", false),
        ("(url(x))", false),
    ] {
        assert_eq!(clean(&s, &format!("<svg><g fill=\"{fill}\">")).contains("fill"), kept, "{fill}");
    }

    let s =
        Sanitizer::new().remove_attributes(&["TITLE", "href"]).data_attributes(true).comments(true).unwrap_element("b");
    assert_eq!(clean(&s, "<a href=x title=y data-z=1><!--c--><b>d<i>e"), "<a data-z=\"1\"><!--c-->d<i>e</i></a>");
    let s = Sanitizer::new().keep_text(true);
    assert_eq!(clean(&s, "<font>a<script>b</script><style>c</style><video>d</video><custom-x>e"), "ae");
    assert_eq!(clean(&s.remove_element("P"), "<p>a<p>b"), "ab");
}

#[test]
fn what_is_never_kept_is_an_error() {
    let s = Sanitizer::new;
    for e in [
        "script",
        "SCRIPT",
        "svg script",
        "math style",
        "svg use",
        "iframe",
        "xmp",
        "plaintext",
        "noscript",
        "",
        "a b",
        "a\tb",
    ] {
        let bad = s().allow_element(e, &[]);
        assert_eq!(bad.check(), bad.clean("x").map(drop), "{e}");
        assert!(bad.check().is_err(), "{e}");
    }
    for a in [
        "onclick",
        "ONX",
        "style",
        "srcdoc",
        "http-equiv",
        "ping",
        "v-html",
        "@click",
        ":href",
        "x-data",
        "hx-on:x",
        "xmlns:x",
        "",
    ] {
        assert!(s().allow_attributes(&[a]).check().is_err(), "{a}");
        assert!(s().allow_element("p", &[a]).check().is_err(), "{a}");
    }
    for a in ["VBScript:", "", "a b", "é"] {
        assert!(s().allow_scheme(a).check().is_err(), "{a}");
    }
    for e in ["svg svg", "math math", "script", "template", "xmp"] {
        assert!(s().unwrap_element(e).check().is_err(), "{e}");
    }
    // the first mistake is the one that is told
    let e = s().allow_scheme("javascript").allow_element("script", &[]).check().unwrap_err();
    assert_eq!(e.message, "a sanitizer never keeps 'javascript:' addresses");
    for c in ["script", "style", "title", "textarea", "xmp", "iframe", "html", "svg script"] {
        assert!(s().clean_in("x", c).is_err(), "{c}");
    }
}

#[test]
fn a_report_says_what_was_taken_out() {
    let text = "<!DOCTYPE html><p\n onclick=x style='color:red' class=y>a<a href=javascript:x>b</a><img><font>c<!--d--></font><svg><use/>";
    let s = Sanitizer::new().unwrap_element("font").allow_styles(&["width"]);
    let c = s.clean_report(text, "div").unwrap();
    assert_eq!(c.html, "<p>a<a>b</a>c<svg></svg></p>");
    let short: Vec<_> = c.removed.iter().map(|r| (r.kind, &*r.element, &*r.attribute, r.pos.line)).collect();
    use RemovedKind::*;
    assert_eq!(
        short,
        [
            (Attribute, "p", "onclick", 2),
            (Value, "p", "style", 2),
            (Attribute, "p", "class", 2),
            (Value, "a", "href", 2),
            (Element, "img", "", 2),
            (Tags, "font", "", 2),
            (Comment, "", "", 2),
            (Element, "svg use", "", 2),
        ]
    );
    assert!(s.clean_report(&c.html, "div").unwrap().removed.is_empty());
    assert_eq!(s.clean_report(&"<img>".repeat(5000), "div").unwrap().removed.len(), 1000);
}

#[test]
fn a_part_of_a_page_is_cleaned_in_its_place() {
    let mut doc = Document::parse_html(
        "<title>t</title><table onclick=x><tr><td onclick=x>1<script>2</script></table><svg><use/><g/></svg>",
    )
    .unwrap();
    let id = |doc: &Document, q: &str| doc.query(q).unwrap().unwrap().id();
    for q in ["table", "svg"] {
        let n = id(&doc, q);
        Sanitizer::new().clean_node(&mut doc, n).unwrap();
    }
    let body = id(&doc, "body");
    assert_eq!(
        doc.inner_html(body).unwrap(),
        "<table onclick=\"x\"><tbody><tr><td>1</td></tr></tbody></table><svg><g></g></svg>"
    );
    let title = id(&doc, "title");
    let root = doc.root();
    assert!(Sanitizer::new().clean_node(&mut doc, title).is_err());
    assert!(Sanitizer::new().clean_node(&mut doc, root).is_err());
}

#[test]
fn big_and_deep_texts_take_time_in_step_with_their_size() {
    let s = wide().keep_text(true);
    let time = |text: &str| {
        let start = Instant::now();
        s.clean(text).unwrap();
        start.elapsed().as_secs_f64()
    };
    for part in [
        "<b>",
        "<a><b>",
        "<table>",
        "<table><b>x",
        "<form><div></form>",
        "<img src=x style='a:b;color:red'>",
        "a",
        "<svg><desc>",
        "</p>",
        "<!--",
    ] {
        let deep = part.starts_with("<b")
            || part.starts_with("<a")
            || part.contains("table")
            || part.contains("div")
            || part.contains("desc");
        let n = if deep { 400 } else { 20_000 };
        let (small, large) = (time(&part.repeat(n)), time(&part.repeat(n * 4)));
        assert!(large < 40.0 * small + 1.0, "{part}: {small} s, then {large} s");
    }
    let limits = Limits::default();
    let e = Sanitizer::new().limits(Limits { max_nodes: 10, ..limits }).clean(&"<b></b>".repeat(20));
    assert!(e.is_err());
}

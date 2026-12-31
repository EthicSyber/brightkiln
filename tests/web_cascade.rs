//! The cascade: web-platform-tests' pages with the values that Chrome has for them, and what those do not ask.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{Document, ReadOptions, Value};
use brightkiln::web::css::*;
use std::collections::BTreeMap;

fn list(v: &Value) -> &[Value] {
    let Value::Array(l) = v else { panic!("{v:?}") };
    l
}

fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    let Value::Object(l) = v else { panic!("{v:?}") };
    &l.iter().find(|(k, _)| k == key).unwrap().1
}

fn text(v: &Value) -> &str {
    let Value::String(s) = v else { panic!("{v:?}") };
    s
}

/// The numbers in a value, and what is around them.
fn numbers(value: &str) -> (Vec<f64>, String) {
    let (mut all, mut rest) = (Vec::new(), String::new());
    let b = value.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
        let starts =
            digit(i) || b[i] == b'.' && digit(i + 1) || b[i] == b'-' && (digit(i + 1) || b.get(i + 1) == Some(&b'.'));
        if !starts {
            rest.push(b[i] as char);
            i += 1;
            continue;
        }
        let from = i;
        i += 1;
        while digit(i) || b.get(i) == Some(&b'.') || b.get(i) == Some(&b'e') && (digit(i + 1) || digit(i + 2)) {
            i += if b[i] == b'e' { 2 } else { 1 };
        }
        all.push(value[from..i].parse().unwrap());
        rest.push('#');
    }
    (all, rest)
}

/// Whether two values say the same but for the rounding of their numbers.
fn same(a: &str, b: &str) -> bool {
    let ((x, a), (y, b)) = (numbers(a), numbers(b));
    let near = |(x, y): (&f64, &f64)| (x - y).abs() <= f64::max(0.02, 2e-5 * x.abs().max(y.abs()));
    a == b && x.len() == y.len() && x.iter().zip(&y).all(near)
}

/// The sheet in a `data:` address.
fn data_sheet(address: &str) -> Option<StyleSheet> {
    let (_, body) = address.strip_prefix("data:")?.split_once(',')?;
    let mut bytes = Vec::new();
    let mut rest = body.bytes();
    while let Some(b) = rest.next() {
        let hex = |b: Option<u8>| (b.unwrap() as char).to_digit(16).unwrap() as u8;
        bytes.push(if b == b'%' { hex(rest.next()) * 16 + hex(rest.next()) } else { b });
    }
    StyleSheet::parse(&String::from_utf8(bytes).unwrap()).ok()
}

fn wpt() -> Value {
    let gz = inflate(include_bytes!("assets/web/css_cascade.json.gz"), Format::Gzip).unwrap();
    let doc = Document::read_json(&gz, &ReadOptions::default()).unwrap();
    doc.to_value(doc.root()).unwrap()
}

/// Goes through all of web-platform-tests' values, and gives each that is not Chrome's.
#[allow(clippy::type_complexity)]
fn compare(each: &mut dyn FnMut(&str, &str, usize, &str, Option<&str>, &str)) {
    for file in list(&wpt()) {
        let (start, end) = (text(field(file, "start")), text(field(file, "end")));
        for page in list(field(file, "pages")) {
            let [middle, checks] = list(page) else { panic!() };
            let html = format!("{start}{}{end}", text(middle));
            let doc = Document::parse_html(&html).unwrap();
            let mut media = Media::screen(800.0, 600.0);
            media.set("scripting", "enabled").unwrap();
            let mut cascade = Cascade::new(media);
            cascade.add_page(&doc, "", &mut data_sheet);
            let styles = cascade.styles(&doc);
            let all = doc.query_all("*").unwrap();
            for check in list(checks) {
                let [Value::Int(i), name, value] = list(check) else { panic!("{check:?}") };
                let got = styles.get(all[*i as usize]).and_then(|s| s.get(text(name)));
                each(text(field(file, "file")), &html, *i as usize, text(name), got.as_deref(), text(value));
            }
        }
    }
}

/// The pages with values that are not Chrome's, how many, and why.
const OTHERS: &[(&str, usize, &str)] = &[
    ("css/css-backgrounds/parsing/background-clip-computed.html", 3, "border-area"),
    ("css/css-backgrounds/parsing/background-computed.html", 4, "border-area"),
    ("css/css-color/parsing/color-computed-color-function.html", 19, "lengths in a colour's numbers"),
    (
        "css/css-color/parsing/color-computed-color-mix-function.html",
        9,
        "the same; what greys that are not sRGB's have for a hue",
    ),
    ("css/css-color/parsing/color-computed-hwb.html", 5, "lengths in a colour's numbers"),
    ("css/css-color/parsing/color-computed-lab.html", 14, "the same, and calc(infinity) as itself"),
    ("css/css-color/parsing/color-computed-none.html", 38, "saturations over 100%"),
    ("css/css-color/parsing/color-computed-rgb.html", 5, "lengths in a colour's numbers"),
    ("css/css-flexbox/parsing/flex-basis-computed.html", 1, "10% + 0px as 10%"),
    ("css/css-fonts/parsing/font-computed.html", 36, "the system's fonts, and the smaller size of monospace"),
    ("css/css-lists/parsing/list-style-type-computed.html", 6, "symbols()"),
    ("css/css-overflow/parsing/text-overflow-computed.html", 3, "text of one's own"),
    ("css/css-text-decor/parsing/text-decoration-line-computed.html", 2, "the lines of spelling errors"),
    ("css/css-text/parsing/text-indent-computed.html", 5, "hanging, each-line"),
    ("css/css-values/acos-asin-atan-atan2-computed.html", 1, "units in a calc() that stays one"),
    ("css/css-values/hypot-pow-sqrt-computed.html", 3, "the same; the font's ex"),
    ("css/css-values/lh-rlh-on-root-001.html", 4, "the font's own line height"),
    ("css/css-values/minmax-length-computed.html", 5, "the font's ex"),
    ("css/css-values/round-mod-rem-computed.html", 5, "the font's ex"),
    ("css/css-values/signs-abs-computed.html", 5, "the font's ex; lengths of containers"),
    ("css/css-variables/variable-substitution-variable-declaration.html", 1, "which properties a circle has in it"),
    ("css/cssom/getComputedStyle-resolved-min-size-auto.html", 8, "min-width: auto where nothing is laid out"),
];

#[test]
fn values_are_chromes() {
    let (mut right, mut wrong) = (0, BTreeMap::<String, Vec<String>>::new());
    compare(&mut |file, html, i, name, got, want| {
        if got.is_some_and(|g| same(g, want)) || got.is_none() && want.is_empty() {
            right += 1;
        } else {
            let line = format!("{i} {name}: {got:?}, not {want:?}   {}", if html.len() < 700 { html } else { "" });
            wrong.entry(file.to_string()).or_default().push(line);
        }
    });
    let known: BTreeMap<&str, usize> = OTHERS.iter().map(|o| (o.0, o.1)).collect();
    for (file, l) in &wrong {
        assert_eq!(known.get(file.as_str()), Some(&l.len()), "{file}:\n{}", l.join("\n"));
    }
    let gone: Vec<&&str> = known.keys().filter(|k| !wrong.contains_key(**k)).collect();
    assert!(gone.is_empty(), "all right now: {gone:?}");
    assert!(right > 50_000, "{right}");
}

// ---- what web-platform-tests do not ask

fn page(css: &str, html: &str) -> (Document, Styles) {
    let doc = Document::parse_html(html).unwrap();
    let mut cascade = Cascade::new(Media::screen(800.0, 600.0));
    cascade.add(StyleSheet::parse(css).unwrap());
    let styles = cascade.styles(&doc);
    (doc, styles)
}

fn value(css: &str, html: &str, name: &str) -> String {
    let (doc, styles) = page(css, html);
    styles.get(doc.query("#x").unwrap().unwrap()).unwrap().get(name).unwrap_or_else(|| "none at all".into())
}

#[test]
fn whose_sheet_wins() {
    use Origin::*;
    let doc = Document::parse_html("<!doctype html><p id=x style='top: 4px; left: 4px !important'>").unwrap();
    let get = |sheets: &[(Origin, &str)], name: &str| {
        let mut cascade = Cascade::bare(Media::default());
        for (origin, css) in sheets {
            let options = SheetOptions { origin: *origin, ..Default::default() };
            cascade.add_with(StyleSheet::parse(css).unwrap(), &options, &mut |_| None);
        }
        cascade.styles(&doc).get(doc.query("#x").unwrap().unwrap()).unwrap().get(name).unwrap()
    };
    // (whatever the order they come in)
    let plain = [(Author, "p {right: 3px}"), (Browser, "#x {right: 1px}"), (User, "#x {right: 2px}")];
    assert_eq!(get(&plain, "right"), "3px");
    let strong = plain.map(|(o, c)| (o, c.replace("}", " !important}")));
    let strong: Vec<_> = strong.iter().map(|(o, c)| (*o, c.as_str())).collect();
    assert_eq!(get(&strong, "right"), "1px");
    assert_eq!(get(&strong[..1], "right"), "3px");
    assert_eq!(get(&[strong[2], strong[0]], "right"), "2px");
    // The style attribute is over the page's sheets, and under their !important.
    assert_eq!(get(&[(Author, "#x {top: 1px}")], "top"), "4px");
    assert_eq!(get(&[(Author, "p {top: 1px !important; left: 1px !important}")], "top"), "1px");
    assert_eq!(get(&[(Author, "p {top: 1px !important; left: 1px !important}")], "left"), "4px");
    assert_eq!(get(&[(User, "p {left: 1px !important}")], "left"), "1px");
    // `revert` goes to the one before, and from an !important too.
    let three = [(Browser, "p {right: 1px}"), (User, "p {right: 2px}"), (Author, "p {right: 3px} #x {right: revert}")];
    assert_eq!(get(&three, "right"), "2px");
    assert_eq!(get(&[three[0], three[2]], "right"), "1px");
    assert_eq!(get(&three[2..], "right"), "auto");
    assert_eq!(get(&[three[0], (User, "p {right: revert !important}"), three[2]], "right"), "1px");
}

#[test]
fn layers() {
    let css =
        "@layer a, b; @layer b {#x {top: 2px; left: 2px !important}} @layer a {#x {top: 1px; left: 1px !important}}";
    assert_eq!(value(css, "<p id=x>", "top"), "2px");
    assert_eq!(value(css, "<p id=x>", "left"), "1px");
    assert_eq!(value(&format!("{css} p {{top: 3px}}"), "<p id=x>", "top"), "3px");
    assert_eq!(value(&format!("{css} p {{top: revert-layer}}"), "<p id=x>", "top"), "2px");
    assert_eq!(value(&format!("{css} p {{left: 3px !important}}"), "<p id=x>", "left"), "1px");
    // What is in a layer comes before the layers in it.
    let css = "@layer a {@layer b {#x {top: 1px}} p {top: 2px}} @layer a.b {#x {top: 3px}}";
    assert_eq!(value(css, "<p id=x>", "top"), "2px");
}

#[test]
fn declarations_name_their_places() {
    let doc = Document::parse_html("<!doctype html><div class=a><p id=x align=left style='color: red'>").unwrap();
    let mut cascade = Cascade::new(Media::default());
    let css = "@layer base { p { margin: 1px 2px } }\n@layer { p { margin-left: 5px !important } }";
    cascade.add(StyleSheet::parse(css).unwrap());
    let css = "@import 'c.css';\n.a {\n  b, & > p { margin-inline-start: var(--m, 3px); --m: 7px; mask: none }\n}";
    cascade.add_with(StyleSheet::parse(css).unwrap(), &SheetOptions::default(), &mut |a| {
        assert_eq!(a, "c.css");
        StyleSheet::parse("p {margin: 0}").ok()
    });
    let styles = cascade.styles(&doc);
    let p = doc.query("#x").unwrap().unwrap();
    let all = styles.declarations(p, "MARGIN-left");
    let say = |d: &AppliedDeclaration| {
        let (selector, layer) = (d.selector.clone().unwrap_or_default(), d.layer.clone().unwrap_or_default());
        format!("{:?} {}:{} {selector} [{layer}] {}: {}", d.sheet, d.pos.line, d.pos.column, d.name, d.value)
    };
    assert_eq!(
        all.iter().map(say).collect::<Vec<_>>(),
        [
            "Some(0) 2:14 p [<anonymous>] margin-left: 5px",
            "Some(2) 3:14 & b, & > p [] margin-inline-start: var(--m, 3px)",
            "Some(1) 1:4 p [] margin: 0",
            "Some(0) 1:19 p [base] margin: 1px 2px",
        ]
    );
    assert!(all[0].important && !all[1].important);
    assert_eq!((all[1].specificity, all[1].origin), (Specificity { ids: 0, classes: 1, types: 1 }, Origin::Author));
    let color = styles.declarations(p, "color");
    assert_eq!((color[0].selector.as_deref(), color[0].sheet, color[0].value.as_str()), (None, None, "red"));
    assert_eq!(styles.declarations(p, "--m").len(), 1);
    assert_eq!(styles.declarations(p, "mask")[0].value, "none");
    assert_eq!(styles.declarations(p, "margin").len(), 5);
    assert!(styles.declarations(p, "nonsense").is_empty());
}

#[test]
fn values_in_numbers() {
    let html = "<!doctype html><div id=x>";
    let css =
        "#x {font: 20px/1.5 a; width: calc(50% - 2em); padding: 10%; color: rgb(255 0 0 / 50%); border: 3px solid;
        letter-spacing: 10%; margin: auto; max-width: min(100%, 300px); height: 5px}";
    let (doc, styles) = page(css, html);
    let s = styles.get(doc.query("#x").unwrap().unwrap()).unwrap();
    assert_eq!(s.px("width", Some(200.0)), Some(60.0));
    assert_eq!(s.px("width", Some(20.0)), Some(0.0)); // (no width is less than none)
    assert_eq!(s.px("width", None), None);
    assert_eq!(s.px("height", None), Some(5.0));
    assert_eq!(s.px("max-width", Some(1000.0)), Some(300.0));
    assert_eq!((s.px("margin-left", None), s.px("color", None), s.px("nonsense", None)), (None, None, None));
    assert_eq!((s.number("line-height"), s.get("line-height").as_deref()), (Some(1.5), Some("30px")));
    assert_eq!(s.color("border-top-color"), Some([1.0, 0.0, 0.0, 0.5]));
    assert_eq!(s.text_style().letter_spacing, Some(brightkiln::text::Length::Px(2.0)));
    assert_eq!(s.get("nonsense"), None);
    assert_eq!(s.get("border").as_deref(), Some("3px solid rgba(255, 0, 0, 0.5)"));
    assert!(ComputedStyle::properties().count() > 100);
    assert!(format!("{s:?}").contains("\"height\": \"5px\""));
}

#[test]
fn screens() {
    let css = "@media print {#x {top: 1px}} @media (prefers-color-scheme: dark) {#x {top: 2px}} @media (width < 20em) {#x {left: 3px}}
        :root {color-scheme: light dark} #x {color: light-dark(red, blue); width: 1.4px; border: 1.4px solid}";
    let doc = Document::parse_html("<!doctype html><p id=x>").unwrap();
    let get = |media: &Media, name: &str| {
        let mut cascade = Cascade::new(media.clone());
        cascade.add(StyleSheet::parse(css).unwrap());
        cascade.styles(&doc).get(doc.query("#x").unwrap().unwrap()).unwrap().get(name).unwrap()
    };
    let mut media = Media::screen(800.0, 600.0);
    assert_eq!((get(&media, "top"), get(&media, "left")), ("auto".into(), "auto".into()));
    assert_eq!((get(&media, "color"), get(&media, "border-top-width")), ("rgb(255, 0, 0)".into(), "1px".into()));
    assert_eq!(get(&Media::paper(300.0, 600.0), "top"), "1px");
    assert_eq!(get(&Media::paper(300.0, 600.0), "left"), "3px");
    media.set("prefers-color-scheme", "dark").unwrap();
    media.scale = 5.0;
    assert_eq!((get(&media, "top"), get(&media, "color")), ("2px".into(), "rgb(0, 0, 255)".into()));
    assert_eq!(get(&media, "border-top-width"), "1.4px");
    assert!(media.set("prefers-color-scheme", "pink").is_err() && media.set("width", "3px").is_err());
    assert!(media.matches("(prefers-color-scheme: dark) and (resolution: 5dppx)") && !media.matches("print, nonsense"));
}

#[test]
fn links_in_text() {
    let (doc, styles) = page(
        ".up {text-transform: capitalize} .no {display: none} .in {visibility: hidden} pre {color: green}",
        "<!doctype html><title>Not this</title><body>
         <p>One  <b>bold <i>and</i> </b> <a href='a b'> two <b>words</b> </a> , end </p>
         <a>no link</a><a href=c class=no>gone</a><a href=d></a><span class=in>unseen <u style='visibility: visible'>seen</u></span>
         <pre>x  y
z
</pre><p class=up>it's o'clock<br>  after</p><table><tr><td>1<td><a href=e>2</a><tr><td>3</table>",
    );
    let rich = styles.rich_text(doc.node(doc.root()).unwrap());
    let text = rich.text.text();
    assert_eq!(text, "One bold and two words , end\n\nno linkseen\nx  y\nz\n\nIt's O'clock\nAfter\n\n1\t2\n3");
    let links: Vec<_> = rich.links.iter().map(|l| l.href.as_str()).collect();
    assert_eq!(links, ["a b", "d", "e"]);
    let tagged: Vec<_> = rich.text.tagged_spans().into_iter().map(|s| (s.tag, &text[s.range])).collect();
    assert_eq!(tagged, [(1, "two words "), (3, "2")]);
    assert_eq!(rich.link(3).unwrap().href, "e");
    assert!(rich.link(0).is_none() && rich.link(4).is_none());
    // The spans nest as the text engine wants them, and the styles are the elements'.
    let mut again = brightkiln::text::RichText::new(text, rich.text.root().clone());
    rich.text.spans().iter().for_each(|s| again.push_tagged_span(s.range.clone(), s.style.clone(), s.tag).unwrap());
    assert_eq!(again, rich.text);
    let runs = rich.text.style_runs();
    let at = |word: &str| runs.iter().find(|r| r.range.contains(&text.find(word).unwrap())).unwrap().style.clone();
    assert_eq!((at("bold").font_weight, at("end").font_weight), (700.0, 400.0));
    assert_eq!(at("z").color, [0.0, 128.0 / 255.0, 0.0, 1.0]);
    // One link alone, and nothing.
    let a = doc.query("a").unwrap().unwrap();
    assert_eq!(styles.rich_text(a).text.tagged_spans().len(), 1);
    assert_eq!(styles.rich_text(a.items().next().unwrap()), RichPage::default());
}

#[test]
fn hostile_sheets_take_no_time() {
    let start = std::time::Instant::now();
    let lines = |n: usize, f: &dyn Fn(usize) -> String| (0..n).map(f).collect::<String>();
    // Values that double, a long chain, one large circle.
    let doubles = lines(200, &|i| format!("--a{}: var(--a{i}) var(--a{i});", i + 1));
    assert_eq!(value(&format!("#x {{--a0: 1px 2px; {doubles} margin: var(--a200)}}"), "<p id=x>", "margin-top"), "0px");
    let chain = lines(20_000, &|i| format!("--a{i}: var(--a{});", i + 1));
    assert_eq!(value(&format!("#x {{{chain} --a20000: 3px; top: var(--a0)}}"), "<p id=x>", "top"), "3px");
    let circle = lines(20_000, &|i| format!("--a{i}: var(--a{}) var(--a0);", (i + 1) % 20_000));
    assert_eq!(value(&format!("#x {{{circle} --b: var(--a7, 9px); top: var(--b)}}"), "<p id=x>", "top"), "9px");
    // Large values in many elements and many properties.
    let large = "a ".repeat(90_000);
    let copies = lines(500, &|i| format!("--c{i}: x var(--big);"));
    let page = format!("<body style='--big: {large}'>{}", "<p style='font-family: var(--big)'>".repeat(500));
    assert_eq!(value(&format!("#x {{{copies}}}"), &format!("{page}<p id=x>"), "top"), "auto");
    // Depth, of rules and of the page.
    let deep = format!("{}top: 1px{}", "& {".repeat(200), "}".repeat(200));
    value(&format!("#x {{{deep}}}"), "<p id=x>", "top");
    let html = format!("{}<b id=x>", "<div>".repeat(4000));
    assert_eq!(value("div {font-size: 1.001em} b {width: 1em}", &html, "top"), "auto");
    // Sheets that ask for themselves and for ever more.
    let mut cascade = Cascade::new(Media::default());
    let mut asked = 0;
    let options = SheetOptions { address: "0", ..Default::default() };
    cascade.add_with(StyleSheet::parse("@import '0'; @import '1'; @import 'x1';").unwrap(), &options, &mut |a| {
        asked += 1;
        let n: usize = a.trim_start_matches('x').parse().unwrap();
        StyleSheet::parse(&format!("@import '{}'; @import 'x{}'; p {{top: {n}px}}", n + 1, n + 1)).ok()
    });
    assert!(asked <= 1000, "{asked}");
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

/// A rule is only asked about the elements that its names, classes and attributes leave. What it matches must be what the selector
/// finds alone.
#[test]
fn rules_match_what_their_selectors_find() {
    let html = "<!DOCTYPE html><div class='A b' id=One><p class=a>x<b HREF=1>y</b><p dir=rtl><a href=1>l</a><a>n</a></div>\
        <template class=a><p class=a>t</p></template><h1>1</h1><section class='b c'><h3 hidden>2</h3>\
        <ul><li class=a><ul><li>i</ul><li></ul></section><svg viewBox='0 0 1 1'><a xlink:href=1 class=a><g/></a><foreignObject><p>f\
        </svg><a:b class=c>odd</a:b><map><area href=2></map>";
    let quirks = &html[15..];
    let xml = "<r xmlns:q='urn:q' xmlns:h='http://www.w3.org/1999/xhtml'><q:p class='a' q:one='1'><b id='One'/></q:p>\
        <h:h1 class='b'>t</h:h1><h:a href='1'><P one='2'/></h:a><p class='A'><q:b/></p></r>";
    let last = [
        "p",
        "P",
        "b",
        "a",
        "li",
        "h1",
        "a\\:b",
        ".a",
        ".A",
        "#One",
        "#one",
        "[href]",
        "[HREF]",
        "[class~=b]",
        "[*|one]",
        "[*|href]",
        ":link",
        ":any-link",
        ":heading",
        ":heading(3)",
        ":is(p, .b)",
        ":is(:is(li, .a), [hidden])",
        ":where(h1, :root)",
        ":is(section > h3, a)",
        ":not(p)",
        ":not(.a)",
        "*",
        "p.a",
        "b[href]",
        ":is()",
        ":hover",
        "p:hover",
        "[viewbox]",
        ":is(p, :first-child)",
        ":nth-child(1 of .a)",
        ":has(a)",
        "p::before",
        "foreignObject",
    ];
    let before = [
        "",
        "div ",
        "div > ",
        "body > ",
        ".b ",
        "ul li ",
        "ul > li > ",
        "ul ul > ",
        "p + ",
        "p ~ ",
        ".b > ul ",
        ":root > ",
        "svg ",
    ];
    let xml = Document::parse_xml(xml).unwrap();
    for doc in [Document::parse_html(html).unwrap(), Document::parse_html(quirks).unwrap(), xml] {
        let mut lists: Vec<String> = before.iter().flat_map(|b| last.iter().map(move |l| format!("{b}{l}"))).collect();
        lists.extend(
            (0..200)
                .map(|i| format!("{}, {}", lists[i * 37 % lists.len()], lists[i * 101 % lists.len()]))
                .collect::<Vec<_>>(),
        );
        for list in lists {
            let Ok(selector) = Selector::parse(&list) else { continue };
            // The first rule has the selector alone, the second as `&`.
            let mut cascade = Cascade::bare(Media::default());
            cascade.add(
                StyleSheet::parse(&format!("{list} {{ width: 7px; & {{ height: 8px }} }} {list} {{ z-index: 9 }}"))
                    .unwrap(),
            );
            let styles = cascade.styles(&doc);
            let found: Vec<_> = doc.query_all("*").unwrap().into_iter().filter(|n| styles.get(*n).is_some()).collect();
            assert!(found.len() > 5);
            for n in found {
                let style = styles.get(n).unwrap();
                let has = ["width", "height", "z-index"].map(|p| style.get(p).unwrap()) == ["7px", "8px", "9"];
                let none = ["width", "height", "z-index"].map(|p| style.get(p).unwrap()) == ["auto"; 3];
                assert!(has != none && has == selector.matches(n), "{list} on {:?}", n.name());
            }
        }
    }
}

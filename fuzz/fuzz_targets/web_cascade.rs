#![no_main]
//! The cascade: any sheet on any page, on a screen or on paper. Each element has a style, and its values as a `style` attribute give
//! the same values again.
use brightkiln::data::Document;
use brightkiln::web::css::{Cascade, ComputedStyle, Media, Origin, SheetOptions, StyleSheet};
use libfuzzer_sys::fuzz_target;

const PAGE: &str = "<!doctype html><body><div id=a class='x y'><p class=x style='--a: 1px; color: red'>One <b>two</b><a href=q>three</a></p>
<ul dir=rtl><li id=b>x<li class=y align=center></ul></div><table border=1 bgcolor=#eee><tr><td width=5%>1<th>2</table><font size=7>x</font>";

fuzz_target!(|data: &[u8]| {
    let [how, text @ ..] = data else { return };
    let text = String::from_utf8_lossy(text);
    // (a page may come after the sheet)
    let (css, html) = text.split_once('\0').unwrap_or((&text, PAGE));
    let mut media = if how & 1 != 0 { Media::paper(300.0, 200.0) } else { Media::screen(800.0, 600.0) };
    media.scale = if how & 2 != 0 { 1.5 } else { 1.0 };
    if how & 4 != 0 {
        media.set("prefers-color-scheme", "dark").unwrap();
    }
    let (Ok(sheet), Ok(doc)) = (StyleSheet::parse(css), Document::parse_html(html)) else { return };
    let mut cascade = if how & 8 != 0 { Cascade::bare(media.clone()) } else { Cascade::new(media.clone()) };
    let origin = if how & 16 != 0 { Origin::User } else { Origin::Author };
    let mut calls = 0;
    cascade.add_with(sheet.clone(), &SheetOptions { origin, address: "a/b.css", ..Default::default() }, &mut |_| {
        calls += 1;
        (calls < 5).then(|| sheet.clone())
    });
    cascade.add_page(&doc, "", &mut |_| None);
    let styles = cascade.styles(&doc);
    let rich = styles.rich_text(doc.node(doc.root()).unwrap());
    for s in rich.text.spans() {
        assert!(!s.range.is_empty() && rich.text.text().get(s.range.clone()).is_some());
        assert!(s.tag == 0 || rich.link(s.tag).is_some());
    }
    for e in doc.query_all("*").unwrap().into_iter().take(20) {
        let Some(style) = styles.get(e) else { continue };
        let all: Vec<(&str, String)> = ComputedStyle::properties().map(|p| (p, style.get(p).unwrap())).collect();
        styles.declarations(e, "margin");
        let own: String = all.iter().map(|(p, v)| format!("{p}: {v};")).collect();
        let mut page = Document::parse_html("<!doctype html><p>").unwrap();
        let p = page.query("p").unwrap().unwrap().id();
        page.set_attr(p, "style", &own).unwrap();
        let again = Cascade::bare(media.clone()).styles(&page);
        let again = again.get(page.node(p).unwrap()).unwrap();
        // (in another box, `inline` can be `inline-block`, and `min-width: auto` nothing)
        for (p, v) in all.iter().filter(|(p, _)| !matches!(*p, "display" | "min-width" | "min-height")) {
            assert_eq!(again.get(p).as_ref(), Some(v), "{p} of <{}>", e.name().unwrap_or(""));
        }
    }
});

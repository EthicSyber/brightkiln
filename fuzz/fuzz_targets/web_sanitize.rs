#![no_main]
//! The sanitizer: any text comes out clean, with narrow and wide settings (the first byte) and in any place (the second). What
//! comes out is read as a browser reads it, alone and in a page, with scripts on and off: there is nothing in it that is not on the
//! list, and to clean it again changes nothing.
use brightkiln::data::{Document, HtmlNamespace, HtmlOptions, Kind, ReadOptions};
use brightkiln::web::sanitize::Sanitizer;
use libfuzzer_sys::fuzz_target;

const PLACES: [&str; 10] =
    ["div", "td", "table", "select", "svg svg", "math math", "template", "p", "svg foreignObject", "math annotation-xml"];
const MORE: [&str; 40] = [
    "img", "form", "input", "button", "select", "option", "optgroup", "textarea", "template", "title", "audio", "video", "source",
    "picture", "details", "summary", "label", "font", "center", "nobr", "marquee", "area", "map", "x-y", "frameset-x", "svg image",
    "svg animate", "svg set", "svg filter", "svg feImage", "svg switch", "svg a", "svg img", "math annotation-xml", "math mglyph",
    "math malignmark", "math annotation", "math maction", "math img", "dialog",
];

fn check(s: &Sanitizer, html: &str, place: Option<&str>, more: &[&str]) {
    for scripting in [false, true] {
        let opts = ReadOptions { html: HtmlOptions { scripting, ..Default::default() }, ..Default::default() };
        let doc = match place {
            Some(place) => Document::read_html_fragment(html, place, &opts),
            None => Document::read_html(html.as_bytes(), &opts),
        };
        let Ok(doc) = doc else { return };
        let mut work: Vec<_> = doc.node(doc.root()).unwrap().items().collect();
        while let Some(n) = work.pop() {
            work.extend(n.items());
            if n.kind() != Kind::Element {
                continue;
            }
            let space = match n.html_namespace() {
                Some(HtmlNamespace::Svg) => "svg ",
                Some(HtmlNamespace::MathMl) => "math ",
                _ => "",
            };
            let name = format!("{space}{}", n.name().unwrap());
            assert!(s.allows(&name) || more.contains(&&*name), "<{name}> in {html}");
            for (k, v) in n.attrs() {
                assert!(!k.to_ascii_lowercase().starts_with("on"), "{k} in {html}");
                let v: String = v.chars().filter(|c| *c > ' ').collect();
                if ["href", "xlink:href", "src", "action", "formaction"].contains(&k) {
                    assert!(!v.to_ascii_lowercase().starts_with("javascript:"), "{k}={v} in {html}");
                }
                assert!(k != "style" || !v.to_ascii_lowercase().contains("url("), "{v} in {html}");
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let [how, place, text @ ..] = data else { return };
    let text = String::from_utf8_lossy(text);
    let place = PLACES[usize::from(*place) % PLACES.len()];
    let mut s = Sanitizer::new().keep_text(how & 1 != 0).comments(how & 2 != 0).data_attributes(how & 4 != 0);
    if how & 8 != 0 {
        s = s.allow_attributes(&["id", "class", "name", "src", "href", "xlink:href", "action", "formaction", "srcset", "values"]);
        s = s.allow_attributes(&["attributeName", "encoding", "type", "value"]).allow_styles(&["color", "background", "--x"]);
        for e in MORE {
            s = s.allow_element(e, &[]);
        }
    }
    if how & 16 != 0 {
        s = s.unwrap_element("table").unwrap_element("svg foreignObject").unwrap_element("math mi").unwrap_element("a");
    }
    if how & 32 != 0 {
        s = s.link_rel("nofollow").relative_addresses(false);
    }
    s.check().unwrap();
    let Ok(clean) = s.clean_in(&text, place) else { return };
    check(&s, &clean, Some(place), &[]);
    // (written longer than it came, it can pass a limit)
    if let Ok(again) = s.clean_in(&clean, place) {
        assert_eq!(again, clean, "in {place}");
    }
    if place == "div" {
        let page = format!("<!DOCTYPE html><div>{clean}</div><hr>");
        check(&s, &page, None, &["html", "head", "body", "div", "hr"]);
    }
});

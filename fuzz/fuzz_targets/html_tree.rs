#![no_main]
//! HTML trees: bad markup never fails, only limits do; every page has its `<html>`, `<head>` and body; the tree is sound (no
//! text beside text, no empty text, every place in the page); it comes back whole from the binary form, and from XML unless
//! that refuses it; and writing it as HTML and replacing a part of it work. The first byte picks the options, the second an
//! element to replace the contents of.
use brightkiln::data::{Document, HtmlOptions, Kind, Limits, Node, ReadOptions, WriteOptions};
use brightkiln::web::encoding::Encoding;
use libfuzzer_sys::fuzz_target;

/// Every node with its depth, in document order.
fn all(doc: &Document) -> Vec<Node<'_>> {
    let (mut out, mut stack) = (Vec::new(), vec![doc.node(doc.root()).unwrap()]);
    while let Some(n) = stack.pop() {
        out.push(n);
        let from = stack.len();
        stack.extend(n.items());
        stack[from..].reverse();
    }
    out
}

fn check(doc: &Document, length: u64) {
    for n in all(doc) {
        assert!(n.pos().offset <= length, "{:?}", n.pos());
        let mut before = None;
        for child in n.items() {
            assert_eq!(child.parent().map(|p| p.id()), Some(n.id()));
            assert!(child.kind() != Kind::String || (before != Some(Kind::String) && child.text() != Some("")));
            before = Some(child.kind());
        }
        assert_eq!(n.kind() == Kind::Element, n.html_namespace().is_some());
    }
}

fuzz_target!(|input: &[u8]| {
    let &[first, second, ref data @ ..] = input else { return };
    let html = HtmlOptions {
        encoding: (first & 1 == 0).then_some(Encoding::Utf8),
        scripting: first & 2 != 0,
        max_errors: usize::from(first & 4),
        ..HtmlOptions::default()
    };
    let limits = match first >> 6 {
        0 => Limits { max_nodes: 200, ..Limits::default() },
        1 => Limits::none(),
        _ => Limits::default(),
    };
    let opts = ReadOptions { html, limits, ..ReadOptions::default() };
    let (mut doc, _) = match Document::read_html_report(data, &opts) {
        Ok(read) => read,
        Err(e) => {
            assert!(limits != Limits::none() && e.message.contains("limit"), "{e}");
            return;
        }
    };
    check(&doc, data.len() as u64 * 3); // a byte is at most three in UTF-8
    let top: Vec<Node> = doc.node(doc.root()).unwrap().items().filter(|n| n.kind() == Kind::Element).collect();
    assert!(top.len() == 1 && top[0].name() == Some("html"));
    let parts = top[0].items().filter(|n| n.kind() == Kind::Element);
    let parts: Vec<_> = parts.filter_map(|n| n.name()).collect();
    assert_eq!(parts[0], "head");
    assert!(parts[1..].iter().any(|n| *n == "body" || *n == "frameset"), "{parts:?}");

    let free = ReadOptions { limits: Limits::none(), ..opts };
    let write = WriteOptions { html_scripting: html.scripting, ..WriteOptions::default() };
    let bytes = doc.to_binary(doc.root(), &write).unwrap();
    let again = Document::read_binary(&bytes, &free).unwrap();
    assert!(again.same(again.root(), &doc, doc.root()));
    if let Ok(xml) = doc.to_xml(doc.root(), &write) {
        let again = Document::read_xml(xml.as_bytes(), &free).unwrap();
        let names = |doc: &Document| -> Vec<_> {
            // (`<fb:like>` is a plain name in HTML; in XML it is in the namespace a page may have declared for `fb`)
            let elements = all(doc).into_iter().filter(|n| n.kind() == Kind::Element && !n.name().unwrap().contains(':'));
            elements.map(|n| (n.name().unwrap().to_string(), doc.namespace(n.id()).map(str::to_string))).collect()
        };
        assert_eq!(names(&again), names(&doc));
    }
    let page = doc.to_html(doc.root(), &write).unwrap();
    let again = Document::read_html(page.as_bytes(), &ReadOptions {
        html: HtmlOptions { encoding: Some(Encoding::Utf8), ..html },
        ..free
    })
    .unwrap();
    assert_eq!(again.html_quirks(), doc.html_quirks());

    let elements: Vec<_> = all(&doc).into_iter().filter(|n| n.kind() == Kind::Element).map(|n| n.id()).collect();
    let at = elements[usize::from(second) % elements.len()];
    let part = String::from_utf8_lossy(data);
    if doc.set_inner_html(at, &part, &opts).is_ok() {
        check(&doc, u64::MAX);
        doc.inner_html(at).unwrap();
    }
});

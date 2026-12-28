#![no_main]
//! Selectors: one that is read is written as one that finds the same, and asking about each element, looking upwards and
//! searching all agree. The input is a byte of options, a selector up to a line's end, and a page.
use brightkiln::data::{Document, Node, NodeId};
use brightkiln::web::css::{Matcher, Selector};
use libfuzzer_sys::fuzz_target;

fn ids(found: Vec<Node>) -> Vec<NodeId> {
    found.into_iter().map(|n| n.id()).collect()
}

fuzz_target!(|input: &[u8]| {
    let &[first, ref data @ ..] = input else { return };
    let text = String::from_utf8_lossy(data);
    let (selector, page) = text.split_once('\n').unwrap_or((&text, "<p class=a><b id=b>x</b><i></i><p lang=en>"));
    let Ok(selector) = Selector::parse(selector) else { return };
    let written = selector.to_string();
    let again = Selector::parse(&written).unwrap_or_else(|e| panic!("{written:?}: {e}"));
    assert_eq!(again.to_string(), written);
    assert_eq!(again.specificities(), selector.specificities(), "{written:?}");

    let doc = if first & 1 == 0 { Document::parse_html(page) } else { Document::parse_xml(page) };
    let Ok(doc) = doc else { return };
    let all = doc.query_all("*").unwrap();
    let mut matcher = Matcher::new(&selector, &doc);
    // From the top, and from one element
    let some = all.get(usize::from(first >> 1) % all.len().max(1)).map(|n| n.id());
    for from in std::iter::once(doc.root()).chain(some) {
        let from = doc.node(from).unwrap();
        let found = ids(selector.query_all(from));
        assert_eq!(ids(again.query_all(from)), found, "{written:?}");
        assert_eq!(ids(matcher.query_all(from)), found, "{written:?}");
        assert_eq!(selector.query(from).map(|n| n.id()), found.first().copied(), "{written:?}");
    }
    for (i, n) in all.iter().enumerate() {
        let is = matcher.matches(*n);
        let near = matcher.closest(*n).map(|n| n.id());
        assert!(!is || near == Some(n.id()), "{written:?}");
        if i < 20 {
            assert_eq!(selector.matches(*n), is, "{written:?}");
            assert_eq!(selector.closest(*n).map(|n| n.id()), near, "{written:?}");
        }
    }
});

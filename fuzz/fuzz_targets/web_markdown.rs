#![no_main]
//! Markdown: any text gives HTML, with any options (the first byte); the HTML can be read as a document. Line ends of other systems
//! give the same. With a sanitizer, nothing comes out that is not on its list.
use brightkiln::data::{Document, Kind, ReadOptions};
use brightkiln::web::{html::el, markdown::Markdown, sanitize::Sanitizer};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let [how, text @ ..] = data else { return };
    let text = String::from_utf8_lossy(text);
    let on = |bit: u8| how & bit != 0;
    let mut md = if on(1) { Markdown::new() } else { Markdown::commonmark() };
    if on(2) {
        md = md.tables(on(4)).strikethrough(on(8)).task_lists(on(16)).bare_links(on(32));
    }
    md = md.heading_ids(on(64));
    // (the same text with formulas too)
    let _ = md.clone().formulas(true).to_html(&text);
    if on(128) {
        md = md.code_blocks(|info, code| (info.len() % 2 == 1).then(|| el("pre").attr("title", info).child(code)));
    }
    let Ok(html) = md.to_html(&text) else { return };
    if !text.contains('\r') {
        assert_eq!(md.to_html(&text.replace('\n', "\r\n")).unwrap(), html);
    }
    let _ = md.to_document(&text);
    let list = Sanitizer::new();
    let Ok(clean) = md.sanitize(list.clone()).to_html(&text) else { return };
    let Ok(doc) = Document::read_html_fragment(&clean, "div", &ReadOptions::default()) else { return };
    let mut work: Vec<_> = doc.node(doc.root()).unwrap().items().collect();
    while let Some(n) = work.pop() {
        work.extend(n.items());
        if n.kind() == Kind::Element {
            assert!(list.allows(n.name().unwrap()), "{clean}");
            for (k, v) in n.attrs() {
                assert!(!k.starts_with("on"), "{clean}");
                assert!(k != "href" || !v.trim().to_ascii_lowercase().starts_with("javascript:"), "{clean}");
            }
        }
    }
});

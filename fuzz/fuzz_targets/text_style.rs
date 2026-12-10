#![no_main]
//! Styles as CSS text (0.35, 6a): `Style::from_css` on fuzzed text fails cleanly or gives a style whose CSS reads
//! back as itself; rich text edited at fuzzed ranges keeps its spans nested inside the text.
use brightkiln::text::{RichText, Style};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&k, rest)) = data.split_first() else { return };
    let text = String::from_utf8_lossy(rest);
    if let Ok(s) = Style::from_css(&text) {
        let css = s.to_css();
        let back = Style::from_css(&css).expect("a style's CSS reads back");
        assert!(back == s, "{css}");
        assert!(s.is_valid());
        assert_eq!(back.to_css(), css);
    }
    // rich text: spans pushed and the text edited by the bytes
    let mut t = RichText::plain(&text);
    let b = rest;
    for p in b.as_chunks::<3>().0.iter().take(64) {
        let n = t.text().len();
        let (x, y) = (p[0] as usize * n / 255, p[1] as usize * n / 255);
        let r = x.min(y)..x.max(y);
        if p[2] & 1 == 0 || k & 1 == 0 {
            let _ = t.push_span(r, Style::new());
        } else {
            let ins = ["", "é", "ab", "\n"][(p[2] >> 1) as usize % 4];
            let before = t.clone();
            if t.replace_range(r, ins).is_err() {
                assert!(t == before);
            }
        }
        let mut again = RichText::plain(t.text());
        for s in t.spans() {
            assert!(s.range.end <= t.text().len() && t.text().is_char_boundary(s.range.start));
            again.push_span(s.range.clone(), s.style.clone()).expect("spans nest");
        }
    }
});

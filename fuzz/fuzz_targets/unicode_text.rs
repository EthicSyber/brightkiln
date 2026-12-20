#![no_main]
//! brightkiln's Unicode segmentation on any text (bytes read as lossy UTF-8): grapheme clusters join back into the
//! text, boundaries rise and fall on char boundaries, `next`/`prev`/`is_grapheme_boundary` agree with the
//! iterator, and every cluster is 0 to 2 cells wide; line breaks rise, fall on char boundaries, end at the end of
//! the text, and are mandatory after every line separator; word segments join back into the text, and
//! `next`/`prev`/`is_word_boundary` agree with them; NFC and NFD of its start are what a plain reading of UAX #15
//! gives, and neither changes a second time; every character's script names itself back.
use brightkiln::unicode::{
    cluster_width, grapheme_indices, is_grapheme_boundary, line_breaks, next_grapheme_boundary, prev_grapheme_boundary,
    str_width, AmbiguousWidth, BreakKind,
};
use brightkiln::unicode::{combining_class, is_nfc, is_nfd, nfc, nfd};
use brightkiln::unicode::{
    is_word_boundary, is_word_like, next_word_boundary, prev_word_boundary, script, word_segment_indices, Script,
};
use libfuzzer_sys::fuzz_target;

/// NFD or NFC a character at a time, marks moved and pairs tried one by one.
fn plain_form(s: &str, compose: bool) -> String {
    let mut v: Vec<char> = Vec::new();
    for c in s.chars().flat_map(|c| nfd(&c.to_string()).chars().collect::<Vec<_>>()) {
        let mut at = v.len();
        while combining_class(c) != 0 && at > 0 && combining_class(v[at - 1]) > combining_class(c) {
            at -= 1;
        }
        v.insert(at, c);
    }
    let mut i = 1;
    while compose && i < v.len() {
        let class = combining_class(v[i]);
        let whole = (0..i).rev().find(|&j| combining_class(v[j]) == 0).and_then(|j| {
            let blocked = v[j + 1..i].iter().any(|&c| combining_class(c) >= class);
            let one: Vec<char> = nfc(&format!("{}{}", v[j], v[i])).chars().collect();
            (!blocked && one.len() == 1).then(|| (j, one[0]))
        });
        match whole {
            Some((j, c)) => {
                v[j] = c;
                v.remove(i);
            }
            None => i += 1,
        }
    }
    v.into_iter().collect()
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(&data[..data.len().min(4096)]);
    let s: &str = &text;
    let mut bounds = Vec::new();
    let mut joined = String::new();
    let mut width = 0usize;
    for (i, g) in grapheme_indices(s) {
        assert!(!g.is_empty() && s.is_char_boundary(i));
        assert!(bounds.last().is_none_or(|&b| b < i));
        bounds.push(i);
        joined.push_str(g);
        let w = cluster_width(g, AmbiguousWidth::Narrow);
        assert!(w <= 2 && cluster_width(g, AmbiguousWidth::Wide) <= 2);
        width += usize::from(w);
    }
    bounds.push(s.len());
    assert_eq!(joined, s);
    assert_eq!(str_width(s, AmbiguousWidth::Narrow), width);
    let mut last = 0;
    let mut count = 0;
    for b in line_breaks(s) {
        assert!(b.offset > last && s.is_char_boundary(b.offset));
        let before = s[..b.offset].chars().next_back();
        let hard = matches!(before, Some('\n' | '\u{B}' | '\u{C}' | '\u{85}' | '\u{2028}' | '\u{2029}'))
            || (before == Some('\r') && !s[b.offset..].starts_with('\n'));
        assert!(!hard || b.kind == BreakKind::Mandatory);
        last = b.offset;
        count += 1;
    }
    assert_eq!(last, s.len());
    assert_eq!(count == 0, s.is_empty());
    // Every offset (char boundaries and the bytes inside sequences) of the first 512 bytes.
    for i in 0..=s.len().min(512) {
        assert_eq!(is_grapheme_boundary(s, i), bounds.binary_search(&i).is_ok());
        let next = bounds.iter().copied().find(|&b| b > i).unwrap_or(s.len());
        assert_eq!(next_grapheme_boundary(s, i), next);
        let prev = bounds.iter().copied().rev().find(|&b| b < i).unwrap_or(0);
        assert_eq!(prev_grapheme_boundary(s, i), prev);
    }
    let start = &s[..s.floor_char_boundary(256)];
    let (c, d) = (nfc(start), nfd(start));
    assert_eq!(c, plain_form(start, true));
    assert_eq!(d, plain_form(start, false));
    assert!(nfc(&d) == c && nfd(&c) == d && nfc(&c) == c && nfd(&d) == d);
    assert_eq!((is_nfc(s), is_nfd(s)), (nfc(s) == s, nfd(s) == s));
    let mut words = Vec::new();
    let mut joined = String::new();
    for (i, w) in word_segment_indices(s) {
        assert!(!w.is_empty() && s.is_char_boundary(i));
        assert!(words.last().is_none_or(|&b| b < i));
        words.push(i);
        joined.push_str(w);
        let _ = is_word_like(w);
    }
    words.push(s.len());
    assert_eq!(joined, s);
    for i in 0..=s.len().min(512) {
        assert_eq!(is_word_boundary(s, i), words.binary_search(&i).is_ok());
        let next = words.iter().copied().find(|&b| b > i).unwrap_or(s.len());
        assert_eq!(next_word_boundary(s, i), next);
        let prev = words.iter().copied().rev().find(|&b| b < i).unwrap_or(0);
        assert_eq!(prev_word_boundary(s, i), prev);
    }
    for c in s.chars().take(256) {
        let sc = script(c);
        assert_eq!(Script::from_code(sc.code()), Some(sc));
        assert!(sc.opentype_tags().len() <= 2 && sc.opentype_tags().is_empty() != sc.is_explicit());
    }
});

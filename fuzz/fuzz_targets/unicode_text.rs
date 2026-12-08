#![no_main]
//! brightkiln's Unicode segmentation on any text (bytes read as lossy UTF-8): grapheme clusters join back into the
//! text, boundaries rise and fall on char boundaries, `next`/`prev`/`is_grapheme_boundary` agree with the
//! iterator, and every cluster is 0 to 2 cells wide; line breaks rise, fall on char boundaries, end at the end of
//! the text, and are mandatory after every line separator; word segments join back into the text, and
//! `next`/`prev`/`is_word_boundary` agree with them; every character's script names itself back.
use brightkiln::unicode::{
    cluster_width, grapheme_indices, is_grapheme_boundary, line_breaks, next_grapheme_boundary, prev_grapheme_boundary,
    str_width, AmbiguousWidth, BreakKind,
};
use brightkiln::unicode::{
    is_word_boundary, is_word_like, next_word_boundary, prev_word_boundary, script, word_segment_indices, Script,
};
use libfuzzer_sys::fuzz_target;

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

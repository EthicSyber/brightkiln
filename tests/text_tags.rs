//! Span tags (0.36 2b1): carried by rich text edits, ignored by layout, reported by hit testing.

use brightkiln::text::{Affinity, FontSet, LayoutOptions, RichText, Style};

fn text(s: &str) -> RichText {
    RichText::new(s, Style::new().size_px(10.0))
}

#[test]
fn tags_ride_along_with_edits() {
    let mut t = text("one two three");
    t.push_tagged_span(4..7, Style::new(), 9).unwrap();
    t.push_span(0..3, Style::new()).unwrap();
    assert_eq!(t.spans().iter().map(|s| s.tag).collect::<Vec<_>>(), [9, 0]);
    t.replace_range(0..0, "xx ").unwrap();
    assert_eq!(t.tagged_span_at(7).map(|s| (s.tag, s.range)), Some((9, 7..10)));
    t.replace_range(10..10, "s").unwrap(); // typed at the link's end joins it, as with any span
    assert_eq!(t.tagged_span_at(10).map(|s| s.range), Some(7..11));
    t.replace_range(7..11, "").unwrap(); // the link's text deleted: the span goes
    assert!(t.tagged_spans().is_empty());
    assert!(t.push_tagged_span(1..20, Style::new(), 1).is_err(), "checked as any span");
}

#[test]
fn the_innermost_tagged_span_wins() {
    let mut t = text("outer inner outer");
    t.push_tagged_span(0..17, Style::new(), 1).unwrap();
    t.push_span(6..11, Style::new()).unwrap(); // untagged: no say
    assert_eq!(t.tagged_span_at(8).map(|s| s.tag), Some(1));
    t.push_tagged_span(6..11, Style::new(), 2).unwrap();
    t.push_tagged_span(6..11, Style::new(), 3).unwrap(); // the same range, pushed later: inside it
    assert_eq!(t.tagged_span_at(8).map(|s| (s.tag, s.range)), Some((3, 6..11)));
    assert_eq!(t.tagged_span_at(2).map(|s| (s.tag, s.range)), Some((1, 0..17)));
    assert_eq!(t.tagged_span_at(17), None, "the end is outside");
    t.push_tagged_span(3..3, Style::new(), 4).unwrap();
    assert_eq!(t.tagged_spans().len(), 3, "empty spans tag nothing");
}

#[test]
fn layout_ignores_tags() {
    let set = FontSet::new();
    let mut plain = text("a link in a line that wraps somewhere");
    plain.push_span(2..6, Style::new().size_px(14.0)).unwrap();
    let mut tagged = text("a link in a line that wraps somewhere");
    tagged.push_tagged_span(2..6, Style::new().size_px(14.0), 77).unwrap();
    tagged.push_tagged_span(12..27, Style::new(), 78).unwrap();
    let opts = LayoutOptions::new().width(60.0);
    let (a, b) = (set.layout(&plain, &opts), set.layout(&tagged, &opts));
    assert_eq!(a.glyphs(), b.glyphs());
    assert_eq!(a.lines(), b.lines());
    assert_eq!(b.tagged_spans().iter().map(|s| s.tag).collect::<Vec<_>>(), [77, 78]);
    assert!(a.tagged_spans().is_empty());
}

#[test]
fn span_at_is_inside_a_cluster_box_only() {
    let set = FontSet::new();
    // bk_sans at 10 px: 'a' 5.75, 'b' 5.8, ' ' 2.6; lines 11.5 apart.
    let mut t = text("ab ab\nab");
    t.push_tagged_span(0..2, Style::new(), 1).unwrap();
    t.push_tagged_span(3..8, Style::new(), 2).unwrap(); // over the line break, onto the next line
    let l = set.layout(&t, &LayoutOptions::new());
    let tag = |x: f32, y: f32| l.span_at(x, y).map(|s| s.tag);
    assert_eq!(tag(0.0, 5.0), Some(1), "the first cluster's left edge is in");
    assert_eq!(tag(11.5, 5.0), Some(1));
    assert_eq!(tag(11.6, 5.0), None, "the space between is untagged");
    assert_eq!(tag(15.0, 5.0), Some(2));
    assert_eq!(tag(25.6, 5.0), Some(2)); // "ab " is 14.15 wide, "ab" 11.55 more
    assert_eq!(tag(26.0, 5.0), None, "past the line's last cluster: the line break, then nothing");
    assert_eq!(tag(80.0, 5.0), None);
    assert_eq!(tag(2.0, 12.0), Some(2), "the second line");
    assert_eq!(tag(2.0, -0.1), None, "above the first line");
    assert_eq!(tag(2.0, 23.0), None, "below the last line");
    assert_eq!(tag(f32::NAN, 5.0), None);
    assert_eq!(l.span_at(2.0, 12.0).map(|s| s.range), Some(3..8), "the whole span");
    // Hit testing agrees with the carets: a point just inside each cluster finds the span holding it.
    for (i, _) in t.text().char_indices().filter(|&(_, c)| c != '\n') {
        let c = l.caret(i, Affinity::Downstream);
        let want = t.tagged_span_at(i).map(|s| s.tag);
        assert_eq!(tag(c.x + 0.25, c.y + c.h / 2.0), want, "byte {i}");
    }
}

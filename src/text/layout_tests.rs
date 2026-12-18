//! Tests of lines, alignment, line boxes, decorations and hit testing (0.35). Widths are bk_sans's
//! advances (1000 units an em) at 10 px unless said: 'a' 5.75, 'b' 5.8, 'c' 5.4, 'd' 5.75, 'i' 2.34, 'm' 7.46,
//! 'x' 5.6, '0' 6.0, ' ' 2.6; ascent 9, descent 2.5, no line gap; underline −100 / 50, strikeout 285 / 50.

use super::*;
use crate::font::{Face, GlyphId};
use crate::surface::Surface;
use crate::Rect;
use std::sync::Arc;

const DEJAVU: &[u8] = include_bytes!("../../tests/assets/DejaVuSans.ttf");

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

macro_rules! assert_close {
    ($a:expr, $b:expr) => {{
        let (a, b): (f32, f32) = ($a, $b);
        assert!(close(a, b), "{} = {a}, expected {b}", stringify!($a));
    }};
}

fn rich(text: &str) -> RichText {
    RichText::new(text, Style::new().size_px(10.0))
}

fn lay(text: &str, options: LayoutOptions) -> Layout {
    FontSet::new().layout(&rich(text), &options)
}

fn ranges(l: &Layout) -> Vec<std::ops::Range<usize>> {
    l.lines().iter().map(|l| l.range.clone()).collect()
}

fn with_dejavu() -> FontSet {
    let mut set = FontSet::new();
    set.add_bytes(DEJAVU).expect("DejaVu Sans");
    assert!(set.push_fallback("DejaVu Sans"));
    set
}

/// bk_sans with a table's tag changed, so the reader does not find it.
fn without(tag: &[u8; 4]) -> Face {
    let mut d = Font::builtin_bytes().to_vec();
    let n = u16::from_be_bytes([d[4], d[5]]) as usize;
    let rec = (0..n).map(|i| 12 + i * 16).find(|&r| &d[r..r + 4] == tag).expect("table");
    d[rec + 3] = b'_';
    Face::new(d, 0).expect("face")
}

// ---- lines and wrapping ----

#[test]
fn no_width_breaks_only_at_mandatory_breaks() {
    let l = lay("ab cd\nx\r\ny", LayoutOptions::new());
    assert_eq!(ranges(&l), [0..6, 6..9, 9..10]);
    assert_eq!(l.lines().iter().map(|l| l.end).collect::<Vec<_>>(), [LineEnd::Break, LineEnd::Break, LineEnd::End]);
    assert_close!(l.lines()[0].width, 5.75 + 5.8 + 2.6 + 5.4 + 5.75);
    assert_close!(l.size().0, l.lines()[0].width);
    assert_close!(l.size().1, 3.0 * 11.5);
}

#[test]
fn text_ending_in_a_break_has_an_empty_last_line() {
    let l = lay("ab\n", LayoutOptions::new());
    assert_eq!(ranges(&l), [0..3, 3..3]);
    assert_eq!((l.lines()[1].top, l.lines()[1].height, l.lines()[1].end), (11.5, 11.5, LineEnd::End));
    let empty = lay("", LayoutOptions::new());
    assert_eq!(ranges(&empty), vec![0..0]);
    assert_eq!((empty.first_baseline(), empty.size()), (9.0, (0.0, 11.5)));
    assert_eq!(lay("\n\n", LayoutOptions::new()).lines().len(), 3);
}

#[test]
fn lines_wrap_at_opportunities_with_spaces_hanging() {
    let l = lay("ab cd ab", LayoutOptions::new().width(25.0));
    // "ab cd" is 25.3 wide: too wide, so each word gets a line.
    assert_eq!(ranges(&l), [0..3, 3..6, 6..8]);
    assert_eq!(l.lines()[0].end, LineEnd::Wrap);
    assert_close!(l.lines()[0].width, 11.55);
    assert_close!(l.lines()[0].hanging, 2.6);
    let wider = lay("ab cd ab", LayoutOptions::new().width(25.3));
    assert_eq!(ranges(&wider), [0..6, 6..8]);
    // Spaces hang however many there are.
    let spaces = lay("ab      cd", LayoutOptions::new().width(12.0));
    assert_eq!(ranges(&spaces), [0..8, 8..10]);
    assert_close!(spaces.lines()[0].hanging, 6.0 * 2.6);
}

#[test]
fn words_too_long_are_cut_by_grapheme_cluster() {
    let l = lay("abcd ab", LayoutOptions::new().width(12.0));
    // "ab" (11.55) fits, "abc" does not; then "cd " and "ab".
    assert_eq!(ranges(&l), [0..2, 2..5, 5..7]);
    assert!(l.lines().iter().take(2).all(|l| l.end == LineEnd::Wrap));
    // One cluster per line at least, and clusters stay whole.
    let narrow = lay("ae\u{301}b", LayoutOptions::new().width(0.0));
    assert_eq!(ranges(&narrow), [0..1, 1..4, 4..5]);
}

#[test]
fn white_space_before_a_mandatory_break_hangs_only_where_it_does_not_fit() {
    let fits = lay("ab  \ncd", LayoutOptions::new().width(20.0));
    assert_eq!(ranges(&fits), [0..5, 5..7]);
    assert_close!(fits.lines()[0].width, 11.55 + 5.2);
    assert_close!(fits.lines()[0].hanging, 0.0);
    let tight = lay("ab  \ncd", LayoutOptions::new().width(13.0));
    assert_close!(tight.lines()[0].width, 13.0);
    assert_close!(tight.lines()[0].hanging, 11.55 + 5.2 - 13.0);
    // At a wrap all of it hangs.
    let wrap = lay("ab  cd", LayoutOptions::new().width(20.0));
    assert_close!(wrap.lines()[0].width, 11.55);
}

#[test]
fn tabs_go_to_stops() {
    // Tab size 2: stops every 5.2 px; a stop nearer than 3 px (half of '0') is passed.
    let l = lay("a\tb", LayoutOptions::new().tab_size(2.0));
    let x = |l: &Layout, i: usize| l.glyphs().iter().find(|g| g.cluster == i).map(|g| g.x).expect("glyph");
    assert_close!(x(&l, 2), 10.4);
    let near = lay("ii\tb", LayoutOptions::new().tab_size(2.0));
    assert_close!(x(&near, 3), 10.4); // 4.68 to 5.2 is too near: the stop after
    let default = lay("a\tb", LayoutOptions::new());
    assert_close!(x(&default, 2), 20.8);
    // Stops count from each line's start.
    let second = lay("abc\n\tb", LayoutOptions::new());
    assert_close!(x(&second, 5), 20.8);
    let zero = lay("a\tb", LayoutOptions::new().tab_size(0.0));
    assert_close!(x(&zero, 2), 5.75);
}

#[test]
fn letter_spacing_stops_at_line_ends() {
    let text = RichText::new("ab cd", Style::new().size_px(10.0).letter_spacing(Length::Px(1.0)));
    let set = FontSet::new();
    let l = set.layout(&text, &LayoutOptions::new());
    assert_close!(l.lines()[0].width, 6.75 + 6.8 + 3.6 + 6.4 + 5.75);
    let wrapped = set.layout(&text, &LayoutOptions::new().width(20.0));
    assert_close!(wrapped.lines()[0].width, 6.75 + 5.8);
    assert_close!(wrapped.lines()[0].hanging, 3.6);
    assert_close!(wrapped.lines()[1].width, 6.4 + 5.75);
}

#[test]
fn kerning_across_a_wrap_is_taken_back() {
    // DejaVu Sans kerns hyphen-T by −188 of 2048 units; a line may wrap after the hyphen.
    let set = with_dejavu();
    let text = RichText::new("x-T", Style::new().family("DejaVu Sans").size_px(20.48));
    let one = set.layout(&text, &LayoutOptions::new());
    assert_close!(one.lines()[0].width, 12.12 + 7.39 - 1.88 + 12.51);
    let two = set.layout(&text, &LayoutOptions::new().width(25.0));
    assert_eq!(ranges(&two), [0..2, 2..3]);
    assert_close!(two.lines()[0].width, 12.12 + 7.39);
    assert_close!(two.glyphs()[2].x, 0.0);
    assert_close!(two.lines()[1].width, 12.51);
}

// ---- alignment ----

#[test]
fn alignments() {
    let x0 = |a: Align| lay("ab cd", LayoutOptions::new().width(30.0).align(a)).lines()[0].x;
    let w = 25.3;
    assert_close!(x0(Align::Start), 0.0);
    assert_close!(x0(Align::End), 30.0 - w);
    assert_close!(x0(Align::Center), (30.0 - w) / 2.0);
    assert_close!(x0(Align::Justify), 0.0); // the last line
                                            // Hanging spaces are not aligned.
    let c = lay("ab   cd", LayoutOptions::new().width(14.0).align(Align::End));
    assert_close!(c.lines()[0].x, 14.0 - 11.55);
    // Without a width, lines align in the widest.
    let nw = lay("ab cd\nab", LayoutOptions::new().align(Align::Center));
    assert_close!(nw.size().0, w);
    assert_close!(nw.lines()[1].x, (w - 11.55) / 2.0);
    // A line too long starts at the start.
    let long = lay("abcd", LayoutOptions::new().width(12.0).align(Align::End));
    assert!(long.lines().iter().all(|l| l.x >= 0.0));
}

#[test]
fn justify_stretches_separators_else_clusters() {
    let l = lay("ab ab ab ab", LayoutOptions::new().width(30.0).align(Align::Justify));
    assert_eq!(ranges(&l), [0..6, 6..11]);
    assert_close!(l.lines()[0].width, 30.0);
    let second_ab = l.glyphs().iter().find(|g| g.cluster == 3).expect("glyph").x;
    assert_close!(second_ab, 11.55 + 2.6 + (30.0 - 25.7));
    assert_close!(l.lines()[1].width, 25.7); // the last line: not justified
                                             // Lines ending in a mandatory break are not justified either.
    let brk = lay("ab ab\nab", LayoutOptions::new().width(30.0).align(Align::Justify));
    assert_close!(brk.lines()[0].width, 25.7);
    // No separator: between clusters (not after the last).
    let cut = lay("aaaaaa", LayoutOptions::new().width(20.0).align(Align::Justify));
    assert_eq!(ranges(&cut), [0..3, 3..6]);
    let xs: Vec<f32> = cut.glyphs().iter().take(3).map(|g| g.x).collect();
    let each = (20.0 - 17.25) / 2.0;
    assert_close!(xs[1], 5.75 + each);
    assert_close!(xs[2], 11.5 + 2.0 * each);
    assert_close!(cut.lines()[0].width, 20.0);
}

// ---- line boxes ----

#[test]
fn line_boxes_follow_the_inline_model() {
    let set = with_dejavu();
    let mut t = rich("ab cd");
    t.push_span(3..5, Style::new().size_px(20.0)).expect("span");
    let l = set.layout(&t, &LayoutOptions::new());
    assert_eq!((l.first_baseline(), l.lines()[0].height), (18.0, 23.0));
    // A line height of 2 on the root: the strut and each piece are 20 px with 4.25 px of leading each side.
    let double = RichText::new("ab", Style::new().size_px(10.0).line_height(LineHeight::Number(2.0)));
    let d = set.layout(&double, &LayoutOptions::new());
    assert_eq!((d.first_baseline(), d.lines()[0].height), (13.25, 20.0));
    // A span with a smaller line height does not shrink the strut.
    let mut small = rich("ab");
    small.push_span(0..2, Style::new().line_height(LineHeight::Length(Length::Px(4.0)))).expect("span");
    assert_eq!(set.layout(&small, &LayoutOptions::new()).lines()[0].height, 11.5);
    // `normal` counts the fallback face (DejaVu Sans for Hebrew); a number only the primary face.
    let dejavu = set.face(set.match_face("DejaVu Sans", &Computed::default()).expect("dejavu").0).expect("face");
    let m = dejavu.line_metrics();
    assert_eq!((m.ascent, m.descent, m.line_gap), (1901, 483, 0));
    let hebrew = set.layout(&rich("aק"), &LayoutOptions::new());
    assert_close!(hebrew.first_baseline(), 19010.0 / 2048.0);
    assert_close!(hebrew.lines()[0].height, 19010.0 / 2048.0 + 2.5);
    let fixed = RichText::new("aק", Style::new().size_px(10.0).line_height(LineHeight::Number(1.15)));
    let f = set.layout(&fixed, &LayoutOptions::new());
    assert_close!(f.first_baseline(), 9.0);
    assert_close!(f.lines()[0].height, 11.5);
    // Lines stack.
    let two = set.layout(&t, &LayoutOptions::new().width(30.0));
    assert_eq!(ranges(&two), [0..3, 3..5]);
    assert_eq!((two.lines()[1].top, two.lines()[1].baseline, two.lines()[1].height), (11.5, 29.5, 23.0));
    assert_eq!(two.glyphs().last().map(|g| g.baseline), Some(29.5));
}

#[test]
fn zero_line_heights_give_empty_boxes() {
    let t = RichText::new("ab\ncd", Style::new().size_px(10.0).line_height(LineHeight::Number(0.0)));
    let l = FontSet::new().layout(&t, &LayoutOptions::new());
    assert!(l.lines().iter().all(|l| l.height == 0.0 && l.top == 0.0));
    assert_eq!(l.first_baseline(), 3.25); // the ascent with half of −11.5 above
}

// ---- decorations ----

#[test]
fn decorations_from_the_face() {
    let t = RichText::new(
        "ab cd",
        Style::new()
            .size_px(10.0)
            .decoration(DecorationLine { underline: true, overline: true, line_through: true })
            .color([1.0, 0.0, 0.0, 1.0]),
    );
    let l = FontSet::new().layout(&t, &LayoutOptions::new().width(14.0));
    let d = l.decorations();
    assert_eq!(d.len(), 6);
    let kinds: Vec<DecorationKind> = d.iter().take(3).map(|d| d.kind).collect();
    assert_eq!(kinds, [DecorationKind::Underline, DecorationKind::Overline, DecorationKind::LineThrough]);
    let (u, o, s) = (d[0], d[1], d[2]);
    assert_eq!((u.line, u.x0, u.color), (0, 0.0, [1.0, 0.0, 0.0, 1.0]));
    assert_close!(u.x1, 11.55); // not the hanging space
    assert_close!(u.top, 10.0);
    assert_close!(u.thickness, 0.5);
    assert_close!(o.top, 0.0);
    assert_close!(s.top, 9.0 - 2.85);
    assert_close!(s.thickness, 0.5);
    assert_eq!((d[3].line, d[3].x0), (1, 0.0));
    assert_close!(d[3].x1, 11.15);
    assert_close!(d[3].top, 11.5 + 10.0);
}

#[test]
fn decoration_fallbacks_and_thickness() {
    let mut set = FontSet::new();
    set.add_as(without(b"post"), "NoPost").expect("face");
    set.add_as(without(b"OS/2"), "NoOS2").expect("face");
    let deco = |family: &str, th: DecorationThickness| {
        let t = RichText::new(
            "x",
            Style::new()
                .family(family)
                .size_px(16.0)
                .decoration(DecorationLine { underline: true, overline: false, line_through: true })
                .decoration_thickness(th),
        );
        let l = set.layout(&t, &LayoutOptions::new());
        (l.decorations()[0], l.decorations()[1], l.first_baseline())
    };
    // No `post`: the underline a tenth of an em down, an em over 16 thick (the line-through takes OS/2's).
    let (u, s, base) = deco("NoPost", DecorationThickness::Auto);
    assert_close!(u.top, base + 1.6);
    assert_close!(u.thickness, 1.0);
    assert_close!(s.thickness, 0.8);
    // No `OS/2`: the line-through centred on half the top of 'x' (bk_sans's 'x' reaches 520 units).
    let (_, s, base) = deco("NoOS2", DecorationThickness::Auto);
    assert_close!(s.thickness, 0.8); // the underline's
    assert_close!(s.top, base - 520.0 * 0.016 / 2.0 - 0.4);
    // A thickness in pixels; `from-font` as auto.
    let (u, s, _) = deco("bk_sans", DecorationThickness::Length(Length::Px(3.0)));
    assert_eq!((u.thickness, s.thickness), (3.0, 3.0));
    let (u, _, _) = deco("bk_sans", DecorationThickness::FromFont);
    assert_close!(u.thickness, 0.8);
}

#[test]
fn decorations_follow_the_decorating_span() {
    let set = with_dejavu();
    // An underlined DejaVu span around bk_sans text and a colour change: one line, placed by DejaVu Sans.
    let mut t = rich("ab cd");
    t.push_span(0..5, Style::new().family("DejaVu Sans").decoration(DecorationLine::underline())).expect("span");
    t.push_span(1..4, Style::new().family("bk_sans").color([0.0, 0.0, 1.0, 1.0])).expect("span");
    let l = set.layout(&t, &LayoutOptions::new());
    assert_eq!(l.decorations().len(), 1);
    let u = l.decorations()[0];
    assert_eq!(u.color, [0.0, 0.0, 0.0, 1.0]);
    assert_close!(u.top, l.first_baseline() + 400.0 / 2048.0);
    assert_close!(u.thickness, 900.0 / 2048.0);
    assert_close!(u.x1, l.lines()[0].width);
    // Spans side by side give a line each.
    let mut s = rich("abcd");
    s.push_span(0..2, Style::new().decoration(DecorationLine::underline())).expect("span");
    s.push_span(2..4, Style::new().decoration(DecorationLine::underline()).size_px(20.0)).expect("span");
    let ls = set.layout(&s, &LayoutOptions::new());
    assert_eq!(ls.decorations().len(), 2);
    assert_close!(ls.decorations()[0].x1, 11.55);
    assert_close!(ls.decorations()[1].x0, 11.55);
    assert_close!(ls.decorations()[1].thickness, 1.0);
}

// ---- hit testing ----

#[test]
fn offsets_and_carets() {
    let l = lay("ab cd", LayoutOptions::new().width(14.0));
    assert_eq!(l.offset_at(-5.0, -5.0), (0, Affinity::Downstream));
    assert_eq!(l.offset_at(2.0, 5.0), (0, Affinity::Downstream));
    assert_eq!(l.offset_at(3.0, 5.0), (1, Affinity::Downstream));
    assert_eq!(l.offset_at(13.0, 5.0), (3, Affinity::Upstream)); // past the hanging space's middle
    assert_eq!(l.offset_at(12.0, 5.0), (2, Affinity::Downstream));
    assert_eq!(l.offset_at(0.0, 12.0), (3, Affinity::Downstream));
    assert_eq!(l.offset_at(0.0, 11.5), (3, Affinity::Downstream)); // a line's top is in it, its bottom is not
    assert_eq!(l.offset_at(100.0, 100.0), (5, Affinity::Downstream));
    let up = l.caret(3, Affinity::Upstream);
    assert_eq!((up.y, up.h, up.w), (0.0, 11.5, 0.0));
    assert_close!(up.x, 14.15);
    let down = l.caret(3, Affinity::Downstream);
    assert_eq!((down.x, down.y), (0.0, 11.5));
    // Affinity matters only at wrap points.
    assert_eq!(l.caret(1, Affinity::Upstream), l.caret(1, Affinity::Downstream));
    assert_close!(l.caret(5, Affinity::Downstream).x, 11.15);
    assert_close!(l.caret(99, Affinity::Upstream).x, 11.15);
    // Offsets inside a cluster go back to its start.
    let acc = lay("ae\u{301}b", LayoutOptions::new());
    assert_eq!(acc.caret(2, Affinity::Downstream), acc.caret(1, Affinity::Downstream));
    assert_eq!(acc.caret(3, Affinity::Downstream), acc.caret(1, Affinity::Downstream));
    assert_eq!(acc.offset_at(8.0, 0.0), (1, Affinity::Downstream));
}

#[test]
fn carets_at_mandatory_breaks() {
    let l = lay("ab\n\ncd", LayoutOptions::new());
    assert_eq!(l.offset_at(100.0, 5.0), (2, Affinity::Downstream)); // before the break
    assert_eq!(l.offset_at(100.0, 15.0), (3, Affinity::Downstream));
    assert_eq!(l.caret(3, Affinity::Upstream), l.caret(3, Affinity::Downstream));
    assert_eq!((l.caret(3, Affinity::Upstream).x, l.caret(3, Affinity::Upstream).y), (0.0, 11.5));
    let end = lay("ab\n", LayoutOptions::new());
    assert_eq!(end.caret(3, Affinity::Downstream).y, 11.5);
    assert_eq!(end.offset_at(5.0, 20.0), (3, Affinity::Downstream));
}

#[test]
fn selections() {
    let l = lay("ab cd", LayoutOptions::new().width(14.0));
    let r = l.selection_rects(1..4);
    assert_eq!(r.len(), 2);
    assert_close!(r[0].x, 5.75);
    assert_close!(r[0].w, 14.15 - 5.75); // the hanging space included
    assert_eq!((r[1].x, r[1].y, r[1].h), (0.0, 11.5, 11.5));
    assert_close!(r[1].w, 5.4);
    // Ending at the wrap point: the hanging space is still covered.
    assert_close!(l.selection_rects(0..3)[0].w, 14.15);
    assert_close!(l.selection_rects(0..2)[0].w, 11.55);
    assert!(l.selection_rects(2..2).is_empty());
    assert!(l.selection_rects(std::ops::Range { start: 4, end: 1 }).is_empty());
    // Mandatory breaks show a space wide; empty lines too.
    let b = lay("ab\n\ncd", LayoutOptions::new());
    let r = b.selection_rects(0..6);
    assert_eq!(r.len(), 3);
    assert_close!(r[0].w, 11.55 + 2.6);
    assert_eq!((r[1].x, r[1].y), (0.0, 11.5));
    assert_close!(r[1].w, 2.6);
    assert_close!(r[2].w, 11.15);
    assert_close!(b.selection_rects(0..2)[0].w, 11.55);
    // Ends move out to cluster boundaries.
    let acc = lay("ae\u{301}b", LayoutOptions::new());
    assert_eq!(acc.selection_rects(2..3), acc.selection_rects(1..4));
}

#[test]
fn relayout_keeps_the_shaping() {
    let set = FontSet::new();
    let mut l = set.layout(&rich("ab cd ab"), &LayoutOptions::new());
    assert_eq!(l.lines().len(), 1);
    l.relayout(&set, &LayoutOptions::new().width(14.0).align(Align::Center));
    assert_eq!(ranges(&l), [0..3, 3..6, 6..8]);
    assert_eq!(l.options().align, Align::Center);
    let fresh = set.layout(&rich("ab cd ab"), &LayoutOptions::new().width(14.0).align(Align::Center));
    assert_eq!(l.glyphs(), fresh.glyphs());
    assert_eq!(l.lines(), fresh.lines());
}

#[test]
fn options_out_of_range() {
    let o = |w: f32, tab: f32| lay("a\tb", LayoutOptions::new().width(w).tab_size(tab)).options();
    assert_eq!((o(f32::NAN, f32::NAN).width, o(f32::NAN, f32::NAN).tab_size), (None, 8.0));
    assert_eq!((o(-3.0, -1.0).width, o(-3.0, -1.0).tab_size), (Some(0.0), 8.0));
    assert_eq!((o(f32::INFINITY, 1e9).width, o(f32::INFINITY, 1e9).tab_size), (None, 1000.0));
}

/// The fuzz target's invariants on a few texts: lines cover the text, offsets are cluster boundaries, carets do
/// not go back along a line, and `offset_at` finds a caret again.
#[test]
fn hit_testing_invariants() {
    let set = with_dejavu();
    let texts =
        ["ab cd\n\tef  gh\u{200B}ij\r\nkl m", "x-T  T\u{301}\u{301} 👍🏽👨‍👩‍👧 αβγ abc\n", "", "\n", "a\u{200B}\u{200B}b"];
    for text in texts {
        for width in [None, Some(0.0), Some(15.0), Some(40.0)] {
            for align in [Align::Start, Align::End, Align::Center, Align::Justify] {
                let mut o = LayoutOptions::new().align(align);
                o.width = width;
                let l = set.layout(&rich(text), &o);
                check_invariants(&l);
            }
        }
    }
}

pub(super) fn check_invariants(l: &Layout) {
    let text = l.text();
    let mut at = 0;
    for line in l.lines() {
        assert_eq!(line.range.start, at);
        at = line.range.end;
        assert!(line.height >= 0.0 && line.width >= 0.0 && line.hanging >= 0.0);
    }
    assert_eq!(at, text.len());
    let bounds: Vec<usize> = (0..=text.len()).filter(|&i| crate::unicode::is_grapheme_boundary(text, i)).collect();
    for (k, line) in l.lines().iter().enumerate() {
        let mut last = f32::NEG_INFINITY;
        for &o in bounds.iter().filter(|&&o| line.range.contains(&o) || o == line.range.end) {
            let aff = if o == line.range.end { Affinity::Upstream } else { Affinity::Downstream };
            let c = l.caret(o, aff);
            if o == line.range.end && line.end != LineEnd::Wrap && k + 1 < l.lines().len() {
                continue; // that offset is the next line's start
            }
            assert!(c.x >= last, "carets go back at {o} in {text:?}");
            last = c.x;
            // Only where the line has a middle in f32 (lines far down can be thinner than f32 tells apart).
            let mid = c.y + c.h * 0.5;
            if c.y < mid && mid < c.y + c.h {
                let (o2, a2) = l.offset_at(c.x, mid);
                assert!(bounds.contains(&o2));
                assert_eq!(l.caret(o2, a2), c, "offset {o} found as {o2} in {text:?}");
            }
        }
    }
}

/// The invariants over random texts, spans and options (what the fuzz target checks, as a plain test).
#[test]
fn hit_testing_invariants_on_random_text() {
    let set = with_dejavu();
    let pieces = [
        "a",
        "b",
        "m",
        "i",
        " ",
        "  ",
        "\t",
        "\n",
        "\r\n",
        "\r",
        "\u{2028}",
        "-",
        "T",
        "x-T",
        "e\u{301}",
        "\u{200B}",
        "\u{A0}",
        "\u{3000}",
        "α",
        "Ж",
        "中",
        "文",
        "👍🏽",
        "👨\u{200D}👩",
        "🇫🇷",
        "\u{200D}",
        "\u{FE0F}",
        "(",
        ")",
        "1",
        ".",
    ];
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for round in 0..400 {
        let len = next(30);
        let text: String = (0..len).map(|_| pieces[next(pieces.len())]).collect();
        let mut root = Style::new().size_px([0.0, 4.0, 10.0, 13.5, 30.0][next(5)]);
        if next(3) == 0 {
            root = root.letter_spacing(Length::Px([-3.0, -0.5, 1.0, 4.0][next(4)]));
        }
        if next(3) == 0 {
            root = root.line_height(LineHeight::Number([0.0, 0.5, 1.0, 2.0][next(4)]));
        }
        let mut rich = RichText::new(&text, root);
        let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
        for _ in 0..next(4) {
            let (a, b) = (bounds[next(bounds.len())], bounds[next(bounds.len())]);
            let style = Style::new()
                .size_px([6.0, 20.0][next(2)])
                .decoration(DecorationLine::underline())
                .family(["bk_sans", "DejaVu Sans"][next(2)]);
            let _ = rich.push_span(a.min(b)..a.max(b), style);
        }
        let mut o = LayoutOptions::new().align([Align::Start, Align::End, Align::Center, Align::Justify][next(4)]);
        o.width = [None, Some(0.0), Some(7.0), Some(25.0), Some(80.0)][next(5)];
        o.tab_size = [8.0, 0.0, 1.0][next(3)];
        let l = set.layout(&rich, &o);
        check_invariants(&l);
        let (w, h) = l.size();
        assert!(w.is_finite() && h.is_finite() && w >= 0.0 && h >= 0.0, "round {round}");
        for g in l.glyphs() {
            assert!(g.x.is_finite() && g.baseline.is_finite(), "round {round}");
        }
        for d in l.decorations() {
            assert!(d.x0 < d.x1 && d.top.is_finite() && d.thickness >= 0.0, "round {round}");
        }
        for r in l.selection_rects(0..text.len()) {
            assert!(r.w >= 0.0 && r.h >= 0.0, "round {round}");
        }
    }
}

// ---- drawing (4b2) ----

#[test]
fn layouts_draw_plain_text_as_fonts_do() {
    // bk_sans at 20 px with the root's strut: the same baseline and pens as `Font::draw`, so the same pixels.
    let set = FontSet::new();
    let mut font = Font::builtin();
    for (text, x, y) in [("Hello, kiln!", 3, 4), ("fox jumps", -2, 7), ("quarter pens", 5, 0)] {
        let mut a = Surface::new(160, 40);
        let mut b = Surface::new(160, 40);
        a.fill(crate::Color::new(255, 255, 255, 255));
        b.fill(crate::Color::new(255, 255, 255, 255));
        font.draw(&mut a, text, x, y, 20.0, crate::Color::new(20, 40, 200, 255));
        let rich =
            RichText::new(text, Style::new().size_px(20.0).color([20.0 / 255.0, 40.0 / 255.0, 200.0 / 255.0, 1.0]));
        set.layout(&rich, &LayoutOptions::new()).draw(&set, &mut b, x, y);
        assert_eq!(a.as_bytes(), b.as_bytes(), "{text}");
    }
}

#[test]
fn glyph_cache_keys() {
    let set = FontSet::new();
    let bold = Synthesis { oblique: 0.0, bold: true };
    let big = Rect { x: -100, y: -100, w: 200, h: 200 };
    let a = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 20.0, 0, Synthesis::default(), big);
    let b = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 20.0, 0, Synthesis::default(), big);
    assert!(Arc::ptr_eq(&a, &b));
    let c = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 20.0, 0, bold, big);
    assert!(!Arc::ptr_eq(&a, &c) && c.width > a.width, "bold is wider");
    let d = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 20.0, 1, Synthesis::default(), big);
    assert!(!Arc::ptr_eq(&a, &d));
    // Clones share the cache.
    let e = set.clone().glyph_bitmap_at(FaceId(0), GlyphId(5), 20.0, 0, Synthesis::default(), big);
    assert!(Arc::ptr_eq(&a, &e));
    // UI fonts and faces of sets never share an id.
    let f = Font::builtin();
    assert_ne!(f.id(), set.face_uid(FaceId(0)));
    // Above 512 px glyphs are drawn uncached, inside the clip.
    let clip = Rect { x: -50, y: -600, w: 400, h: 300 };
    let g = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 2000.0, 0, Synthesis::default(), clip);
    assert!(g.width <= 400 && g.height <= 300 && g.width > 0);
    let h = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 2000.0, 0, Synthesis::default(), clip);
    assert!(!Arc::ptr_eq(&g, &h));
}

#[test]
fn pens_round_to_quarters_and_baselines_to_pixels() {
    let p = raster::Pen::at(10.3, 7.5);
    assert_eq!((p.x, p.quarter, p.baseline), (10, 1, 8));
    let n = raster::Pen::at(-0.3, -0.4);
    assert_eq!((n.x, n.quarter, n.baseline), (-1, 3, 0));
}

#[test]
fn decoration_shapes() {
    use raster::{decoration_shape, DecorationShape};
    let d = |style, kind, thickness: f32| DecorationRect {
        line: 0,
        kind,
        style,
        color: [0.0, 0.0, 0.0, 1.0],
        x0: 1.2,
        x1: 30.6,
        top: 10.4,
        thickness,
    };
    let rects = |s: Option<DecorationShape>| match s {
        Some(DecorationShape::Rects(r)) => r,
        _ => panic!("rectangles"),
    };
    let solid = rects(decoration_shape(&d(DecorationStyle::Solid, DecorationKind::Underline, 0.4), 0.0, 0.0, 100.0));
    assert_eq!(solid, [Rect { x: 1, y: 10, w: 30, h: 1 }]); // at least a pixel thick
    let double = rects(decoration_shape(&d(DecorationStyle::Double, DecorationKind::Underline, 2.0), 0.0, 0.0, 100.0));
    assert_eq!(double.iter().map(|r| (r.y, r.h)).collect::<Vec<_>>(), [(10, 2), (14, 2)]);
    let over = rects(decoration_shape(&d(DecorationStyle::Double, DecorationKind::Overline, 2.0), 0.0, 0.0, 100.0));
    assert_eq!(over.iter().map(|r| r.y).collect::<Vec<_>>(), [6, 10]);
    let through =
        rects(decoration_shape(&d(DecorationStyle::Double, DecorationKind::LineThrough, 2.0), 0.0, 0.0, 100.0));
    assert_eq!(through.iter().map(|r| r.y).collect::<Vec<_>>(), [8, 12]);
    let dashed = rects(decoration_shape(&d(DecorationStyle::Dashed, DecorationKind::Underline, 2.0), 0.0, 0.0, 100.0));
    assert_eq!(dashed.iter().map(|r| (r.x, r.w)).collect::<Vec<_>>(), [(1, 6), (11, 6), (21, 6)]);
    for style in [DecorationStyle::Dotted, DecorationStyle::Wavy] {
        let Some(DecorationShape::Path(p)) =
            decoration_shape(&d(style, DecorationKind::Underline, 2.0), 5.0, 1.0, 100.0)
        else {
            panic!("a path");
        };
        let b = p.bounds().expect("bounds");
        assert!(b.x >= 6 && b.x + b.w <= 36, "{style:?} {b:?}");
    }
    assert!(decoration_shape(
        &DecorationRect { x1: 1.2, ..d(DecorationStyle::Solid, DecorationKind::Underline, 1.0) },
        0.0,
        0.0,
        100.0
    )
    .is_none());
    // Only what can show is built, in phase with the line's start.
    let wide = |style| DecorationRect { x0: -1.0e7, x1: 1.0e7, ..d(style, DecorationKind::Underline, 2.0) };
    let dashes = rects(decoration_shape(&wide(DecorationStyle::Dashed), 0.0, 0.0, 100.0));
    assert!(dashes.len() <= 16 && dashes.iter().all(|r| (r.x as i64 + 10_000_000) % 10 == 0), "{dashes:?}");
    let solid = rects(decoration_shape(&wide(DecorationStyle::Solid), 0.0, 0.0, 100.0));
    assert!(solid[0].x >= -20 && solid[0].x + solid[0].w <= 120);
    for style in [DecorationStyle::Dotted, DecorationStyle::Wavy] {
        let Some(DecorationShape::Path(p)) = decoration_shape(&wide(style), 0.0, 0.0, 100.0) else { panic!("a path") };
        let b = p.bounds().expect("bounds");
        assert!(b.x >= -20 && b.x + b.w <= 120 && p.len() < 2000, "{style:?} {b:?} {}", p.len());
    }
}

/// Lines far down can be thinner than f32 tells apart at their position (found by fuzzing): a point on the
/// boundary between two lines is in the lower one, and the invariants hold where a line has a middle.
#[test]
fn thin_lines_far_down() {
    let text = "a\n".repeat(60) + &"b\n".repeat(10);
    let mut t = RichText::new(&text, Style::new().size_px(10.0).line_height(LineHeight::Number(2e-7)));
    t.push_span(0..120, Style::new().line_height(LineHeight::Number(6.2))).expect("span");
    let l = FontSet::new().layout(&t, &LayoutOptions::new().width(20.0));
    let thin = &l.lines()[61];
    assert!(thin.height > 0.0 && thin.top + thin.height * 0.5 == thin.top, "a line thinner than f32 resolves");
    // A boundary between two lines belongs to the lower one.
    let tall = &l.lines()[59];
    assert_eq!(l.offset_at(0.0, tall.top).0, tall.range.start);
    check_invariants(&l);
}

#[test]
fn glyphs_outside_the_clip_are_not_rasterized() {
    let set = FontSet::new();
    let away = Rect { x: 5000, y: 5000, w: 10, h: 10 };
    let near = Rect { x: -100, y: -100, w: 200, h: 200 };
    let g = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 300.0, 0, Synthesis::default(), away);
    assert_eq!((g.width, g.height), (0, 0));
    // Not cached as empty: drawn where it shows.
    let h = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 300.0, 0, Synthesis::default(), near);
    assert!(h.width > 0);
    // Once cached, the clip does not matter.
    let i = set.glyph_bitmap_at(FaceId(0), GlyphId(5), 300.0, 0, Synthesis::default(), away);
    assert!(Arc::ptr_eq(&h, &i));
}

#[test]
fn drawing_lines_and_skipping_what_cannot_show() {
    // `draw_lines` over every line is `draw`; a range draws only its lines; glyphs far off the target are skipped
    // without changing a pixel (a crop of a wide drawing).
    let set = FontSet::new();
    let mut t = RichText::new(&"wavy kiln text ".repeat(30), Style::new().size_px(12.0).color([0.1, 0.2, 0.6, 1.0]));
    t.push_span(5..9, Style::new().decoration(DecorationLine::underline()).decoration_style(DecorationStyle::Wavy))
        .unwrap();
    t.push_span(200..260, Style::new().size_px(30.0)).unwrap();
    let wrapped = set.layout(&t, &LayoutOptions::new().width(300.0));
    let white = crate::Color::new(255, 255, 255, 255);
    let (mut a, mut b) = (Surface::new(320, 400), Surface::new(320, 400));
    a.fill(white);
    b.fill(white);
    wrapped.draw(&set, &mut a, 3, 4);
    wrapped.draw_lines(&set, &mut b, 3, 4, 0..usize::MAX, None);
    assert_eq!(a.as_bytes(), b.as_bytes());
    let (mut c, mut d) = (Surface::new(320, 400), Surface::new(320, 400));
    c.fill(white);
    d.fill(white);
    wrapped.draw_lines(&set, &mut c, 3, 4, 1..3, None);
    assert_ne!(c.as_bytes(), d.as_bytes());
    let top = (4.0 + wrapped.lines()[1].top) as i32 - 1;
    assert!((0..top.max(0)).all(|y| (0..320).all(|x| c.get(x, y) == Some(white))), "nothing above line 1");
    // One long line, drawn 1500 px to the left onto a narrow target: the same pixels as a crop of the whole.
    let long = set.layout(&t, &LayoutOptions::new());
    let w = long.size().0.ceil() as u32 + 8;
    let mut whole = Surface::new(w, 48);
    whole.fill(white);
    long.draw(&set, &mut whole, 0, 6);
    let mut part = Surface::new(200, 48);
    part.fill(white);
    long.draw(&set, &mut part, -1500, 6);
    for y in 0..48 {
        for x in 0..200 {
            assert_eq!(part.get(x, y), whole.get(x + 1500, y), "({x}, {y})");
        }
    }
    // A paint fills the root's inherited colour and scales the others' alpha.
    let mut ui = RichText::new("ab", Style::new().size_px(20.0).color(super::INHERIT));
    ui.push_span(1..2, Style::new().color([1.0, 0.0, 0.0, 1.0])).unwrap();
    let l = set.layout(&ui, &LayoutOptions::new());
    let mut s = Surface::new(40, 30);
    l.draw(&set, &mut s, 0, 0);
    assert!(s.as_bytes().chunks(4).all(|p| p[..3] == [0, 0, 0] || p[0] > 0), "INHERIT alone draws nothing");
    let mut s = Surface::new(40, 30);
    l.draw_lines(&set, &mut s, 0, 0, 0..1, Some(crate::Color::new(0, 0, 255, 255)));
    let px: Vec<&[u8]> = s.as_bytes().chunks(4).filter(|p| p[3] > 0).collect();
    assert!(px.iter().any(|p| p[2] > 0 && p[0] == 0) && px.iter().any(|p| p[0] > 0 && p[2] == 0));
    let mut s = Surface::new(40, 30);
    l.draw_lines(&set, &mut s, 0, 0, 0..1, Some(crate::Color::new(0, 0, 255, 0)));
    assert!(s.as_bytes().iter().all(|&v| v == 0), "a transparent paint hides both");
}

/// 0.36 2b3b: shaped text cut and joined again is the text shaped whole; and a piece shaped on past where it is cut
/// (as a long line's chunk is) joins the next piece's shaping as one shaping of both (DejaVu Sans kerns "AV").
#[test]
fn shaped_text_cuts_and_joins() {
    let set = with_dejavu();
    let text = "AVAVAV Two Ty AV Wa\u{301}VA To AVA";
    let mut r = RichText::new(text, Style::new().size_px(20.0).family("DejaVu Sans"));
    r.push_span(4..10, Style::new().color([1.0, 0.0, 0.0, 1.0])).unwrap();
    let whole = set.shape(&r);
    let kerned = whole.runs[0].glyphs[0].advance;
    assert!(
        kerned
            < set.shape(&RichText::new("A", Style::new().size_px(20.0).family("DejaVu Sans"))).runs[0].glyphs[0]
                .advance
    );
    let cuts = [0, 3, 7, 11, 17, text.len()];
    let mut joined = Shaped { runs: Vec::new(), styles: Vec::new() };
    for w in cuts.windows(2) {
        joined.append(w[0], whole.slice(w[0]..w[1]));
    }
    assert_eq!(joined, whole);
    // Pieces shaped on their own, each running on past its cut by a few bytes (letters at the cuts).
    let sub = |a: usize, b: usize| {
        let mut p = RichText::new(&text[a..b], Style::new().size_px(20.0).family("DejaVu Sans"));
        if a < 10 && b > 4 {
            p.push_span(4usize.saturating_sub(a)..(10 - a).min(b - a), Style::new().color([1.0, 0.0, 0.0, 1.0]))
                .unwrap();
        }
        set.shape(&p)
    };
    let mut joined = Shaped { runs: Vec::new(), styles: Vec::new() };
    for w in [(0, 3), (3, 9), (9, 15), (15, text.len())] {
        let end = (w.1 + 4).min(text.len());
        joined.append(w.0, sub(w.0, end).slice(0..w.1 - w.0));
    }
    assert_eq!(joined.runs, whole.runs);
    let flat = |s: &Shaped| s.styles.iter().map(|x| (x.range.clone(), (*x.style).clone())).collect::<Vec<_>>();
    assert_eq!(flat(&joined), flat(&whole));
}

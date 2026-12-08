#![no_main]
//! Rich text shaped and laid out by a font set (bk_sans and DejaVu Sans) on any text, styles and layout options:
//! the bytes give the text (lossy UTF-8) after a header of span edits; the first byte also picks the width and
//! the alignment. Runs cover the text in order, each glyph lies in its run on a grapheme boundary, and every
//! advance is finite; lines cover the text in order, every offset hit testing gives is a grapheme boundary,
//! carets do not go back along a line, and `offset_at` at a caret finds that caret again; drawing the layout
//! onto a small surface, at an offset the bytes give, does not panic.
use brightkiln::text::{
    Affinity, Align, DecorationLine, FontSet, FontStyle, FontWeight, LayoutOptions, Length, LineEnd, LineHeight,
    RichText, Style,
};
use brightkiln::unicode::is_grapheme_boundary;
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

fn set() -> &'static FontSet {
    static SET: OnceLock<FontSet> = OnceLock::new();
    SET.get_or_init(|| {
        let mut s = FontSet::new();
        let _ = s.add_bytes(include_bytes!("../../tests/assets/DejaVuSans.ttf"));
        s
    })
}

fn style_of(b: &[u8]) -> Style {
    let f = |i: usize| b.get(i).copied().unwrap_or(0);
    let mut s = Style::new();
    if f(0) & 1 != 0 {
        s = s.family(["bk_sans", "DejaVu Sans", "serif", "nope, monospace"][usize::from(f(1)) % 4]);
    }
    if f(0) & 2 != 0 {
        s = s.size_px(f32::from(f(2)) * 0.5);
    }
    if f(0) & 4 != 0 {
        s = s.weight(match f(3) % 3 {
            0 => FontWeight::Absolute(f32::from(f(4)) * 4.0),
            1 => FontWeight::Bolder,
            _ => FontWeight::Lighter,
        });
    }
    if f(0) & 8 != 0 {
        s = s.style(match f(5) % 3 {
            0 => FontStyle::Normal,
            1 => FontStyle::Italic,
            _ => FontStyle::Oblique(f32::from(f(6) as i8)),
        });
    }
    if f(0) & 16 != 0 {
        s = s.letter_spacing(Length::Em(f32::from(f(7) as i8) / 16.0)).stretch(f32::from(f(8)));
    }
    if f(0) & 32 != 0 {
        s = s.line_height(LineHeight::Number(f32::from(f(9)) / 32.0)).decoration(DecorationLine::underline());
    }
    if f(0) & 64 != 0 {
        s = s.size_em(f32::from(f(10)) / 64.0);
    }
    s
}

fuzz_target!(|data: &[u8]| {
    let spans = usize::from(data.first().copied().unwrap_or(0) % 8);
    let header = (1 + spans * 13).min(data.len());
    let text = String::from_utf8_lossy(&data[header..data.len().min(header + 2048)]).into_owned();
    let mut rich = RichText::new(&text, style_of(data.get(1..12).unwrap_or(&[])));
    let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    for k in 0..spans {
        let h = &data[(1 + k * 13).min(header)..header.min(1 + (k + 1) * 13)];
        if h.len() < 13 {
            break;
        }
        let a = bounds[usize::from(h[0]) % bounds.len()];
        let b = bounds[usize::from(h[1]) % bounds.len()];
        let _ = rich.push_span(a.min(b)..a.max(b), style_of(&h[2..]));
    }
    let shaped = set().shape(&rich);
    let mut at = 0;
    for r in &shaped.runs {
        assert_eq!(r.range.start, at);
        at = r.range.end;
        assert!(r.size.is_finite() && r.letter_spacing.is_finite());
        for g in &r.glyphs {
            assert!(r.range.contains(&g.cluster) && is_grapheme_boundary(&text, g.cluster));
            assert!(g.advance.is_finite() && g.offset.is_finite());
        }
    }
    assert_eq!(at, text.len());
    let mut at = 0;
    for s in &shaped.styles {
        assert_eq!(s.range.start, at);
        at = s.range.end;
    }
    assert_eq!(at, text.len());

    let b0 = data.first().copied().unwrap_or(0);
    let mut options =
        LayoutOptions::new().align([Align::Start, Align::End, Align::Center, Align::Justify][usize::from(b0 >> 3) % 4]);
    options.width = [None, Some(0.0), Some(5.0), Some(12.5), Some(40.0), Some(100.0), Some(300.0), Some(1000.0)]
        [usize::from(b0 >> 5)];
    options.tab_size = [8.0, 0.0, 1.0, 4.0][usize::from(data.get(12).copied().unwrap_or(0)) % 4];
    let layout = set().layout(&rich, &options);
    let mut at = 0;
    for line in layout.lines() {
        assert_eq!(line.range.start, at);
        at = line.range.end;
        assert!(line.height >= 0.0 && line.width >= 0.0 && line.hanging >= 0.0);
        assert!(line.top.is_finite() && line.baseline.is_finite() && line.x.is_finite());
    }
    assert_eq!(at, text.len());
    for g in layout.glyphs() {
        assert!(g.x.is_finite() && g.baseline.is_finite());
    }
    let bounds: Vec<usize> = (0..=text.len()).filter(|&i| is_grapheme_boundary(&text, i)).collect();
    let count = layout.lines().len();
    for (k, line) in layout.lines().iter().enumerate() {
        let mut last = f32::NEG_INFINITY;
        for &o in bounds.iter().filter(|&&o| line.range.contains(&o) || o == line.range.end) {
            if o == line.range.end && line.end != LineEnd::Wrap && k + 1 < count {
                continue; // the next line's start
            }
            let aff = if o == line.range.end { Affinity::Upstream } else { Affinity::Downstream };
            let c = layout.caret(o, aff);
            assert!(c.x >= last, "carets go back at {o}");
            last = c.x;
            // Only where the line has a middle in f32 (lines far down can be thinner than f32 tells apart).
            let mid = c.y + c.h * 0.5;
            if c.y < mid && mid < c.y + c.h {
                let (o2, a2) = layout.offset_at(c.x, mid);
                assert!(is_grapheme_boundary(&text, o2));
                assert_eq!(layout.caret(o2, a2), c, "offset {o} found as {o2}");
            }
        }
    }
    let rects = layout.selection_rects(0..text.len());
    assert!(rects.iter().all(|r| r.w >= 0.0 && r.h >= 0.0));
    let mut surface = brightkiln::Surface::new(48, 32);
    let at = |i: usize| i32::from(data.get(i).copied().unwrap_or(0) as i8) * 4;
    layout.draw(set(), &mut surface, at(13), at(14));
});

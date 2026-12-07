#![no_main]
//! Rich text shaped by a font set (bk_sans and DejaVu Sans) on any text and styles: the bytes give the text
//! (lossy UTF-8) after a header of span edits. Runs cover the text in order, each glyph lies in its run on a
//! grapheme boundary, and every advance is finite. (Piece 0.35 4b adds lines, wrapping and hit testing.)
use brightkiln::text::{DecorationLine, FontSet, FontStyle, FontWeight, Length, LineHeight, RichText, Style};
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
});

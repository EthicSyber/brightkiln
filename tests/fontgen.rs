//! The built-in bk_sans font matches its source, covers printable ASCII, and random glyph sources always build valid,
//! reproducible fonts (random text never panics the parser).
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::fontgen::FontSource;
use brightkiln::{Color, Font, Surface};
use proptest::prelude::*;

const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/bk_sans.glyphs");
const TTF: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/bk_sans.ttf");

#[test]
fn bk_sans_ttf_is_built_from_its_source() {
    let source = FontSource::parse(&std::fs::read_to_string(SOURCE).unwrap()).unwrap();
    let built = source.to_ttf().unwrap();
    if std::env::var_os("BRIGHTKILN_UPDATE_GOLDEN").is_some() {
        std::fs::write(TTF, &built).unwrap();
    }
    assert!(
        built == Font::builtin_bytes(),
        "assets/fonts/bk_sans.ttf is stale: rebuild it with BRIGHTKILN_UPDATE_GOLDEN=1"
    );
    assert_eq!(source.info.family, "bk_sans");
}

#[test]
fn bk_sans_has_the_binding_label_marks() {
    let mut font = Font::builtin();
    let white = Color { r: 255, g: 255, b: 255, a: 255 };
    let shape = |font: &mut Font, ch: char| {
        let mut s = Surface::new(60, 60);
        font.draw(&mut s, &ch.to_string(), 5, 5, 40.0, white);
        s.as_bytes().to_vec()
    };
    let missing = shape(&mut font, '\u{4E00}'); // no glyph: the placeholder box
    let mut seen = Vec::new();
    for ch in ['\u{2190}', '\u{2191}', '\u{2192}', '\u{2193}', '\u{2212}'] {
        let ink = shape(&mut font, ch);
        assert!(ink.chunks(4).any(|p| p[3] > 0), "{ch:?} drew nothing");
        assert_ne!(ink, missing, "{ch:?} is the placeholder");
        assert!(!seen.contains(&ink), "{ch:?} looks like another mark");
        seen.push(ink);
    }
    // The minus sign is the plus sign's bar: the same width, so "+1" and "\u{2212}1" line up.
    assert_eq!(font.measure("\u{2212}", 30.0), font.measure("+", 30.0));
}

#[test]
fn bk_sans_covers_printable_ascii() {
    let mut font = Font::builtin();
    let white = Color { r: 255, g: 255, b: 255, a: 255 };
    for ch in ' '..='~' {
        let text = ch.to_string();
        let (w, h) = font.measure(&text, 40.0);
        assert!(w > 0 && h > 0, "{ch:?}");
        let mut s = Surface::new(60, 60);
        font.draw(&mut s, &text, 5, 5, 40.0, white);
        let ink = s.as_bytes().chunks(4).filter(|p| p[3] > 0).count();
        assert_eq!(ink == 0, ch == ' ', "{ch:?} drew {ink} pixels");
    }
    // Digits share one width, so numbers do not jitter as they change.
    let widths: Vec<i32> = ('0'..='9').map(|d| font.measure(&d.to_string(), 50.0).0).collect();
    assert!(widths.iter().all(|&w| w == widths[0]), "{widths:?}");
}

/// The characters bk_sans covers (0.35 piece 5): ASCII, Latin-1, Latin Extended-A and the marks, punctuation and
/// symbols listed in dev/plan.md.
const COVERAGE: &[(u32, u32)] = &[
    (0x20, 0x7E),
    (0xA0, 0x17F),
    (0x218, 0x21B),
    (0x237, 0x237),
    (0x2C6, 0x2C7),
    (0x2D8, 0x2DD),
    (0x300, 0x304),
    (0x306, 0x308),
    (0x30A, 0x30C),
    (0x326, 0x328),
    (0x2002, 0x2003),
    (0x2007, 0x200A),
    (0x2010, 0x2011),
    (0x2013, 0x2014),
    (0x2018, 0x201A),
    (0x201C, 0x201E),
    (0x2020, 0x2022),
    (0x2026, 0x2026),
    (0x202F, 0x2030),
    (0x2032, 0x2033),
    (0x2039, 0x203A),
    (0x2044, 0x2044),
    (0x2074, 0x2074),
    (0x20AC, 0x20AC),
    (0x20B4, 0x20B4),
    (0x20B9, 0x20B9),
    (0x20BD, 0x20BD),
    (0x2122, 0x2122),
    (0x2190, 0x2195),
    (0x2212, 0x2212),
    (0x221A, 0x221A),
    (0x221E, 0x221E),
    (0x2248, 0x2248),
    (0x2260, 0x2260),
    (0x2264, 0x2265),
    (0x25A0, 0x25A1),
    (0x25B2, 0x25B2),
    (0x25B6, 0x25B6),
    (0x25BC, 0x25BC),
    (0x25C0, 0x25C0),
    (0x25CB, 0x25CB),
    (0x25CF, 0x25CF),
    (0x25E6, 0x25E6),
    (0x2713, 0x2715),
    (0x2717, 0x2717),
    (0xFFFD, 0xFFFD),
];

/// Characters drawn with no ink: the spaces.
const BLANK: &[u32] = &[0x20, 0xA0, 0x2002, 0x2003, 0x2007, 0x2008, 0x2009, 0x200A, 0x202F];

fn planned() -> Vec<char> {
    COVERAGE.iter().flat_map(|&(a, b)| a..=b).filter_map(char::from_u32).collect()
}

#[test]
fn bk_sans_maps_exactly_the_planned_characters() {
    let face = brightkiln::font::Face::new(Font::builtin_bytes().to_vec(), 0).unwrap();
    let mut mapped = Vec::new();
    face.for_each_mapping(|c, _| mapped.push(c));
    let want = planned();
    let extra: Vec<String> =
        mapped.iter().filter(|c| !want.contains(c)).map(|c| format!("U+{:04X}", *c as u32)).collect();
    let missing: Vec<String> =
        want.iter().filter(|c| !mapped.contains(c)).map(|c| format!("U+{:04X}", *c as u32)).collect();
    assert!(extra.is_empty() && missing.is_empty(), "not planned: {extra:?}; missing: {missing:?}");
}

#[test]
fn bk_sans_draws_every_planned_character() {
    let mut font = Font::builtin();
    let white = Color { r: 255, g: 255, b: 255, a: 255 };
    let draw = |font: &mut Font, ch: char| {
        let mut s = Surface::new(100, 70);
        // Combining marks have no advance and draw left of the pen.
        font.draw(&mut s, &ch.to_string(), 40, 10, 40.0, white);
        s.as_bytes().to_vec()
    };
    let missing = draw(&mut font, '\u{4E00}');
    for ch in planned() {
        let ink = draw(&mut font, ch);
        let lit = ink.chunks(4).filter(|p| p[3] > 0).count();
        assert_eq!(lit == 0, BLANK.contains(&(ch as u32)), "{ch:?} U+{:04X} drew {lit} pixels", ch as u32);
        assert!(ink != missing, "U+{:04X} is the placeholder", ch as u32);
    }
    // Combining marks have no advance; every other character does.
    for ch in planned() {
        let mark = (0x300..=0x36F).contains(&(ch as u32));
        assert_eq!(font.measure(&ch.to_string(), 40.0).0 == 0, mark, "U+{:04X}", ch as u32);
    }
}

#[test]
fn bk_sans_ascii_is_as_before_piece_5() {
    // Advances, side bearings and outlines of printable ASCII, hashed (FNV-1a 64 of their debug text): the value the
    // font of 0.35 piece 4 gave, so text in plain ASCII lays out and draws exactly as it did.
    let face = brightkiln::font::Face::new(Font::builtin_bytes().to_vec(), 0).unwrap();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for c in ' '..='~' {
        let g = face.glyph(c).unwrap();
        let t = format!("{} {} {:?};", face.advance(g), face.left_side_bearing(g), face.outline(g).unwrap().segments());
        for b in t.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        // Glyph ids too: ASCII keeps 1 to 95.
        assert_eq!(g.0 as u32, c as u32 - 0x1F);
    }
    assert_eq!(format!("{h:016x}"), "47872ef7a479da4d");
}

#[test]
fn bk_sans_stays_within_its_line() {
    // Every glyph, marks and accented capitals included, between the descent (250) and the ascent (900).
    let face = brightkiln::font::Face::new(Font::builtin_bytes().to_vec(), 0).unwrap();
    for g in 0..face.glyph_count() {
        let id = brightkiln::font::GlyphId(g);
        if let Some([_, y0, _, y1]) = face.outline(id).unwrap().control_bounds() {
            assert!(y0 >= -250.0 && y1 <= 900.0, "glyph {g}: {y0} to {y1}");
        }
    }
    let m = face.line_metrics();
    assert_eq!((m.ascent, m.descent, m.line_gap), (900, 250, 0));
}

fn shape() -> impl Strategy<Value = String> {
    let n = || -2000.0f32..2000.0;
    let r = || 0.0f32..800.0;
    prop_oneof![
        prop::collection::vec((n(), n()), 2..6).prop_map(|p| format!("line {}", pairs(&p))),
        prop::collection::vec((n(), n()), 3..6).prop_map(|p| format!("loop {}", pairs(&p))),
        prop::collection::vec((n(), n()), 3..6).prop_map(|p| format!("fill {}", pairs(&p))),
        (n(), n(), r(), r(), -720.0f32..720.0, -360.0f32..360.0)
            .prop_filter("nonzero sweep", |a| a.5 != 0.0)
            .prop_map(|(a, b, c, d, e, f)| format!("arc {a} {b} {c} {d} {e} {f}")),
        (n(), n(), r(), r()).prop_map(|(a, b, c, d)| format!("ring {a} {b} {c} {d}")),
        (n(), n(), 1.0f32..500.0).prop_map(|(a, b, c)| format!("dot {a} {b} {c}")),
        (1.0f32..300.0).prop_map(|w| format!("width {w}")),
    ]
}

fn pairs(p: &[(f32, f32)]) -> String {
    p.iter().map(|(x, y)| format!("{x} {y}")).collect::<Vec<_>>().join(" ")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn random_sources_build_valid_reproducible_fonts(
        glyphs in prop::collection::vec((0u32..0x3000, 0u16..3000, prop::collection::vec(shape(), 0..5)), 0..8),
    ) {
        let mut text = String::from("brightkiln font 1\nfamily Random\nstroke 70\n");
        let mut seen = std::collections::BTreeSet::new();
        for (c, adv, shapes) in &glyphs {
            let Some(ch) = char::from_u32(*c).filter(|ch| !ch.is_whitespace() && seen.insert(*ch)) else { continue };
            text += &format!("glyph U+{:04X} {adv}\n{}\n", ch as u32, shapes.join("\n"));
        }
        let src = FontSource::parse(&text).unwrap();
        let ttf = src.to_ttf().unwrap();
        prop_assert_eq!(&ttf, &src.to_ttf().unwrap());
        let mut font = Font::from_bytes(&ttf).unwrap();
        let all: String = seen.iter().collect();
        let mut s = Surface::new(200, 80);
        font.draw(&mut s, &all, 0, 0, 30.0, Color { r: 255, g: 255, b: 255, a: 255 });
        font.measure(&all, 30.0);
    }

    #[test]
    fn random_text_never_panics(lines in prop::collection::vec(
        prop::sample::select(vec!["glyph", "line", "arc", "ring", "dot", "fill", "loop", "width", "units", "family", "x",
            "U+41", "1", "-3", "1e9", "nan", "0", "360", "#", "stroke", "glyph a 9", "ascent"]), 0..40),
        cuts in prop::collection::vec(0usize..40, 0..10),
    ) {
        let mut text = String::from("brightkiln font 1\n");
        for (i, t) in lines.iter().enumerate() {
            text += t;
            text += if cuts.contains(&i) { "\n" } else { " " };
        }
        if let Ok(src) = FontSource::parse(&text) {
            let _ = src.to_ttf();
        }
    }
}

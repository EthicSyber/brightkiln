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
    let missing = shape(&mut font, '\u{100}'); // no glyph: the placeholder box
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

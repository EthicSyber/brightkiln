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

/// The characters bk_sans covers (0.35): ASCII, Latin-1, Latin Extended-A, monotonic Greek, Cyrillic (U+0400
/// to U+045F, Ґ ґ and the letters of living languages), and the marks, punctuation and symbols listed in dev/plan.md.
const COVERAGE: &[(u32, u32)] = &[
    (0x20, 0x7E),
    (0xA0, 0x17F),
    (0x192, 0x192),
    (0x218, 0x21B),
    (0x237, 0x237),
    (0x2BC, 0x2BC),
    (0x2C6, 0x2C7),
    (0x2D8, 0x2DD),
    (0x300, 0x304),
    (0x306, 0x308),
    (0x30A, 0x30C),
    (0x326, 0x328),
    (0x37A, 0x37A),
    (0x37E, 0x37E),
    (0x384, 0x38A),
    (0x38C, 0x38C),
    (0x38E, 0x3A1),
    (0x3A3, 0x3CE),
    (0x400, 0x45F),
    (0x490, 0x493),
    (0x496, 0x49B),
    (0x4A0, 0x4A3),
    (0x4AA, 0x4AB),
    (0x4AE, 0x4B3),
    (0x4B6, 0x4B7),
    (0x4BA, 0x4BB),
    (0x4C0, 0x4C0),
    (0x4CF, 0x4D3),
    (0x4D6, 0x4D9),
    (0x4E2, 0x4E3),
    (0x4E6, 0x4E9),
    (0x4EE, 0x4F3),
    (0x4F8, 0x4F9),
    (0x2002, 0x2003),
    (0x2007, 0x200A),
    (0x2010, 0x2011),
    (0x2013, 0x2015),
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
    (0x20AF, 0x20AF),
    (0x20B4, 0x20B4),
    (0x20B9, 0x20B9),
    (0x20BD, 0x20BD),
    (0x2116, 0x2116),
    (0x2122, 0x2122),
    (0x2126, 0x2126),
    (0x2190, 0x2195),
    (0x2202, 0x2202),
    (0x2206, 0x2206),
    (0x220F, 0x220F),
    (0x2211, 0x2211),
    (0x2212, 0x2212),
    (0x221A, 0x221A),
    (0x221E, 0x221E),
    (0x222B, 0x222B),
    (0x2248, 0x2248),
    (0x2260, 0x2260),
    (0x2264, 0x2265),
    (0x25A0, 0x25A1),
    (0x25B2, 0x25B2),
    (0x25B6, 0x25B6),
    (0x25BC, 0x25BC),
    (0x25C0, 0x25C0),
    (0x25CA, 0x25CA),
    (0x25CB, 0x25CB),
    (0x25CF, 0x25CF),
    (0x25E6, 0x25E6),
    (0x2713, 0x2715),
    (0x2717, 0x2717),
    (0xFB01, 0xFB02),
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
    // font gave before it grew past ASCII (0.35), so text in plain ASCII lays out and draws exactly as it did.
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

/// Characters drawn exactly as another one, in pairs of strings read side by side (each character with the one whose
/// shape it reuses): Greek and Cyrillic letters shaped as Latin or Greek ones, and symbols sharing a letter's or a
/// dash's shape.
const TWINS: &[(&str, &str)] = &[
    // Greek.
    ("ΑΒΕΖΗΙΚΜΝΟΡΤΥΧΪΫικμνοϊ\u{387}\u{37E}", "ABEZHIKMNOPTYXÏŸıĸµvoï·;"),
    // Cyrillic.
    ("АВГЕКМНОПРСТФХЅІЈЁЀЇ", "ABΓEKMHOΠPCTΦXSIJËÈÏ"),
    ("аеорсухѕіјёѐїкфћ", "aeopcyxsijëèïĸφħ"),
    ("ҪҫҮүһӀӏӨӐӑӒӓӖӗӦӧӱ", "ÇçYγhIIΘĂăÄäĔĕÖöÿ"),
    // Symbols.
    ("\u{2015}\u{2206}\u{220F}\u{2211}\u{2126}\u{2BC}", "\u{2014}ΔΠΣΩ\u{2019}"),
    // From 0.35: the hyphens and the soft hyphen, Đ.
    ("\u{2010}\u{2011}\u{AD}Đ", "---Ð"),
];

fn twins() -> Vec<(char, char)> {
    let mut out = Vec::new();
    for (a, b) in TWINS {
        assert_eq!(a.chars().count(), b.chars().count(), "{a}");
        out.extend(a.chars().zip(b.chars()));
    }
    out
}

#[test]
fn bk_sans_letters_look_alike_only_as_planned() {
    // Every planned character with ink draws either exactly as its twin or unlike every other one, so a Greek or
    // Cyrillic letter that reuses a Latin shape is that shape, and no letter copied another by mistake.
    let mut font = Font::builtin();
    let white = Color { r: 255, g: 255, b: 255, a: 255 };
    let twins = twins();
    let root = |c: char| twins.iter().find(|t| t.0 == c).map_or(c, |t| t.1);
    let mut seen: std::collections::HashMap<Vec<u8>, char> = std::collections::HashMap::new();
    let planned = planned();
    for &(c, twin) in &twins {
        assert!(planned.contains(&c) && planned.contains(&twin), "{c:?} {twin:?}");
        assert_eq!(root(twin), twin, "{twin:?} is itself a twin");
    }
    for ch in planned.into_iter().filter(|c| !BLANK.contains(&(*c as u32))) {
        let mut s = Surface::new(100, 70);
        font.draw(&mut s, &ch.to_string(), 40, 10, 40.0, white);
        let ink = s.as_bytes().to_vec();
        if let Some(&other) = seen.get(&ink) {
            assert_eq!(root(ch), root(other), "U+{:04X} draws as U+{:04X}", ch as u32, other as u32);
        } else {
            seen.insert(ink, ch);
        }
    }
    for &(c, twin) in &twins {
        assert_eq!(font.measure(&c.to_string(), 40.0), font.measure(&twin.to_string(), 40.0), "{c:?}");
    }
}

/// The printable characters (from U+00A0) of 8-bit code pages bk_sans covers whole; Mac Roman's Apple logo (private
/// use) left out.
const CODE_PAGES: &[(&str, &str)] = &[
    ("Windows-1250", "€‚„…†‡‰Š‹ŚŤŽŹ‘’“”•–—™š›śťžź\u{A0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{AD}®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙"),
    ("Windows-1251", "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–—™љ›њќћџ\u{A0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{AD}®Ї°±Ііґµ¶·ё№є»јЅѕїАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя"),
    ("Windows-1252", "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ\u{A0}¡¢£¤¥¦§¨©ª«¬\u{AD}®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖ×ØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõö÷øùúûüýþÿ"),
    ("Windows-1253", "€‚ƒ„…†‡‰‹‘’“”•–—™›\u{A0}΅Ά£¤¥¦§¨©«¬\u{AD}®―°±²³΄µ¶·ΈΉΊ»Ό½ΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ"),
    ("Windows-1254", "€‚ƒ„…†‡ˆ‰Š‹Œ‘’“”•–—˜™š›œŸ\u{A0}¡¢£¤¥¦§¨©ª«¬\u{AD}®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏĞÑÒÓÔÕÖ×ØÙÚÛÜİŞßàáâãäåæçèéêëìíîïğñòóôõö÷øùúûüışÿ"),
    ("Windows-1257", "€‚„…†‡‰‹¨ˇ¸‘’“”•–—™›¯˛\u{A0}¢£¤¦§Ø©Ŗ«¬\u{AD}®Æ°±²³´µ¶·ø¹ŗ»¼½¾æĄĮĀĆÄÅĘĒČÉŹĖĢĶĪĻŠŃŅÓŌÕÖ×ŲŁŚŪÜŻŽßąįāćäåęēčéźėģķīļšńņóōõö÷ųłśūüżž˙"),
    ("Mac Roman", "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{A0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ"),
    ("Mac Cyrillic", "АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ†°Ґ£§•¶І®©™Ђђ≠Ѓѓ∞±≤≥іµґЈЄєЇїЉљЊњјЅ¬√ƒ≈∆«»…\u{A0}ЋћЌќѕ–—“”‘’÷„ЎўЏџ№Ёёяабвгдежзийклмнопрстуфхцчшщъыьэю€"),
    ("Mac Greek", "Ä¹²É³ÖÜ΅àâä΄¨çéèêë£™îï•½‰ôö¦€ùûü†ΓΔΘΛΞΠß®©ΣΪ§≠°·Α±≤≥¥ΒΕΖΗΙΚΜΦΫΨΩάΝ¬ΟΡ≈Τ«»…\u{A0}ΥΧΆΈœ–―“”‘’÷ΉΊΌΎέήίόΏύαβψδεφγηιξκλμνοπώρστθωςχυζϊϋΐΰ\u{AD}"),
    ("ISO 8859-5", "\u{A0}ЁЂЃЄЅІЇЈЉЊЋЌ\u{AD}ЎЏАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя№ёђѓєѕіїјљњћќ§ўџ"),
    ("ISO 8859-7", "\u{A0}‘’£€₯¦§¨©ͺ«¬\u{AD}―°±²³΄΅Ά·ΈΉΊ»Ό½ΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ"),
];

#[test]
fn bk_sans_covers_whole_code_pages() {
    let face = brightkiln::font::Face::new(Font::builtin_bytes().to_vec(), 0).unwrap();
    for (page, chars) in CODE_PAGES {
        let missing: String = chars.chars().filter(|&c| face.glyph(c).is_none()).collect();
        assert!(missing.is_empty(), "{page}: {missing:?}");
    }
}

#[test]
fn bk_sans_fits_its_budget() {
    // The built-in font stays under 64 KB (it is in every build of the library).
    assert!(Font::builtin_bytes().len() < 64 * 1024, "{} bytes", Font::builtin_bytes().len());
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

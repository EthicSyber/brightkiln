//! The text guide's pictures and bk_sans's coverage table (`docs/text.md`): the pictures in `docs/images/text` are
//! what these tests draw, byte for byte, and the table is what bk_sans maps. `BK_BLESS=1` writes both again.

use brightkiln::font::Face;
use brightkiln::imageio::encode_png;
use brightkiln::text::{FontSet, LayoutOptions, RichText, Style};
use brightkiln::unicode::{self, GeneralCategory};
use brightkiln::{Color, Font, Surface};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn bless() -> bool {
    std::env::var_os("BK_BLESS").is_some()
}

/// Checks a picture against `docs/images/text/<name>` (writes it with `BK_BLESS=1`).
fn check_picture(name: &str, s: &Surface) {
    let png = encode_png(s).unwrap();
    let path = root().join("docs/images/text").join(name);
    if bless() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &png).unwrap();
    }
    let kept = fs::read(&path).unwrap_or_else(|_| panic!("docs/images/text/{name} is missing (BK_BLESS=1 writes it)"));
    assert!(kept == png, "docs/images/text/{name} differs from what is drawn (BK_BLESS=1 writes it again)");
}

/// The characters bk_sans maps.
fn bk_sans_chars() -> BTreeSet<char> {
    let face = Face::new(Font::builtin_bytes(), 0).unwrap();
    let mut chars = BTreeSet::new();
    face.for_each_mapping(|c, _| {
        chars.insert(c);
    });
    chars
}

/// Rich text of lines, each a list of (text, CSS) pieces over a root style.
fn rich(root: &str, lines: &[&[(&str, &str)]]) -> RichText {
    let mut text = String::new();
    let mut spans = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        for (piece, css) in line.iter() {
            let start = text.len();
            text.push_str(piece);
            if !css.is_empty() {
                spans.push((start..text.len(), Style::from_css(css).unwrap()));
            }
        }
    }
    let mut r = RichText::new(&text, Style::from_css(root).unwrap());
    for (range, style) in spans {
        r.push_span(range, style).unwrap();
    }
    r
}

/// Lays rich text out and draws it on white, `pad` pixels from the edges.
fn picture(r: &RichText, pad: u32) -> Surface {
    let set = FontSet::new();
    let layout = set.layout(r, &LayoutOptions::new());
    let (w, h) = layout.size();
    let mut s = Surface::new(w.ceil() as u32 + 2 * pad, h.ceil() as u32 + 2 * pad);
    s.fill(Color::new(255, 255, 255, 255));
    layout.draw(&set, &mut s, pad as i32, pad as i32);
    s
}

const SPECIMEN: &[&[(&str, &str)]] = &[
    &[("bk_sans", "font-size: 34px; color: #7a2e12")],
    &[
        ("Regular", ""),
        ("  ·  ", "color: #9a9a9a"),
        ("Bold", "font-weight: bold"),
        ("  ·  ", "color: #9a9a9a"),
        ("Italic", "font-style: italic"),
        ("  ·  ", "color: #9a9a9a"),
        ("Bold italic", "font-weight: bold; font-style: italic"),
        ("  (synthesized)", "color: #9a9a9a; font-size: 14px"),
    ],
    &[("The quick brown fox jumps over the lazy dog. 0123456789 (&) {…} [@#%]", "font-size: 16px")],
    &[
        ("Latin  ", "color: #9a9a9a; font-size: 14px"),
        ("Àà Çç Ðð Éé Ïï Ññ Øø Þþ ß Ăă Ęę Ğğ İı Łł Ňň Őő Œœ Řř Şş Ș ș Țț Ůů Žž", ""),
    ],
    &[
        ("Greek  ", "color: #9a9a9a; font-size: 14px"),
        ("Ελληνικά · ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ αβγδεζηθικλμνξοπρσςτυφχψω ά έ ΰ", ""),
    ],
    &[
        ("Cyrillic  ", "color: #9a9a9a; font-size: 14px"),
        ("Кириллица · Українська · Қазақша · Ўзбек · Ђђ Љљ Њњ Ћћ Џџ Ґґ Ёё Її №", ""),
    ],
    &[
        ("Symbols  ", "color: #9a9a9a; font-size: 14px"),
        ("€ £ ¥ ₹ ₽ ₴ ™ © ® § ¶ † ‡ • … ‰ ″ ↔ ↕ √ ∞ ≈ ≠ ≤ ≥ ∑ ∫ Ω ✓ ✗ ● ○ ■ □ ▲ ▶", ""),
    ],
];

const DECORATIONS: &[&[(&str, &str)]] = &[
    &[("solid underline", "text-decoration: underline")],
    &[("double underline", "text-decoration: underline double #c0392b")],
    &[("dotted underline", "text-decoration: underline dotted #2471a3")],
    &[("dashed underline", "text-decoration: underline dashed #1e8449")],
    &[("wavy underline", "text-decoration: underline wavy #c0392b")],
    &[("an overline", "text-decoration: overline")],
    &[("a line-through", "text-decoration: line-through #7a2e12; text-decoration-thickness: 2px")],
];

#[test]
fn the_specimen_draws_only_characters_bk_sans_has() {
    let chars = bk_sans_chars();
    for line in SPECIMEN {
        for (piece, _) in line.iter() {
            for c in piece.chars() {
                assert!(chars.contains(&c), "bk_sans has no {c:?} (U+{:04X})", c as u32);
            }
        }
    }
}

#[test]
fn the_guides_pictures_are_what_is_drawn() {
    check_picture("specimen.png", &picture(&rich("font-size: 20px; color: #1b1b1b; line-height: 1.5", SPECIMEN), 12));
    check_picture(
        "decorations.png",
        &picture(&rich("font-size: 20px; color: #1b1b1b; line-height: 1.6", DECORATIONS), 12),
    );
}

/// The Unicode blocks bk_sans has characters in, in order.
const BLOCKS: &[(&str, u32, u32)] = &[
    ("Basic Latin", 0x0000, 0x007F),
    ("Latin-1 Supplement", 0x0080, 0x00FF),
    ("Latin Extended-A", 0x0100, 0x017F),
    ("Latin Extended-B", 0x0180, 0x024F),
    ("IPA Extensions", 0x0250, 0x02AF),
    ("Spacing Modifier Letters", 0x02B0, 0x02FF),
    ("Combining Diacritical Marks", 0x0300, 0x036F),
    ("Greek and Coptic", 0x0370, 0x03FF),
    ("Cyrillic", 0x0400, 0x04FF),
    ("General Punctuation", 0x2000, 0x206F),
    ("Superscripts and Subscripts", 0x2070, 0x209F),
    ("Currency Symbols", 0x20A0, 0x20CF),
    ("Letterlike Symbols", 0x2100, 0x214F),
    ("Number Forms", 0x2150, 0x218F),
    ("Arrows", 0x2190, 0x21FF),
    ("Mathematical Operators", 0x2200, 0x22FF),
    ("Geometric Shapes", 0x25A0, 0x25FF),
    ("Dingbats", 0x2700, 0x27BF),
    ("Alphabetic Presentation Forms", 0xFB00, 0xFB4F),
    ("Specials", 0xFFF0, 0xFFFF),
];

/// Characters a font can show: assigned, and not a control, surrogate or private use code point.
fn showable(c: char) -> bool {
    !matches!(
        unicode::general_category(c),
        GeneralCategory::Unassigned
            | GeneralCategory::Control
            | GeneralCategory::Surrogate
            | GeneralCategory::PrivateUse
    )
}

/// The guide's table: one row per block bk_sans has a character in.
fn coverage_table() -> String {
    let chars = bk_sans_chars();
    let mut out = String::from("| Block | Range | Characters |\n|---|---|---|\n");
    let mut listed = 0;
    for &(name, a, b) in BLOCKS {
        let block: Vec<char> = (a..=b).filter_map(char::from_u32).collect();
        let has = block.iter().filter(|c| chars.contains(c)).count();
        if has == 0 {
            continue;
        }
        listed += has;
        let of = block.iter().filter(|&&c| showable(c)).count();
        out += &format!("| {name} | U+{a:04X} to U+{b:04X} | {has} of {of} |\n");
    }
    let outside: Vec<String> = chars
        .iter()
        .filter(|&&c| !BLOCKS.iter().any(|&(_, a, b)| (a..=b).contains(&(c as u32))))
        .map(|&c| format!("U+{:04X}", c as u32))
        .collect();
    assert!(outside.is_empty(), "bk_sans maps characters in no block of the table: {outside:?} (add their blocks)");
    out += &format!("\n{listed} characters in all.\n");
    out
}

#[test]
fn the_coverage_table_is_what_bk_sans_maps() {
    const START: &str = "<!-- bk_sans coverage: written by tests/text_guide.rs (BK_BLESS=1) -->\n";
    const END: &str = "<!-- end of bk_sans coverage -->";
    let path = root().join("docs/text.md");
    let guide = fs::read_to_string(&path).unwrap();
    let a = guide.find(START).expect("the guide's coverage start marker") + START.len();
    let b = a + guide[a..].find(END).expect("the guide's coverage end marker");
    let table = coverage_table();
    if bless() {
        fs::write(&path, format!("{}{}{}", &guide[..a], table, &guide[b..])).unwrap();
        return;
    }
    assert!(guide[a..b] == table, "docs/text.md's coverage table is not bk_sans's (BK_BLESS=1 writes it):\n{table}");
}

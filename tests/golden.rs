//! Golden-image tests. Regenerate with: BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test golden
use brightkiln::{imageio, Color, Font, Rect, Surface};
use std::path::PathBuf;

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.png"))
}

/// Compare against the stored PNG. `tol` is the allowed max per-channel difference.
fn check(name: &str, actual: &Surface, tol: u8) {
    let path = golden_path(name);
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(actual).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(
        &std::fs::read(&path)
            .unwrap_or_else(|_| panic!("missing golden {path:?}; run with BRIGHTKILN_UPDATE_GOLDEN=1 to create it")),
    )
    .unwrap();
    match actual.diff(&expected) {
        Some((max, _)) if max <= tol => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join(format!("{name}.png")), imageio::encode_png(actual).unwrap()).ok();
            panic!("golden mismatch for {name}: {other:?} (tolerance {tol}); actual saved to target/golden-failures");
        }
    }
}

const fn c(r: u8, g: u8, b: u8) -> Color {
    Color::new(r, g, b, 255)
}

#[test]
fn shapes() {
    let mut s = Surface::new(160, 120);
    s.fill(c(18, 20, 32));
    s.rect(Rect { x: 8, y: 8, w: 40, h: 28 }, c(220, 70, 70));
    s.rect_outline(Rect { x: 56, y: 8, w: 40, h: 28 }, 3, c(240, 200, 80));
    s.circle(28, 70, 20, c(80, 200, 140));
    s.circle_outline(76, 70, 20, c(120, 160, 255));
    s.line(104, 8, 152, 40, c(255, 255, 255));
    s.line_thick(104, 50, 152, 70, 6.0, c(200, 120, 255));
    s.polygon(&[(120, 80), (130, 110), (100, 90), (140, 90), (110, 110)], c(255, 160, 40));
    s.circle(60, 40, 30, Color::new(255, 255, 255, 90)); // translucent overlap
    check("shapes", &s, 0);
}

#[test]
fn text() {
    let mut font = Font::from_bytes(include_bytes!("assets/DejaVuSans.ttf")).unwrap();
    let mut s = Surface::new(220, 110);
    s.fill(c(250, 250, 245));
    font.draw(&mut s, "Hello, kiln!", 8, 6, 24.0, c(20, 20, 20));
    font.draw(&mut s, "Second line\nthird (16px)", 8, 44, 16.0, c(30, 60, 160));
    let (w, h) = font.measure("Hello, kiln!", 24.0);
    assert!((100..200).contains(&w) && (24..40).contains(&h), "measure gave {w}x{h}");
    check("text", &s, 4); // small tolerance for cross-platform float differences
}

#[test]
fn blit_alpha_sprite() {
    let mut bg = Surface::new(64, 64);
    bg.fill(c(40, 40, 60));
    let mut sprite = Surface::new(24, 24);
    sprite.circle(12, 12, 11, Color::new(255, 220, 80, 200));
    bg.blit(&sprite, 10, 10);
    bg.blit(&sprite, 40, 50); // partially off-screen
    bg.blit(&sprite, -12, -12);
    check("blit_alpha_sprite", &bg, 0);
}

/// Rich text laid out and drawn (piece 0.35 4b2): wrapping and justification with spans of other weights, styles,
/// colours, sizes and fonts (synthesized bold and oblique on bk_sans, Greek and Cyrillic in bk_sans since 5b), the
/// four alignments, the five decoration styles on each line kind, tabs, letter spacing and a mandatory break.
fn rich_text_scene() -> Surface {
    use brightkiln::text::{
        Align, DecorationLine, DecorationStyle, DecorationThickness, FontSet, FontStyle, FontWeight, LayoutOptions,
        Length, RichText, Style,
    };
    let mut set = FontSet::new();
    set.add_bytes(include_bytes!("assets/DejaVuSans.ttf")).unwrap();
    assert!(set.push_fallback("DejaVu Sans"));
    let mut s = Surface::new(400, 300);
    s.fill(c(250, 250, 245));
    let ink = [0.08, 0.08, 0.1, 1.0];

    // A justified paragraph with spans.
    let text =
        "The quick brown fox jumps over the lazy dog: bold, slanted, red, big, DejaVu, Ελληνικά and Русский text.";
    let mut p = RichText::new(text, Style::new().size_px(14.0).color(ink));
    let at = |w: &str| text.find(w).unwrap()..text.find(w).unwrap() + w.len();
    p.push_span(at("bold"), Style::new().weight(FontWeight::bold())).unwrap();
    p.push_span(at("slanted"), Style::new().style(FontStyle::Italic)).unwrap();
    p.push_span(at("red"), Style::new().color([0.8, 0.1, 0.1, 1.0])).unwrap();
    p.push_span(at("big"), Style::new().size_px(22.0)).unwrap();
    p.push_span(at("DejaVu"), Style::new().family("DejaVu Sans")).unwrap();
    let l = set.layout(&p, &LayoutOptions::new().width(190.0).align(Align::Justify));
    s.rect(Rect { x: 8, y: 8, w: 190, h: l.size().1.ceil() as i32 }, c(232, 236, 245));
    l.draw(&set, &mut s, 8, 8);

    // The four alignments in a 180 px box.
    for (i, align) in [Align::Start, Align::End, Align::Center, Align::Justify].into_iter().enumerate() {
        let y = 8 + i as i32 * 38;
        s.rect(Rect { x: 210, y, w: 180, h: 34 }, c(236, 240, 230));
        let t = RichText::new(
            &format!("{align:?}: some words to wrap over two lines"),
            Style::new().size_px(13.0).color(ink),
        );
        set.layout(&t, &LayoutOptions::new().width(180.0).align(align)).draw(&set, &mut s, 210, y);
    }

    // The decoration styles, each on a line kind.
    let styles = [
        (DecorationStyle::Solid, DecorationLine::underline(), [0.1, 0.4, 0.8, 1.0]),
        (DecorationStyle::Double, DecorationLine::underline(), [0.7, 0.2, 0.2, 1.0]),
        (DecorationStyle::Dotted, DecorationLine::overline(), [0.2, 0.6, 0.2, 1.0]),
        (DecorationStyle::Dashed, DecorationLine::line_through(), [0.5, 0.2, 0.6, 1.0]),
        (DecorationStyle::Wavy, DecorationLine::underline(), [0.9, 0.4, 0.0, 1.0]),
    ];
    for (i, (style, line, color)) in styles.into_iter().enumerate() {
        let mut t = RichText::new(&format!("{style:?} decoration, gjpqy"), Style::new().size_px(16.0).color(ink));
        t.push_span(0..t.text().len(), Style::new().decoration(line).decoration_style(style).decoration_color(color))
            .unwrap();
        set.layout(&t, &LayoutOptions::new()).draw(&set, &mut s, 8 + (i as i32 % 2) * 200, 170 + (i as i32 / 2) * 30);
    }
    // Thick double line-through in DejaVu Sans, and an overline across two spans.
    let mut t = RichText::new("thick double", Style::new().family("DejaVu Sans").size_px(16.0).color(ink));
    t.push_span(
        0..12,
        Style::new()
            .decoration(DecorationLine { underline: false, overline: true, line_through: true })
            .decoration_style(DecorationStyle::Double)
            .decoration_thickness(DecorationThickness::Length(Length::Px(2.0))),
    )
    .unwrap();
    t.push_span(6..12, Style::new().color([0.1, 0.5, 0.5, 1.0])).unwrap();
    set.layout(&t, &LayoutOptions::new()).draw(&set, &mut s, 208, 230);

    // Tabs, letter spacing and a mandatory break.
    let t = RichText::new("a\tb\tc\nspaced out", Style::new().size_px(14.0).letter_spacing(Length::Px(3.0)).color(ink));
    set.layout(&t, &LayoutOptions::new().tab_size(4.0)).draw(&set, &mut s, 8, 255);
    s
}

#[test]
fn rich_text() {
    check("rich_text", &rich_text_scene(), 4);
}

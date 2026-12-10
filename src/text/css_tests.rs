use super::*;
use crate::rng::Rng;

fn css(s: &str) -> Style {
    Style::from_css(s).unwrap_or_else(|e| panic!("{s}: {e}"))
}

fn fails(s: &str, at: usize) {
    match Style::from_css(s) {
        Ok(v) => panic!("{s} read as {v:?}"),
        Err(e) => assert!(e.message().ends_with(&format!("(at byte {at})")), "{s}: {e}"),
    }
}

#[test]
fn every_property_reads() {
    let s = css("font-family: \"Fira Sans\", Open   Sans, SANS-SERIF; font-size: 150%; font-weight: bold; \
                 font-style: oblique -10deg; font-stretch: condensed; color: rebeccapurple; line-height: 1.5; \
                 letter-spacing: 0.1em; text-decoration-line: underline line-through; \
                 text-decoration-color: currentColor; text-decoration-style: wavy; \
                 text-decoration-thickness: from-font;");
    assert_eq!(
        s.font_family,
        Some(vec![
            Family::Named("Fira Sans".into()),
            Family::Named("Open Sans".into()),
            Family::Generic(Generic::SansSerif)
        ])
    );
    assert_eq!(s.font_size, Some(FontSize::Em(1.5)));
    assert_eq!(s.font_weight, Some(FontWeight::Absolute(700.0)));
    assert_eq!(s.font_style, Some(FontStyle::Oblique(-10.0)));
    assert_eq!(s.font_stretch, Some(75.0));
    assert_eq!(s.color, Some([102.0 / 255.0, 51.0 / 255.0, 153.0 / 255.0, 1.0]));
    assert_eq!(s.line_height, Some(LineHeight::Number(1.5)));
    assert_eq!(s.letter_spacing, Some(Length::Em(0.1)));
    assert_eq!(s.text_decoration_line, Some(DecorationLine { underline: true, overline: false, line_through: true }));
    assert_eq!(s.text_decoration_color, None);
    assert_eq!(s.text_decoration_style, Some(DecorationStyle::Wavy));
    assert_eq!(s.text_decoration_thickness, Some(DecorationThickness::FromFont));
}

#[test]
fn colours_read_in_every_form() {
    let c = |v: &str| css(&format!("color: {v}")).color.unwrap();
    let b = |v: u32| v as f32 / 255.0;
    assert_eq!(c("#f00"), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(c("#F008"), [1.0, 0.0, 0.0, b(0x88)]);
    assert_eq!(c("#102030"), [b(16), b(32), b(48), 1.0]);
    assert_eq!(c("#10203040"), [b(16), b(32), b(48), b(64)]);
    assert_eq!(c("rgb(16, 32, 48)"), [b(16), b(32), b(48), 1.0]);
    assert_eq!(c("rgba(16,32,48,0.5)"), [b(16), b(32), b(48), 0.5]);
    assert_eq!(c("rgb(16 32 48 / 50%)"), [b(16), b(32), b(48), 0.5]);
    assert_eq!(c("rgb(300 -5 100%)"), [1.0, 0.0, 1.0, 1.0]);
    assert_eq!(c("color(srgb 0.1 0.2 0.3)"), [0.1, 0.2, 0.3, 1.0]);
    assert_eq!(c("color(srgb 0.1 0.2 0.3 / 0.25)"), [0.1, 0.2, 0.3, 0.25]);
    assert_eq!(c("Transparent"), [0.0; 4]);
    assert_eq!(c("white"), [1.0; 4]);
    for (name, _) in NAMED {
        c(name);
    }
    assert!(NAMED.windows(2).all(|w| w[0].0 < w[1].0));
}

#[test]
fn errors_say_where() {
    fails("font-size: 12pt", 11);
    fails("font-size: -1px", 11);
    fails("color: #12345", 7);
    fails("color: currentcolor", 7);
    fails("color: nocolour", 7);
    fails("color: color(srgb 1.5 0 0)", 18);
    fails("color: color(display-p3 1 0 0)", 7);
    fails("font-weight: 0", 13);
    fails("font-weight: 1001", 13);
    fails("font-style: oblique 91deg", 20);
    fails("font-size: 1px; float: left", 16);
    fails("font-size 12px", 0);
    fails("font-family: \"a", 13);
    fails("font-family: a,, b", 15);
    fails("font-family: 1x", 13);
    fails("line-height: -1", 13);
    fails("text-decoration-line: underline underline", 32);
    fails("text-decoration: underline wavy dotted", 32);
    fails("color: rgb(1, 2)", 7);
    fails("font-size: 1e40px", 11);
    fails("font-size:", 0);
    fails("x: y", 0);
}

#[test]
fn the_shorthand_sets_every_longhand() {
    let s = css("text-decoration: wavy underline red 2px");
    assert_eq!(s.text_decoration_line, Some(DecorationLine::underline()));
    assert_eq!(s.text_decoration_style, Some(DecorationStyle::Wavy));
    assert_eq!(s.text_decoration_color, Some([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(s.text_decoration_thickness, Some(DecorationThickness::Length(Length::Px(2.0))));
    let s = css("text-decoration: none");
    assert_eq!(s.text_decoration_line, Some(DecorationLine::none()));
    assert_eq!(s.text_decoration_style, Some(DecorationStyle::Solid));
    assert_eq!(s.text_decoration_thickness, Some(DecorationThickness::Auto));
}

#[test]
fn names_with_quotes_escapes_and_controls_round_trip() {
    for n in ["a\"b", "a'b", "back\\slash", "tab\tand\u{1}", "\u{7f} x", "café, bold", "sans-serif", "x\u{1} ab"] {
        let s = Style { font_family: Some(vec![Family::Named(n.into())]), ..Style::new() };
        assert_eq!(Style::from_css(&s.to_css()).unwrap(), s, "{}", s.to_css());
    }
    assert_eq!(css("font-family: \"\\41 b\"").font_family, Some(vec![Family::Named("Ab".into())]));
    assert_eq!(css("font-family: 'x;y'").font_family, Some(vec![Family::Named("x;y".into())]));
}

fn random_style(r: &mut Rng) -> Style {
    let num = |r: &mut Rng, a: f32, b: f32| {
        if r.chance(0.3) {
            (r.range(a, b) * 4.0).round() / 4.0
        } else {
            // any bits of a float in range: the shortest decimals still read back exactly
            (f32::from_bits(r.next_u32() & 0x3fff_ffff) * r.range(1.0, 2048.0)).clamp(a, b)
        }
    };
    let len = |r: &mut Rng, a: f32, b: f32| {
        let v = r.range(a, b);
        if r.chance(0.5) {
            Length::Px(v)
        } else {
            Length::Em(v / 16.0)
        }
    };
    let col = |r: &mut Rng| -> Rgba {
        if r.chance(0.5) {
            [0, 1, 2, 3].map(|_| r.below(256) as f32 / 255.0)
        } else {
            [0, 1, 2, 3].map(|_| r.next_f32())
        }
    };
    let mut s = Style::new();
    if r.chance(0.5) {
        let g = Generic::all();
        let n = 1 + r.below(3);
        s.font_family = Some(
            (0..n)
                .map(|_| {
                    if r.chance(0.3) {
                        Family::Generic(g[r.below(g.len() as u32) as usize])
                    } else {
                        let chars: String =
                            (0..1 + r.below(8)).map(|_| char::from_u32(32 + r.below(200)).unwrap_or('x')).collect();
                        Family::Named(chars)
                    }
                })
                .collect(),
        );
    }
    if r.chance(0.5) {
        let v = num(r, 0.0, 4096.0);
        s.font_size = Some(if r.chance(0.5) { FontSize::Px(v) } else { FontSize::Em(v / 64.0) });
    }
    if r.chance(0.5) {
        s.font_weight = Some(match r.below(3) {
            0 => FontWeight::Bolder,
            1 => FontWeight::Lighter,
            _ => FontWeight::Absolute(num(r, 1.0, 1000.0)),
        });
    }
    if r.chance(0.5) {
        s.font_style = Some(match r.below(3) {
            0 => FontStyle::Normal,
            1 => FontStyle::Italic,
            _ => FontStyle::Oblique(r.range(-90.0, 90.0)),
        });
    }
    if r.chance(0.5) {
        s.font_stretch = Some(r.range(0.0, 300.0));
    }
    if r.chance(0.5) {
        s.color = Some(col(r));
    }
    if r.chance(0.5) {
        s.line_height = Some(match r.below(3) {
            0 => LineHeight::Normal,
            1 => LineHeight::Number(r.range(0.0, 8.0)),
            _ => LineHeight::Length(len(r, 0.0, 200.0)),
        });
    }
    if r.chance(0.5) {
        s.letter_spacing = Some(len(r, -20.0, 20.0));
    }
    if r.chance(0.5) {
        s.text_decoration_line =
            Some(DecorationLine { underline: r.chance(0.5), overline: r.chance(0.5), line_through: r.chance(0.5) });
    }
    if r.chance(0.3) {
        s.text_decoration_color = Some(col(r));
    }
    if r.chance(0.3) {
        let k = [
            DecorationStyle::Solid,
            DecorationStyle::Double,
            DecorationStyle::Dotted,
            DecorationStyle::Dashed,
            DecorationStyle::Wavy,
        ];
        s.text_decoration_style = Some(k[r.below(5) as usize]);
    }
    if r.chance(0.3) {
        s.text_decoration_thickness = Some(match r.below(3) {
            0 => DecorationThickness::Auto,
            1 => DecorationThickness::FromFont,
            _ => DecorationThickness::Length(len(r, 0.0, 30.0)),
        });
    }
    s
}

#[test]
fn styles_round_trip_through_their_css() {
    let mut r = Rng::new(35);
    for _ in 0..4000 {
        let s = random_style(&mut r);
        let text = s.to_css();
        assert_eq!(Style::from_css(&text).as_ref(), Ok(&s), "{text}");
        assert!(s.is_valid());
    }
    assert_eq!(Style::new().to_css(), "");
    assert_eq!(css(""), Style::new());
}

#[test]
fn styles_outside_the_ranges_are_not_valid() {
    for s in [
        Style::new().size_px(f32::NAN),
        Style::new().size_px(-1.0),
        Style::new().color([1.5, 0.0, 0.0, 1.0]),
        Style::new().color([f32::INFINITY, 0.0, 0.0, 1.0]),
        Style::new().weight(FontWeight::Absolute(0.5)),
        Style::new().style(FontStyle::Oblique(120.0)),
        Style::new().line_height(LineHeight::Number(-1.0)),
        Style::new().family("\"\""),
        Style { font_family: Some(vec![Family::Named(String::new())]), ..Style::new() },
    ] {
        assert!(!s.is_valid(), "{s:?}");
    }
}

#[test]
fn edits_keep_spans_nested_and_in_the_text() {
    use super::super::style::RichText;
    let mut r = Rng::new(7);
    for _ in 0..2000 {
        let mut t = RichText::plain("abcdéfghij klmnop");
        for _ in 0..r.below(6) {
            let n = t.text().len() as u32;
            let (a, b) = (r.below(n + 1) as usize, r.below(n + 1) as usize);
            let (a, b) = (a.min(b), a.max(b));
            let _ = t.push_span(a..b, Style::new().size_px(r.below(40) as f32));
        }
        for _ in 0..4 {
            let n = t.text().len() as u32;
            let (a, b) = (r.below(n + 1) as usize, r.below(n + 1) as usize);
            let (a, b) = (a.min(b), a.max(b));
            let ins = ["", "x", "ünï", "  "][r.below(4) as usize];
            let before = t.clone();
            match t.replace_range(a..b, ins) {
                Ok(()) => {
                    let mut back = RichText::plain(t.text());
                    for s in t.spans() {
                        assert!(!s.range.is_empty());
                        back.push_span(s.range.clone(), s.style.clone()).unwrap();
                    }
                }
                Err(_) => assert_eq!(t, before),
            }
        }
    }
}

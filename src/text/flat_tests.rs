//! Flat styles against nested spans (0.36 2b2a1).

use super::*;
use crate::text::{DecorationStyle, Family, FontStyle, Rgba};

/// A small random generator (xorshift).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }

    fn unit(&mut self) -> f32 {
        self.below(1001) as f32 / 1000.0
    }
}

fn length(r: &mut Rng) -> Length {
    if r.below(2) == 0 {
        Length::Px(r.unit() * 8.0)
    } else {
        Length::Em(r.unit())
    }
}

/// A random style setting some of the properties, with values in the ranges people use.
fn style(r: &mut Rng) -> Style {
    let mut s = Style::new();
    if r.below(3) == 0 {
        s.font_family = Some(Family::parse_list(["serif", "bk_sans", "monospace"][r.below(3) as usize]));
    }
    if r.below(2) == 0 {
        s.font_size = Some(if r.below(2) == 0 {
            FontSize::Px(4.0 + r.unit() * 60.0)
        } else {
            FontSize::Em(0.5 + r.unit() * 2.0)
        });
    }
    if r.below(2) == 0 {
        s.font_weight = Some(match r.below(3) {
            0 => FontWeight::Bolder,
            1 => FontWeight::Lighter,
            _ => FontWeight::Absolute((1 + r.below(1000)) as f32),
        });
    }
    if r.below(3) == 0 {
        s.font_style = Some([FontStyle::Normal, FontStyle::Italic, FontStyle::Oblique(10.0)][r.below(3) as usize]);
    }
    if r.below(4) == 0 {
        s.font_stretch = Some(50.0 + r.unit() * 150.0);
    }
    if r.below(2) == 0 {
        let c: Rgba = [r.unit(), r.unit(), r.unit(), 1.0];
        s.color = Some(c);
    }
    if r.below(3) == 0 {
        s.line_height = Some(match r.below(3) {
            0 => LineHeight::Normal,
            1 => LineHeight::Number(0.5 + r.unit() * 2.0),
            _ => LineHeight::Length(length(r)),
        });
    }
    if r.below(3) == 0 {
        s.letter_spacing = Some(length(r));
    }
    if r.below(3) == 0 {
        s.text_decoration_line = Some(match r.below(4) {
            0 => DecorationLine::none(),
            1 => DecorationLine::underline(),
            2 => DecorationLine::line_through(),
            _ => DecorationLine::overline(),
        });
        if r.below(2) == 0 {
            s.text_decoration_color = Some([r.unit(), 0.0, 0.0, 1.0]);
        }
        if r.below(2) == 0 {
            s.text_decoration_style = Some(DecorationStyle::Dashed);
        }
        if r.below(2) == 0 {
            s.text_decoration_thickness = Some(DecorationThickness::Length(length(r)));
        }
    }
    s
}

#[test]
fn nested_spans_fold_into_flat_styles_that_look_the_same() {
    for seed in 1..3000u64 {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let n = 12usize;
        let mut rich = RichText::new(&"abcdefghijkl"[..n], style(&mut r));
        // Up to four spans, each inside the one before or after it.
        let (mut a, mut b) = (0usize, n);
        for _ in 0..1 + r.below(4) {
            let tag = if r.below(3) == 0 { 1 + r.below(3) } else { 0 };
            rich.push_tagged_span(a..b, style(&mut r), tag).unwrap();
            let na = a + r.below((b - a) as u64 / 2 + 1) as usize;
            let nb = b - r.below(((b - na) as u64) / 2 + 1) as usize;
            (a, b) = (na, nb.max(na));
        }
        let flat = flatten(&rich);
        check_same_look(&rich, &flat).unwrap_or_else(|m| panic!("seed {seed}: {m}\n{rich:?}"));
        // Flat: no span inside another.
        let spans = flat.spans();
        for (i, x) in spans.iter().enumerate() {
            for y in &spans[i + 1..] {
                assert!(x.range.end <= y.range.start || y.range.end <= x.range.start, "seed {seed}: {spans:?}");
            }
        }
    }
}

#[test]
fn relative_values_stay_relative_to_the_root() {
    let root = Style::new().size_px(10.0).weight(FontWeight::Absolute(300.0)).compute(&Computed::default());
    let outer = nest(&Style::new(), &Style::new().size_em(2.0).weight(FontWeight::Bolder), &root);
    let inner = nest(&outer, &Style::new().size_em(1.5).letter_spacing(Length::Em(0.5)), &root);
    assert_eq!(inner.font_size, Some(FontSize::Em(3.0)));
    assert_eq!(inner.font_weight, Some(FontWeight::Absolute(400.0))); // bolder than 300
    assert_eq!(inner.letter_spacing, Some(Length::Em(0.5)));
    // An em length of the outer span's size, for the inner span's size: 1.5 x 2 / 3.
    let lh = nest(&Style::new(), &Style::new().size_em(2.0).line_height(LineHeight::Length(Length::Em(1.5))), &root);
    let lh2 = nest(&lh, &Style::new().size_em(1.5), &root);
    assert_eq!(lh2.line_height, Some(LineHeight::Length(Length::Em(1.0))));
    // Pixels on one side: pixels.
    let px = nest(&lh, &Style::new().size_px(30.0), &root);
    assert_eq!(px.line_height, Some(LineHeight::Length(Length::Px(30.0))));
}

#[test]
fn decorations_join_and_keep_their_colour() {
    let root = Style::new().color([0.0, 0.0, 1.0, 1.0]).compute(&Computed::default());
    let under = Style::new().decoration(DecorationLine::underline());
    let inside = nest(&under, &Style::new().color([1.0, 0.0, 0.0, 1.0]), &root);
    // The underline keeps the outer span's colour (the root's blue), the text goes red.
    assert_eq!(inside.text_decoration_color, Some([0.0, 0.0, 1.0, 1.0]));
    let both = nest(&under, &Style::new().decoration(DecorationLine::line_through()), &root);
    let l = both.text_decoration_line.unwrap();
    assert!(l.underline && l.line_through && !l.overline);
}

#[test]
fn property_names_clear_their_properties() {
    assert_eq!(property_mask(["font-weight"]), Some(1 << 2));
    assert_eq!(property_mask(["Color ", "text-decoration"]), Some((1 << 5) | (0b1111 << 8)));
    assert_eq!(property_mask(["font"]), Some(0b1_1111));
    assert_eq!(property_mask(["colour"]), None);
    let s = Style::new().weight(FontWeight::bold()).color([1.0; 4]);
    assert_eq!(clear(&s, property_mask(["color"]).unwrap()), Style::new().weight(FontWeight::bold()));
    assert_eq!(clear(&s, u16::MAX), Style::new());
}

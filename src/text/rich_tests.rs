//! Tests of the style model, font sets, synthesized faces and shaping (piece 0.35 4a).

use super::*;
use crate::font::{GlyphId, Outline, Segment};
use crate::unicode::Script;
use std::sync::Arc;

const DEJAVU: &[u8] = include_bytes!("../../tests/assets/DejaVuSans.ttf");

/// bk_sans with its `OS/2` weight class, width class and italic / oblique bits changed: a face of another style
/// for matching (its family stays `bk_sans` unless added under another name).
fn variant(weight: u16, width: u16, italic: bool, oblique: bool) -> Face {
    let mut d = Font::builtin_bytes().to_vec();
    let n = u16::from_be_bytes([d[4], d[5]]) as usize;
    let rec = (0..n).map(|i| 12 + i * 16).find(|&r| &d[r..r + 4] == b"OS/2").expect("OS/2");
    let at = u32::from_be_bytes([d[rec + 8], d[rec + 9], d[rec + 10], d[rec + 11]]) as usize;
    d[at + 4..at + 6].copy_from_slice(&weight.to_be_bytes());
    d[at + 6..at + 8].copy_from_slice(&width.to_be_bytes());
    let mut sel = u16::from_be_bytes([d[at + 62], d[at + 63]]) & !(1 | (1 << 6) | (1 << 9));
    if italic {
        sel |= 1;
    }
    if oblique {
        sel |= 1 << 9;
    }
    d[at + 62..at + 64].copy_from_slice(&sel.to_be_bytes());
    Face::new(d, 0).expect("variant")
}

fn computed(style: Style) -> Computed {
    style.compute(&Computed::default())
}

// ---- styles ----

#[test]
fn initial_values() {
    let c = Computed::default();
    assert_eq!(&*c.font_family, [Family::Generic(Generic::SansSerif)]);
    assert_eq!((c.font_size, c.font_weight, c.font_stretch, c.letter_spacing), (16.0, 400.0, 100.0, 0.0));
    assert_eq!(
        (c.font_style, c.line_height, c.color),
        (FontStyle::Normal, ComputedLineHeight::Normal, [0.0, 0.0, 0.0, 1.0])
    );
    assert!(c.decorations.is_empty());
    assert_eq!(computed(Style::new()), c);
}

#[test]
fn inheritance_and_relative_values() {
    let parent = computed(
        Style::new()
            .family("DejaVu Sans, serif")
            .size_px(20.0)
            .weight(FontWeight::Absolute(500.0))
            .style(FontStyle::Italic)
            .stretch(75.0)
            .color([0.5, 0.25, 0.0, 1.0])
            .line_height(LineHeight::Number(1.5))
            .letter_spacing(Length::Em(0.1)),
    );
    assert_eq!(parent.letter_spacing, 2.0);
    let child = Style::new().size_em(1.5).compute(&parent);
    assert_eq!(child.font_size, 30.0);
    assert_eq!(child.font_family, parent.font_family);
    assert_eq!((child.font_weight, child.font_style, child.font_stretch), (500.0, FontStyle::Italic, 75.0));
    assert_eq!(child.color, [0.5, 0.25, 0.0, 1.0]);
    // A number inherits as a factor; letter spacing as pixels (the parent's em, not the child's).
    assert_eq!(child.line_height, ComputedLineHeight::Number(1.5));
    assert_eq!(child.letter_spacing, 2.0);
    // A length line height and letter spacing in em compute at the element.
    let c = Style::new().size_px(10.0).line_height(LineHeight::Length(Length::Em(2.0))).compute(&parent);
    assert_eq!(c.line_height, ComputedLineHeight::Px(20.0));
    assert_eq!(Style::new().letter_spacing(Length::Em(0.5)).size_px(8.0).compute(&parent).letter_spacing, 4.0);
}

#[test]
fn bolder_and_lighter_follow_css() {
    let rel = |parent: f32, w: FontWeight| {
        let p = computed(Style::new().weight(FontWeight::Absolute(parent)));
        Style::new().weight(w).compute(&p).font_weight
    };
    for (p, bolder, lighter) in [
        (50.0, 400.0, 50.0),
        (100.0, 400.0, 100.0),
        (349.0, 400.0, 100.0),
        (350.0, 700.0, 100.0),
        (549.0, 700.0, 100.0),
        (550.0, 900.0, 400.0),
        (749.0, 900.0, 400.0),
        (750.0, 900.0, 700.0),
        (899.0, 900.0, 700.0),
        (900.0, 900.0, 700.0),
        (1000.0, 1000.0, 700.0),
    ] {
        assert_eq!(rel(p, FontWeight::Bolder), bolder, "bolder of {p}");
        assert_eq!(rel(p, FontWeight::Lighter), lighter, "lighter of {p}");
    }
}

#[test]
fn values_are_clamped() {
    let c = computed(
        Style::new()
            .size_px(1e9)
            .weight(FontWeight::Absolute(5000.0))
            .style(FontStyle::Oblique(200.0))
            .stretch(10.0)
            .color([2.0, -1.0, f32::NAN, 0.5]),
    );
    assert_eq!(
        (c.font_size, c.font_weight, c.font_style, c.font_stretch),
        (4096.0, 1000.0, FontStyle::Oblique(90.0), 50.0)
    );
    assert_eq!(c.color, [1.0, 0.0, 0.0, 0.5]);
    let c = computed(Style::new().size_px(f32::NAN).weight(FontWeight::Absolute(f32::NAN)).size_px(f32::INFINITY));
    assert_eq!((c.font_size, c.font_weight), (16.0, 400.0));
    assert_eq!(computed(Style::new().size_px(-3.0)).font_size, 0.0);
}

#[test]
fn decorations_propagate_but_do_not_inherit() {
    let outer = computed(
        Style::new()
            .color([1.0, 0.0, 0.0, 1.0])
            .decoration(DecorationLine::underline())
            .decoration_thickness(DecorationThickness::Length(Length::Em(0.1)))
            .size_px(20.0),
    );
    assert_eq!(outer.decorations.len(), 1);
    let d = outer.decorations[0].clone();
    assert_eq!(
        (d.line, d.color, d.style, d.thickness),
        (DecorationLine::underline(), [1.0, 0.0, 0.0, 1.0], DecorationStyle::Solid, ComputedThickness::Px(2.0))
    );
    // A child changing colour does not change its parent's underline; its own line-through is added.
    let inner = Style::new()
        .color([0.0, 0.0, 1.0, 1.0])
        .decoration(DecorationLine::line_through())
        .decoration_style(DecorationStyle::Wavy)
        .compute(&outer);
    assert_eq!(inner.decorations.len(), 2);
    assert_eq!(inner.decorations[0], d);
    assert_eq!(
        (inner.decorations[1].line, inner.decorations[1].color),
        (DecorationLine::line_through(), [0.0, 0.0, 1.0, 1.0])
    );
    assert_eq!(inner.decorations[1].thickness, ComputedThickness::Auto, "thickness is not inherited");
    // Decoration fields without a line draw nothing.
    assert!(Style::new().decoration_color([0.0; 4]).compute(&Computed::default()).decorations.is_empty());
    assert!(Style::new().decoration(DecorationLine::none()).compute(&Computed::default()).decorations.is_empty());
}

#[test]
fn family_lists_parse_as_css() {
    use Family::*;
    assert_eq!(
        Family::parse_list("  'Gill   Sans' , Gill   Sans MT,SERIF,, \"monospace\""),
        [
            Named("Gill   Sans".into()),
            Named("Gill Sans MT".into()),
            Generic(super::Generic::Serif),
            Named("monospace".into())
        ]
    );
    assert!(Family::parse_list("").is_empty());
    for g in super::Generic::all() {
        assert_eq!(super::Generic::from_keyword(g.keyword()), Some(g));
    }
}

// ---- rich text ----

#[test]
fn spans_must_nest() {
    let mut t = RichText::plain("aé b c");
    assert!(t.push_span(0..7, Style::new()).is_ok());
    assert!(t.push_span(1..4, Style::new()).is_ok());
    assert!(t.push_span(1..4, Style::new()).is_ok(), "equal ranges nest");
    assert!(t.push_span(2..3, Style::new()).is_err(), "inside é");
    assert!(t.push_span(3..8, Style::new()).is_err(), "past the end");
    assert!(t.push_span(3..5, Style::new()).is_err(), "crosses 1..4");
    assert!(t.push_span(4..4, Style::new()).is_ok(), "empty");
    assert!(t.push_span(5..6, Style::new()).is_ok());
    #[allow(clippy::reversed_empty_ranges)]
    let backwards = 6..5;
    assert!(t.push_span(backwards, Style::new()).is_err());
}

#[test]
fn style_runs_follow_the_tree() {
    let mut t = RichText::new("0123456789", Style::new().size_px(10.0));
    t.push_span(2..8, Style::new().size_px(20.0)).unwrap();
    t.push_span(4..6, Style::new().size_em(2.0)).unwrap();
    t.push_span(4..6, Style::new().color([1.0, 0.0, 0.0, 1.0])).unwrap(); // inside the one before
    t.push_span(8..10, Style::new().size_px(5.0)).unwrap();
    t.push_span(0..1, Style::new()).unwrap(); // same values as the root: a run of its own
    let runs = t.style_runs();
    let got: Vec<(std::ops::Range<usize>, f32, f32)> =
        runs.iter().map(|r| (r.range.clone(), r.style.font_size, r.style.color[0])).collect();
    assert_eq!(
        got,
        [
            (0..1, 10.0, 0.0),
            (1..2, 10.0, 0.0),
            (2..4, 20.0, 0.0),
            (4..6, 40.0, 1.0),
            (6..8, 20.0, 0.0),
            (8..10, 5.0, 0.0)
        ]
    );
    // Runs of one span share their computed style.
    assert!(Arc::ptr_eq(&runs[2].style, &runs[4].style));
    assert_eq!(RichText::plain("").style_runs().len(), 1);
    assert_eq!(RichText::plain("abc").style_runs()[0].range, 0..3);
}

// ---- font sets ----

fn family_set(faces: &[(u16, u16, bool, bool)]) -> FontSet {
    let mut set = FontSet::new();
    for &(w, s, i, o) in faces {
        set.add_as(variant(w, s, i, o), "Test").unwrap();
    }
    set
}

fn matched(set: &FontSet, style: Style) -> (u16, f32, FaceStyle, Synthesis) {
    let c = computed(style);
    let (id, syn) = set.match_face("test", &c).unwrap();
    let info = set.face(id).unwrap().info();
    let fs = if info.italic {
        FaceStyle::Italic
    } else if info.oblique {
        FaceStyle::Oblique
    } else {
        FaceStyle::Normal
    };
    let stretch = [0.0, 50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0][info.width as usize];
    (info.weight, stretch, fs, syn)
}

#[test]
fn weights_match_as_css_says() {
    let set =
        family_set(&[(300, 5, false, false), (400, 5, false, false), (600, 5, false, false), (900, 5, false, false)]);
    let w = |want: f32| matched(&set, Style::new().weight(FontWeight::Absolute(want))).0;
    assert_eq!(
        [w(400.0), w(450.0), w(500.0), w(350.0), w(200.0), w(700.0), w(950.0), w(600.0)],
        [400, 400, 400, 300, 300, 900, 900, 600]
    );
    let set = family_set(&[(300, 5, false, false), (500, 5, false, false), (600, 5, false, false)]);
    let w = |want: f32| matched(&set, Style::new().weight(FontWeight::Absolute(want))).0;
    // 400 to 500: up to 500 first; 450 finds 500, 400 finds 500 too.
    assert_eq!([w(400.0), w(450.0), w(510.0), w(100.0)], [500, 500, 600, 300]);
    let set = family_set(&[(300, 5, false, false), (700, 5, false, false)]);
    let w = |want: f32| matched(&set, Style::new().weight(FontWeight::Absolute(want))).0;
    // Nothing from 400 to 500: lighter first, then above 500.
    assert_eq!([w(400.0), w(500.0), w(550.0)], [300, 300, 700]);
    let set = family_set(&[(700, 5, false, false), (800, 5, false, false)]);
    assert_eq!(matched(&set, Style::new()).0, 700);
}

#[test]
fn styles_and_stretches_match_as_css_says() {
    let set = family_set(&[(400, 5, false, false), (400, 5, true, false)]);
    let st = |s: FontStyle| matched(&set, Style::new().style(s)).2;
    assert_eq!(
        [st(FontStyle::Normal), st(FontStyle::Italic), st(FontStyle::oblique())],
        [FaceStyle::Normal, FaceStyle::Italic, FaceStyle::Italic]
    );
    let set = family_set(&[(400, 5, false, false), (400, 5, false, true)]);
    let st = |s: FontStyle| matched(&set, Style::new().style(s)).2;
    assert_eq!(
        [st(FontStyle::Normal), st(FontStyle::Italic), st(FontStyle::Oblique(0.0))],
        [FaceStyle::Normal, FaceStyle::Oblique, FaceStyle::Normal]
    );
    let set = family_set(&[(400, 5, true, false), (400, 5, false, true)]);
    assert_eq!(matched(&set, Style::new()).2, FaceStyle::Oblique, "normal tries oblique before italic");
    // Stretch first: a narrower face is chosen even when its style is the wrong one.
    let set = family_set(&[(400, 3, true, false), (400, 7, false, false)]);
    let sw = |s: f32| matched(&set, Style::new().stretch(s)).1;
    assert_eq!([sw(100.0), sw(110.0), sw(50.0), sw(200.0), sw(75.0)], [75.0, 125.0, 75.0, 125.0, 75.0]);
    let (_, _, fs, syn) = matched(&set, Style::new().stretch(90.0));
    assert_eq!((fs, syn.oblique), (FaceStyle::Italic, 0.0));
}

#[test]
fn synthesis_where_the_family_lacks_a_style() {
    let set = family_set(&[(400, 5, false, false)]);
    let syn = |s: Style| matched(&set, s).3;
    assert_eq!(syn(Style::new()), Synthesis::default());
    assert!(syn(Style::new().weight(FontWeight::bold())).bold);
    assert!(syn(Style::new().weight(FontWeight::Absolute(600.0))).bold);
    assert!(!syn(Style::new().weight(FontWeight::Absolute(599.0))).bold);
    assert_eq!(syn(Style::new().style(FontStyle::Italic)).oblique, 14.0);
    assert_eq!(syn(Style::new().style(FontStyle::Oblique(-20.0))).oblique, -20.0);
    let both = syn(Style::new().style(FontStyle::Italic).weight(FontWeight::Absolute(900.0)));
    assert!(both.bold && both.oblique == 14.0);
    // A semibold face is not emboldened again; an italic face is not sheared.
    let set = family_set(&[(400, 5, false, false), (600, 5, false, false), (400, 5, true, false)]);
    assert_eq!(matched(&set, Style::new().weight(FontWeight::bold())).3, Synthesis::default());
    assert_eq!(matched(&set, Style::new().style(FontStyle::Italic)).3, Synthesis::default());
    let set = family_set(&[(500, 5, false, false)]);
    assert!(matched(&set, Style::new().weight(FontWeight::bold())).3.bold, "500 is light enough to embolden");
}

fn dejavu_set() -> (FontSet, FaceId) {
    let mut set = FontSet::new();
    let ids = set.add_bytes(DEJAVU).unwrap();
    (set, ids[0])
}

#[test]
fn families_generics_and_fallback() {
    let (mut set, dv) = dejavu_set();
    assert_eq!(set.families(), ["bk_sans", "DejaVu Sans"]);
    assert_eq!(set.family_of(dv), "DejaVu Sans");
    let faces = |set: &FontSet, family: &str, text: &str| -> Vec<(char, FaceId, u16)> {
        let shaped = set.shape(&RichText::new(text, Style::new().family(family)));
        shaped.runs.iter().flat_map(|r| r.glyphs.iter().map(move |g| (g.ch, r.face_id, g.glyph.0))).collect()
    };
    let bk = FaceId(0);
    // bk_sans has no Hebrew (ק): without a fallback it is bk_sans's .notdef.
    assert_eq!(faces(&set, "bk_sans", "aק"), [('a', bk, 66), ('ק', bk, 0)]);
    // Named families in order; unknown names skipped; case-insensitive.
    assert_eq!(faces(&set, "Nope, dejavu sans, bk_sans", "a")[0].1, dv);
    assert_eq!(faces(&set, "bk_sans, DejaVu Sans", "aק").iter().map(|g| g.1).collect::<Vec<_>>(), [bk, dv]);
    // A combining mark bk_sans lacks (dot below) takes its whole cluster to DejaVu; one it has stays.
    let e = faces(&set, "bk_sans, DejaVu Sans", "e\u{323}");
    assert_eq!(e.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(), [('e', dv), ('\u{323}', dv)]);
    let e = faces(&set, "bk_sans, DejaVu Sans", "e\u{301}");
    assert_eq!(e.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(), [('e', bk), ('\u{301}', bk)]);
    // Generic families.
    assert_eq!(faces(&set, "serif", "a")[0].1, bk);
    assert!(set.set_generic(Generic::Serif, "dejavu sans"));
    assert!(!set.set_generic(Generic::Serif, "nope"));
    assert_eq!(faces(&set, "serif", "a")[0].1, dv);
    assert_eq!(faces(&set, "monospace", "a")[0].1, bk);
    assert!(set.set_default_family("DejaVu Sans"));
    assert_eq!(faces(&set, "monospace", "a")[0].1, dv);
    assert_eq!(faces(&set, "sans-serif", "a")[0].1, bk, "sans-serif stays bk_sans");
    // The fallback list comes before bk_sans.
    assert!(set.push_fallback("DejaVu Sans"));
    assert_eq!(faces(&set, "bk_sans", "aק").iter().map(|g| g.1).collect::<Vec<_>>(), [bk, dv]);
    // A character no face has: the first family's .notdef.
    assert_eq!(faces(&set, "DejaVu Sans", "\u{10FFFD}"), [('\u{10FFFD}', dv, 0)]);
}

// ---- synthesized outlines ----

fn square(x0: f32, y0: f32, x1: f32, y1: f32, clockwise: bool) -> Vec<Segment> {
    let pts =
        if clockwise { [[x0, y0], [x0, y1], [x1, y1], [x1, y0]] } else { [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] };
    vec![Segment::Move(pts[0]), Segment::Line(pts[1]), Segment::Line(pts[2]), Segment::Line(pts[3]), Segment::Close]
}

#[test]
fn emboldening_by_hand() {
    // A ring: an outer square clockwise (TrueType's direction) and a counter counter-clockwise.
    let mut segs = square(0.0, 0.0, 100.0, 100.0, true);
    segs.extend(square(30.0, 30.0, 70.0, 70.0, false));
    let bold = Outline::from_segments(segs).embolden(5.0);
    let s = bold.segments();
    // Outer corners move 5 out on both axes, the counter's 5 in; then everything 5 right.
    assert_eq!(s[0], Segment::Move([0.0, -5.0]));
    assert_eq!(s[1], Segment::Line([0.0, 105.0]));
    assert_eq!(s[2], Segment::Line([110.0, 105.0]));
    assert_eq!(s[3], Segment::Line([110.0, -5.0]));
    assert_eq!(s[5], Segment::Move([40.0, 35.0]));
    assert_eq!(s[7], Segment::Line([70.0, 65.0]));
    // The same shapes drawn the other way round (CFF's direction) grow the same.
    let mut segs = square(0.0, 0.0, 100.0, 100.0, false);
    segs.extend(square(30.0, 30.0, 70.0, 70.0, true));
    let b = Outline::from_segments(segs).embolden(5.0);
    assert_eq!(b.control_bounds(), Some([0.0, -5.0, 110.0, 105.0]));
    assert_eq!(b.segments()[5], Segment::Move([40.0, 35.0]));
    // A curve's control point moves along its bisector; a straight run's middle point along the normal.
    let tri = Outline::from_segments(vec![
        Segment::Move([0.0, 0.0]),
        Segment::Quad([0.0, 50.0], [0.0, 100.0]),
        Segment::Line([100.0, 0.0]),
        Segment::Close,
    ]);
    let b = tri.embolden(2.0);
    match b.segments()[1] {
        Segment::Quad(c, _) => assert_eq!(c, [0.0, 50.0]),
        ref s => panic!("{s:?}"),
    }
    // Nothing to do: zero or not-a-number strength, empty outlines.
    let o = Outline::from_segments(square(0.0, 0.0, 1.0, 1.0, true));
    assert_eq!(o.embolden(0.0), o);
    assert_eq!(o.embolden(f32::NAN), o);
    assert!(Outline::default().embolden(3.0).is_empty());
    // A contour that turns back on itself (a spike) leaves its tip where it is.
    let spike = Outline::from_segments(vec![
        Segment::Move([0.0, 0.0]),
        Segment::Line([100.0, 1.0]),
        Segment::Line([0.0, 2.0]),
        Segment::Close,
    ]);
    match spike.embolden(4.0).segments()[1] {
        Segment::Line(p) => assert_eq!(p, [104.0, 1.0]),
        ref s => panic!("{s:?}"),
    }
}

#[test]
fn oblique_by_hand() {
    let o = Outline::from_segments(vec![
        Segment::Move([0.0, -100.0]),
        Segment::Cubic([10.0, 0.0], [0.0, 100.0], [50.0, 200.0]),
        Segment::Close,
    ]);
    let s = o.oblique(45.0);
    assert_eq!(s.segments()[0], Segment::Move([-100.0, -100.0]));
    assert_eq!(s.segments()[1], Segment::Cubic([10.0, 0.0], [100.0, 100.0], [250.0, 200.0]));
    let t = crate::font::shear(14.0);
    assert!((t - (14f64.to_radians().tan()) as f32).abs() <= f32::EPSILON);
    assert_eq!(o.oblique(14.0).segments()[0], Segment::Move([-100.0 * t, -100.0]));
    assert_eq!(o.oblique(0.0), o);
    assert_eq!(o.oblique(f32::INFINITY), o);
    // Clamped to 89°.
    assert_eq!(o.oblique(120.0), o.oblique(89.0));
}

/// FNV-1a 64 over bytes.
fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= u64::from(*b);
        *h = h.wrapping_mul(0x0100_0000_01b3);
    }
}

fn hash_outline(h: &mut u64, o: &Outline) {
    for s in o.segments() {
        let (tag, pts): (u8, Vec<[f32; 2]>) = match *s {
            Segment::Move(p) => (0, vec![p]),
            Segment::Line(p) => (1, vec![p]),
            Segment::Quad(a, p) => (2, vec![a, p]),
            Segment::Cubic(a, b, p) => (3, vec![a, b, p]),
            Segment::Close => (4, vec![]),
        };
        fnv(h, &[tag]);
        for p in pts {
            fnv(h, &p[0].to_bits().to_le_bytes());
            fnv(h, &p[1].to_bits().to_le_bytes());
        }
    }
}

/// The synthesized outlines of every glyph of three fonts, hashed per 256 glyphs for bold, a 14° oblique and
/// both, against `tests/assets/fonts/ref/synth.txt` (`BK_BLESS_FONT_SYNTH=1` writes it).
#[test]
fn synthesized_faces_match_stored_outputs() {
    let fonts: [(&str, Vec<u8>); 3] = [
        ("bk_sans", Font::builtin_bytes().to_vec()),
        ("DejaVuSans", DEJAVU.to_vec()),
        (
            "dejavu_cff",
            std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/fonts/dejavu_cff.otf")).unwrap(),
        ),
    ];
    let synths = [
        ("bold", Synthesis { oblique: 0.0, bold: true }),
        ("oblique", Synthesis { oblique: 14.0, bold: false }),
        ("both", Synthesis { oblique: 14.0, bold: true }),
    ];
    let mut out = String::from(
        "# Synthesized outlines (src/text/rich_tests.rs): font, synthesis, then FNV-1a 64 of each 256 glyphs' outlines\n",
    );
    for (name, data) in &fonts {
        let face = Face::new(data.clone(), 0).unwrap();
        for (sname, syn) in synths {
            let mut line = format!("{name} {sname}");
            for block in (0..face.glyph_count()).collect::<Vec<u16>>().chunks(256) {
                let mut h = 0xcbf2_9ce4_8422_2325u64;
                for &g in block {
                    match syn.outline(&face, GlyphId(g)) {
                        Ok(o) => hash_outline(&mut h, &o),
                        Err(_) => fnv(&mut h, b"error"),
                    }
                }
                line.push_str(&format!(" {h:016x}"));
            }
            out.push_str(&line);
            out.push('\n');
        }
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/fonts/ref/synth.txt");
    if std::env::var_os("BK_BLESS_FONT_SYNTH").is_some() {
        std::fs::write(path, &out).unwrap();
    }
    let stored =
        std::fs::read_to_string(path).expect("stored synthesized outlines (BK_BLESS_FONT_SYNTH=1 writes them)");
    for (got, want) in out.lines().zip(stored.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(out.lines().count(), stored.lines().count());
}

// ---- shaping ----

#[test]
fn runs_split_by_face_size_spacing_and_script_not_colour() {
    let (set, dv) = dejavu_set();
    let mut t = RichText::new("ab cd Жж 12", Style::new().family("DejaVu Sans").size_px(20.0));
    t.push_span(1..2, Style::new().color([1.0, 0.0, 0.0, 1.0])).unwrap();
    let shaped = set.shape(&t);
    let latin = Script::from_code("Latn").unwrap();
    let cyrillic = Script::from_code("Cyrl").unwrap();
    // Latin up to and with the space after "cd"; Cyrillic from Ж, digits and spaces following it.
    let got: Vec<(std::ops::Range<usize>, Script)> = shaped.runs.iter().map(|r| (r.range.clone(), r.script)).collect();
    assert_eq!(got, [(0..6, latin), (6..13, cyrillic)]);
    assert!(shaped.runs.iter().all(|r| r.face_id == dv && r.size == 20.0));
    assert_eq!(shaped.styles.len(), 3);
    // Size and letter spacing cut runs.
    let mut t = RichText::new("abcd", Style::new().size_px(10.0));
    t.push_span(1..2, Style::new().size_px(11.0)).unwrap();
    t.push_span(2..3, Style::new().letter_spacing(Length::Px(1.0))).unwrap();
    let r = set.shape(&t).runs;
    assert_eq!(r.iter().map(|r| r.range.clone()).collect::<Vec<_>>(), [0..1, 1..2, 2..3, 3..4]);
    // Text with no script of its own is Common.
    assert_eq!(set.shape(&RichText::plain("12 ")).runs[0].script, Script::common());
    // Empty text: one empty run.
    let e = set.shape(&RichText::plain(""));
    assert_eq!((e.runs.len(), e.runs[0].glyphs.len(), e.runs[0].range.clone()), (1, 0, 0..0));
}

#[test]
fn advances_kerning_spacing_and_synthesis() {
    let (set, _) = dejavu_set();
    let dejavu = Face::new(DEJAVU, 0).unwrap();
    let (a, v) = (dejavu.glyph('A').unwrap(), dejavu.glyph('V').unwrap());
    let k = dejavu.kerning(a, v).left_advance;
    assert!(k < 0);
    let upem = f32::from(dejavu.units_per_em());
    let shaped = set.shape(&RichText::new("AV", Style::new().family("DejaVu Sans").size_px(upem)));
    let g = &shaped.runs[0].glyphs;
    assert_eq!(g[0].advance, f32::from(dejavu.advance(a)) + k as f32);
    assert_eq!(g[1].advance, f32::from(dejavu.advance(v)));
    // Letter spacing after each cluster: a base and its mark get it once.
    let s = set.shape(&RichText::new(
        "e\u{301}x",
        Style::new().family("DejaVu Sans").size_px(upem).letter_spacing(Length::Px(3.0)),
    ));
    let g = &s.runs[0].glyphs;
    assert_eq!(g.len(), 3);
    let e = dejavu.glyph('e').unwrap();
    assert_eq!(g[0].advance, f32::from(dejavu.advance(e)));
    assert_eq!(g[1].advance, f32::from(dejavu.advance(dejavu.glyph('\u{301}').unwrap())) + 3.0);
    assert_eq!((g[0].cluster, g[1].cluster, g[2].cluster), (0, 0, 3));
    // A synthesized bold widens each advance by an em over 24.
    let bk = Face::new(Font::builtin_bytes(), 0).unwrap();
    let b = set.shape(&RichText::new("a", Style::new().size_px(24.0).weight(FontWeight::bold())));
    assert!(b.runs[0].synthesis.bold);
    let plain = f32::from(bk.advance(bk.glyph('a').unwrap())) * 24.0 / 1000.0;
    assert!((b.runs[0].glyphs[0].advance - (plain + 1.0)).abs() < 1e-4);
    // Controls and joiners have no glyph; a tab is a space glyph; a variation selector picks nothing here.
    let c = set.shape(&RichText::plain("a\n\t\u{200D}b\u{FE0F}"));
    let chars: Vec<char> = c.runs.iter().flat_map(|r| r.glyphs.iter().map(|g| g.ch)).collect();
    assert_eq!(chars, ['a', '\t', 'b']);
    assert_eq!(c.runs[0].glyphs[1].glyph, bk.glyph(' ').unwrap());
}

#[test]
fn shaping_random_text_never_panics_and_covers_the_text() {
    let (mut set, _) = dejavu_set();
    set.push_fallback("DejaVu Sans");
    let pool =
        ['a', 'Ж', ' ', '\u{301}', '\u{200D}', '👍', '\u{1F3FD}', '\n', '\t', '中', 'ק', '\u{FE0F}', '1', '\u{0}'];
    let mut seed = 0x1234_5678u32;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % n
    };
    for _ in 0..300 {
        let text: String = (0..rnd(24)).map(|_| pool[rnd(pool.len())]).collect();
        let mut t = RichText::new(&text, Style::new().size_px(rnd(40) as f32));
        let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
        for _ in 0..rnd(4) {
            let (a, b) = (bounds[rnd(bounds.len())], bounds[rnd(bounds.len())]);
            let style = Style::new()
                .weight(FontWeight::Absolute(rnd(1000) as f32))
                .style(if rnd(2) == 0 { FontStyle::Italic } else { FontStyle::Normal })
                .family(if rnd(2) == 0 { "DejaVu Sans" } else { "bk_sans" });
            let _ = t.push_span(a.min(b)..a.max(b), style);
        }
        let shaped = set.shape(&t);
        // The runs cover the text in order.
        let mut at = 0;
        for r in &shaped.runs {
            assert_eq!(r.range.start, at, "{text:?}");
            at = r.range.end;
            assert!(r.glyphs.iter().all(|g| r.range.contains(&g.cluster) && g.advance.is_finite()));
        }
        assert_eq!(at, text.len(), "{text:?}");
    }
}

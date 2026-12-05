use super::*;

const DEJAVU: &[u8] = include_bytes!("../../tests/assets/DejaVuSans.ttf");

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/assets/fonts/{name}", env!("CARGO_MANIFEST_DIR"))).expect("fixture")
}

fn face(data: &[u8]) -> Face {
    Face::new(data.to_vec(), 0).expect("a valid face")
}

/// swash's unhinted outline in font units, as segments (the reference while swash is still a dependency).
fn swash_outline(data: &[u8], index: usize, g: u16) -> Option<Vec<Segment>> {
    use swash::zeno::Verb;
    let font = swash::FontRef::from_index(data, index)?;
    let mut ctx = swash::scale::ScaleContext::new();
    let mut scaler = ctx.builder(font).size(0.0).hint(false).build();
    let o = scaler.scale_outline(g)?;
    let mut it = o.points().iter().map(|p| [p.x, p.y]);
    let mut out = Vec::new();
    for v in o.verbs() {
        out.push(match v {
            Verb::MoveTo => Segment::Move(it.next()?),
            Verb::LineTo => Segment::Line(it.next()?),
            Verb::QuadTo => Segment::Quad(it.next()?, it.next()?),
            Verb::CurveTo => Segment::Cubic(it.next()?, it.next()?, it.next()?),
            Verb::Close => Segment::Close,
        });
    }
    Some(out)
}

/// Every glyph's outline and advance, the line metrics and (when `chars`) every character's glyph match swash's.
fn matches_swash(data: &[u8], index: u32, chars: bool) {
    let f = Face::new(data.to_vec(), index).unwrap();
    let s = swash::FontRef::from_index(data, index as usize).unwrap();
    let m = s.metrics(&[]);
    let line = f.line_metrics();
    assert_eq!((line.ascent as f32, line.descent as f32, line.line_gap as f32), (m.ascent, m.descent, m.leading));
    assert_eq!((f.units_per_em(), f.glyph_count()), (m.units_per_em, m.glyph_count));
    let gm = s.glyph_metrics(&[]);
    for g in 0..f.glyph_count() {
        assert_eq!(f.advance(GlyphId(g)) as f32, gm.advance_width(g), "advance of glyph {g}");
        let ours = f.outline(GlyphId(g)).ok().map(|o| o.segments().to_vec());
        assert_eq!(ours, swash_outline(data, index as usize, g), "outline of glyph {g}");
    }
    if chars {
        let map = s.charmap();
        for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
            assert_eq!(f.glyph(c).map_or(0, |g| g.0), map.map(c), "glyph of U+{:04X}", c as u32);
        }
    }
}

#[test]
fn dejavu_matches_swash() {
    matches_swash(DEJAVU, 0, true);
}

#[test]
fn builtin_matches_swash() {
    matches_swash(crate::Font::builtin_bytes(), 0, true);
}

#[test]
fn composites_match_swash() {
    let data = fixture("composite.ttf");
    matches_swash(&data, 0, true);
    // The same font as the second face of a collection.
    matches_swash(&fixture("pair.ttc"), 1, false);
    matches_swash(&fixture("cmap4.ttf"), 0, true);
    matches_swash(&fixture("cmap12.ttf"), 0, true);
}

#[test]
fn contours_start_as_freetype_starts_them() {
    let f = face(&fixture("composite.ttf"));
    let o = |c: char| f.outline(f.glyph(c).unwrap()).unwrap().segments().to_vec();
    use Segment::*;
    // All off-curve: start at the midpoint of the last and first points (every x then moves by the left side
    // bearing, 0, less the header's x_min, 128).
    let alloff = (b'a' + 9) as char;
    assert_eq!(
        o(alloff),
        [
            Move([256.0, 128.0]),
            Quad([512.0, 128.0], [320.0, 96.0]),
            Quad([128.0, 64.0], [320.0, 64.0]),
            Quad([512.0, 64.0], [256.0, 96.0]),
            Quad([0.0, 128.0], [256.0, 128.0]),
            Close
        ]
    );
    // First point off, last on: start at the last one, which is not repeated.
    assert_eq!(
        o((b'a' + 10) as char),
        [Move([0.0, 128.0]), Quad([512.0, 128.0], [128.0, 64.0]), Quad([512.0, 64.0], [0.0, 128.0]), Close]
    );
    // A 0.5 scale: each point times 0.5, rounded to a whole unit, then moved by (7, 9), then by -7 (x_min 7).
    let half = o('d');
    assert_eq!(half[0], Move([0.0, 9.0]));
    assert_eq!(half[1], Quad([50.0, 160.0], [100.5, 160.0])); // (100, 301) → (50, 151) (150.5 rounds up)
}

#[test]
fn faces_and_collections() {
    assert_eq!(face_count(crate::Font::builtin_bytes()).unwrap(), 1);
    let pair = fixture("pair.ttc");
    assert_eq!(face_count(&pair).unwrap(), 2);
    assert_eq!(Face::new(pair.clone(), 0).unwrap().glyph('\u{4E00}'), Some(GlyphId(5)));
    assert_eq!(Face::new(pair.clone(), 2).unwrap_err().kind(), FontErrorKind::NoSuchFace);
    assert_eq!(face_count(b"").unwrap_err().kind(), FontErrorKind::NotAFont);
    assert_eq!(face_count(b"wOFF0000").unwrap_err().kind(), FontErrorKind::Unsupported);
    assert_eq!(face_count(b"ttcf\0\x01\0\0\0\0\0\0").unwrap_err().kind(), FontErrorKind::Damaged);
    let f = face(crate::Font::builtin_bytes());
    assert_eq!(f.outline(GlyphId(f.glyph_count())).unwrap_err().kind(), FontErrorKind::NoSuchGlyph);
    assert_eq!(f.outline_format(), OutlineFormat::TrueType);
    assert!(f.table(b"glyf").is_some() && f.table(b"CFF ").is_none());
    assert!(f.outline(f.glyph(' ').unwrap()).unwrap().is_empty());
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Face>();
}

#[test]
fn character_maps() {
    let g = |file: &str, c: char| face(&fixture(file)).glyph(c).map(|g| g.0);
    // Format 0, Mac Roman: Ä is code 0x80.
    assert_eq!((g("cmap0.ttf", 'A'), g("cmap0.ttf", 'Ä'), g("cmap0.ttf", 'B')), (Some(1), Some(2), None));
    // Format 4.
    let f4: Vec<_> = ['A', 'B', 'C', 'D', '\u{4E00}', '\u{FFEE}'].map(|c| g("cmap4.ttf", c)).into();
    assert_eq!(f4, [Some(1), Some(2), None, Some(4), Some(5), Some(3)]);
    // Format 6.
    assert_eq!(['A', 'C', 'D'].map(|c| g("cmap6.ttf", c)), [Some(1), Some(3), None]);
    // Format 12 is preferred to the format 4 listed before it.
    assert_eq!(['A', '\u{1F600}', '\u{1F601}'].map(|c| g("cmap12.ttf", c)), [Some(1), Some(5), Some(4)]);
    // Format 13.
    assert_eq!(['\u{100}', '\u{1FF}', '\u{200}'].map(|c| g("cmap13.ttf", c)), [Some(3), Some(3), None]);
    // Symbol: 'A' is found at U+F041.
    assert_eq!(['A', 'B', '\u{F041}'].map(|c| g("cmap_symbol.ttf", c)), [Some(1), Some(2), Some(1)]);
    // Format 14.
    let f = face(&fixture("cmap14.ttf"));
    assert_eq!(f.glyph('\u{82A6}'), Some(GlyphId(3)));
    assert_eq!(f.variant_glyph('\u{82A6}', '\u{E0100}'), Some(GlyphId(4)));
    assert_eq!(f.variant_glyph('\u{82A6}', '\u{E0101}'), Some(GlyphId(3)));
    assert_eq!(f.variant_glyph('\u{82A6}', '\u{E0102}'), None);
    assert_eq!(f.variant_glyph('A', '\u{E0100}'), None);
    // Every mapping, in order.
    let mut all = Vec::new();
    face(&fixture("cmap4.ttf")).for_each_mapping(|c, g| all.push((c, g.0)));
    assert_eq!(all, [('A', 1), ('B', 2), ('D', 4), ('\u{4E00}', 5), ('\u{FFEE}', 3)]);
    let mut mac = Vec::new();
    face(&fixture("cmap0.ttf")).for_each_mapping(|c, g| mac.push((c, g.0)));
    assert_eq!(mac, [('A', 1), ('Ä', 2)]);
}

#[test]
fn metrics_info_and_names() {
    let f = face(&fixture("metrics.ttf"));
    assert_eq!(f.line_metrics(), LineMetrics { ascent: 750, descent: 250, line_gap: 10 });
    let i = f.info();
    assert_eq!((i.weight, i.width, i.italic, i.oblique, i.bold, i.monospace), (700, 3, true, false, false, true));
    assert_eq!((i.italic_angle, i.x_height, i.cap_height), (-12.5, Some(480), Some(690)));
    assert_eq!((i.underline, i.strikeout), (Some((-120, 50)), Some((280, 44))));
    let n = f.names();
    assert_eq!(n.family.as_deref(), Some("Typo")); // Windows before Mac
    assert_eq!(n.full_name.as_deref(), Some("Café ™")); // only a Mac Roman one
    assert_eq!(n.typographic_family.as_deref(), Some("Typo Fam")); // English (United States) first
    assert_eq!(n.postscript_name, None);
    // Without the flag, hhea's.
    assert_eq!(face(&fixture("cmap4.ttf")).line_metrics(), LineMetrics { ascent: 800, descent: 200, line_gap: 90 });
    assert_eq!(face(DEJAVU).names().family.as_deref(), Some("DejaVu Sans"));
}

/// The `glyf` offset of a glyph, read from `loca`.
fn glyph_offset(f: &Face, g: usize) -> usize {
    let long = f.table(b"head").unwrap()[51] == 1;
    let loca = f.table(b"loca").unwrap();
    let glyf_at = f.table(b"glyf").unwrap().as_ptr() as usize - f.data().as_ptr() as usize;
    glyf_at
        + if long {
            u32::from_be_bytes(loca[g * 4..g * 4 + 4].try_into().unwrap()) as usize
        } else {
            u16::from_be_bytes([loca[g * 2], loca[g * 2 + 1]]) as usize * 2
        }
}

#[test]
fn limits_and_damage() {
    let data = fixture("composite.ttf");
    let f = face(&data);
    // A composite naming itself: past 32 levels.
    let nested = f.glyph((b'a' + 8) as char).unwrap();
    let at = glyph_offset(&f, nested.0 as usize) + 12; // header (10), flags (2), glyph index
    let mut bad = data.clone();
    bad[at..at + 2].copy_from_slice(&nested.0.to_be_bytes());
    assert_eq!(face(&bad).outline(nested).unwrap_err().kind(), FontErrorKind::Limit);
    // A component naming a glyph the face does not have.
    bad[at..at + 2].copy_from_slice(&999u16.to_be_bytes());
    assert_eq!(face(&bad).outline(nested).unwrap_err().kind(), FontErrorKind::Damaged);
    // Every prefix and many byte changes: errors, never panics.
    for len in (0..data.len()).step_by(7) {
        if let Ok(f) = Face::new(data[..len].to_vec(), 0) {
            for g in 0..f.glyph_count() {
                let _ = f.outline(GlyphId(g));
            }
        }
    }
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..3000 {
        let mut d = data.clone();
        for _ in 0..4 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let i = (seed >> 8) as usize % d.len();
            d[i] = (seed >> 40) as u8;
        }
        if let Ok(f) = Face::new(d, 0) {
            for g in 0..f.glyph_count() {
                let _ = f.outline(GlyphId(g));
            }
            let _ = (f.names(), f.glyph('a'), f.variant_glyph('a', '\u{FE00}'));
            f.for_each_mapping(|_, _| {});
        }
    }
}

#[test]
fn cff_outlines_match_swash() {
    // DejaVu Sans converted: subroutines (global ones biased by 1131), `seac`, fractional points.
    let dejavu = fixture("dejavu_cff.otf");
    assert_eq!(face(&dejavu).outline_format(), OutlineFormat::Cff);
    matches_swash(&dejavu, 0, true);
    // CID-keyed, two Font DICTs (one with its own matrix), every operator.
    matches_swash(&fixture("cid.otf"), 0, true);
}

#[test]
fn cff_operators_and_limits() {
    let f = face(&fixture("cid.otf"));
    let o = |c: char| f.outline(f.glyph(c).unwrap());
    let names = ["hints", "flexes", "curves", "moves", "typeone_flex", "divide", "unknown", "stale", "nested"];
    for (i, n) in names.iter().enumerate() {
        let r = o((b'A' + i as u8) as char);
        assert!(r.as_ref().is_ok_and(|o| !o.is_empty()), "{n}: {r:?}");
    }
    // Subroutines 11 deep, and 514 operands: past the limits.
    assert_eq!(o('J').unwrap_err().kind(), FontErrorKind::Limit);
    assert_eq!(o('N').unwrap_err().kind(), FontErrorKind::Limit);
    // `endchar` in a subroutine; no `endchar` at all; nothing drawn.
    assert!(!o('K').unwrap().is_empty());
    assert!(!o('L').unwrap().is_empty());
    assert!(o('M').unwrap().is_empty() && o('O').unwrap().is_empty());
    // A box after hints and masks, from the first Font DICT (its width, 600, is read and not drawn).
    use Segment::*;
    assert_eq!(o('A').unwrap().segments()[..3], [Move([20.0, 20.0]), Line([300.0, 20.0]), Line([300.0, 400.0])]);
}

/// Bytes changed at random inside a font's `CFF ` table: our outlines still match swash's (where swash does not
/// panic), errors included.
#[test]
fn damaged_cff_matches_swash() {
    for (data, glyphs) in [(fixture("cid.otf"), 17u16), (fixture("dejavu_cff.otf"), 40)] {
        let f = face(&data);
        let cff = f.table(b"CFF ").unwrap();
        let start = cff.as_ptr() as usize - f.data().as_ptr() as usize;
        // The header, INDEXes and DICTs, and the first charstrings and subroutines.
        let span = cff.len().min(6000);
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut compared = 0;
        for _ in 0..1500 {
            let mut d = data.clone();
            for _ in 0..3 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                d[start + (seed >> 8) as usize % span] = (seed >> 40) as u8;
            }
            let Ok(ours) = Face::new(d.clone(), 0) else { continue };
            for g in 0..glyphs {
                let theirs = std::panic::catch_unwind(|| swash_outline(&d, 0, g));
                let Ok(theirs) = theirs else { continue };
                let o = ours.outline(GlyphId(g)).ok().map(|o| o.segments().to_vec());
                assert_eq!(o, theirs, "glyph {g}");
                compared += 1;
            }
        }
        assert!(compared > 1000);
    }
}

#[test]
fn cff_damage_never_panics() {
    for data in [fixture("cid.otf"), fixture("dejavu_cff.otf")[..60_000].to_vec()] {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..1500 {
            let mut d = data.clone();
            for _ in 0..6 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let i = (seed >> 8) as usize % d.len();
                d[i] = (seed >> 40) as u8;
            }
            if let Ok(f) = Face::new(d, 0) {
                for g in 0..f.glyph_count().min(64) {
                    let _ = f.outline(GlyphId(g));
                }
            }
        }
    }
}

/// Compares every pair of the glyphs a `.kerning.txt` file lists with the kerning fontTools read
/// (`scripts/make_font_fixtures.py` writes them).
fn kerning_vs_fonttools(font: &[u8], reference: &str) -> usize {
    let f = face(font);
    let text = std::fs::read_to_string(format!("{}/tests/assets/fonts/{reference}", env!("CARGO_MANIFEST_DIR")))
        .expect("reference");
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let glyphs: Vec<u16> = lines.next().unwrap().split(' ').map(|v| v.parse().unwrap()).collect();
    let mut want = std::collections::HashMap::new();
    for l in lines {
        let v: Vec<i32> = l.split(' ').map(|v| v.parse().unwrap()).collect();
        want.insert((v[0] as u16, v[1] as u16), (v[2], v[3], v[4]));
    }
    for &a in &glyphs {
        for &b in &glyphs {
            let k = f.kerning(GlyphId(a), GlyphId(b));
            let w = want.get(&(a, b)).copied().unwrap_or_default();
            assert_eq!((k.left_advance, k.right_offset, k.right_advance), w, "kerning of {a} {b} in {reference}");
        }
    }
    want.len()
}

#[test]
fn kerning_matches_fonttools() {
    assert_eq!(kerning_vs_fonttools(&fixture("kern0.ttf"), "kern0.kerning.txt"), 5);
    assert_eq!(kerning_vs_fonttools(&fixture("kern_apple.ttf"), "kern_apple.kerning.txt"), 2);
    assert_eq!(kerning_vs_fonttools(&fixture("gpos_pair.ttf"), "gpos_pair.kerning.txt"), 9);
    assert!(kerning_vs_fonttools(DEJAVU, "dejavu.kerning.txt") > 900);
    // No kerning: bk_sans, and glyph ids the face does not have.
    let f = face(crate::Font::builtin_bytes());
    assert_eq!(f.kerning(GlyphId(1), GlyphId(2)), Kerning::default());
    let g = face(&fixture("gpos_pair.ttf"));
    assert_eq!(g.kerning(GlyphId(60_000), GlyphId(1)), Kerning::default());
    // A value record for the second glyph: its offset and advance.
    let k = g.kerning(g.glyph('A').unwrap(), g.glyph('E').unwrap());
    assert_eq!((k.left_advance, k.right_offset, k.right_advance), (-10, 5, 7));
}

#[test]
fn damaged_kerning_never_panics() {
    for data in [fixture("gpos_pair.ttf"), fixture("kern0.ttf"), fixture("kern_apple.ttf")] {
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        for _ in 0..3000 {
            let mut d = data.clone();
            for _ in 0..3 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let i = (seed >> 8) as usize % d.len();
                d[i] = (seed >> 40) as u8;
            }
            if let Ok(f) = Face::new(d, 0) {
                for a in 0..8 {
                    for b in 0..8 {
                        let _ = f.kerning(GlyphId(a), GlyphId(b));
                    }
                }
            }
        }
    }
}

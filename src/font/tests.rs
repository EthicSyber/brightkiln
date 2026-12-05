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

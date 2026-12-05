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

/// A face's reading as stored records: line metrics, units per em and glyph count; one hash per 256 glyphs (each
/// glyph's advance and outline, `None` for an outline that cannot be read); with `chars`, one per Unicode plane of
/// every character's glyph; and the segments of eight sample glyphs.
fn reading(
    metrics: [f32; 4],
    count: u16,
    advance: impl Fn(u16) -> f32,
    outline: impl Fn(u16) -> Option<Vec<Segment>>,
    glyph: Option<&dyn Fn(char) -> u16>,
) -> Vec<String> {
    use super::stored::Fnv;
    let mut out = vec![format!("metrics {} {} {} {} {count}", metrics[0], metrics[1], metrics[2], metrics[3])];
    for start in (0..count as u32).step_by(256) {
        let end = (start + 256).min(count as u32);
        let mut h = Fnv::new();
        for g in start..end {
            h.f32(advance(g as u16));
            match outline(g as u16) {
                None => h.u8(0xFF),
                Some(o) => segments_hash(&mut h, &o),
            }
        }
        out.push(format!("glyphs {start}-{} {:016x}", end - 1, h.finish()));
    }
    if let Some(glyph) = glyph {
        for plane in 0..=16u32 {
            let (mut h, mut mapped) = (Fnv::new(), 0);
            for c in (plane << 16..(plane + 1) << 16).filter_map(char::from_u32) {
                let g = glyph(c);
                if g != 0 {
                    h.u32(c as u32);
                    h.u16(g);
                    mapped += 1;
                }
            }
            out.push(format!("chars {plane} {mapped} {:016x}", h.finish()));
        }
    }
    for k in 0..8u32 {
        let g = (k * count as u32 / 8) as u16;
        let text = outline(g).map_or("none".to_string(), |o| segments_text(&o));
        out.push(format!("sample {g} {text}"));
    }
    out
}

fn segments_hash(h: &mut super::stored::Fnv, segs: &[Segment]) {
    for s in segs {
        let (code, pts): (u8, &[[f32; 2]]) = match s {
            Segment::Move(p) => (0, std::slice::from_ref(p)),
            Segment::Line(p) => (1, std::slice::from_ref(p)),
            Segment::Quad(a, b) => {
                h.u8(2);
                for p in [a, b] {
                    h.f32(p[0]);
                    h.f32(p[1]);
                }
                continue;
            }
            Segment::Cubic(a, b, c) => {
                h.u8(3);
                for p in [a, b, c] {
                    h.f32(p[0]);
                    h.f32(p[1]);
                }
                continue;
            }
            Segment::Close => (4, &[]),
        };
        h.u8(code);
        for p in pts {
            h.f32(p[0]);
            h.f32(p[1]);
        }
    }
}

fn segments_text(segs: &[Segment]) -> String {
    let mut t = Vec::new();
    for s in segs {
        match s {
            Segment::Move(p) => t.push(format!("M {} {}", p[0], p[1])),
            Segment::Line(p) => t.push(format!("L {} {}", p[0], p[1])),
            Segment::Quad(a, b) => t.push(format!("Q {} {} {} {}", a[0], a[1], b[0], b[1])),
            Segment::Cubic(a, b, c) => t.push(format!("C {} {} {} {} {} {}", a[0], a[1], b[0], b[1], c[0], c[1])),
            Segment::Close => t.push("Z".to_string()),
        }
    }
    if t.is_empty() {
        "empty".to_string()
    } else {
        t.join(" ")
    }
}

/// The reader's reading of a face, as [`reading`]'s records.
fn our_reading(data: &[u8], index: u32, chars: bool) -> Vec<String> {
    let f = Face::new(data.to_vec(), index).unwrap();
    let line = f.line_metrics();
    let m = [f.units_per_em() as f32, line.ascent as f32, line.descent as f32, line.line_gap as f32];
    let glyph = |c: char| f.glyph(c).map_or(0, |g| g.0);
    reading(
        m,
        f.glyph_count(),
        |g| f.advance(GlyphId(g)) as f32,
        |g| f.outline(GlyphId(g)).ok().map(|o| o.segments().to_vec()),
        chars.then_some(&glyph as &dyn Fn(char) -> u16),
    )
}

/// swash's reading of a face, as [`reading`]'s records.
fn swash_reading(data: &[u8], index: u32, chars: bool) -> Vec<String> {
    let s = swash::FontRef::from_index(data, index as usize).unwrap();
    let m = s.metrics(&[]);
    let gm = s.glyph_metrics(&[]);
    let map = s.charmap();
    let glyph = |c: char| map.map(c);
    reading(
        [m.units_per_em as f32, m.ascent, m.descent, m.leading],
        m.glyph_count,
        |g| gm.advance_width(g),
        |g| swash_outline(data, index as usize, g),
        chars.then_some(&glyph as &dyn Fn(char) -> u16),
    )
}

/// Every glyph's outline and advance, the line metrics and (when `chars`) every character's glyph match swash's,
/// as stored in `tests/assets/fonts/ref/<name>.txt`.
fn matches_swash(name: &str, data: &[u8], index: u32, chars: bool) {
    let header = format!(
        "swash 0.2.10's reading of {name}, face {index}: metrics (units per em, ascent, descent, line gap, glyphs),\n\
         FNV-1a 64 of each 256 glyphs' advances and outlines, {}eight sample outlines.\n\
         Written by font::tests with BK_BLESS_FONT_REFS=1 while swash was a dependency (0.35, piece 2a).",
        if chars { "of each plane's characters' glyphs, " } else { "" }
    );
    let file = format!("{}.txt", name.replace(['.', ' '], "_"));
    let theirs = swash_reading(data, index, chars);
    super::stored::stored(&file, &header, Some(&theirs), &our_reading(data, index, chars));
}

#[test]
fn dejavu_matches_swash() {
    matches_swash("DejaVuSans.ttf", DEJAVU, 0, true);
}

#[test]
fn builtin_matches_swash() {
    matches_swash("bk_sans.ttf", crate::Font::builtin_bytes(), 0, true);
}

#[test]
fn composites_match_swash() {
    let data = fixture("composite.ttf");
    matches_swash("composite.ttf", &data, 0, true);
    // The same font as the second face of a collection.
    matches_swash("pair.ttc 1", &fixture("pair.ttc"), 1, false);
    matches_swash("cmap4.ttf", &fixture("cmap4.ttf"), 0, true);
    matches_swash("cmap12.ttf", &fixture("cmap12.ttf"), 0, true);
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
    matches_swash("dejavu_cff.otf", &dejavu, 0, true);
    // CID-keyed, two Font DICTs (one with its own matrix), every operator.
    matches_swash("cid.otf", &fixture("cid.otf"), 0, true);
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
/// panic), errors included. Stored in `tests/assets/fonts/ref/damaged_cff.txt`: per font, one hash per 100 rounds of
/// the outlines compared, and each (round, glyph) where swash panicked (not compared).
#[test]
fn damaged_cff_matches_swash() {
    use super::stored::{self, Fnv};
    // The skipped glyphs: swash's panics when writing or comparing with swash, the stored list after.
    let stored_skips: Vec<String> = if stored::writing() {
        Vec::new()
    } else {
        stored::load("damaged_cff.txt").into_iter().filter(|r| r.starts_with("skip ")).collect()
    };
    let mut records = Vec::new();
    let mut skips = Vec::new();
    for (k, (data, glyphs)) in [(fixture("cid.otf"), 17u16), (fixture("dejavu_cff.otf"), 40)].into_iter().enumerate() {
        let f = face(&data);
        let cff = f.table(b"CFF ").unwrap();
        let start = cff.as_ptr() as usize - f.data().as_ptr() as usize;
        // The header, INDEXes and DICTs, and the first charstrings and subroutines.
        let span = cff.len().min(6000);
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut compared = 0;
        let (mut h, mut n) = (Fnv::new(), 0);
        for round in 0..1500 {
            let mut d = data.clone();
            for _ in 0..3 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                d[start + (seed >> 8) as usize % span] = (seed >> 40) as u8;
            }
            if let Ok(ours) = Face::new(d.clone(), 0) {
                for g in 0..glyphs {
                    let o = ours.outline(GlyphId(g)).ok().map(|o| o.segments().to_vec());
                    let skip = format!("skip {k} {round} {g}");
                    match std::panic::catch_unwind(|| swash_outline(&d, 0, g)) {
                        Ok(theirs) => {
                            assert_eq!(o, theirs, "glyph {g}");
                            compared += 1;
                        }
                        Err(_) => skips.push(skip.clone()),
                    }
                    let skipped =
                        if stored::writing() { skips.last() == Some(&skip) } else { stored_skips.contains(&skip) };
                    if !skipped {
                        h.u16(g);
                        match o {
                            None => h.u8(0xFF),
                            Some(o) => segments_hash(&mut h, &o),
                        }
                        n += 1;
                    }
                }
            } else {
                h.u8(0xFE);
            }
            if round % 100 == 99 {
                records.push(format!("rounds {k} {}-{round} {n} {:016x}", round - 99, h.finish()));
                (h, n) = (Fnv::new(), 0);
            }
        }
        assert!(compared > 1000);
    }
    let header = "Our CFF outlines of damaged copies of cid.otf (font 0, 17 glyphs) and dejavu_cff.otf (font 1, 40 \
                  glyphs),\nas font::tests' damaged_cff_matches_swash makes them, where they matched swash 0.2.10's: \
                  per font, FNV-1a 64 of\neach 100 rounds' outlines (the count compared), and each (font, round, \
                  glyph) where swash's release\nbuild panicked (not compared). Written with BK_BLESS_FONT_REFS=1 in \
                  a release build while swash was a\ndependency (0.35, piece 2a).";
    let mut all = records.clone();
    all.extend(if stored::writing() { skips.clone() } else { stored_skips.clone() });
    if stored::writing() {
        stored::write("damaged_cff.txt", header, &all);
    }
    stored::check("damaged_cff.txt", "the reader", &all);
    // swash's debug build panics where its release build wraps: it may skip more, never fewer.
    assert!(stored_skips.iter().all(|s| skips.contains(s)) || stored::writing(), "swash panicked elsewhere");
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

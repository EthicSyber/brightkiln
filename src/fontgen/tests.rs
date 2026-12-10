use super::*;
use crate::{Color, Font, Surface};

fn src(body: &str) -> FontSource {
    FontSource::parse(&format!("brightkiln font 1\nfamily T\n{body}")).unwrap()
}

fn area(c: &Contour) -> i64 {
    let p = &c.points;
    (0..p.len())
        .map(|i| p[i].x as i64 * p[(i + 1) % p.len()].y as i64 - p[(i + 1) % p.len()].x as i64 * p[i].y as i64)
        .sum()
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

#[test]
fn table_checksums_and_file_checksum_are_valid() {
    let ttf = src("glyph o 600\nring 300 250 200 220\nglyph l 260\nline 130 0 130 740\n").to_ttf().unwrap();
    let n = u16::from_be_bytes([ttf[4], ttf[5]]) as usize;
    assert_eq!(n, 10);
    let sum = |d: &[u8]| {
        d.chunks(4).fold(0u32, |s, c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(w))
        })
    };
    let mut tags = Vec::new();
    for i in 0..n {
        let r = 12 + 16 * i;
        let (tag, check, off, len) =
            (&ttf[r..r + 4], be32(&ttf, r + 4), be32(&ttf, r + 8) as usize, be32(&ttf, r + 12) as usize);
        assert!(off.is_multiple_of(4));
        let mut data = ttf[off..off + len].to_vec();
        if tag == b"head" {
            data[8..12].fill(0);
        }
        assert_eq!(sum(&data), check, "{}", String::from_utf8_lossy(tag));
        tags.push(tag.to_vec());
    }
    let mut sorted = tags.clone();
    sorted.sort();
    assert_eq!(tags, sorted);
    assert_eq!(sum(&ttf), 0xB1B0_AFBA);
}

#[test]
fn every_character_maps_to_its_glyph() {
    let s = src(
        "glyph a 500\ndot 250 250 100\nglyph b 500\ndot 250 250 100\nglyph z 500\nglyph U+00E9 500\nglyph U+FFFE 10\n",
    );
    let ttf = s.to_ttf().unwrap();
    let font = crate::font::Face::new(ttf, 0).unwrap();
    let id = |c: char| font.glyph(c).map_or(0, |g| g.0);
    let ids: Vec<u16> = ['a', 'b', 'z', '\u{e9}', '\u{fffe}'].into_iter().map(id).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert_eq!(id('c'), 0);
    use crate::font::GlyphId;
    assert_eq!(font.advance(GlyphId(5)), 10);
    assert_eq!(font.advance(GlyphId(0)), 500); // .notdef is half an em
}

#[test]
fn rings_have_clockwise_outsides_and_anticlockwise_holes() {
    let c = Shape::Ring { cx: 300.0, cy: 300.0, rx: 200.0, ry: 150.0, width: 80.0 }.outline().unwrap();
    assert_eq!(c.len(), 2);
    assert!(area(&c[0]) < 0 && area(&c[1]) > 0);
    // 8 quadratic pieces each: on and off points alternate.
    assert_eq!(c[0].points.len(), 16);
    assert_eq!(c[0].points.iter().map(|p| p.x).max(), Some(540));
    assert_eq!(c[1].points.iter().map(|p| p.x).max(), Some(460));
    // Too thin for a hole: only the outside.
    let solid = Shape::Ring { cx: 0.0, cy: 0.0, rx: 30.0, ry: 30.0, width: 80.0 }.outline().unwrap();
    assert_eq!(solid.len(), 1);
}

#[test]
fn every_shape_outline_is_clockwise() {
    let shapes = [
        Shape::Line { points: vec![(0.0, 0.0), (100.0, 300.0), (300.0, 0.0)], closed: false, width: 50.0 },
        Shape::Line { points: vec![(0.0, 0.0), (0.0, 300.0), (300.0, 0.0)], closed: true, width: 50.0 },
        Shape::Arc { cx: 0.0, cy: 0.0, rx: 200.0, ry: 100.0, start: 30.0, sweep: -200.0, width: 40.0 },
        Shape::Arc { cx: 0.0, cy: 0.0, rx: 200.0, ry: 100.0, start: 30.0, sweep: 200.0, width: 40.0 },
        Shape::Dot { cx: 5.0, cy: 5.0, r: 40.0 },
        Shape::Fill { points: vec![(0.0, 0.0), (100.0, 0.0), (0.0, 100.0)] },
    ];
    for s in &shapes {
        for c in s.outline().unwrap() {
            assert!(area(&c) < 0, "{s:?}");
        }
    }
}

#[test]
fn corners_are_mitred_unless_sharp() {
    let corner = |pts: Vec<(f32, f32)>| Shape::Line { points: pts, closed: false, width: 40.0 }.outline().unwrap();
    // Right angle: two bars and a 4-point mitre wedge reaching the outer corner (-20, 120).
    let right = corner(vec![(0.0, 0.0), (0.0, 100.0), (100.0, 100.0)]);
    assert_eq!(right.len(), 3);
    assert_eq!(right[2].points.len(), 4);
    assert!(right[2].points.contains(&Point { x: -20, y: 120, on_curve: true }));
    // A hairpin is bevelled: a 3-point wedge.
    let sharp = corner(vec![(0.0, 0.0), (0.0, 100.0), (20.0, 0.0)]);
    assert_eq!(sharp[2].points.len(), 3);
    // Straight on: no wedge; repeated points are ignored.
    assert_eq!(corner(vec![(0.0, 0.0), (0.0, 50.0), (0.0, 50.0), (0.0, 100.0)]).len(), 2);
}

#[test]
fn butt_caps_end_exactly_at_the_end_points() {
    let c = Shape::Line { points: vec![(100.0, 0.0), (100.0, 700.0)], closed: false, width: 84.0 }.outline().unwrap();
    let ys: Vec<i16> = c[0].points.iter().map(|p| p.y).collect();
    let xs: Vec<i16> = c[0].points.iter().map(|p| p.x).collect();
    assert_eq!((ys.iter().min(), ys.iter().max()), (Some(&0), Some(&700)));
    assert_eq!((xs.iter().min(), xs.iter().max()), (Some(&58), Some(&142)));
}

#[test]
fn rendered_o_has_a_hole() {
    let ttf = src("glyph o 600\nring 300 250 200 200\n").to_ttf().unwrap();
    let mut font = Font::from_bytes(&ttf).unwrap();
    let mut s = Surface::new(100, 100);
    font.draw(&mut s, "o", 0, 0, 100.0, Color { r: 255, g: 255, b: 255, a: 255 });
    let (w, _) = font.measure("o", 100.0);
    assert_eq!(w, 60);
    // Some row crosses stroke, hole, stroke: the centre (x 30) stays empty between lit pixels on both sides.
    let px = |x: i32, y: i32| s.get(x, y).map_or(0, |c| c.r);
    let crossed =
        (0..100).any(|y| px(30, y) == 0 && (0..20).any(|x| px(x, y) > 200) && (40..60).any(|x| px(x, y) > 200));
    assert!(crossed);
}

#[test]
fn same_source_same_bytes() {
    let text =
        "glyph a 500\narc 250 250 200 180 37.5 -291\nline 0 0 100 400 300 10\nglyph b 400\nfill 0 0 100 0 50 90\n";
    assert_eq!(src(text).to_ttf().unwrap(), src(text).to_ttf().unwrap());
}

#[test]
fn source_errors_name_their_line() {
    let cases = [
        ("brightkiln font 2\n", 1, "the first line must be \"brightkiln font 1\""),
        ("brightkiln font 1\nunits 5\n", 2, "units must be a whole number 16 to 16384"),
        ("brightkiln font 1\nring 1 1 1 1\n", 2, "unknown header line \"ring\" (shapes go after a glyph line)"),
        ("brightkiln font 1\nglyph ab 10\n", 2, "a glyph is one character, U+XXXX or a .name"),
        ("brightkiln font 1\nglyph U+10000 10\n", 2, "glyph character must be at most U+FFFE"),
        ("brightkiln font 1\nglyph a 10\n\nglyph a 20\n", 4, "this character or name already has a glyph"),
        ("brightkiln font 1\nglyph .x 10\nglyph .x 20\n", 3, "this character or name already has a glyph"),
        (
            "brightkiln font 1\nglyph .notdef 10\n",
            2,
            "a glyph name is '.' then 1 to 63 letters, digits, '.', '_' or '-' (not .notdef)",
        ),
        ("brightkiln font 1\nglyph a -1\n", 2, "advance must be a whole number 0 to 65535"),
        ("brightkiln font 1\nglyph a 1\nline 1 2 3\n", 3, "line takes 2 or more x y pairs"),
        ("brightkiln font 1\nglyph a 1\nloop 1 2 3 4\n", 3, "loop takes 3 or more x y pairs"),
        (
            "brightkiln font 1\nglyph a 1\narc 0 0 1 1 0 400\n",
            3,
            "arc radii must not be negative; sweep must be nonzero, at most 360",
        ),
        ("brightkiln font 1\nglyph a 1\ndot 0 0 0\n", 3, "dot radius must be positive"),
        ("brightkiln font 1\nglyph a 1\nwidth 0\n", 3, "width takes one positive number"),
        ("brightkiln font 1\nglyph a 1\nline 0 0 nan 1\n", 3, "\"nan\" is not a number from -16384 to 16384"),
        (
            "brightkiln font 1\nglyph a 1\nring 16384 0 16384 1\n",
            3,
            "a point lands outside the font's coordinate range",
        ),
        ("brightkiln font 1\nglyph a 1\nsquare 1\n", 3, "unknown shape \"square\""),
        // Anchors and uses.
        ("brightkiln font 1\nglyph a 1\nanchor top 1\n", 3, "anchor takes a name and 2 numbers"),
        ("brightkiln font 1\nglyph a 1\nanchor t-p 1 2\n", 3, "an anchor name is 1 to 32 letters, digits or '_'"),
        ("brightkiln font 1\nglyph a 1\nanchor t 1 2\nanchor t 3 4\n", 4, "this glyph already has that anchor"),
        ("brightkiln font 1\nglyph a 1\nuse\n", 3, "use takes a glyph, then an anchor or numbers"),
        ("brightkiln font 1\nglyph a 1\nuse b\n", 3, "no glyph \"b\" to use"),
        ("brightkiln font 1\nglyph a 1\n\nuse .m\n", 4, "no glyph \".m\" to use"),
        (
            "brightkiln font 1\nglyph a 1\nuse b 1\nglyph b 1\n",
            3,
            "use takes a glyph, an anchor or not, then dx dy, dx dy s or dx dy sx sy",
        ),
        ("brightkiln font 1\nglyph a 1\nuse b 0 0 2\nglyph b 1\n", 3, "a scale must be from -2 to under 2, and not 0"),
        (
            "brightkiln font 1\nglyph a 1\nuse b 0 0 1 0\nglyph b 1\n",
            3,
            "a scale must be from -2 to under 2, and not 0",
        ),
        ("brightkiln font 1\nglyph a 1\nuse a\n", 3, "use cycle: a \u{2192} a"),
        (
            "brightkiln font 1\nglyph a 1\nuse b\nglyph b 1\nuse c\nglyph c 1\ndot 0 0 5\nuse a 5 5\n",
            8,
            "use cycle: a \u{2192} b \u{2192} c \u{2192} a",
        ),
        ("brightkiln font 1\nglyph a 1\nuse b top\nglyph b 1\n", 3, "an anchored use needs an earlier use to sit on"),
        (
            "brightkiln font 1\nglyph a 1\nuse b\nuse c up\nglyph b 1\ndot 0 0 5\nglyph c 1\n",
            4,
            "the first use's glyph has no anchor \"up\"",
        ),
        (
            "brightkiln font 1\nglyph a 1\nuse b\nuse c top\nglyph b 1\ndot 0 0 5\nglyph c 1\n",
            4,
            "\"c\" has no anchor \"_top\"",
        ),
    ];
    for (text, line, message) in cases {
        let e = FontSource::parse(text).unwrap_err();
        assert_eq!((e.line, e.message.as_str()), (line, message), "{text:?}");
    }
}

#[test]
fn build_ttf_checks_its_input() {
    let p = |x, y| Point { x, y, on_curve: true };
    let g = |ch, pts: Vec<Point>| Glyph {
        ch: Some(ch),
        advance: 100,
        contours: vec![Contour { points: pts }],
        components: Vec::new(),
    };
    let info = FontInfo::default();
    assert!(build_ttf(&info, &[g('a', vec![p(0, 0), p(9, 9)]), g('a', vec![p(0, 0), p(9, 9)])])
        .unwrap_err()
        .contains("twice"));
    assert!(build_ttf(&info, &[g('a', vec![p(0, 0)])]).is_err());
    let off = Point { x: 0, y: 0, on_curve: false };
    assert!(build_ttf(&info, &[g('a', vec![off, off])]).is_err());
    assert!(build_ttf(&info, &[g('\u{10000}', vec![p(0, 0), p(9, 9)])]).is_err());
    assert!(build_ttf(&FontInfo { family: " x".into(), ..info.clone() }, &[]).is_err());
    assert!(build_ttf(&FontInfo { units_per_em: 8, ..info.clone() }, &[]).is_err());
    // No glyphs at all still makes a valid font (just .notdef).
    assert!(Font::from_bytes(&build_ttf(&info, &[]).unwrap()).is_ok());
}

// ---- Composites (0.35 piece 5).

fn bk_sans() -> FontSource {
    FontSource::parse(include_str!("../../assets/fonts/bk_sans.glyphs")).unwrap()
}

/// Whether build_ttf stores the glyph at `gid` as a composite (numberOfContours -1).
fn stored_composite(ttf: &[u8], gid: u16) -> bool {
    let face = crate::font::Face::new(ttf.to_vec(), 0).unwrap();
    let (loca, glyf) = (face.table(b"loca").unwrap(), face.table(b"glyf").unwrap());
    let at = be32(loca, gid as usize * 4) as usize;
    let end = be32(loca, gid as usize * 4 + 4) as usize;
    end > at && i16::from_be_bytes([glyf[at], glyf[at + 1]]) == -1
}

#[test]
fn uses_place_glyphs_by_offsets_and_anchors() {
    let s = src("x_height 500\ncap_height 700\n\
         glyph b 600\nline 100 0 100 500\nanchor ogonek 100 0\n\
         glyph .m 0\nanchor _top -50 500\ndot -50 600 40\n\
         glyph .o 0\nanchor _ogonek 10 0\ndot 10 -60 30\n\
         glyph c 600\nuse b\nuse .m top\nuse .o ogonek 5 -5\n\
         glyph d 700\nuse c 50 0\nuse .m top 0 100\n\
         glyph U+00A1 600\nuse b 600 500 -1 -1\n");
    let c = &s.glyphs[s.find("c").unwrap()];
    // `top` defaults to the ink's middle at the x height: b's ink is 60..140 wide and reaches 500.
    assert_eq!(c.uses[1], Use { glyph: 1, dx: 150, dy: 0, sx: 1.0, sy: 1.0 });
    assert_eq!(c.uses[2], Use { glyph: 2, dx: 95, dy: -5, sx: 1.0, sy: 1.0 });
    // d takes c's anchors from its first use (moved by 50): top is still b's.
    let d = &s.glyphs[s.find("d").unwrap()];
    assert_eq!((d.uses[1].dx, d.uses[1].dy), (200, 100));
    // A rotated glyph (both scales negative) keeps its direction and stays a composite.
    assert_eq!(s.glyphs[s.find("\u{a1}").unwrap()].uses[0].sx, -1.0);
    let ttf = s.to_ttf().unwrap();
    let face = crate::font::Face::new(ttf.clone(), 0).unwrap();
    let gid = |c: char| face.glyph(c).unwrap();
    let bounds = |c: char| face.outline(gid(c)).unwrap().control_bounds().unwrap();
    assert_eq!(bounds('c'), [60.0, -95.0, 140.0, 640.0]);
    assert_eq!(bounds('d'), [110.0, -95.0, 190.0, 740.0]);
    assert_eq!(bounds('\u{a1}'), [460.0, 0.0, 540.0, 500.0]);
    assert!(stored_composite(&ttf, gid('c').0) && stored_composite(&ttf, gid('d').0));
    assert!(stored_composite(&ttf, gid('\u{a1}').0));
    // Unencoded glyphs follow the encoded ones: .notdef, b, c, d, ¡, then .m and .o.
    assert_eq!(face.glyph_count(), 7);
    assert_eq!([gid('b').0, gid('c').0, gid('d').0, gid('\u{a1}').0], [1, 2, 3, 4]);
}

#[test]
fn default_anchors_snap_to_the_x_and_cap_heights() {
    let s = src("x_height 500\ncap_height 700\nstroke 80\n\
         glyph o 600\nring 300 250 200 240\n\
         glyph O 800\nring 400 350 300 330\n\
         glyph f 400\nline 100 0 100 900\n\
         glyph .m 0\nanchor _top 0 0\nanchor _bottom 0 0\ndot 0 50 10\n\
         glyph a 600\nuse o\nuse .m top\nuse .m bottom\n\
         glyph A 800\nuse O\nuse .m top\n\
         glyph b 400\nuse f\nuse .m top\n");
    let at = |k: &str, n: usize| {
        let u = s.glyphs[s.find(k).unwrap()].uses[n];
        (u.dx, u.dy)
    };
    assert_eq!(at("a", 1), (300, 500)); // o reaches 530: within 60 of the x height
    assert_eq!(at("a", 2), (300, 0));
    assert_eq!(at("A", 1), (400, 700)); // O reaches 720
    assert_eq!(at("b", 1), (100, 900)); // past the cap height: the ink's top
}

#[test]
fn mixed_and_mirrored_glyphs_are_flattened() {
    let s = src("glyph b 600\nfill 0 0 100 0 100 300\n\
         glyph c 600\nuse b\nline 200 0 200 400\n\
         glyph d 600\nuse b 300 0 -1 1\n\
         glyph e 600\nuse b\nuse b 300 0 1 0.5\n");
    let ttf = s.to_ttf().unwrap();
    let face = crate::font::Face::new(ttf.clone(), 0).unwrap();
    let gid = |c: char| face.glyph(c).unwrap().0;
    assert!(!stored_composite(&ttf, gid('c')) && !stored_composite(&ttf, gid('d')));
    assert!(stored_composite(&ttf, gid('e')));
    // The mirrored triangle still runs clockwise, so it fills; flattening turned its points back.
    let flat = flatten(&s.to_glyphs().unwrap()).unwrap();
    assert!(flat[2].contours.iter().all(|c| area(c) < 0));
    assert_eq!(flat[2].contours[0].points.iter().map(|p| p.x).max(), Some(300));
    // A half scale: y 300 lands at 150, as the reader computes it.
    let e = face.outline(face.glyph('e').unwrap()).unwrap();
    assert_eq!(e.control_bounds(), Some([0.0, 0.0, 400.0, 300.0]));
    assert_eq!(flat[3].contours[1].points.iter().map(|p| p.y).max(), Some(150));
}

#[test]
fn build_ttf_checks_components() {
    let p = |x, y| Point { x, y, on_curve: true };
    let dot = Glyph {
        ch: Some('a'),
        advance: 100,
        contours: vec![Contour { points: vec![p(0, 0), p(9, 9), p(9, 0)] }],
        components: vec![],
    };
    let using =
        |ch: char, comps: Vec<Component>| Glyph { ch: Some(ch), advance: 100, contours: vec![], components: comps };
    let info = FontInfo::default();
    let err = |g: &[Glyph]| build_ttf(&info, g).unwrap_err();
    assert!(err(&[dot.clone(), using('b', vec![Component::at(5, 0, 0)])]).contains("not given"));
    assert!(err(&[dot.clone(), using('b', vec![Component::at(1, 0, 0)])]).contains("cycle"));
    assert!(
        err(&[using('b', vec![Component::at(1, 0, 0)]), using('c', vec![Component::at(0, 0, 0)])]).contains("cycle")
    );
    let bad = Component { glyph: 0, dx: 0, dy: 0, sx: 2.0, sy: 1.0 };
    assert!(err(&[dot.clone(), using('b', vec![bad])]).contains("scale"));
    let tiny = Component { sx: 0.00001, ..bad };
    assert!(err(&[dot.clone(), using('b', vec![tiny])]).contains("scale"));
    assert!(err(&[dot.clone(), using('b', vec![Component::at(0, 16380, 0)])]).contains("coordinate range"));
    // Points must stay within ±16383 so each step between them fits 16 bits (the fuzzer's find, 0.35 5a: a flattened
    // glyph from 25350 to -13060 wrapped its step and drew wrong); the widest glyph allowed still reads back.
    let far = Glyph {
        ch: Some('z'),
        advance: 1,
        contours: vec![Contour { points: vec![p(16384, 0), p(0, 9)] }],
        components: vec![],
    };
    assert!(err(&[far]).contains("outside -16383 to 16383"));
    let edge = |x: i16| Contour { points: vec![p(x, 0), p(-x, 9), p(0, 0)] };
    let ok = Glyph { ch: Some('z'), advance: 1, contours: vec![edge(16383)], components: vec![] };
    let face = crate::font::Face::new(build_ttf(&info, &[ok]).unwrap(), 0).unwrap();
    assert_eq!(face.outline(face.glyph('z').unwrap()).unwrap().control_bounds(), Some([-16383.0, 0.0, 16383.0, 9.0]));
    // A chain of 8 levels builds; 9 does not.
    let chain = |n: usize| {
        let mut g = vec![dot.clone()];
        for i in 0..n {
            g.push(using(char::from(b'b' + i as u8), vec![Component::at(i, 1, 0)]));
        }
        g
    };
    let ttf = build_ttf(&info, &chain(8)).unwrap();
    let face = crate::font::Face::new(ttf, 0).unwrap();
    let deepest = face.outline(face.glyph('i').unwrap()).unwrap();
    assert_eq!(deepest.control_bounds(), Some([8.0, 0.0, 17.0, 9.0]));
    assert!(err(&chain(9)).contains("nested more than 8 deep"));
    // A long chain of uses fails fast, without walking it all.
    assert!(err(&chain(60)).contains("nested more than 8 deep"));
}

#[test]
fn bk_sans_composites_read_as_their_flattened_twin() {
    let s = bk_sans();
    let glyphs = s.to_glyphs().unwrap();
    let ttf = build_ttf(&s.info, &glyphs).unwrap();
    let twin = build_ttf(&s.info, &flatten(&glyphs).unwrap()).unwrap();
    let (a, b) = (crate::font::Face::new(ttf.clone(), 0).unwrap(), crate::font::Face::new(twin.clone(), 0).unwrap());
    assert_eq!(a.glyph_count(), b.glyph_count());
    let mut composites = 0;
    for g in 0..a.glyph_count() {
        let id = crate::font::GlyphId(g);
        composites += usize::from(stored_composite(&ttf, g));
        assert!(!stored_composite(&twin, g));
        assert_eq!(a.advance(id), b.advance(id), "glyph {g}");
        assert_eq!(a.left_side_bearing(id), b.left_side_bearing(id), "glyph {g}");
        assert_eq!(a.outline(id).unwrap().segments(), b.outline(id).unwrap().segments(), "glyph {g}");
    }
    assert!(composites > 150, "{composites}");
    // Drawn: the same pixels at several sizes and quarter-pixel pens (the advances add up to quarters).
    let text: String = s.glyphs.iter().filter_map(|g| g.ch).collect();
    let (mut fa, mut fb) = (Font::from_bytes(&ttf).unwrap(), Font::from_bytes(&twin).unwrap());
    let white = Color { r: 255, g: 255, b: 255, a: 255 };
    for px in [9.0, 13.0, 16.0, 27.5, 48.0] {
        for line in text.chars().collect::<Vec<_>>().chunks(40) {
            let line: String = line.iter().collect();
            let (mut sa, mut sb) = (Surface::new(1400, 80), Surface::new(1400, 80));
            fa.draw(&mut sa, &line, 3, 10, px, white);
            fb.draw(&mut sb, &line, 3, 10, px, white);
            assert!(sa.as_bytes() == sb.as_bytes(), "{px} px: {line}");
        }
    }
}

/// What fontgen meant to build, in the records `scripts/make_font_fixtures.py bk_sans` writes from fontTools'
/// reading of bk_sans.ttf.
#[test]
fn bk_sans_matches_fonttools_reading() {
    let s = bk_sans();
    let glyphs = s.to_glyphs().unwrap();
    let flat = flatten(&glyphs).unwrap();
    let mut order: Vec<usize> = (0..glyphs.len()).filter(|&i| glyphs[i].ch.is_some()).collect();
    order.sort_by_key(|&i| glyphs[i].ch);
    order.extend((0..glyphs.len()).filter(|&i| glyphs[i].ch.is_none()));
    let mut gid = vec![0usize; glyphs.len()];
    for (n, &i) in order.iter().enumerate() {
        gid[i] = n + 1;
    }
    let record = |n: usize, g: &Glyph, contours: &[Contour]| {
        let mut h = crate::font::stored::Fnv::new();
        let mut end = 0u16;
        let mut ends = Vec::new();
        for c in contours {
            for p in &c.points {
                h.u16(p.x as u16);
                h.u16(p.y as u16);
                h.u8(u8::from(p.on_curve));
            }
            end += c.points.len() as u16;
            ends.push(end - 1);
        }
        for e in ends {
            h.u16(e);
        }
        let composite =
            !g.components.is_empty() && g.contours.is_empty() && g.components.iter().all(|c| c.sx * c.sy > 0.0);
        let kind = if contours.is_empty() {
            "e"
        } else if composite {
            "c"
        } else {
            "s"
        };
        let comps = if kind == "c" {
            let f = |v: f32| (v as f64 * 16384.0).round() as i32;
            g.components
                .iter()
                .map(|c| format!("{}:{}:{}:{}:{}", gid[c.glyph], c.dx, c.dy, f(c.sx), f(c.sy)))
                .collect::<Vec<_>>()
                .join(",")
        } else {
            "-".to_string()
        };
        let lsb = contours.iter().flat_map(|c| c.points.iter()).map(|p| p.x).min().unwrap_or(0);
        let ch = g.ch.map_or("-".to_string(), |c| format!("U+{:04X}", c as u32));
        format!("{n} {ch} {} {lsb} {kind} {comps} {:016x}", g.advance, h.finish())
    };
    let mut ours = Vec::new();
    // .notdef's record is fontTools' own (its box is not from the source).
    let stored = crate::font::stored::load_path(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/assets/fonts/bk_sans.fonttools.txt"
    ));
    ours.push(stored[0].clone());
    for (n, &i) in order.iter().enumerate() {
        ours.push(record(n + 1, &glyphs[i], &flat[i].contours));
    }
    let diff: Vec<String> = stored
        .iter()
        .zip(&ours)
        .filter(|(a, b)| a != b)
        .map(|(a, b)| format!("fontTools: {a}\n     ours: {b}"))
        .collect();
    assert!(
        diff.is_empty() && stored.len() == ours.len(),
        "{} of {} differ\n{}",
        diff.len(),
        stored.len(),
        diff[..diff.len().min(6)].join("\n")
    );
}

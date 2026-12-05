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
        ("brightkiln font 1\nglyph ab 10\n", 2, "glyph character must be one character or U+XXXX"),
        ("brightkiln font 1\nglyph U+10000 10\n", 2, "glyph character must be at most U+FFFE"),
        ("brightkiln font 1\nglyph a 10\n\nglyph a 20\n", 4, "this character already has a glyph"),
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
    ];
    for (text, line, message) in cases {
        let e = FontSource::parse(text).unwrap_err();
        assert_eq!((e.line, e.message.as_str()), (line, message), "{text:?}");
    }
}

#[test]
fn build_ttf_checks_its_input() {
    let p = |x, y| Point { x, y, on_curve: true };
    let g = |ch, pts: Vec<Point>| Glyph { ch, advance: 100, contours: vec![Contour { points: pts }] };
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

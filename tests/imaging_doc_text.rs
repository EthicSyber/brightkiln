//! Text layers (0.34): the drawing rule against a slow reference (outlines read with brightkiln's font reader, as
//! swash read them, placed as the rule says, flattened as `Path` does, and filled pixel by pixel by clipping each
//! contour to the pixel), and what every other part of the editor does with a text layer.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::font::{Face, GlyphId, Segment};
use brightkiln::imaging::doc::{
    load, Command, Content, Document, Fill, History, Layer, LayerId, LayerSource, LoadOptions, OraOptions, Parts,
    PsdOptions, Resampling, SaveOptions, Script, SelectOp, Shape, ShapeKind, Stroke, StrokePoint, StrokeTool,
    TextAlign, TextFont, TextFrame, TextLayer, TextLayerFont,
};
use brightkiln::imaging::resample::{Affine, Projective};
use brightkiln::imaging::{Depth, ErrorKind, Orientation, Raster};
use brightkiln::text::{DecorationLine, DecorationStyle, FontStyle, FontWeight, Style, Synthesis};
use brightkiln::Rect;
use doc_fix::{random_doc, test_font, Lcg};

// ------------------------------------------------------------------ the reference's fonts

/// FNV-1a 64 of a face's reading: units per em, line metrics, glyph count, every glyph's advance and outline, and
/// the glyph of every character of the Basic Multilingual Plane.
fn reading_hash(f: &Face) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |b: &[u8]| {
        for &x in b {
            h = (h ^ x as u64).wrapping_mul(0x0100_0000_01b3);
        }
    };
    let m = f.line_metrics();
    for v in [f.units_per_em() as i32, m.ascent, m.descent, m.line_gap, f.glyph_count() as i32] {
        eat(&v.to_le_bytes());
    }
    for g in 0..f.glyph_count() {
        eat(&f.advance(GlyphId(g)).to_le_bytes());
        let Ok(o) = f.outline(GlyphId(g)) else {
            eat(&[0xFF]);
            continue;
        };
        for seg in o.segments() {
            let (code, pts): (u8, Vec<[f32; 2]>) = match *seg {
                Segment::Move(p) => (0, vec![p]),
                Segment::Line(p) => (1, vec![p]),
                Segment::Quad(a, b) => (2, vec![a, b]),
                Segment::Cubic(a, b, c) => (3, vec![a, b, c]),
                Segment::Close => (4, vec![]),
            };
            eat(&[code]);
            for p in pts {
                eat(&p[0].to_bits().to_le_bytes());
                eat(&p[1].to_bits().to_le_bytes());
            }
        }
    }
    for c in (0..0x10000u32).filter_map(char::from_u32) {
        eat(&f.glyph(c).map_or(0, |g| g.0).to_le_bytes());
    }
    h
}

/// doc_fix's test font as the reader reads it, the same as swash 0.2.10 read it (checked while swash was a
/// dependency, 0.35 piece 2a). The built-in font and the CFF fixtures are compared with swash's stored readings by
/// `font::tests`.
const TEST_FONT_READING: u64 = 0x4958_b629_635f_88f3;

#[test]
fn reference_fonts_read_as_swash_read_them() {
    let f = Face::new(test_font().data().to_vec(), 0).unwrap();
    assert_eq!(reading_hash(&f), TEST_FONT_READING, "{:#018x}", reading_hash(&f));
}

// ------------------------------------------------------------------ the reference

/// The largest distance between a curve and its lines, as `Path` flattens.
const TOLERANCE: f64 = 1.0 / 64.0;

fn steps(v: f64) -> usize {
    if v.is_finite() {
        v.ceil().clamp(1.0, 65_536.0) as usize
    } else {
        65_536
    }
}

/// A glyph placed on the canvas: its contours flattened, and its whole-pixel bounds.
struct Glyph {
    subs: Vec<Vec<[f64; 2]>>,
    bounds: (i64, i64, i64, i64),
}

/// The glyphs of a text layer as the documented rule places them: the layout's glyphs (the lines shown), each its
/// face's outline (emboldened, then sheared, where synthesized) scaled and placed.
fn ref_glyphs(t: &TextLayer) -> Vec<Glyph> {
    let l = t.layout().unwrap();
    let mut fonts = vec![Face::new(TextFont::builtin().data().to_vec(), 0).unwrap()];
    for f in &t.fonts {
        fonts.push(Face::new(f.font.data().to_vec(), f.font.face()).unwrap());
    }
    let (ox, oy) = l.offset;
    let mut out = Vec::new();
    {
        for g in l.layout.glyphs().iter().filter(|g| g.line < l.shown) {
            let font = &fonts[g.face_id.0 as usize];
            let s = g.size as f64 / font.units_per_em() as f64;
            let Ok(mut o) = font.outline(g.glyph) else { continue };
            if g.synthesis.bold {
                o = o.embolden(Synthesis::bold_strength(font.units_per_em()));
            }
            if g.synthesis.oblique != 0.0 {
                o = o.oblique(g.synthesis.oblique);
            }
            let (gx, base) = (ox + g.x as f64, oy + g.baseline as f64);
            let at = |p: &[f32; 2]| -> [f64; 2] {
                let (x, y) = t.placement.apply(gx + p[0] as f64 * s, base - p[1] as f64 * s);
                [x as f32 as f64, y as f32 as f64]
            };
            let mut subs: Vec<Vec<[f64; 2]>> = Vec::new();
            for seg in o.segments() {
                match seg {
                    Segment::Move(p) => subs.push(vec![at(p)]),
                    Segment::Line(p) => subs.last_mut().unwrap().push(at(p)),
                    Segment::Quad(c, e) => {
                        let (c, e) = (at(c), at(e));
                        let sub = subs.last_mut().unwrap();
                        let st = *sub.last().unwrap();
                        let dd = [st[0] - 2.0 * c[0] + e[0], st[1] - 2.0 * c[1] + e[1]];
                        let n = steps((dd[0] * dd[0] + dd[1] * dd[1]).sqrt() / (4.0 * TOLERANCE));
                        for k in 1..=n {
                            let tt = k as f64 / n as f64;
                            let u = 1.0 - tt;
                            sub.push(if k == n {
                                e
                            } else {
                                [
                                    u * u * st[0] + 2.0 * u * tt * c[0] + tt * tt * e[0],
                                    u * u * st[1] + 2.0 * u * tt * c[1] + tt * tt * e[1],
                                ]
                            });
                        }
                    }
                    Segment::Cubic(c1, c2, e) => {
                        let (c1, c2, e) = (at(c1), at(c2), at(e));
                        let sub = subs.last_mut().unwrap();
                        let st = *sub.last().unwrap();
                        let d1 = [st[0] - 2.0 * c1[0] + c2[0], st[1] - 2.0 * c1[1] + c2[1]];
                        let d2 = [c1[0] - 2.0 * c2[0] + e[0], c1[1] - 2.0 * c2[1] + e[1]];
                        let mm = (d1[0] * d1[0] + d1[1] * d1[1]).max(d2[0] * d2[0] + d2[1] * d2[1]).sqrt();
                        let n = steps(0.75 * mm / TOLERANCE);
                        for k in 1..=n {
                            let tt = k as f64 / n as f64;
                            let u = 1.0 - tt;
                            let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * tt, 3.0 * u * tt * tt, tt * tt * tt);
                            sub.push(if k == n {
                                e
                            } else {
                                [
                                    w0 * st[0] + w1 * c1[0] + w2 * c2[0] + w3 * e[0],
                                    w0 * st[1] + w1 * c1[1] + w2 * c2[1] + w3 * e[1],
                                ]
                            });
                        }
                    }
                    Segment::Close => {}
                }
            }
            let all: Vec<&[f64; 2]> = subs.iter().flatten().collect();
            if all.is_empty() {
                continue;
            }
            let lo = |k: usize| all.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min).floor();
            let hi = |k: usize| all.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max).ceil();
            let (bx0, by0) = (lo(0), lo(1));
            let (bx1, by1) = (hi(0).max(bx0 + 1.0), hi(1).max(by0 + 1.0));
            out.push(Glyph { subs, bounds: (bx0 as i64, by0 as i64, bx1 as i64, by1 as i64) });
        }
    }
    out
}

/// The signed area of a closed polygon inside the unit pixel at `(px, py)` (Sutherland–Hodgman, then the
/// shoelace formula): the integral of its winding number over the pixel.
fn clipped_area(poly: &[[f64; 2]], px: f64, py: f64) -> f64 {
    let mut cur: Vec<[f64; 2]> = poly.to_vec();
    let planes: [(usize, f64, bool); 4] = [(0, px, true), (0, px + 1.0, false), (1, py, true), (1, py + 1.0, false)];
    for (axis, v, keep_above) in planes {
        if cur.is_empty() {
            break;
        }
        let inside = |p: &[f64; 2]| if keep_above { p[axis] >= v } else { p[axis] <= v };
        let mut next = Vec::with_capacity(cur.len() + 4);
        for i in 0..cur.len() {
            let (a, b) = (cur[i], cur[(i + 1) % cur.len()]);
            let (ia, ib) = (inside(&a), inside(&b));
            if ia {
                next.push(a);
            }
            if ia != ib {
                let t = (v - a[axis]) / (b[axis] - a[axis]);
                let mut p = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                p[axis] = v;
                next.push(p);
            }
        }
        cur = next;
    }
    let mut area = 0.0;
    for i in 0..cur.len() {
        let (a, b) = (cur[i], cur[(i + 1) % cur.len()]);
        area += a[0] * b[1] - b[0] * a[1];
    }
    area / 2.0
}

/// The winding number at a point, and whether the point lies within `eps` of an edge's crossing (where rounding
/// may count it either way).
fn winding(glyphs: &[&Glyph], x: f64, y: f64) -> (i32, bool) {
    let (mut w, mut near) = (0, false);
    for g in glyphs {
        for s in &g.subs {
            for i in 0..s.len() {
                let (a, b) = (s[i], s[(i + 1) % s.len()]);
                if a[1] == b[1] {
                    continue;
                }
                let (top, bot, dir) = if a[1] < b[1] { (a, b, 1) } else { (b, a, -1) };
                if (y - top[1]).abs() < 1e-9 || (y - bot[1]).abs() < 1e-9 {
                    near = true;
                }
                if top[1] <= y && y < bot[1] {
                    let xc = top[0] + (y - top[1]) * (bot[0] - top[0]) / (bot[1] - top[1]);
                    if (xc - x).abs() < 1e-6 {
                        near = true;
                    }
                    if xc < x {
                        w += dir;
                    }
                }
            }
        }
    }
    (w, near)
}

/// The reference drawing: the rectangle, and per pixel its four codes and whether rounding may move its alpha.
type Drawing = (Rect, Vec<([u32; 4], bool)>);

fn ref_draw(t: &TextLayer, depth: Depth) -> Option<Drawing> {
    let glyphs = ref_glyphs(t);
    let first = glyphs.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = first.bounds;
    for g in &glyphs {
        (x0, y0, x1, y1) = (x0.min(g.bounds.0), y0.min(g.bounds.1), x1.max(g.bounds.2), y1.max(g.bounds.3));
    }
    let top: f32 = if depth == Depth::U16 { 65535.0 } else { 255.0 };
    let code = |v: f32| (v.clamp(0.0, 1.0) * top).round() as u32;
    let [r, g, b, a] = t.root().color.map(code);
    let tol = a as f64 * 1e-7 + 1e-9;
    let mut px = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let reach: Vec<&Glyph> = glyphs
                .iter()
                .filter(|gl| gl.bounds.0 <= x && x < gl.bounds.2 && gl.bounds.1 <= y && y < gl.bounds.3)
                .collect();
            let (cov, near) = if t.antialias {
                let sum: f64 = reach.iter().flat_map(|gl| &gl.subs).map(|s| clipped_area(s, x as f64, y as f64)).sum();
                let c = sum.abs().min(1.0);
                let v = a as f64 * c;
                (c, (v - v.floor() - 0.5).abs() < tol)
            } else {
                let (w, near) = winding(&reach, x as f64 + 0.5, y as f64 + 0.5);
                (if w != 0 { 1.0 } else { 0.0 }, near)
            };
            let al = (a as f64 * cov).round() as u32;
            px.push((if al == 0 { [0; 4] } else { [r, g, b, al] }, near));
        }
    }
    Some((Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 }, px))
}

fn codes(r: &Raster) -> Vec<[u32; 4]> {
    let b = r.to_bytes();
    if r.format().depth == Depth::U16 {
        b.as_chunks::<8>()
            .0
            .iter()
            .map(|p| {
                let s = |k: usize| u16::from_ne_bytes([p[2 * k], p[2 * k + 1]]) as u32;
                [s(0), s(1), s(2), s(3)]
            })
            .collect()
    } else {
        b.as_chunks::<4>().0.iter().map(|p| p.map(|v| v as u32)).collect()
    }
}

/// A document holding the text layer, and its drawn pixels and place.
fn drawn(t: &TextLayer, depth: Depth) -> (Raster, i32, i32) {
    let mut d = Document::new(64, 64, depth).unwrap();
    let id = d.push(Layer::text("t", t.clone())).unwrap();
    let Content::Text(t) = &d.layer(id).unwrap().content else { panic!("a text layer") };
    let (r, x, y) = t.drawn().expect("drawn");
    (r.clone(), x, y)
}

fn check_rule(t: &TextLayer, depth: Depth) -> usize {
    let (r, x, y) = drawn(t, depth);
    let Some((rect, want)) = ref_draw(t, depth) else {
        assert_eq!((r.width(), r.height(), x, y), (0, 0, 0, 0), "nothing to draw: an empty raster at the origin");
        return 0;
    };
    assert_eq!(Rect { x, y, w: r.width() as i32, h: r.height() as i32 }, rect, "{t:?}");
    let got = codes(&r);
    let mut loose = 0;
    for (i, (g, (w, near))) in got.iter().zip(&want).enumerate() {
        if g == w {
            continue;
        }
        let close = g[3].abs_diff(w[3]) <= 1 && (g[..3] == w[..3] || g[3] == 0 || w[3] == 0);
        assert!(*near && close, "pixel {i} of {rect:?}: {g:?}, want {w:?} ({t:?}, {depth:?})");
        loose += 1;
    }
    loose
}

fn placements() -> Vec<Affine> {
    vec![
        Affine::translate(3.25, 2.5),
        Affine::rotate(30.0).then(&Affine::translate(20.0, 4.0)),
        Affine::flip_h(0.0).then(&Affine::translate(60.0, 1.0)),
        Affine::scale(1.7, 0.6).then(&Affine::translate(0.5, 0.75)),
        Affine::shear(0.35, -0.1).then(&Affine::translate(2.0, 6.0)),
        Affine::rotate(90.0).then(&Affine::translate(40.0, 0.0)),
        Affine::flip_v(0.0).then(&Affine::translate(1.0, 40.0)),
    ]
}

/// Spans of one colour that synthesize bold and oblique faces (the reference draws glyphs, in the root's colour).
fn synthesized(t: &mut TextLayer, k: usize) {
    let n = t.text.text().len();
    if k.is_multiple_of(3) && n > 3 {
        t.text.push_span(1..3, Style::new().weight(FontWeight::bold())).unwrap();
        t.text.push_span(n - 2..n, Style::new().style(FontStyle::Italic)).unwrap();
    }
}

#[test]
fn text_draws_by_its_rule() {
    let mut cases = 0;
    let mut loose = 0;
    for (fi, font) in [TextFont::builtin(), test_font()].into_iter().enumerate() {
        for (ai, align) in [TextAlign::Left, TextAlign::Centre, TextAlign::Right].into_iter().enumerate() {
            for (pi, p) in placements().into_iter().enumerate() {
                let mut t = TextLayer::new(["Hi, kiln!\nAx o.", "Ax.o\nW x"][fi]);
                t.set_font(font.clone());
                t.set_size([17.0, 23.5, 11.0][ai]);
                t.set_color([0.2, 0.6, 0.9, [1.0, 0.55][pi % 2]]);
                t.set_line_spacing([1.0, 1.25][ai % 2]);
                t.align = align;
                t.placement = if align == TextAlign::Left { p } else { p.then(&Affine::translate(30.0, 0.0)) };
                t.antialias = !(fi + ai + pi).is_multiple_of(5);
                synthesized(&mut t, fi + ai + pi);
                if pi == 3 {
                    t.frame = TextFrame::Area { width: 40.0, height: Some(60.0) };
                    t.align = [TextAlign::Left, TextAlign::Justify, TextAlign::Right][ai];
                }
                for depth in [Depth::U8, Depth::U16] {
                    loose += check_rule(&t, depth);
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 84);
    assert!(loose < 50, "{loose} pixels a code away");
}

/// Fonts with CFF outlines (0.35, 1b): DejaVu Sans converted, and a CID-keyed one with two font matrices.
#[test]
fn cff_text_draws_by_its_rule() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/fonts/");
    let mut loose = 0;
    for (fi, (file, text)) in
        [("dejavu_cff.otf", "Kiln: Ägé ∑ж\nWAVE fi"), ("cid.otf", "ABCDEFGH\nIJKLP")].into_iter().enumerate()
    {
        let font = TextFont::from_bytes(&std::fs::read(format!("{dir}{file}")).unwrap(), 0).unwrap();
        for (pi, p) in placements().into_iter().enumerate().take(4) {
            let mut t = TextLayer::new(text);
            t.set_font(font.clone());
            t.set_size([19.0, 9.5][fi]);
            t.placement = p;
            t.antialias = pi != 2;
            synthesized(&mut t, pi);
            loose += check_rule(&t, Depth::U8);
        }
    }
    assert!(loose < 30, "{loose} pixels a code away");
}

#[test]
fn text_layouts_follow_the_rule() {
    // point text, centred: each line centred on the origin
    let mut t = TextLayer::new("ab\ncde");
    t.set_size(20.0);
    t.align = TextAlign::Centre;
    t.set_line_spacing(1.5);
    let l = t.layout().unwrap();
    let lines = l.layout.lines();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].range, 3..6);
    for line in lines {
        let mid = l.offset.0 + line.x as f64 + line.width as f64 / 2.0;
        assert!(mid.abs() < 1e-4, "centred on the origin: {mid}");
    }
    // the line height is 1.5 times bk_sans's (ascent 900, descent 250, no gap), its half-leading above the ascent
    assert!((lines[1].top - lines[0].top - 1.5 * 23.0).abs() < 1e-3);
    assert!((l.layout.first_baseline() - (18.0 + (34.5 - 23.0) / 2.0)).abs() < 1e-3);
    // area text wraps in its width, aligns in it, and hides the lines past its height
    let mut a = TextLayer::new("one two three four five six");
    a.set_size(10.0);
    a.frame = TextFrame::Area { width: 40.0, height: None };
    a.align = TextAlign::Right;
    let la = a.layout().unwrap();
    assert!(la.layout.lines().len() > 2 && la.shown == la.layout.lines().len());
    for line in la.layout.lines() {
        assert!((line.x + line.width - 40.0).abs() < 1e-3, "right aligned in the area");
    }
    assert!(!a.overflows().unwrap());
    a.frame = TextFrame::Area { width: 40.0, height: Some(25.0) };
    let lb = a.layout().unwrap();
    assert_eq!(lb.shown, 2);
    assert!(a.overflows().unwrap());
    let mut tall = a.clone();
    tall.frame = TextFrame::Area { width: 40.0, height: None };
    let (all, two) = (drawn(&tall, Depth::U8), drawn(&a, Depth::U8));
    assert!(two.0.height() < all.0.height(), "fewer lines drawn");
    // an empty text has one empty line and draws nothing
    let (r, x, y) = drawn(&TextLayer::new(""), Depth::U8);
    assert_eq!((r.width(), r.height(), x, y), (0, 0, 0, 0));
    assert_eq!(TextLayer::new("").layout().unwrap().layout.lines().len(), 1);
}

/// Layers of several colours and decorations: each colour drawn where it alone would be, decorations under and
/// over the glyphs, and colours composited where they overlap.
#[test]
fn colours_and_decorations_paint_in_order() {
    let mut t = TextLayer::new("AAAA    oooo");
    t.set_size(30.0);
    t.placement = Affine::translate(2.0, 2.0);
    t.text.push_span(0..4, Style::new().color([1.0, 0.0, 0.0, 1.0])).unwrap();
    t.text.push_span(8..12, Style::new().color([0.0, 0.0, 1.0, 0.5])).unwrap();
    let (r, x, y) = drawn(&t, Depth::U8);
    // each half alone
    let mut red = TextLayer::new("AAAA");
    red.set_size(30.0);
    red.set_color([1.0, 0.0, 0.0, 1.0]);
    red.placement = t.placement;
    let (rr, rx, ry) = drawn(&red, Depth::U8);
    let px = |r: &brightkiln::imaging::Raster, x: i32, y: i32, cx: i32, cy: i32| -> [u32; 4] {
        let (u, v) = (cx - x, cy - y);
        if u < 0 || v < 0 || u >= r.width() as i32 || v >= r.height() as i32 {
            return [0; 4];
        }
        codes(r)[(v as u32 * r.width() + u as u32) as usize]
    };
    for cy in ry..ry + rr.height() as i32 {
        for cx in rx..rx + rr.width() as i32 {
            assert_eq!(px(&r, x, y, cx, cy), px(&rr, rx, ry, cx, cy), "the red part at {cx},{cy}");
        }
    }
    let blue: Vec<[u32; 4]> = codes(&r).into_iter().filter(|p| p[2] > 0).collect();
    assert!(!blue.is_empty() && blue.iter().all(|p| p[0] == 0 && p[3] <= 128));
    // an underline under the glyphs and a line-through over them, in their own colours
    let mut d = TextLayer::new("xxxx");
    d.set_size(40.0);
    d.set_color([0.0, 0.0, 0.0, 1.0]);
    d.placement = Affine::translate(1.0, 1.0);
    d.text
        .push_span(0..4, Style::new().decoration(DecorationLine::line_through()).decoration_color([0.0, 1.0, 0.0, 1.0]))
        .unwrap();
    let (dr, _, _) = drawn(&d, Depth::U8);
    let greens = codes(&dr).iter().filter(|p| p[1] == 255 && p[3] == 255).count();
    assert!(greens > 40, "the line-through over the glyphs: {greens}");
    let mut u = TextLayer::new("xxxx");
    u.set_size(40.0);
    u.text
        .push_span(
            0..4,
            Style::new()
                .decoration(DecorationLine::underline())
                .decoration_style(DecorationStyle::Wavy)
                .decoration_color([1.0, 0.0, 1.0, 1.0]),
        )
        .unwrap();
    let (ur, _, _) = drawn(&u, Depth::U16);
    assert!(codes(&ur).iter().any(|p| p[0] == 65535 && p[2] == 65535 && p[3] == 65535));
    // 16-bit and 8-bit drawings agree to a code
    let (a8, b16) = (codes(&drawn(&t, Depth::U8).0), codes(&drawn(&t, Depth::U16).0));
    for (p, q) in a8.iter().zip(&b16) {
        assert!((p[3] as f64 - q[3] as f64 / 257.0).abs() <= 1.0 + 1e-9, "{p:?} {q:?}");
        if p[3] > 8 {
            for k in 0..3 {
                assert!((p[k] as f64 - q[k] as f64 / 257.0).abs() <= 2.0 + 1e-9, "{p:?} {q:?}");
            }
        }
    }
}

/// 0.34's files and scripts (written at 9c3a664 by a program of that commit): versions 2, 3 and 4 read as rich
/// text layers drawn where 0.34 drew them (bk_sans and the fixture font have no kerning: the same pixels to a code
/// at glyph edges, from 32-bit positions), and a script of 0.34's text steps plays the same way.
#[test]
fn version_4_files_and_scripts_draw_where_0_34_drew_them() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/text_layers_034/");
    let read_png =
        |name: &str| brightkiln::imaging::open(format!("{dir}{name}.png"), &Default::default()).unwrap().raster;
    let near = |a: &brightkiln::imaging::Raster, b: &brightkiln::imaging::Raster, what: &str| {
        assert_eq!((a.width(), a.height()), (b.width(), b.height()), "{what}");
        let (ca, cb) = (codes(a), codes(b));
        let top = if a.format().depth == Depth::U16 { 65535.0 } else { 255.0 };
        let mut off = 0;
        for (p, q) in ca.iter().zip(&cb) {
            let d = (0..4).map(|k| (p[k] as f64 - q[k] as f64).abs() / top).fold(0.0, f64::max);
            assert!(d <= 3.0 / 255.0 + 1e-9, "{what}: {p:?} {q:?}");
            if d > 0.0 {
                off += 1;
            }
        }
        assert!(off * 50 < ca.len(), "{what}: {off} of {} pixels differ", ca.len());
    };
    for (name, version) in [("v2", 2), ("v3_16", 3), ("v4", 4)] {
        let bytes = std::fs::read(format!("{dir}{name}.bkimage")).unwrap();
        assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), version);
        let back = load(&bytes, &LoadOptions::default()).unwrap().document;
        assert_eq!(texts(&back).len(), 4, "{name}");
        near(&back.flatten(&Default::default()).unwrap(), &read_png(name), name);
        // saved again: version 5, reading back equal
        let again = back.to_bkimage(&SaveOptions::default()).unwrap();
        assert_eq!(u16::from_le_bytes([again[20], again[21]]), 5);
        assert_eq!(load(&again, &LoadOptions::default()).unwrap().document, back);
    }
    let script = Script::load(format!("{dir}session.json"), &Default::default()).unwrap();
    let mut h = History::new(Document::new(128, 72, Depth::U8).unwrap(), Default::default());
    script.play(&mut h, &Default::default()).unwrap();
    near(&h.document().flatten(&Default::default()).unwrap(), &read_png("session"), "session");
}

// ------------------------------------------------------------------ everything else

fn texts(d: &Document) -> Vec<LayerId> {
    d.ids().into_iter().filter(|&i| matches!(d.layer(i).unwrap().content, Content::Text(_))).collect()
}

fn text_of(d: &Document, id: LayerId) -> TextLayer {
    match &d.layer(id).unwrap().content {
        Content::Text(t) => t.clone(),
        _ => panic!("layer {} is not text", id.get()),
    }
}

/// A random document holding at least one text layer.
fn text_doc(seed: u64, depth: Depth) -> Document {
    let mut d = random_doc(seed, 40, 30, depth, 5);
    if texts(&d).is_empty() {
        let mut rng = Lcg(seed ^ 0x55);
        d.push(Layer::text("text", doc_fix::text_layer(&mut rng, 40, 30))).unwrap();
    }
    d
}

/// The document with every text layer made a pixel layer of what it draws.
fn rasterized(d: &Document) -> Document {
    let mut r = d.clone();
    for id in texts(d) {
        r.rasterize(id).unwrap();
    }
    r
}

/// The settings drawn again in a fresh document equal the pixels held.
fn fresh(d: &Document, id: LayerId) {
    let t = text_of(d, id);
    let (r, x, y) = drawn(&t, d.depth());
    let (r2, x2, y2) = t.drawn().unwrap();
    assert_eq!((&r, x, y), (r2, x2, y2), "layer {} holds its settings' drawing", id.get());
}

#[test]
fn text_layers_draw_as_pixel_layers_of_their_drawing() {
    for seed in 0..24u64 {
        let depth = if seed.is_multiple_of(2) { Depth::U8 } else { Depth::U16 };
        let mut d = text_doc(seed, depth);
        if seed.is_multiple_of(3) {
            d.select(SelectOp::Rect { x: 3.0, y: 2.0, w: 20.0, h: 15.0, antialias: true }, Default::default()).unwrap();
        }
        let flat = d.flatten(&Default::default()).unwrap();
        assert_eq!(flat, rasterized(&d).flatten(&Default::default()).unwrap(), "seed {seed}");
        for id in texts(&d) {
            fresh(&d, id);
        }
        // regions of a render are that part of the whole
        let part = d.render(Rect { x: 5, y: 3, w: 17, h: 20 }, &Default::default()).unwrap();
        assert_eq!(part, flat.crop(Rect { x: 5, y: 3, w: 17, h: 20 }).unwrap());
    }
}

/// Each text layer of `before` and `after`: its placement in `after` is `map(id)` after its placement in
/// `before`, and it holds that drawing.
fn mapped_by(before: &Document, after: &Document, map: impl Fn(LayerId) -> Option<Affine>) {
    for id in texts(before) {
        let (a, b) = (text_of(before, id), text_of(after, id));
        let want = match map(id) {
            Some(m) => a.placement.then(&m),
            None => a.placement,
        };
        assert_eq!(b.placement, want, "layer {}", id.get());
        let mut a = a.clone();
        a.placement = want;
        assert_eq!(a, b);
        fresh(after, id);
    }
}

fn in_layer(d: &Document, id: LayerId, t: LayerId) -> bool {
    let mut p = Some(t);
    while let Some(q) = p {
        if q == id {
            return true;
        }
        p = d.location(q).unwrap().0;
    }
    false
}

#[test]
fn layer_transforms_compose_into_text_placements() {
    for seed in 0..20u64 {
        let depth = if seed.is_multiple_of(2) { Depth::U8 } else { Depth::U16 };
        let d0 = text_doc(seed + 100, depth);
        let mut rng = Lcg(seed);
        let ids = d0.ids();
        let id = ids[rng.below(ids.len() as u32) as usize];
        if d0.layer(id).unwrap().locked || d0.layer(id).unwrap().children().iter().any(|c| c.locked) {
            continue;
        }
        let parts = [Parts::Both, Parts::Content, Parts::Mask][rng.below(3) as usize];
        let ok = |p: Parts| p != Parts::Mask;
        let moves = |t: LayerId| in_layer(&d0, id, t) && ok(parts);
        // a move
        let mut d = d0.clone();
        if d.translate(id, 7, -3, parts).is_ok() {
            mapped_by(&d0, &d, |t| moves(t).then(|| Affine::translate(7.0, -3.0)));
        }
        // an affine map, and a perspective (refused when it names text)
        let mut d = d0.clone();
        let m = Affine::rotate_about(25.0, 20.0, 15.0).then(&Affine::scale(1.1, 0.9));
        if d.transform(id, &m.into(), &Resampling::default(), parts).is_ok() {
            mapped_by(&d0, &d, |t| moves(t).then_some(m));
        }
        let mut d = d0.clone();
        let q =
            Projective::quad([0.0, 0.0, 40.0, 30.0], [[0.0, 0.0], [44.0, 2.0], [41.0, 33.0], [-2.0, 29.0]]).unwrap();
        let held = texts(&d0).into_iter().any(moves);
        let r = d.transform(id, &q, &Resampling::default(), parts);
        if held {
            let e = r.unwrap_err();
            assert!(e.message.contains("rasterize"), "{}", e.message);
            assert_eq!(d, d0);
        }
        // a turn about what shows
        let mut d = d0.clone();
        let o = doc_fix::ORIENTS[1 + rng.below(7) as usize];
        if let Ok(Some(u)) = d0.content_bounds(id, parts) {
            d.orient_layer(id, o, parts).unwrap();
            let (w2, h2) = if o.swaps_size() { (u.h, u.w) } else { (u.w, u.h) };
            let to = (
                u.x as i64 + (u.w as i64 - w2 as i64).div_euclid(2),
                u.y as i64 + (u.h as i64 - h2 as i64).div_euclid(2),
            );
            let turn2 = Affine::translate(-(u.x as f64), -(u.y as f64))
                .then(&orientation_map(o, u.w as f64, u.h as f64))
                .then(&Affine::translate(to.0 as f64, to.1 as f64));
            mapped_by(&d0, &d, |t| moves(t).then_some(turn2));
        }
    }
}

/// The map turning and mirroring a `w` x `h` box as an orientation does.
fn orientation_map(o: Orientation, w: f64, h: f64) -> Affine {
    let m = |a, b, c, d, e, f| Affine { a, b, c, d, e, f };
    match o {
        Orientation::MirrorHorizontal => m(-1.0, 0.0, w, 0.0, 1.0, 0.0),
        Orientation::Rotate180 => m(-1.0, 0.0, w, 0.0, -1.0, h),
        Orientation::MirrorVertical => m(1.0, 0.0, 0.0, 0.0, -1.0, h),
        Orientation::Transpose => m(0.0, 1.0, 0.0, 1.0, 0.0, 0.0),
        Orientation::Rotate90 => m(0.0, -1.0, h, 1.0, 0.0, 0.0),
        Orientation::Transverse => m(0.0, -1.0, h, -1.0, 0.0, w),
        Orientation::Rotate270 => m(0.0, 1.0, 0.0, -1.0, 0.0, w),
        _ => Affine::IDENTITY,
    }
}

#[test]
fn canvas_geometry_maps_text_placements() {
    for seed in 0..12u64 {
        let depth = if seed.is_multiple_of(2) { Depth::U8 } else { Depth::U16 };
        let d0 = text_doc(seed + 300, depth);
        let (w, h) = (d0.width() as f64, d0.height() as f64);
        let all = |m: Affine| move |_: LayerId| Some(m);
        let mut d = d0.clone();
        d.crop(Rect { x: 4, y: -3, w: 30, h: 30 }, seed.is_multiple_of(2)).unwrap();
        mapped_by(&d0, &d, all(Affine::translate(-4.0, 3.0)));
        let mut d = d0.clone();
        d.canvas_size(50, 20, brightkiln::imaging::batch::Anchor::BottomRight, false).unwrap();
        mapped_by(&d0, &d, all(Affine::translate(10.0, -10.0)));
        let o = doc_fix::ORIENTS[1 + (seed % 7) as usize];
        let mut d = d0.clone();
        d.orient(o).unwrap();
        mapped_by(&d0, &d, all(orientation_map(o, w, h)));
        let mut d = d0.clone();
        d.image_size(60, 20, &Resampling::default()).unwrap();
        mapped_by(&d0, &d, all(Affine::scale(60.0 / w, 20.0 / h)));
        let mut d = d0.clone();
        d.rotate(20.0, &Resampling::default()).unwrap();
        let turn = Affine::rotate_about(20.0, w / 2.0, h / 2.0);
        let b = turn.bounds(d0.width(), d0.height()).unwrap();
        mapped_by(&d0, &d, all(turn.then(&Affine::translate(-(b.x as f64), -(b.y as f64)))));
        let mut d = d0.clone();
        d.set_depth(if depth == Depth::U8 { Depth::U16 } else { Depth::U8 }).unwrap();
        for id in texts(&d) {
            fresh(&d, id);
        }
    }
}

fn refused(r: Result<(), brightkiln::imaging::ImagingError>) {
    let e = r.expect_err("refused");
    assert!(e.message.contains("text layer"), "{}", e.message);
}

#[test]
fn tools_refuse_text_layers_until_rasterized() {
    let mut d = Document::new(40, 30, Depth::U8).unwrap();
    let mut t = TextLayer::new("Ax");
    t.placement = Affine::translate(2.0, 1.0);
    let id = d.push(Layer::text("t", t)).unwrap();
    d.select(SelectOp::Rect { x: 0.0, y: 0.0, w: 20.0, h: 20.0, antialias: false }, Default::default()).unwrap();
    let before = d.clone();
    let red = [1.0, 0.0, 0.0, 1.0];
    let stroke = Stroke::new(id, StrokeTool::paint(red), Default::default(), vec![StrokePoint::new(3.0, 3.0)]);
    let cmds = vec![
        Command::Stroke(stroke),
        Command::Fill(Fill::new(id, 3, 3, red)),
        Command::Shape(Shape::new(id, ShapeKind::Rect { x: 1.0, y: 1.0, w: 5.0, h: 5.0 })),
        Command::SetPixels { id, raster: Raster::new(2, 2, d.format()).unwrap() },
        Command::WritePixels { id, x: 0, y: 0, pixels: Raster::new(1, 1, d.format()).unwrap() },
        Command::SelectionToAlpha(id),
        Command::MoveSelected { id, mask: false, dx: 2, dy: 2 },
    ];
    let mut h = History::new(d.clone(), Default::default());
    for c in cmds {
        refused(h.apply(c).map(|_| ()));
        assert_eq!(*h.document(), before);
    }
    assert_eq!(h.undo_count(), 0);
    // a mask on a text layer paints, and its alpha selects
    h.select(SelectOp::FromLayer { id, source: LayerSource::Alpha }, Default::default()).unwrap();
    let Content::Text(t) = &h.document().layer(id).unwrap().content else { unreachable!() };
    let (r, x, y) = t.drawn().unwrap();
    let sel = h.document().selection().unwrap().clone();
    let (rb, sb) = (r.to_bytes(), sel.to_bytes());
    for yy in 0..r.height() as i32 {
        for xx in 0..r.width() as i32 {
            let (cx, cy) = (x + xx, y + yy);
            if (0..40).contains(&cx) && (0..30).contains(&cy) {
                assert_eq!(sb[(cy * 40 + cx) as usize], rb[((yy * r.width() as i32 + xx) * 4 + 3) as usize]);
            }
        }
    }
    // rasterized, the same pixels become paintable
    let flat = h.document().flatten(&Default::default()).unwrap();
    h.rasterize(id).unwrap();
    assert_eq!(h.undo_name(), Some("rasterize"));
    assert!(matches!(h.document().layer(id).unwrap().content, Content::Pixels { .. }));
    assert_eq!(h.document().flatten(&Default::default()).unwrap(), flat);
    h.apply(Command::Fill(Fill::new(id, 3, 3, red))).unwrap();
    h.undo().unwrap();
    h.undo().unwrap();
    assert!(matches!(h.document().layer(id).unwrap().content, Content::Text(_)));
    h.rasterize(id).unwrap();
    refused(h.rasterize(id));
}

#[test]
fn text_steps_undo_exactly() {
    for seed in 0..16u64 {
        let depth = if seed.is_multiple_of(2) { Depth::U8 } else { Depth::U16 };
        let d0 = text_doc(seed + 500, depth);
        let mut h = History::new(d0.clone(), Default::default());
        let id = texts(&d0)[0];
        let mut t = text_of(&d0, id);
        let more = format!("{}\nmore", t.text.text());
        t.set_plain_text(&more);
        t.set_size(t.root().font_size + 3.5);
        h.set_text(id, t.clone()).unwrap();
        assert_eq!(h.undo_name(), Some("edit text"));
        let _ = h.translate(id, 3, 5, Parts::Both);
        h.orient(doc_fix::ORIENTS[1 + (seed % 7) as usize]).unwrap();
        h.crop(Rect { x: 1, y: 2, w: 25, h: 20 }, false).unwrap();
        let _ = h.orient_layer(id, Orientation::Rotate90, Parts::Both);
        let after = h.document().clone();
        while h.undo().unwrap() {}
        assert_eq!(*h.document(), d0, "seed {seed}: undone to the original");
        for i in texts(&d0) {
            assert_eq!(text_of(h.document(), i).placement, text_of(&d0, i).placement);
        }
        while h.redo().unwrap() {}
        assert_eq!(*h.document(), after, "seed {seed}: redone to the end");
        assert_eq!(h.document().flatten(&Default::default()).unwrap(), after.flatten(&Default::default()).unwrap());
        // the same settings make no step
        let n = h.undo_count();
        h.set_text(id, text_of(h.document(), id)).unwrap();
        assert_eq!(h.undo_count(), n);
        // an edit through History::edit is a text step too
        h.edit(id, |l| {
            if let Content::Text(t) = &mut l.content {
                t.align = TextAlign::Right;
            }
        })
        .unwrap();
        assert_eq!(text_of(h.document(), id).align, TextAlign::Right);
        fresh(h.document(), id);
    }
}

#[test]
fn bkimage_files_are_version_5_only_with_text() {
    let version = |b: &[u8]| u16::from_le_bytes([b[20], b[21]]);
    for seed in 0..16u64 {
        let depth = if seed.is_multiple_of(2) { Depth::U8 } else { Depth::U16 };
        let d = text_doc(seed + 700, depth);
        let bytes = d.to_bkimage(&SaveOptions::default()).unwrap();
        assert_eq!(&bytes[8..12], b"HEAD");
        assert_eq!(version(&bytes), 5);
        let back = load(&bytes, &LoadOptions::default()).unwrap();
        assert_eq!(back.document, d, "seed {seed}");
        assert!(back.warnings.is_empty());
        for id in texts(&back.document) {
            fresh(&back.document, id);
        }
        let plain = rasterized(&d);
        let pb = plain.to_bkimage(&SaveOptions::default()).unwrap();
        assert_eq!(version(&pb), 1);
        assert!(!String::from_utf8_lossy(&pb).contains("\"version\": 5"));
        assert_eq!(load(&pb, &LoadOptions::default()).unwrap().document, plain);
    }
    // two layers of one font keep its bytes once
    let mut d = Document::new(30, 20, Depth::U8).unwrap();
    for s in ["one", "two"] {
        let mut t = TextLayer::new(s);
        t.set_font(test_font());
        d.push(Layer::text(s, t)).unwrap();
    }
    let bytes = d.to_bkimage(&SaveOptions::default()).unwrap();
    let ttf = test_font().data().to_vec();
    let found = bytes.windows(ttf.len()).filter(|w| *w == &ttf[..]).count();
    assert_eq!(found, 1);
}

#[test]
fn openraster_and_psd_bake_text_into_its_pixels() {
    for seed in 0..8u64 {
        let depth = if seed.is_multiple_of(2) { Depth::U8 } else { Depth::U16 };
        let mut d = Document::new(40, 30, depth).unwrap();
        let mut rng = Lcg(seed);
        let mut t = doc_fix::text_layer(&mut rng, 40, 30);
        t.set_plain_text("Ax o");
        let id = d.push(Layer::text("words", t)).unwrap();
        let ora = d.to_ora(&OraOptions::default()).unwrap();
        assert!(ora.warnings.iter().any(|w| w.message.contains("text layer")));
        let psd = d.to_psd(&PsdOptions::default()).unwrap();
        assert!(psd.warnings.iter().any(|w| w.message.contains("text layer")));
        let flat = d.flatten(&Default::default()).unwrap();
        for bytes in [ora.data, psd.data] {
            let back = load(&bytes, &LoadOptions::default()).unwrap().document;
            assert!(texts(&back).is_empty());
            assert_eq!(back.flatten(&Default::default()).unwrap(), flat, "seed {seed}");
        }
        let _ = id;
    }
}

#[test]
fn scripts_hold_text_layers_and_their_fonts() {
    let dir = std::env::temp_dir().join(format!("bk_text_script_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = Document::new(50, 30, Depth::U8).unwrap();
    let mut h = History::new(doc.clone(), Default::default());
    h.record_hashed();
    let mut t = TextLayer::new("Ax\no");
    t.set_font(test_font());
    t.placement = Affine::rotate(10.0).then(&Affine::translate(4.5, 2.0));
    let id = h.push(Layer::text("t", t.clone())).unwrap();
    let id2 = h.push(Layer::text("b", TextLayer::new("built in"))).unwrap();
    t.set_size(21.0);
    h.set_text(id, t).unwrap();
    h.translate(id2, 2, 1, Parts::Both).unwrap();
    h.orient(Orientation::Rotate270).unwrap();
    h.rasterize(id2).unwrap();
    h.undo().unwrap();
    let script = h.take_script().unwrap();
    let text = script.to_text().unwrap();
    assert!(text.contains("\"set_text\"") && text.contains("\"ttf\"") && text.contains("\"rasterize\""), "{text}");
    // the built-in font is the default: left out
    assert!(!text.contains("bk_sans"));
    let back = Script::from_text(&text, &Default::default()).unwrap();
    for threads in [1, 3] {
        let mut p = History::new(doc.clone(), Default::default());
        p.set_threads(threads);
        back.play(&mut p, &Default::default()).unwrap();
        assert_eq!(*p.document(), *h.document(), "{threads} threads");
    }
    let path = dir.join("s.json");
    script.save(&path, &brightkiln::imaging::doc::ScriptSaveOptions { files: true }).unwrap();
    assert_eq!(std::fs::read(dir.join("fonts/0001.ttf")).unwrap(), test_font().data());
    assert!(!std::fs::read_to_string(&path).unwrap().contains("\"ttf\""));
    let loaded = Script::load(&path, &Default::default()).unwrap();
    let mut p = History::new(doc.clone(), Default::default());
    loaded.play(&mut p, &Default::default()).unwrap();
    assert_eq!(*p.document(), *h.document());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A change of a text layer's settings.
type Change = Box<dyn Fn(&mut TextLayer)>;

#[test]
fn hostile_settings_fail_cleanly() {
    let base = TextLayer::new("hi");
    let bad: Vec<Change> = vec![
        Box::new(|t| t.set_size(f32::NAN)),
        Box::new(|t| t.set_size(-1.0)),
        Box::new(|t| t.set_line_spacing(-1.0)),
        Box::new(|t| t.set_line_spacing(f64::INFINITY)),
        Box::new(|t| t.set_color([0.0, 2.0, 0.0, 1.0])),
        Box::new(|t| t.set_color([f32::NAN, 0.0, 0.0, 1.0])),
        Box::new(|t| t.text.push_span(0..1, Style::new().color([0.0, 0.0, 9.0, 1.0])).unwrap()),
        Box::new(|t| t.text.push_span(0..2, Style::new().weight(FontWeight::Absolute(0.0))).unwrap()),
        Box::new(|t| {
            for _ in 0..4097 {
                t.text.push_span(0..1, Style::new()).unwrap();
            }
        }),
        Box::new(|t| t.fonts = vec![TextLayerFont::new("", test_font())]),
        Box::new(|t| t.fonts = vec![TextLayerFont::new("a\nb", test_font())]),
        Box::new(|t| t.fonts = vec![TextLayerFont::named(test_font()); 65]),
        Box::new(|t| t.frame = TextFrame::Area { width: 0.0, height: None }),
        Box::new(|t| t.frame = TextFrame::Area { width: f64::NAN, height: None }),
        Box::new(|t| t.frame = TextFrame::Area { width: 10.0, height: Some(-1.0) }),
        Box::new(|t| t.frame = TextFrame::Area { width: 1e9, height: None }),
        Box::new(|t| t.placement.c = f64::NAN),
        Box::new(|t| t.placement.a = 1e40),
        Box::new(|t| t.placement = Affine::scale(0.0, 1.0)),
        Box::new(|t| t.placement = Affine::scale(1e-6, 1e-6)),
        Box::new(|t| t.set_plain_text("bell\u{7}")),
        Box::new(|t| t.set_plain_text("cr\r\n")),
        Box::new(|t| t.set_plain_text(&"x".repeat(70_000))),
        Box::new(|t| t.set_plain_text(&"\n".repeat(5000))),
        // too large to draw, too far out
        Box::new(|t| {
            t.set_size(4096.0);
            t.set_plain_text("WWWWWWWWWWWWWWWWWWWW");
        }),
        Box::new(|t| t.placement = Affine::translate(5e8, 0.0)),
    ];
    let mut d = Document::new(20, 20, Depth::U8).unwrap();
    let id = d.push(Layer::text("t", base.clone())).unwrap();
    for (i, f) in bad.iter().enumerate() {
        let mut t = base.clone();
        f(&mut t);
        let before = d.clone();
        let e = d.set_text(id, t.clone()).expect_err(&format!("case {i}"));
        assert!(matches!(e.kind, ErrorKind::Invalid | ErrorKind::Limit), "case {i}: {:?}", e.kind);
        assert_eq!(d, before, "case {i}");
        assert!(d.push(Layer::text("u", t)).is_err(), "case {i}");
    }
}

#[test]
fn hostile_fonts_fail_cleanly() {
    assert!(TextFont::from_bytes(b"", 0).is_err());
    assert!(TextFont::from_bytes(&[0u8; 64], 0).is_err());
    assert!(TextFont::from_bytes(TextFont::builtin().data(), 1).is_err());
    let big = vec![0u8; (64 << 20) + 1];
    assert_eq!(TextFont::from_bytes(&big, 0).unwrap_err().kind, ErrorKind::Limit);
    let good = test_font().data().to_vec();
    let mut rng = Lcg(9);
    let mut d = Document::new(40, 30, Depth::U8).unwrap();
    let mut drew = 0;
    for i in 0..400 {
        let mut b = good.clone();
        match i % 3 {
            0 => b.truncate(rng.below(b.len() as u32) as usize),
            1 => {
                for _ in 0..1 + rng.below(8) {
                    let k = rng.below(b.len() as u32) as usize;
                    b[k] = rng.next_u32() as u8;
                }
            }
            _ => {
                let k = rng.below(b.len() as u32 - 4) as usize;
                b[k..k + 4].copy_from_slice(&rng.next_u32().to_be_bytes());
            }
        }
        if let Ok(f) = TextFont::from_bytes(&b, 0) {
            let mut t = TextLayer::new("Ax.o W\nxo");
            t.set_font(f);
            t.set_size(18.0);
            if d.push(Layer::text("t", t)).is_ok() {
                drew += 1;
            }
        }
    }
    assert!(drew > 0);
    let _ = d.flatten(&Default::default()).unwrap();
}

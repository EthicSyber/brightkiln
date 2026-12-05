//! Text layers (0.34): the drawing rule against a slow reference (outlines read with brightkiln's font reader, as
//! swash read them, placed as the rule says, flattened as `Path` does, and filled pixel by pixel by clipping each
//! contour to the pixel), and what every other part of the editor does with a text layer.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::font::{Face, GlyphId, Segment};
use brightkiln::imaging::doc::{
    load, Command, Content, Document, Fill, History, Layer, LayerId, LayerSource, LoadOptions, OraOptions, Parts,
    PsdOptions, Resampling, SaveOptions, Script, SelectOp, Shape, ShapeKind, Stroke, StrokePoint, StrokeTool,
    TextAlign, TextFont, TextLayer,
};
use brightkiln::imaging::resample::{Affine, Projective};
use brightkiln::imaging::{Depth, ErrorKind, Orientation, Raster};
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
    let ttf = test_font().data().to_vec();
    let f = Face::new(ttf.clone(), 0).unwrap();
    // While swash is a dependency (piece 2a): the reading is swash's.
    let s = swash::FontRef::from_index(&ttf, 0).unwrap();
    let (m, sm) = (f.line_metrics(), s.metrics(&[]));
    assert_eq!((m.ascent as f32, m.descent as f32, m.line_gap as f32), (sm.ascent, sm.descent, sm.leading));
    assert_eq!((f.units_per_em(), f.glyph_count()), (sm.units_per_em, sm.glyph_count));
    let mut ctx = swash::scale::ScaleContext::new();
    for g in 0..f.glyph_count() {
        assert_eq!(f.advance(GlyphId(g)) as f32, s.glyph_metrics(&[]).advance_width(g));
        let mut scaler = ctx.builder(s).size(0.0).hint(false).build();
        let theirs = scaler.scale_outline(g).map(|o| o.points().iter().map(|p| [p.x, p.y]).collect::<Vec<_>>());
        let ours = f.outline(GlyphId(g)).ok().map(|o| {
            let mut v = Vec::new();
            for seg in o.segments() {
                match *seg {
                    Segment::Move(p) | Segment::Line(p) => v.push(p),
                    Segment::Quad(a, b) => v.extend([a, b]),
                    Segment::Cubic(a, b, c) => v.extend([a, b, c]),
                    Segment::Close => {}
                }
            }
            v
        });
        assert_eq!(ours, theirs, "glyph {g}");
    }
    for c in (0..0x10000u32).filter_map(char::from_u32) {
        assert_eq!(f.glyph(c).map_or(0, |g| g.0), s.charmap().map(c));
    }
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

/// The glyphs of a text layer as the documented rule places them.
fn ref_glyphs(t: &TextLayer) -> Vec<Glyph> {
    let font = Face::new(t.font.data().to_vec(), t.font.face()).unwrap();
    let m = font.line_metrics();
    let (upem, a, d, g) = (font.units_per_em() as f64, m.ascent as f64, m.descent as f64, m.line_gap as f64);
    let s = t.size / upem;
    let lh = (a + d + g) * s * t.line_spacing;
    let mut out = Vec::new();
    for (i, line) in t.text.split('\n').enumerate() {
        let base = a * s + i as f64 * lh;
        let ids: Vec<(GlyphId, f64)> = line
            .chars()
            .map(|c| {
                let id = font.glyph(c).unwrap_or(GlyphId(0));
                (id, font.advance(id) as f64)
            })
            .collect();
        let width = ids.iter().fold(0.0f64, |w, (_, adv)| w + adv * s);
        let x0 = match t.align {
            TextAlign::Left => 0.0,
            TextAlign::Centre => -width / 2.0,
            _ => -width,
        };
        let mut pen = 0.0f64;
        for (id, adv) in ids {
            let gx = x0 + pen;
            pen += adv * s;
            let Ok(o) = font.outline(id) else { continue };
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
    let [r, g, b, a] = t.color.map(code);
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

#[test]
fn text_draws_by_its_rule() {
    let mut cases = 0;
    let mut loose = 0;
    for (fi, font) in [TextFont::builtin(), test_font()].into_iter().enumerate() {
        for (ai, align) in [TextAlign::Left, TextAlign::Centre, TextAlign::Right].into_iter().enumerate() {
            for (pi, p) in placements().into_iter().enumerate() {
                let mut t = TextLayer::new(["Hi, kiln!\nAx o.", "Ax.o\nW x"][fi]);
                t.font = font.clone();
                t.size = [17.0, 23.5, 11.0][ai];
                t.color = [0.2, 0.6, 0.9, [1.0, 0.55][pi % 2]];
                t.line_spacing = [1.0, 1.25][ai % 2];
                t.align = align;
                t.placement = if align == TextAlign::Left { p } else { p.then(&Affine::translate(30.0, 0.0)) };
                t.antialias = !(fi + ai + pi).is_multiple_of(5);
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
            t.font = font.clone();
            t.size = [19.0, 9.5][fi];
            t.placement = p;
            t.antialias = pi != 2;
            loose += check_rule(&t, Depth::U8);
        }
    }
    assert!(loose < 30, "{loose} pixels a code away");
}

#[test]
fn text_layouts_follow_the_rule() {
    let mut t = TextLayer::new("ab\ncde");
    t.size = 20.0;
    t.align = TextAlign::Centre;
    t.line_spacing = 1.5;
    let l = t.layout().unwrap();
    assert_eq!(l.lines.len(), 2);
    assert_eq!((l.lines[1].start, l.lines[1].end), (3, 6));
    assert_eq!(l.lines[1].carets.len(), 4);
    for line in &l.lines {
        assert!((line.x + line.width / 2.0).abs() < 1e-12, "centred on the origin");
        assert_eq!(*line.carets.last().unwrap(), line.x + line.width);
    }
    assert!((l.lines[1].baseline - l.lines[0].baseline - l.line_height).abs() < 1e-12);
    let font = Face::new(t.font.data().to_vec(), 0).unwrap();
    let m = font.line_metrics();
    let s = 20.0 / font.units_per_em() as f64;
    assert!((l.line_height - (m.ascent + m.descent + m.line_gap) as f64 * s * 1.5).abs() < 1e-9);
    assert!((l.lines[0].baseline - m.ascent as f64 * s).abs() < 1e-9);
    // an empty text has one empty line and draws nothing
    let (r, x, y) = drawn(&TextLayer::new(""), Depth::U8);
    assert_eq!((r.width(), r.height(), x, y), (0, 0, 0, 0));
    assert_eq!(TextLayer::new("").layout().unwrap().lines.len(), 1);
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
        t.text.push_str("\nmore");
        t.size += 3.5;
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
fn bkimage_files_are_version_2_only_with_text() {
    let version = |b: &[u8]| u16::from_le_bytes([b[20], b[21]]);
    for seed in 0..16u64 {
        let depth = if seed.is_multiple_of(2) { Depth::U8 } else { Depth::U16 };
        let d = text_doc(seed + 700, depth);
        let bytes = d.to_bkimage(&SaveOptions::default()).unwrap();
        assert_eq!(&bytes[8..12], b"HEAD");
        assert_eq!(version(&bytes), 2);
        let back = load(&bytes, &LoadOptions::default()).unwrap();
        assert_eq!(back.document, d, "seed {seed}");
        assert!(back.warnings.is_empty());
        for id in texts(&back.document) {
            fresh(&back.document, id);
        }
        let plain = rasterized(&d);
        let pb = plain.to_bkimage(&SaveOptions::default()).unwrap();
        assert_eq!(version(&pb), 1);
        assert!(!String::from_utf8_lossy(&pb).contains("\"version\": 2"));
        assert_eq!(load(&pb, &LoadOptions::default()).unwrap().document, plain);
    }
    // two layers of one font keep its bytes once
    let mut d = Document::new(30, 20, Depth::U8).unwrap();
    for s in ["one", "two"] {
        let mut t = TextLayer::new(s);
        t.font = test_font();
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
        t.text = "Ax o".into();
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
    t.font = test_font();
    t.placement = Affine::rotate(10.0).then(&Affine::translate(4.5, 2.0));
    let id = h.push(Layer::text("t", t.clone())).unwrap();
    let id2 = h.push(Layer::text("b", TextLayer::new("built in"))).unwrap();
    t.size = 21.0;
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
        Box::new(|t| t.size = f64::NAN),
        Box::new(|t| t.size = 0.25),
        Box::new(|t| t.size = 5000.0),
        Box::new(|t| t.line_spacing = -1.0),
        Box::new(|t| t.line_spacing = f64::INFINITY),
        Box::new(|t| t.color = [0.0, 2.0, 0.0, 1.0]),
        Box::new(|t| t.color = [f32::NAN, 0.0, 0.0, 1.0]),
        Box::new(|t| t.placement.c = f64::NAN),
        Box::new(|t| t.placement.a = 1e40),
        Box::new(|t| t.placement = Affine::scale(0.0, 1.0)),
        Box::new(|t| t.placement = Affine::scale(1e-6, 1e-6)),
        Box::new(|t| t.text = "tab\there".into()),
        Box::new(|t| t.text = "cr\r\n".into()),
        Box::new(|t| t.text = "x".repeat(70_000)),
        Box::new(|t| t.text = "\n".repeat(5000)),
        // too large to draw, too far out
        Box::new(|t| {
            t.size = 4096.0;
            t.text = "WWWWWWWWWWWWWWWWWWWW".into();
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
            t.font = f;
            t.size = 18.0;
            if d.push(Layer::text("t", t)).is_ok() {
                drew += 1;
            }
        }
    }
    assert!(drew > 0);
    let _ = d.flatten(&Default::default()).unwrap();
}

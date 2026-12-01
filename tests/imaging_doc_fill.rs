//! The other painting tools (0.34 2c2): bucket fills, gradients and shapes against a whole-canvas reference of
//! their documented rules on `doc_fix` documents (both depths, with and without a selection, pixel layers and
//! masks); marks, undo and redo, scripts with hashes, and hostile values.

#[path = "support/doc_fix.rs"]
mod doc_fix;
#[path = "support/icc_ref.rs"]
mod icc_ref;
#[path = "support/lin_ref.rs"]
mod lin_ref;

use brightkiln::imaging::adjust::AdjustOptions;
use brightkiln::imaging::composite::{composite, BlendMode, Composite, Mask, MaskChannel, PorterDuff};
use brightkiln::imaging::doc::{
    Command, Content, Document, Fill, Gradient, GradientKind, History, Layer, LayerId, LayerMask, Sample, Script,
    Shape, ShapeKind, Spread,
};
use brightkiln::imaging::path::{coverage, Cap, Join, LineStyle, Path};
use brightkiln::imaging::{ColorSpace, Depth, Mode, PixelFormat, Raster, TILE};
use brightkiln::Rect;
use doc_fix::Lcg;

// ------------------------------------------------------------------ the reference

fn codes(fmt: PixelFormat, vals: &[f32]) -> Vec<u8> {
    let mut out = Vec::new();
    for &v in vals {
        if fmt.depth == Depth::U16 {
            out.extend_from_slice(&((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_ne_bytes());
        } else {
            out.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    out
}

fn luma(c: &[f32; 4]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// One pixel of a colour for a target.
fn paint(fmt: PixelFormat, mask: bool, c: &[f32; 4]) -> Vec<u8> {
    if mask {
        codes(fmt, &[luma(c)])
    } else {
        codes(fmt, c)
    }
}

/// A raster at `(x, y)` read over the whole canvas (`fill` where it has no pixels).
fn on_canvas(r: &Raster, x: i32, y: i32, w: u32, h: u32, fill: &[u8]) -> Vec<u8> {
    let bpp = r.format().bytes_per_pixel();
    let mut out: Vec<u8> = fill.repeat(w as usize * h as usize);
    let b = r.to_bytes();
    for ry in 0..r.height() as i64 {
        let cy = y as i64 + ry;
        if cy < 0 || cy >= h as i64 {
            continue;
        }
        for rx in 0..r.width() as i64 {
            let cx = x as i64 + rx;
            if cx < 0 || cx >= w as i64 {
                continue;
            }
            let s = (ry as usize * r.width() as usize + rx as usize) * bpp;
            let d = (cy as usize * w as usize + cx as usize) * bpp;
            out[d..d + bpp].copy_from_slice(&b[s..s + bpp]);
        }
    }
    out
}

/// A target: its format, raster with offset, outside value.
fn target(d: &Document, id: LayerId, mask: bool) -> (PixelFormat, Raster, i32, i32, Vec<u8>) {
    let l = d.layer(id).unwrap();
    if mask {
        let m = l.mask.as_ref().unwrap();
        let f = d.mask_format();
        (f, m.raster.clone(), m.x, m.y, codes(f, &[if m.reveal_outside { 1.0 } else { 0.0 }]))
    } else {
        let Content::Pixels { raster, x, y } = &l.content else { panic!() };
        let f = d.format();
        (f, raster.clone(), *x, *y, vec![0u8; f.bytes_per_pixel()])
    }
}

fn tile_rects(w: u32, h: u32) -> Vec<Rect> {
    let t = TILE as i32;
    let mut out = Vec::new();
    for ty in 0..(h as i32 + t - 1) / t {
        for tx in 0..(w as i32 + t - 1) / t {
            out.push(Rect { x: tx * t, y: ty * t, w: (w as i32 - tx * t).min(t), h: (h as i32 - ty * t).min(t) });
        }
    }
    out
}

/// One composite of a tool: the tiles it touches, its coverage over the canvas, its source and how.
struct Pass {
    tiles: Vec<Rect>,
    m: Vec<f32>,
    src: Raster,
    how: (PorterDuff, BlendMode, f32),
}

/// The grown rectangle of a raster taking in `tiles`, by whole tiles of its own grid.
fn grown(r: (i64, i64, i64, i64), tiles: &[Rect]) -> (i64, i64, i64, i64) {
    if tiles.is_empty() {
        return r;
    }
    let t = TILE as i64;
    let (x, y, x1, y1) = r;
    let (mut a, mut b, mut c, mut d) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for q in tiles {
        a = a.min(q.x as i64);
        b = b.min(q.y as i64);
        c = c.max((q.x + q.w) as i64);
        d = d.max((q.y + q.h) as i64);
    }
    let down = |o: i64, v: i64| o + (v - o).div_euclid(t) * t;
    let up = |o: i64, v: i64| o + (v - o + t - 1).div_euclid(t) * t;
    if x1 == x || y1 == y {
        return (down(x, a), down(y, b), up(x, c), up(y, d));
    }
    (x.min(down(x, a)), y.min(down(y, b)), x1.max(up(x, c)), y1.max(up(y, d)))
}

/// Checks a tool applied to `before` (giving `after`) against its passes over the whole canvas.
fn check(before: &Document, after: &Document, id: LayerId, mask: bool, passes: &[Pass], what: &str) {
    let (w, h) = (before.width(), before.height());
    let (fmt, raster, rx, ry, fill) = target(before, id, mask);
    let bpp = fmt.bytes_per_pixel();
    let dst0 = Raster::from_bytes(w, h, fmt, &on_canvas(&raster, rx, ry, w, h, &fill)).unwrap();
    let sel: Vec<f32> = match before.selection() {
        Some(r) => {
            let b = r.to_bytes();
            if before.depth() == Depth::U16 {
                b.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c) as f32 / 65535.0).collect()
            } else {
                b.iter().map(|&v| v as f32 / 255.0).collect()
            }
        }
        None => vec![1.0; (w * h) as usize],
    };
    let cf = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
    let mut e = dst0.clone();
    let mut rect = (rx as i64, ry as i64, rx as i64 + raster.width() as i64, ry as i64 + raster.height() as i64);
    let first = rect;
    for p in passes {
        if p.tiles.is_empty() {
            continue;
        }
        // only the tiles touched are composited
        let mut cov = vec![0.0f32; (w * h) as usize];
        for t in &p.tiles {
            for y in t.y..t.y + t.h {
                for x in t.x..t.x + t.w {
                    let i = (y as u32 * w + x as u32) as usize;
                    cov[i] = p.m[i] * sel[i];
                }
            }
        }
        let bytes: Vec<u8> = cov.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let o = Composite {
            op: p.how.0,
            blend: p.how.1,
            opacity: p.how.2,
            mask: Some(Mask {
                raster: Raster::from_bytes(w, h, cf, &bytes).unwrap(),
                offset: Some((0, 0)),
                channel: MaskChannel::Grey,
            }),
            base: AdjustOptions { threads: 1, ..Default::default() },
            ..Default::default()
        };
        e = if before.linear_light() && !mask {
            lin_ref::LinRef::new(&before.profile().unwrap()).composite_keeping(&e, &p.src, &o)
        } else {
            composite(&e, &p.src, &o).unwrap()
        };
        rect = grown(rect, &p.tiles);
    }
    let (_, ar, ax, ay, _) = target(after, id, mask);
    let want = e.to_bytes();
    if rect == first && want == dst0.to_bytes() {
        assert_eq!((ar.bounds(), ax, ay), (raster.bounds(), rx, ry), "{what}: unchanged, yet moved");
        assert_eq!(ar.to_bytes(), raster.to_bytes(), "{what}: unchanged, yet painted");
        return;
    }
    assert_eq!(
        (ax as i64, ay as i64, ax as i64 + ar.width() as i64, ay as i64 + ar.height() as i64),
        rect,
        "{what}: grown rectangle"
    );
    let got = on_canvas(&ar, ax, ay, w, h, &fill);
    for i in 0..(w * h) as usize {
        assert_eq!(
            got[i * bpp..(i + 1) * bpp],
            want[i * bpp..(i + 1) * bpp],
            "{what}: pixel ({}, {})",
            i % w as usize,
            i / w as usize
        );
    }
    // outside the canvas, as it was
    let old = on_canvas(&raster, rx - ax, ry - ay, ar.width(), ar.height(), &fill);
    let ab = ar.to_bytes();
    for yy in 0..ar.height() as i64 {
        for xx in 0..ar.width() as i64 {
            let (cx, cy) = (ax as i64 + xx, ay as i64 + yy);
            if cx >= 0 && cy >= 0 && cx < w as i64 && cy < h as i64 {
                continue;
            }
            let i = (yy as usize * ar.width() as usize + xx as usize) * bpp;
            assert_eq!(ab[i..i + bpp], old[i..i + bpp], "{what}: outside the canvas at ({cx}, {cy})");
        }
    }
}

/// A canvas raster of one pixel.
fn solid_canvas(w: u32, h: u32, fmt: PixelFormat, px: &[u8]) -> Raster {
    Raster::from_bytes(w, h, fmt, &px.repeat((w * h) as usize)).unwrap()
}

/// Canvas colours as RGBA codes as a sample reads them (alpha 0 all zero; a mask's values as grey).
fn sampled(d: &Document, f: &Fill) -> Vec<[u16; 4]> {
    let (w, h) = (d.width(), d.height());
    let read = |r: &Raster, x: i32, y: i32, fill: &[u8], grey: bool| -> Vec<[u16; 4]> {
        let fmt = r.format();
        let b = on_canvas(r, x, y, w, h, fill);
        let wide = fmt.depth == Depth::U16;
        let n = if grey { 1 } else { 4 };
        let bpp = fmt.bytes_per_pixel();
        (0..(w * h) as usize)
            .map(|i| {
                let s = |k: usize| {
                    if wide {
                        u16::from_ne_bytes([b[i * bpp + 2 * k], b[i * bpp + 2 * k + 1]])
                    } else {
                        b[i * bpp + k] as u16
                    }
                };
                if grey {
                    let v = s(0);
                    [v, v, v, if wide { 65535 } else { 255 }]
                } else {
                    let p = [s(0), s(1), s(2), s(3)];
                    let _ = n;
                    if p[3] == 0 {
                        [0; 4]
                    } else {
                        p
                    }
                }
            })
            .collect()
    };
    match f.sample {
        None => {
            let (fmt, r, x, y, fill) = target(d, f.id, f.mask);
            let _ = fmt;
            read(&r, x, y, &fill, f.mask)
        }
        Some(Sample::Merged) => {
            let fl = d.flatten(&Default::default()).unwrap();
            let z = vec![0u8; fl.format().bytes_per_pixel()];
            read(&fl, 0, 0, &z, false)
        }
        Some(Sample::Layer(id)) => {
            let Content::Pixels { raster, x, y } = &d.layer(id).unwrap().content else { panic!() };
            let z = vec![0u8; raster.format().bytes_per_pixel()];
            read(raster, *x, *y, &z, false)
        }
        _ => panic!(),
    }
}

/// The fill's region by the wand's rule, written again here.
fn region(d: &Document, f: &Fill) -> Vec<bool> {
    let (w, h) = (d.width() as usize, d.height() as usize);
    let px = sampled(d, f);
    let unit = if d.depth() == Depth::U16 { 257.0 } else { 1.0 };
    let seed = px[f.y as usize * w + f.x as usize];
    let near = |p: &[u16; 4]| {
        let m = p.iter().zip(&seed).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        m as f32 / unit <= f.tolerance
    };
    let mut out = vec![false; w * h];
    if !f.contiguous {
        for (o, p) in out.iter_mut().zip(&px) {
            *o = near(p);
        }
        return out;
    }
    let mut todo = vec![(f.x as usize, f.y as usize)];
    while let Some((x, y)) = todo.pop() {
        if out[y * w + x] || !near(&px[y * w + x]) {
            continue;
        }
        out[y * w + x] = true;
        let mut n = vec![];
        if x > 0 {
            n.push((x - 1, y));
        }
        if x + 1 < w {
            n.push((x + 1, y));
        }
        if y > 0 {
            n.push((x, y - 1));
        }
        if y + 1 < h {
            n.push((x, y + 1));
        }
        if f.diagonal {
            for (dx, dy) in [(-1i64, -1i64), (1, -1), (-1, 1), (1, 1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                    n.push((nx as usize, ny as usize));
                }
            }
        }
        todo.extend(n);
    }
    out
}

fn fill_passes(d: &Document, f: &Fill) -> Vec<Pass> {
    let (w, h) = (d.width(), d.height());
    let r = region(d, f);
    let m: Vec<f32> = r.iter().map(|&b| if b { 1.0 } else { 0.0 }).collect();
    let tiles = tile_rects(w, h)
        .into_iter()
        .filter(|t| (t.y..t.y + t.h).any(|y| (t.x..t.x + t.w).any(|x| r[(y as u32 * w + x as u32) as usize])))
        .collect();
    let (fmt, ..) = target(d, f.id, f.mask);
    let src = solid_canvas(w, h, fmt, &paint(fmt, f.mask, &f.color));
    vec![Pass { tiles, m, src, how: (PorterDuff::Over, f.blend, f.opacity) }]
}

/// A gradient's colour at a pixel by its documented rule, written again here.
fn gradient_color(g: &Gradient, px: i64, py: i64) -> [f32; 4] {
    let (x, y) = (px as f64 + 0.5, py as f64 + 0.5);
    let (sx, sy) = (g.start[0] as f64, g.start[1] as f64);
    let (dx, dy) = (g.end[0] as f64 - sx, g.end[1] as f64 - sy);
    let l2 = dx * dx + dy * dy;
    if l2 == 0.0 {
        return g.stops.last().unwrap().1;
    }
    let t = match g.kind {
        GradientKind::Radial => (((x - sx).powi(2) + (y - sy).powi(2)) / l2).sqrt(),
        _ => ((x - sx) * dx + (y - sy) * dy) / l2,
    };
    let t = match g.spread {
        Spread::Pad => t.clamp(0.0, 1.0),
        Spread::Repeat => t - t.floor(),
        _ => {
            let u = t - 2.0 * (t / 2.0).floor();
            if u > 1.0 {
                2.0 - u
            } else {
                u
            }
        }
    };
    if t < g.stops[0].0 as f64 {
        return g.stops[0].1;
    }
    let i = g.stops.iter().rposition(|s| s.0 as f64 <= t).unwrap();
    let Some(b) = g.stops.get(i + 1) else { return g.stops[i].1 };
    let a = &g.stops[i];
    let f = ((t - a.0 as f64) / (b.0 as f64 - a.0 as f64)) as f32;
    let al = a.1[3] + (b.1[3] - a.1[3]) * f;
    if al <= 0.0 {
        return [0.0; 4];
    }
    let mut out = [0.0f32; 4];
    for (k, o) in out.iter_mut().take(3).enumerate() {
        let (pa, pb) = (a.1[k] * a.1[3], b.1[k] * b.1[3]);
        *o = ((pa + (pb - pa) * f) / al).clamp(0.0, 1.0);
    }
    out[3] = al.clamp(0.0, 1.0);
    out
}

fn gradient_passes(d: &Document, g: &Gradient) -> Vec<Pass> {
    let (w, h) = (d.width(), d.height());
    let (fmt, ..) = target(d, g.id, g.mask);
    let mut px = Vec::new();
    let tiles = selected_tiles(d);
    let how = (PorterDuff::Over, g.blend, g.opacity);
    if d.linear_light() && !g.mask {
        // the stops decoded by the curves (not rounded), mixed in linear values, given as floats
        let l = lin_ref::LinRef::new(&d.profile().unwrap());
        let mut lg = g.clone();
        for (_, c) in lg.stops.iter_mut() {
            for (k, v) in c.iter_mut().take(3).enumerate() {
                *v = l.curves[k].at(*v as f64) as f32;
            }
        }
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                for v in gradient_color(&lg, x, y) {
                    px.extend_from_slice(&v.to_ne_bytes());
                }
            }
        }
        let src = Raster::from_bytes(w, h, lin_ref::LIN, &px).unwrap();
        return vec![Pass { tiles, m: vec![1.0; (w * h) as usize], src, how }];
    }
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            px.extend(paint(fmt, g.mask, &gradient_color(g, x, y)));
        }
    }
    let src = Raster::from_bytes(w, h, fmt, &px).unwrap();
    vec![Pass { tiles, m: vec![1.0; (w * h) as usize], src, how }]
}

/// The canvas tiles holding a selected pixel (all of them with no selection).
fn selected_tiles(d: &Document) -> Vec<Rect> {
    let w = d.width();
    tile_rects(w, d.height())
        .into_iter()
        .filter(|t| match d.selection() {
            None => true,
            Some(s) => {
                let b = s.to_bytes();
                let bpp = s.format().bytes_per_pixel();
                (t.y..t.y + t.h).any(|y| {
                    (t.x..t.x + t.w)
                        .any(|x| b[(y as u32 * w + x as u32) as usize * bpp..][..bpp].iter().any(|&v| v != 0))
                })
            }
        })
        .collect()
}

fn shape_path(k: &ShapeKind) -> Path {
    let mut p = Path::new();
    match k {
        ShapeKind::Rect { x, y, w, h } => p.rect(*x, *y, *w, *h),
        ShapeKind::Ellipse { x, y, w, h } => p.ellipse(*x, *y, *w, *h),
        ShapeKind::Polygon(pts) => p.add_polygon(pts),
        ShapeKind::Line(pts) => {
            for (i, q) in pts.iter().enumerate() {
                if i == 0 {
                    p.move_to(q[0], q[1]);
                } else {
                    p.line_to(q[0], q[1]);
                }
            }
        }
        _ => panic!(),
    }
    p
}

fn shape_passes(d: &Document, s: &Shape) -> Vec<Pass> {
    let (w, h) = (d.width(), d.height());
    let (fmt, ..) = target(d, s.id, s.mask);
    let outline = shape_path(&s.kind);
    let mut out = Vec::new();
    for (color, path) in [(s.fill, Some(outline.clone())), (s.stroke, s.stroke.map(|_| outline.stroked(&s.line)))] {
        let (Some(color), Some(path)) = (color, path) else { continue };
        // the coverage tile by tile, as the rasterizer gives it for each tile
        let mut m = vec![0.0f32; (w * h) as usize];
        let mut tiles = Vec::new();
        for t in tile_rects(w, h) {
            let c = coverage(&path, t, s.antialias).unwrap().to_bytes();
            let v: Vec<f32> = c.as_chunks::<4>().0.iter().map(|b| f32::from_ne_bytes(*b)).collect();
            if v.iter().any(|&x| x > 0.0) {
                tiles.push(t);
            }
            for y in 0..t.h {
                for x in 0..t.w {
                    m[((t.y + y) as u32 * w + (t.x + x) as u32) as usize] = v[(y * t.w + x) as usize];
                }
            }
        }
        let src = solid_canvas(w, h, fmt, &paint(fmt, s.mask, &color));
        out.push(Pass { tiles, m, src, how: (PorterDuff::Over, s.blend, s.opacity) });
    }
    out
}

fn doc_with_targets(seed: u64, w: u32, h: u32, depth: Depth) -> Document {
    let mut rng = Lcg(seed);
    let mut doc = doc_fix::random_doc(seed, w, h, depth, 2 + rng.below(3));
    let (pw, ph, sparse) = (1 + rng.below(w), 1 + rng.below(h), rng.below(2) == 0);
    let pic = doc_fix::picture(&mut rng, pw, ph, depth, sparse);
    let id = doc.push(Layer::pixels_at("paint", pic, rng.below(w) as i32 - 20, rng.below(h) as i32 - 20)).unwrap();
    let (gw, gh) = (1 + rng.below(w), 1 + rng.below(h));
    let g = doc_fix::grey(&mut rng, gw, gh, depth);
    let mut m = LayerMask::new(g, rng.below(w) as i32 - 10, rng.below(h) as i32 - 10);
    m.reveal_outside = rng.below(2) == 0;
    doc.edit(id, |l| l.mask = Some(m)).unwrap();
    for l in doc.ids() {
        doc.edit(l, |x| x.locked = false).unwrap();
    }
    doc
}

#[test]
fn fills_gradients_and_shapes_follow_their_rules() {
    for seed in 0..60u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) =
            if seed % 9 == 4 { (300, 50) } else { (20 + (seed as u32 * 13) % 50, 16 + (seed as u32 * 7) % 40) };
        let mut doc = doc_with_targets(seed, w, h, depth);
        let mut rng = Lcg(seed * 31 + 7);
        if seed % 3 != 0 {
            let (op, c) = doc_fix::select_op(&mut rng, &doc);
            let _ = doc.select(op, c);
        }
        for k in 0..6 {
            let (cmd, passes, id, mask) = match k % 3 {
                0 => {
                    let Some(f) = doc_fix::fill(&mut rng, &doc) else { continue };
                    let p = fill_passes(&doc, &f);
                    let (id, mask) = (f.id, f.mask);
                    (Command::Fill(f), p, id, mask)
                }
                1 => {
                    let Some(g) = doc_fix::gradient(&mut rng, &doc) else { continue };
                    let p = gradient_passes(&doc, &g);
                    let (id, mask) = (g.id, g.mask);
                    (Command::Gradient(g), p, id, mask)
                }
                _ => {
                    let Some(s) = doc_fix::shape(&mut rng, &doc) else { continue };
                    let p = shape_passes(&doc, &s);
                    let (id, mask) = (s.id, s.mask);
                    (Command::Shape(s), p, id, mask)
                }
            };
            let what = format!("seed {seed} op {k}: {cmd:?}");
            let mut hst = History::new(doc.clone(), Default::default());
            hst.set_threads(1 + k % 3);
            hst.apply(cmd).unwrap_or_else(|e| panic!("{}: {}", what.chars().take(300).collect::<String>(), e.message));
            check(&doc, hst.document(), id, mask, &passes, &what.chars().take(400).collect::<String>());
            doc = hst.into_document();
        }
    }
}

#[test]
fn fills_gradients_and_shapes_follow_their_rules_in_linear_light() {
    for seed in 0..30u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) = (20 + (seed as u32 * 13) % 50, 16 + (seed as u32 * 7) % 40);
        let mut doc = doc_with_targets(seed + 500, w, h, depth);
        let mut prng = icc_ref::Rng(seed + 17);
        doc.assign_profile(Some(&lin_ref::random_profile(&mut prng))).unwrap();
        doc.set_linear_light(true);
        let mut rng = Lcg(seed * 37 + 1);
        if seed % 3 != 0 {
            let (op, c) = doc_fix::select_op(&mut rng, &doc);
            let _ = doc.select(op, c);
        }
        for k in 0..6 {
            let (cmd, passes, id, mask) = match k % 3 {
                0 => {
                    let Some(f) = doc_fix::fill(&mut rng, &doc) else { continue };
                    let p = fill_passes(&doc, &f);
                    let (id, mask) = (f.id, f.mask);
                    (Command::Fill(f), p, id, mask)
                }
                1 => {
                    let Some(g) = doc_fix::gradient(&mut rng, &doc) else { continue };
                    let p = gradient_passes(&doc, &g);
                    let (id, mask) = (g.id, g.mask);
                    (Command::Gradient(g), p, id, mask)
                }
                _ => {
                    let Some(s) = doc_fix::shape(&mut rng, &doc) else { continue };
                    let p = shape_passes(&doc, &s);
                    let (id, mask) = (s.id, s.mask);
                    (Command::Shape(s), p, id, mask)
                }
            };
            let what: String = format!("linear seed {seed} op {k}: {cmd:?}").chars().take(400).collect();
            let mut hst = History::new(doc.clone(), Default::default());
            hst.set_threads(1 + k % 3);
            hst.apply(cmd).unwrap_or_else(|e| panic!("{what}: {}", e.message));
            check(&doc, hst.document(), id, mask, &passes, &what);
            doc = hst.into_document();
        }
    }
}

#[test]
fn a_gradient_in_linear_light_mixes_light() {
    let mut doc = Document::new(256, 1, Depth::U16).unwrap();
    let id = doc.push(Layer::pixels("p", Raster::new(256, 1, PixelFormat::RGBA16).unwrap())).unwrap();
    doc.set_linear_light(true);
    let g = Gradient::new(
        id,
        GradientKind::Linear,
        [0.0, 0.0],
        [256.0, 0.0],
        vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0, 1.0, 1.0, 1.0])],
    );
    let mut h = History::new(doc, Default::default());
    h.apply(Command::Gradient(g)).unwrap();
    let Content::Pixels { raster, .. } = &h.document().layer(id).unwrap().content else { panic!() };
    // the middle pixel (t = 128.5 / 256) holds about half the light, far above stored code 0.5
    let v = raster.get_pixel(128, 0).unwrap()[0] as f64;
    let l = brightkiln::imaging::color::Curve::srgb().eval(v);
    assert!((l - 128.5 / 256.0).abs() < 1e-3 && v > 0.7, "{v} {l}");
}

#[test]
fn simple_cases_by_hand() {
    let mut doc = Document::new(8, 1, Depth::U8).unwrap();
    let id = doc.push(Layer::pixels("p", Raster::new(8, 1, PixelFormat::RGBA8).unwrap())).unwrap();
    let mut h = History::new(doc, Default::default());
    // a linear gradient from black at pixel 0's centre to white at pixel 7's: codes rise by 255/7
    let stops = vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0, 1.0, 1.0, 1.0])];
    h.apply(Command::Gradient(Gradient::new(id, GradientKind::Linear, [0.5, 0.5], [7.5, 0.5], stops))).unwrap();
    let Content::Pixels { raster, .. } = &h.document().layer(id).unwrap().content else { panic!() };
    let r: Vec<u8> = raster.to_bytes().chunks(4).map(|c| c[0]).collect();
    assert_eq!(r[..8], [0, 36, 73, 109, 146, 182, 219, 255]);
    // a fill of everything that colour: one pixel (tolerance 0)
    h.apply(Command::Fill(with(Fill::new(id, 3, 0, [1.0, 0.0, 0.0, 1.0]), |f| f.tolerance = 0.0))).unwrap();
    let Content::Pixels { raster, .. } = &h.document().layer(id).unwrap().content else { panic!() };
    assert_eq!(raster.to_bytes()[8..16], [73, 73, 73, 255, 255, 0, 0, 255]);
    // a filled rectangle over pixels 1.5 to 3.5: half, whole, half
    let mut s = Shape::new(id, ShapeKind::Rect { x: 1.5, y: 0.0, w: 2.0, h: 1.0 });
    s.fill = Some([0.0, 0.0, 1.0, 1.0]);
    h.apply(Command::Shape(s)).unwrap();
    let Content::Pixels { raster, .. } = &h.document().layer(id).unwrap().content else { panic!() };
    assert_eq!(raster.to_bytes()[4..16], [18, 18, 146, 255, 0, 0, 255, 255, 128, 0, 128, 255]);
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    assert_eq!(names, ["gradient", "fill", "rectangle"]);
}

#[test]
fn sessions_with_the_tools_undo_redo_and_play_back() {
    for seed in 0..8u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) = if seed % 3 == 0 { (280, 40) } else { (40, 30) };
        let start = doc_with_targets(seed + 300, w, h, depth);
        let mut hst = History::new(start.clone(), Default::default());
        hst.record_hashed();
        let mut rng = Lcg(seed + 11);
        for _ in 0..12 {
            let c = match rng.below(4) {
                0 => doc_fix::fill(&mut rng, hst.document()).map(Command::Fill),
                1 => doc_fix::gradient(&mut rng, hst.document()).map(Command::Gradient),
                2 => doc_fix::shape(&mut rng, hst.document()).map(Command::Shape),
                _ => None,
            }
            .unwrap_or_else(|| doc_fix::command(&mut rng, hst.document()));
            let before = hst.document().flatten(&Default::default()).unwrap();
            let st = hst.document().stamp();
            let n = hst.undo_count();
            if hst.apply(c).is_ok() && hst.undo_count() > n {
                let after = hst.document().flatten(&Default::default()).unwrap();
                if after.format() == before.format() && after.bounds() == before.bounds() {
                    marked(&before, &after, &hst.document().changed_since(st));
                }
            }
        }
        let fin = hst.document().clone();
        let script = hst.take_script().unwrap();
        let text = script.to_text().unwrap();
        let back = Script::from_text(&text, &Default::default()).unwrap();
        for threads in [1, 3] {
            let mut p = History::new(start.clone(), Default::default());
            p.set_threads(threads);
            back.play(&mut p, &Default::default()).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            assert_eq!(*p.document(), fin, "seed {seed} threads {threads}");
        }
        while hst.can_undo() {
            hst.undo().unwrap();
        }
        assert_eq!(*hst.document(), start, "seed {seed}");
        while hst.can_redo() {
            hst.redo().unwrap();
        }
        assert_eq!(*hst.document(), fin, "seed {seed}");
    }
}

/// A value changed by `f`.
fn with<T>(mut v: T, f: impl FnOnce(&mut T)) -> T {
    f(&mut v);
    v
}

fn marked(a: &Raster, b: &Raster, marks: &[Rect]) {
    let fmt = a.format();
    let bpp = fmt.bytes_per_pixel();
    for r in tile_rects(a.width(), a.height()) {
        let n = r.w as usize * r.h as usize * bpp;
        let (mut x, mut y) = (vec![0; n], vec![0; n]);
        a.read_rect(r, fmt, &mut x, r.w as usize * bpp).unwrap();
        b.read_rect(r, fmt, &mut y, r.w as usize * bpp).unwrap();
        if x != y {
            assert!(marks.contains(&r), "tile {r:?} changed but is not marked");
        }
    }
}

#[test]
fn hostile_values_fail_cleanly() {
    let mut doc = Document::new(32, 32, Depth::U8).unwrap();
    let id = doc.push(Layer::pixels("p", Raster::new(32, 32, PixelFormat::RGBA8).unwrap())).unwrap();
    let g = doc.push(Layer::group("g")).unwrap();
    let mut h = History::new(doc, Default::default());
    let black = [0.0, 0.0, 0.0, 1.0];
    let bad_fills = [
        Fill::new(id, 32, 0, black),
        Fill::new(id, -1, 0, black),
        with(Fill::new(id, 0, 0, black), |f| f.tolerance = 300.0),
        with(Fill::new(id, 0, 0, black), |f| f.tolerance = f32::NAN),
        with(Fill::new(id, 0, 0, black), |f| f.opacity = 2.0),
        Fill::new(id, 0, 0, [f32::NAN, 0.0, 0.0, 1.0]),
        Fill::new(g, 0, 0, black),
        with(Fill::new(id, 0, 0, black), |f| f.mask = true),
        with(Fill::new(id, 0, 0, black), |f| f.sample = Some(Sample::Layer(g))),
    ];
    for f in bad_fills {
        assert!(h.apply(Command::Fill(f.clone())).is_err(), "{f:?}");
    }
    let stops = |v: Vec<(f32, [f32; 4])>| Gradient::new(id, GradientKind::Linear, [0.0; 2], [9.0, 0.0], v);
    let bad_grads = [
        stops(Vec::new()),
        stops((0..257).map(|i| (i as f32 / 256.0, black)).collect()),
        stops(vec![(0.5, black), (0.25, black)]),
        stops(vec![(1.5, black)]),
        stops(vec![(f32::NAN, black)]),
        with(stops(vec![(0.0, black)]), |g| g.start = [f32::INFINITY, 0.0]),
        with(stops(vec![(0.0, black)]), |g| g.end = [3e7, 0.0]),
    ];
    for g in bad_grads {
        assert!(h.apply(Command::Gradient(g.clone())).is_err(), "{g:?}");
    }
    let shape = |k: ShapeKind| {
        let mut s = Shape::new(id, k);
        s.stroke = Some(black);
        s
    };
    let mut wide = shape(ShapeKind::Line(vec![[0.0, 0.0], [5.0, 5.0]]));
    wide.line = LineStyle::new(5000.0);
    let mut miter = shape(ShapeKind::Line(vec![[0.0, 0.0], [5.0, 5.0], [9.0, 0.0]]));
    miter.line.join = Join::Miter(0.5);
    let mut filled_line = shape(ShapeKind::Line(vec![[0.0, 0.0], [5.0, 5.0]]));
    filled_line.fill = Some(black);
    let bad_shapes = [
        wide,
        miter,
        filled_line,
        shape(ShapeKind::Polygon(vec![[0.0, 0.0], [f32::NAN, 1.0], [3.0, 3.0]])),
        shape(ShapeKind::Rect { x: 0.0, y: 0.0, w: f32::INFINITY, h: 1.0 }),
        shape(ShapeKind::Line((0..(1 << 20) + 1).map(|i| [(i % 7) as f32, (i % 5) as f32]).collect())),
    ];
    for s in bad_shapes {
        assert!(h.apply(Command::Shape(s.clone())).is_err(), "{:?}", s.kind.name());
    }
    // degenerate polygons fill nothing; a shape neither filled nor stroked changes nothing
    let mut tiny = Shape::new(id, ShapeKind::Polygon(vec![[1.0, 1.0], [5.0, 5.0]]));
    tiny.fill = Some(black);
    h.apply(Command::Shape(tiny)).unwrap();
    h.apply(Command::Shape(Shape::new(id, ShapeKind::Rect { x: 0.0, y: 0.0, w: 9.0, h: 9.0 }))).unwrap();
    let mut neg = Shape::new(id, ShapeKind::Ellipse { x: 4.0, y: 4.0, w: -3.0, h: 2.0 });
    neg.fill = Some(black);
    h.apply(Command::Shape(neg)).unwrap();
    assert_eq!(h.undo_count(), 0);
    // locked layers are refused
    h.edit(id, |l| l.locked = true).unwrap();
    assert!(h.apply(Command::Fill(Fill::new(id, 0, 0, black))).is_err());
    let mut s = Shape::new(id, ShapeKind::Rect { x: 0.0, y: 0.0, w: 9.0, h: 9.0 });
    s.fill = Some(black);
    assert!(h.apply(Command::Shape(s)).is_err());
    let _ = Cap::Round;
}

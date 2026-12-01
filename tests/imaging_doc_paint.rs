//! Painting (0.34 2c1): the stroke rule against a whole-canvas reference of its documented definition, live
//! strokes against one call, marks, undo and redo, picking, scripts with hashes and hostile values.

#[path = "support/doc_fix.rs"]
mod doc_fix;
#[path = "support/icc_ref.rs"]
mod icc_ref;
#[path = "support/lin_ref.rs"]
mod lin_ref;

use brightkiln::imaging::adjust::AdjustOptions;
use brightkiln::imaging::composite::{composite, BlendMode, Composite, Mask, MaskChannel, PorterDuff};
use brightkiln::imaging::doc::{
    Brush, Command, Content, Document, History, Layer, LayerId, LayerMask, Sample, Script, Stroke, StrokePoint,
    StrokeTool, Tip,
};
use brightkiln::imaging::{ColorSpace, Depth, Mode, PixelFormat, Raster, TILE};
use brightkiln::Rect;
use doc_fix::Lcg;

// ------------------------------------------------------------------ the reference

fn top(d: Depth) -> f64 {
    if d == Depth::U16 {
        65535.0
    } else {
        255.0
    }
}

/// The dabs of a stroke by the documented rule: one at the first point, then one every `max(spacing · d, 1/4)`
/// along the lines, pressure taken linearly.
fn dabs(b: &Brush, pts: &[StrokePoint]) -> Vec<(f64, f64, f64, f32)> {
    let diam = |p: f64| b.size as f64 * (1.0 - b.size_pressure as f64 + b.size_pressure as f64 * p);
    let cap = |p: f64| (b.opacity as f64 * (1.0 - b.opacity_pressure as f64 + b.opacity_pressure as f64 * p)) as f32;
    let step = |d: f64| (b.spacing as f64 * d).max(0.25);
    let mut out = Vec::new();
    let mut left = 0.0;
    for (i, p) in pts.iter().enumerate() {
        let (px, py, pp) = (p.x as f64, p.y as f64, p.pressure as f64);
        if i == 0 {
            out.push((px, py, diam(pp), cap(pp)));
            left = step(diam(pp));
            continue;
        }
        let a = pts[i - 1];
        let (ax, ay, ap) = (a.x as f64, a.y as f64, a.pressure as f64);
        let (ex, ey) = (px - ax, py - ay);
        let len = (ex * ex + ey * ey).sqrt();
        let mut done = 0.0;
        while left <= len - done {
            done += left;
            let f = done / len;
            let q = ap + f * (pp - ap);
            out.push((ax + f * ex, ay + f * ey, diam(q), cap(q)));
            left = step(diam(q));
        }
        left -= len - done;
    }
    out
}

/// An image tip's levels: values (alpha, else Rec. 709 luma), then halved copies (means of four, 0 past the edge).
fn tip_levels(r: &Raster) -> Vec<(usize, usize, Vec<f32>)> {
    let (w, h) = (r.width() as usize, r.height() as usize);
    let alpha = matches!(r.format().mode, Mode::Rgba | Mode::GreyAlpha);
    let mut v = Vec::new();
    for y in 0..h as u32 {
        for x in 0..w as u32 {
            let p = r.get_pixel(x, y).unwrap();
            v.push(if alpha { p[3] } else { 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2] }.clamp(0.0, 1.0));
        }
    }
    let mut out = vec![(w, h, v)];
    while out.last().unwrap().0 > 1 || out.last().unwrap().1 > 1 {
        let (lw, lh, lv) = out.last().unwrap().clone();
        let (nw, nh) = (lw.div_ceil(2), lh.div_ceil(2));
        let mut n = vec![0.0f32; nw * nh];
        for y in 0..nh {
            for x in 0..nw {
                let mut s = 0.0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    if 2 * x + dx < lw && 2 * y + dy < lh {
                        s += lv[(2 * y + dy) * lw + 2 * x + dx];
                    }
                }
                n[y * nw + x] = s / 4.0;
            }
        }
        out.push((nw, nh, n));
    }
    out
}

/// A dab's tip value at a pixel centre, and half the side of its footprint.
fn tip_value(b: &Brush, levels: &[(usize, usize, Vec<f32>)], d: f64, cx: f64, cy: f64, px: f64, py: f64) -> f32 {
    let small = if d < 1.0 { (d * d) as f32 } else { 1.0 };
    let v = if levels.is_empty() {
        let rad = d / 2.0;
        let r = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
        let t = ((rad + 0.5 - r) / (1.0 + (1.0 - b.hardness as f64) * rad)).clamp(0.0, 1.0);
        (t * t * (3.0 - 2.0 * t)) as f32
    } else {
        let mut s = d / levels[0].0.max(levels[0].1) as f64;
        let mut k = 0;
        while s < 0.5 && k + 1 < levels.len() {
            k += 1;
            s *= 2.0;
        }
        let (lw, lh, lv) = &levels[k];
        let u = (px - cx) / s + *lw as f64 / 2.0 - 0.5;
        let v = (py - cy) / s + *lh as f64 / 2.0 - 0.5;
        let (i, j) = (u.floor(), v.floor());
        let (fu, fv) = ((u - i) as f32, (v - j) as f32);
        let at = |x: i64, y: i64| {
            if x < 0 || y < 0 || x >= *lw as i64 || y >= *lh as i64 {
                0.0
            } else {
                lv[y as usize * lw + x as usize]
            }
        };
        let (i, j) = (i as i64, j as i64);
        let t = at(i, j) * (1.0 - fu) + at(i + 1, j) * fu;
        let bt = at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu;
        t * (1.0 - fv) + bt * fv
    };
    v * small
}

fn footprint(b: &Brush, levels: &[(usize, usize, Vec<f32>)], d: f64) -> f64 {
    if levels.is_empty() {
        return d / 2.0 + 0.5;
    }
    let mut s = d / levels[0].0.max(levels[0].1) as f64;
    let mut k = 0;
    while s < 0.5 && k + 1 < levels.len() {
        k += 1;
        s *= 2.0;
    }
    let _ = b;
    (levels[k].0.max(levels[k].1) as f64 * s) / 2.0 + 1.0
}

/// A raster placed at `(x, y)` read over the whole canvas (`fill` where it has no pixels).
fn on_canvas(r: &Raster, x: i32, y: i32, w: u32, h: u32, fill: &[u8]) -> Vec<u8> {
    let fmt = r.format();
    let bpp = fmt.bytes_per_pixel();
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
            let s = ((ry as usize) * r.width() as usize + rx as usize) * bpp;
            let d = (cy as usize * w as usize + cx as usize) * bpp;
            out[d..d + bpp].copy_from_slice(&b[s..s + bpp]);
        }
    }
    out
}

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

/// The canvas tiles a stroke touches (by its dabs' footprints, cut to the canvas), and its coverage over the
/// canvas.
fn coverage(doc: &Document, s: &Stroke) -> (Vec<Rect>, Vec<f32>) {
    let (w, h) = (doc.width() as i64, doc.height() as i64);
    let levels = match &s.brush.tip {
        Tip::Image(r) => tip_levels(r),
        _ => Vec::new(),
    };
    let mut m = vec![0.0f32; (w * h) as usize];
    let t = TILE as i64;
    let tx = (w + t - 1) / t;
    let mut tiles = std::collections::BTreeSet::new();
    for (cx, cy, d, c) in dabs(&s.brush, &s.points) {
        let f = footprint(&s.brush, &levels, d);
        let x0 = ((cx - f).floor().max(0.0) as i64).min(w);
        let y0 = ((cy - f).floor().max(0.0) as i64).min(h);
        let x1 = ((cx + f).ceil().max(0.0) as i64).min(w);
        let y1 = ((cy + f).ceil().max(0.0) as i64).min(h);
        if x0 >= x1 || y0 >= y1 || d <= 0.0 {
            continue;
        }
        for ty in y0 / t..=(y1 - 1) / t {
            for txi in x0 / t..=(x1 - 1) / t {
                tiles.insert(ty * tx + txi);
            }
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let v = tip_value(&s.brush, &levels, d, cx, cy, x as f64 + 0.5, y as f64 + 0.5);
                if v <= 0.0 {
                    continue;
                }
                let p = &mut m[(y * w + x) as usize];
                *p = p.max(c.min(*p + s.brush.flow * v * (1.0 - *p)));
            }
        }
    }
    let rects = tiles
        .into_iter()
        .map(|k| {
            let (x, y) = ((k % tx) * t, (k / tx) * t);
            Rect { x: x as i32, y: y as i32, w: (w - x).min(t) as i32, h: (h - y).min(t) as i32 }
        })
        .collect();
    (rects, m)
}

/// The grown rectangle of a raster (canvas coordinates) taking in `tiles`, by whole tiles of its own grid.
fn grown(x: i32, y: i32, w: u32, h: u32, tiles: &[Rect]) -> (i64, i64, i64, i64) {
    let t = TILE as i64;
    let (x, y, w, h) = (x as i64, y as i64, w as i64, h as i64);
    let (mut a, mut b, mut c, mut d) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for r in tiles {
        a = a.min(r.x as i64);
        b = b.min(r.y as i64);
        c = c.max((r.x + r.w) as i64);
        d = d.max((r.y + r.h) as i64);
    }
    let down = |o: i64, v: i64| o + (v - o).div_euclid(t) * t;
    let up = |o: i64, v: i64| o + (v - o + t - 1).div_euclid(t) * t;
    if w == 0 || h == 0 {
        return (down(x, a), down(y, b), up(x, c), up(y, d));
    }
    (x.min(down(x, a)), y.min(down(y, b)), (x + w).max(up(x, c)), (y + h).max(up(y, d)))
}

/// Checks a stroke applied to `before` (giving `after`) against the reference.
fn check_stroke(before: &Document, after: &Document, s: &Stroke, what: &str) {
    let (w, h) = (before.width(), before.height());
    let l = before.layer(s.id).unwrap();
    let (fmt, (raster, rx, ry), fill) = if s.mask {
        let m = l.mask.as_ref().unwrap();
        let f = before.mask_format();
        (f, (m.raster.clone(), m.x, m.y), codes(f, &[if m.reveal_outside { 1.0 } else { 0.0 }]))
    } else {
        let Content::Pixels { raster, x, y } = &l.content else { panic!() };
        let f = before.format();
        (f, (raster.clone(), *x, *y), vec![0u8; f.bytes_per_pixel()])
    };
    let bpp = fmt.bytes_per_pixel();
    let (tiles, m) = coverage(before, s);
    // the expected canvas
    let dst = Raster::from_bytes(w, h, fmt, &on_canvas(&raster, rx, ry, w, h, &fill)).unwrap();
    let src = match &s.tool {
        StrokeTool::Paint { color, .. } => {
            let px = if s.mask {
                codes(fmt, &[0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]])
            } else {
                codes(fmt, color)
            };
            Raster::from_bytes(w, h, fmt, &px.repeat((w * h) as usize)).unwrap()
        }
        StrokeTool::Erase => {
            let px = if s.mask { codes(fmt, &[0.0]) } else { codes(fmt, &[0.0, 0.0, 0.0, 1.0]) };
            Raster::from_bytes(w, h, fmt, &px.repeat((w * h) as usize)).unwrap()
        }
        StrokeTool::Clone { source, dx, dy, .. } => {
            let (sr, sx, sy, sf) = if s.mask {
                (raster.clone(), rx, ry, fill.clone())
            } else {
                match source {
                    Sample::Merged => (before.flatten(&Default::default()).unwrap(), 0, 0, vec![0u8; bpp]),
                    Sample::Layer(id) => match &before.layer(*id).unwrap().content {
                        Content::Pixels { raster, x, y } => (raster.clone(), *x, *y, vec![0u8; bpp]),
                        _ => panic!(),
                    },
                    _ => panic!(),
                }
            };
            Raster::from_bytes(w, h, fmt, &on_canvas(&sr, sx - dx, sy - dy, w, h, &sf)).unwrap()
        }
        _ => panic!(),
    };
    let sel: Vec<f32> = match before.selection() {
        Some(r) => {
            let b = r.to_bytes();
            let t = top(before.depth()) as f32;
            if before.depth() == Depth::U16 {
                b.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c) as f32 / t).collect()
            } else {
                b.iter().map(|&v| v as f32 / t).collect()
            }
        }
        None => vec![1.0; (w * h) as usize],
    };
    let cov: Vec<u8> = m.iter().zip(&sel).flat_map(|(a, b)| (a * b).to_ne_bytes()).collect();
    let cf = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
    let (op, blend) = match &s.tool {
        StrokeTool::Paint { blend, .. } | StrokeTool::Clone { blend, .. } => (PorterDuff::Over, *blend),
        _ if !s.mask => (PorterDuff::DestinationOut, BlendMode::Normal),
        _ => (PorterDuff::Over, BlendMode::Normal),
    };
    let o = Composite {
        op,
        blend,
        mask: Some(Mask {
            raster: Raster::from_bytes(w, h, cf, &cov).unwrap(),
            offset: Some((0, 0)),
            channel: MaskChannel::Grey,
        }),
        base: AdjustOptions { threads: 1, ..Default::default() },
        ..Default::default()
    };
    let want = if before.linear_light() && !s.mask {
        lin_ref::LinRef::new(&before.profile().unwrap()).composite_keeping(&dst, &src, &o).to_bytes()
    } else {
        composite(&dst, &src, &o).unwrap().to_bytes()
    };
    // the target as painted
    let al = after.layer(s.id).unwrap();
    let (ar, ax, ay) = if s.mask {
        let m = al.mask.as_ref().unwrap();
        (m.raster.clone(), m.x, m.y)
    } else {
        let Content::Pixels { raster, x, y } = &al.content else { panic!() };
        (raster.clone(), *x, *y)
    };
    let grows = (!matches!(s.tool, StrokeTool::Erase) || s.mask) && !tiles.is_empty();
    let rect = if grows {
        grown(rx, ry, raster.width(), raster.height(), &tiles)
    } else {
        (rx as i64, ry as i64, rx as i64 + raster.width() as i64, ry as i64 + raster.height() as i64)
    };
    let same_place =
        rect == (rx as i64, ry as i64, rx as i64 + raster.width() as i64, ry as i64 + raster.height() as i64);
    if same_place && want == dst.to_bytes() {
        assert_eq!((ar.bounds(), ax, ay), (raster.bounds(), rx, ry), "{what}: unchanged stroke moved the layer");
        assert_eq!(ar.to_bytes(), raster.to_bytes(), "{what}: unchanged stroke changed pixels");
        return;
    }
    assert_eq!(
        (ax as i64, ay as i64, ax as i64 + ar.width() as i64, ay as i64 + ar.height() as i64),
        rect,
        "{what}: grown rectangle"
    );
    // inside the canvas: the reference; outside: as it was
    let got = on_canvas(&ar, ax, ay, w, h, &fill);
    let wb = want;
    for i in 0..(w * h) as usize {
        if got[i * bpp..(i + 1) * bpp] != wb[i * bpp..(i + 1) * bpp] {
            panic!(
                "{what}: pixel ({}, {}) is {:?}, the reference {:?} (coverage {})",
                i % w as usize,
                i / w as usize,
                &got[i * bpp..(i + 1) * bpp],
                &wb[i * bpp..(i + 1) * bpp],
                m[i]
            );
        }
    }
    let ab = ar.to_bytes();
    let old = on_canvas_rect(&raster, rx, ry, ax, ay, ar.width(), ar.height(), &fill);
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

/// A raster at `(x, y)` read over rectangle `(ax, ay, w, h)` (`fill` where it has no pixels).
#[allow(clippy::too_many_arguments)]
fn on_canvas_rect(r: &Raster, x: i32, y: i32, ax: i32, ay: i32, w: u32, h: u32, fill: &[u8]) -> Vec<u8> {
    on_canvas(r, x - ax, y - ay, w, h, fill)
}

fn layer_doc(seed: u64, w: u32, h: u32, depth: Depth) -> Document {
    let mut rng = Lcg(seed);
    let mut doc = doc_fix::random_doc(seed, w, h, depth, 2 + rng.below(3));
    // a pixel layer and a masked one always
    let (pw, ph, sparse) = (1 + rng.below(w), 1 + rng.below(h), rng.below(2) == 0);
    let pic = doc_fix::picture(&mut rng, pw, ph, depth, sparse);
    let id = doc.push(Layer::pixels_at("paint", pic, rng.below(w) as i32 - 20, rng.below(h) as i32 - 20)).unwrap();
    let (gw, gh) = (1 + rng.below(w), 1 + rng.below(h));
    let g = doc_fix::grey(&mut rng, gw, gh, depth);
    let mut m = LayerMask::new(g, rng.below(w) as i32 - 10, rng.below(h) as i32 - 10);
    m.reveal_outside = rng.below(2) == 0;
    doc.edit(id, |l| {
        l.mask = Some(m);
        l.locked = false;
    })
    .unwrap();
    doc
}

#[test]
fn strokes_follow_the_documented_rule() {
    for seed in 0..48u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) =
            if seed % 7 == 3 { (300, 70) } else { (24 + (seed as u32 * 13) % 60, 20 + (seed as u32 * 7) % 50) };
        let mut doc = layer_doc(seed, w, h, depth);
        let mut rng = Lcg(seed * 977 + 5);
        for l in doc.ids() {
            doc.edit(l, |x| x.locked = false).unwrap();
        }
        if seed % 3 != 0 {
            let (op, c) = doc_fix::select_op(&mut rng, &doc);
            let _ = doc.select(op, c);
        }
        for k in 0..4 {
            let Some(s) = doc_fix::stroke(&mut rng, &doc) else { continue };
            let mut h = History::new(doc.clone(), Default::default());
            h.set_threads(1 + (k % 3));
            let what = format!("seed {seed} stroke {k} ({:?}, mask {})", s.tool, s.mask);
            h.stroke(s.clone()).unwrap_or_else(|e| panic!("{what}: {}", e.message));
            check_stroke(&doc, h.document(), &s, &what);
            doc = h.into_document();
        }
    }
}

#[test]
fn strokes_follow_the_documented_rule_in_linear_light() {
    for seed in 0..24u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) = (24 + (seed as u32 * 13) % 60, 20 + (seed as u32 * 7) % 50);
        let mut doc = layer_doc(seed + 1000, w, h, depth);
        let mut prng = icc_ref::Rng(seed + 31);
        doc.assign_profile(Some(&lin_ref::random_profile(&mut prng))).unwrap();
        doc.set_linear_light(true);
        let mut rng = Lcg(seed * 131 + 7);
        for l in doc.ids() {
            doc.edit(l, |x| x.locked = false).unwrap();
        }
        if seed % 3 != 0 {
            let (op, c) = doc_fix::select_op(&mut rng, &doc);
            let _ = doc.select(op, c);
        }
        for k in 0..4 {
            let Some(s) = doc_fix::stroke(&mut rng, &doc) else { continue };
            let mut h = History::new(doc.clone(), Default::default());
            h.set_threads(1 + (k % 3));
            let what = format!("linear seed {seed} stroke {k} ({:?}, mask {})", s.tool, s.mask);
            h.stroke(s.clone()).unwrap_or_else(|e| panic!("{what}: {}", e.message));
            check_stroke(&doc, h.document(), &s, &what);
            doc = h.into_document();
        }
    }
}

#[test]
fn a_soft_dab_in_linear_light_keeps_untouched_codes() {
    // a profile whose curve is flat in places: decoding then encoding would merge codes, keeping does not
    let mut doc = Document::new(40, 30, Depth::U8).unwrap();
    let mut rng = Lcg(2);
    let pic = doc_fix::picture(&mut rng, 40, 30, Depth::U8, false);
    let id = doc.push(Layer::pixels("p", pic.clone())).unwrap();
    let flat = icc_ref::IccFix::rgb(
        4,
        [[0.4361, 0.3851, 0.1431], [0.2225, 0.7169, 0.0606], [0.0139, 0.0971, 0.7141]],
        [
            icc_ref::curv(&[0, 0, 30000, 30000, 65535]),
            icc_ref::curv(&[0, 0, 30000, 30000, 65535]),
            icc_ref::curv(&[0, 0, 30000, 30000, 65535]),
        ],
        "flat",
    );
    doc.assign_profile(Some(&brightkiln::imaging::color::Profile::parse(&flat.bytes()).unwrap())).unwrap();
    doc.set_linear_light(true);
    let mut b = Brush::round(9.0);
    b.hardness = 0.0;
    let s = Stroke::new(id, StrokeTool::paint([1.0, 0.0, 0.0, 1.0]), b, vec![StrokePoint::new(20.0, 15.0)]);
    let mut h = History::new(doc.clone(), Default::default());
    h.stroke(s.clone()).unwrap();
    check_stroke(&doc, h.document(), &s, "flat curve");
    let Content::Pixels { raster, .. } = &h.document().layer(id).unwrap().content else { panic!() };
    // far from the dab every pixel is as it was
    assert_eq!(
        raster.crop(Rect { x: 0, y: 0, w: 8, h: 30 }).unwrap(),
        pic.crop(Rect { x: 0, y: 0, w: 8, h: 30 }).unwrap()
    );
}

#[test]
fn a_large_brush_on_a_large_canvas_marks_only_tiles_it_touches() {
    let mut doc = Document::new(1000, 600, Depth::U8).unwrap();
    let id = doc.push(Layer::pixels_at("p", Raster::new(10, 10, doc.format()).unwrap(), 300, 300)).unwrap();
    let mut h = History::new(doc.clone(), Default::default());
    let s0 = h.document().stamp();
    let s = Stroke::new(
        id,
        StrokeTool::paint([1.0, 0.0, 0.0, 1.0]),
        Brush::round(20.0),
        vec![StrokePoint::new(10.0, 10.0), StrokePoint::new(40.0, 30.0), StrokePoint::new(900.0, 30.0)],
    );
    h.stroke(s.clone()).unwrap();
    let marked = h.document().changed_since(s0);
    // the stroke runs along the top row of tiles: 4 tiles of the 4 x 3
    assert_eq!(marked.len(), 4, "{marked:?}");
    check_stroke(&doc, h.document(), &s, "large");
    // the raster grew from 300, 300 by whole tiles to take in the top row
    let Content::Pixels { raster, x, y } = &h.document().layer(id).unwrap().content else { panic!() };
    assert_eq!((*x, *y), (300 - 2 * 256, 300 - 2 * 256));
    assert_eq!((raster.width(), raster.height()), (5 * 256, 2 * 256 + 10));
    assert!(h.undo().unwrap());
    assert_eq!(*h.document(), doc);
}

#[test]
fn live_strokes_give_what_one_call_gives() {
    for seed in 0..24u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) = if seed % 5 == 1 { (290, 60) } else { (30 + seed as u32 % 50, 25 + seed as u32 % 40) };
        let mut doc = layer_doc(seed + 100, w, h, depth);
        for l in doc.ids() {
            doc.edit(l, |x| x.locked = false).unwrap();
        }
        if seed % 3 == 2 {
            // linear light (0.34 4a3)
            doc.assign_profile(Some(&lin_ref::random_profile(&mut icc_ref::Rng(seed)))).unwrap();
            doc.set_linear_light(true);
        }
        let mut rng = Lcg(seed + 31);
        if seed % 2 == 1 {
            let (op, c) = doc_fix::select_op(&mut rng, &doc);
            let _ = doc.select(op, c);
        }
        let Some(mut s) = doc_fix::stroke(&mut rng, &doc) else { continue };
        let n = 2 + rng.below(30);
        s.points = doc_fix::stroke_points(&mut rng, w, h, n);
        let mut one = History::new(doc.clone(), Default::default());
        one.stroke(s.clone()).unwrap();
        let mut live = History::new(doc.clone(), Default::default());
        live.set_threads(1 + seed as usize % 3);
        let mut view = brightkiln::imaging::doc::Renderer::new();
        let _ = view.render(live.document(), live.document().bounds(), &Default::default()).unwrap();
        live.stroke_begin(s.id, s.mask, s.tool.clone(), s.brush.clone()).unwrap();
        assert!(live.stroke_active());
        let mut i = 0;
        while i < s.points.len() {
            let n = rng.below(5) as usize;
            let part = &s.points[i..(i + n).min(s.points.len())];
            let st = live.document().stamp();
            let before = live.document().flatten(&Default::default()).unwrap();
            live.stroke_add(part).unwrap();
            let after = live.document().flatten(&Default::default()).unwrap();
            assert_changes_marked(&before, &after, &live.document().changed_since(st), "live add");
            // a renderer redrawing only the marked tiles stays right
            let v = view.render(live.document(), live.document().bounds(), &Default::default()).unwrap();
            assert_eq!(v.to_bytes(), after.to_bytes(), "seed {seed}: renderer during the stroke");
            // every other change is refused while it is live
            assert!(live.undo().is_err() && live.apply(Command::Remove(s.id)).is_err());
            i += n;
        }
        live.stroke_end().unwrap();
        assert!(!live.stroke_active());
        assert_eq!(*live.document(), *one.document(), "seed {seed}");
        assert_eq!(live.steps(), one.steps(), "seed {seed}");
        // cancelling gives the document back
        let mut c = History::new(doc.clone(), Default::default());
        c.stroke_begin(s.id, s.mask, s.tool.clone(), s.brush.clone()).unwrap();
        c.stroke_add(&s.points).unwrap();
        c.stroke_cancel().unwrap();
        assert_eq!(*c.document(), doc);
        assert_eq!(c.undo_count(), 0);
    }
}

fn assert_changes_marked(a: &Raster, b: &Raster, marked: &[Rect], what: &str) {
    let fmt = a.format();
    let bpp = fmt.bytes_per_pixel();
    let t = TILE as i32;
    for ty in 0..(a.height() as i32 + t - 1) / t {
        for tx in 0..(a.width() as i32 + t - 1) / t {
            let r = Rect {
                x: tx * t,
                y: ty * t,
                w: (a.width() as i32 - tx * t).min(t),
                h: (a.height() as i32 - ty * t).min(t),
            };
            let n = r.w as usize * r.h as usize * bpp;
            let (mut x, mut y) = (vec![0; n], vec![0; n]);
            a.read_rect(r, fmt, &mut x, r.w as usize * bpp).unwrap();
            b.read_rect(r, fmt, &mut y, r.w as usize * bpp).unwrap();
            if x != y {
                assert!(marked.contains(&r), "{what}: tile {tx},{ty} changed but is not marked");
            }
        }
    }
}

#[test]
fn strokes_mixed_into_sessions_undo_and_redo_with_marks() {
    for seed in 0..8u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) = if seed % 3 == 0 { (280, 40) } else { (40, 30) };
        let start = layer_doc(seed + 500, w, h, depth);
        let mut hst = History::new(start.clone(), Default::default());
        let mut rng = Lcg(seed + 7);
        let mut states = vec![start.clone()];
        for _ in 0..12 {
            let c = if rng.below(2) == 0 {
                match doc_fix::stroke(&mut rng, hst.document()) {
                    Some(s) => Command::Stroke(s),
                    None => doc_fix::command(&mut rng, hst.document()),
                }
            } else {
                doc_fix::command(&mut rng, hst.document())
            };
            let before = hst.document().flatten(&Default::default()).unwrap();
            let st = hst.document().stamp();
            let n = hst.undo_count();
            if hst.apply(c).is_ok() && hst.undo_count() > n {
                let after = hst.document().flatten(&Default::default()).unwrap();
                if after.format() == before.format() && after.bounds() == before.bounds() {
                    assert_changes_marked(&before, &after, &hst.document().changed_since(st), "apply");
                }
                states.push(hst.document().clone());
            }
        }
        let fin = hst.document().clone();
        while hst.can_undo() {
            let before = hst.document().flatten(&Default::default()).unwrap();
            let st = hst.document().stamp();
            hst.undo().unwrap();
            let after = hst.document().flatten(&Default::default()).unwrap();
            if after.format() == before.format() && after.bounds() == before.bounds() {
                assert_changes_marked(&before, &after, &hst.document().changed_since(st), "undo");
            }
        }
        assert_eq!(*hst.document(), start, "seed {seed}: undone all the way");
        while hst.can_redo() {
            hst.redo().unwrap();
        }
        assert_eq!(*hst.document(), fin, "seed {seed}: redone");
        let _ = states;
    }
}

#[test]
fn scripts_replay_strokes_on_any_thread_count_and_hashes_catch_a_changed_step() {
    for seed in 0..8u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let start = layer_doc(seed + 900, 48, 36, depth);
        let mut h = History::new(start.clone(), Default::default());
        h.record_hashed();
        let mut rng = Lcg(seed + 3);
        for k in 0..10 {
            if k % 3 == 2 {
                if let Some(s) = doc_fix::stroke(&mut rng, h.document()) {
                    // a live stroke records as one stroke
                    if h.stroke_begin(s.id, s.mask, s.tool.clone(), s.brush.clone()).is_ok() {
                        h.stroke_add(&s.points).unwrap();
                        h.stroke_end().unwrap();
                    }
                }
            } else if let Some(s) = doc_fix::stroke(&mut rng, h.document()) {
                let _ = h.stroke(s);
            } else {
                let _ = h.apply(doc_fix::command(&mut rng, h.document()));
            }
            if rng.below(5) == 0 {
                let _ = h.undo();
            }
        }
        let script = h.take_script().unwrap();
        assert!(script.has_hashes() || script.is_empty());
        let text = script.to_text().unwrap();
        let back = Script::from_text(&text, &Default::default()).unwrap();
        for threads in [1, 2, 5] {
            let mut p = History::new(start.clone(), Default::default());
            p.set_threads(threads);
            back.play(&mut p, &Default::default()).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            assert_eq!(*p.document(), *h.document(), "seed {seed} threads {threads}");
            assert_eq!(p.steps(), h.steps(), "seed {seed} threads {threads}");
        }
        // a changed stroke is caught at its step
        if let Some(i) = text.find("\"stroke\": {") {
            let j = text[i..].find("\"points\": [").unwrap() + i + "\"points\": [".len();
            let mut bad = text.clone();
            bad.insert_str(j, "[3.5, 3.5, 1],");
            let s = Script::from_text(&bad, &Default::default()).unwrap();
            // without the hashes it plays; when that changes the result, the hashes catch it
            let mut q = History::new(start.clone(), Default::default());
            s.without_hashes().play(&mut q, &Default::default()).unwrap();
            if *q.document() != *h.document() {
                let mut p = History::new(start.clone(), Default::default());
                let e = s.play(&mut p, &Default::default()).unwrap_err();
                assert!(e.to_string().contains("differ from the recording"), "seed {seed}: {e}");
            }
        }
    }
}

#[test]
fn picking_colours() {
    let mut doc = Document::new(4, 2, Depth::U8).unwrap();
    let px = [255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0, 255, 0, 128].repeat(2);
    let r = Raster::from_bytes(4, 2, PixelFormat::RGBA8, &px).unwrap();
    let id = doc.push(Layer::pixels("p", r)).unwrap();
    assert_eq!(doc.pick(0, 0, 0, Sample::Merged).unwrap(), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(doc.pick(2, 1, 0, Sample::Layer(id)).unwrap(), [0.0; 4]);
    // the 3 x 2 square around (1, 0): red, blue, clear, twice
    let p = doc.pick(1, 0, 1, Sample::Layer(id)).unwrap();
    assert_eq!(p, [0.5, 0.0, 0.5, 2.0 / 3.0]);
    // alpha-weighted: green at half alpha with clear
    let q = doc.pick(3, 0, 0, Sample::Merged).unwrap();
    assert_eq!(q[1], 1.0);
    assert!(doc.pick(4, 0, 0, Sample::Merged).is_err());
    assert!(doc.pick(0, 0, 501, Sample::Merged).is_err());
    assert!(doc.pick(0, 0, 0, Sample::Layer(LayerId::from_u64(99))).is_err());
}

#[test]
fn hostile_strokes_fail_cleanly() {
    let mut doc = Document::new(64, 64, Depth::U8).unwrap();
    let id = doc.push(Layer::pixels("p", Raster::new(64, 64, doc.format()).unwrap())).unwrap();
    let grp = doc.push(Layer::group("g")).unwrap();
    let mut h = History::new(doc.clone(), Default::default());
    let tool = StrokeTool::paint([1.0, 1.0, 1.0, 1.0]);
    let pts = vec![StrokePoint::new(1.0, 1.0)];
    let bad = |b: Brush| Stroke::new(id, tool.clone(), b, pts.clone());
    let mut b = Brush::round(4097.0);
    assert!(h.stroke(bad(b.clone())).is_err());
    b = Brush::round(f32::NAN);
    assert!(h.stroke(bad(b.clone())).is_err());
    b = Brush::default();
    b.spacing = 0.0;
    assert!(h.stroke(bad(b.clone())).is_err());
    b = Brush::default();
    b.flow = 1.5;
    assert!(h.stroke(bad(b)).is_err());
    let mut tip = Brush::default();
    tip.tip = Tip::Image(Raster::new(4097, 1, PixelFormat::GREY8).unwrap());
    assert!(h.stroke(bad(tip)).is_err());
    // NaN pressure, infinite points, a colour outside 0 to 1, no points
    for p in [
        StrokePoint::with_pressure(1.0, 1.0, f32::NAN),
        StrokePoint::new(f32::INFINITY, 0.0),
        StrokePoint::new(3e7, 0.0),
    ] {
        assert!(h.stroke(Stroke::new(id, tool.clone(), Brush::default(), vec![p])).is_err());
    }
    assert!(h.stroke(Stroke::new(id, StrokeTool::paint([2.0, 0.0, 0.0, 1.0]), Brush::default(), pts.clone())).is_err());
    assert!(h.stroke(Stroke::new(id, tool.clone(), Brush::default(), Vec::new())).is_err());
    // a group's pixels, a mask it lacks, a locked layer
    assert!(h.stroke(Stroke::new(grp, tool.clone(), Brush::default(), pts.clone())).is_err());
    let mut m = Stroke::new(id, tool.clone(), Brush::default(), pts.clone());
    m.mask = true;
    assert!(h.stroke(m).is_err());
    h.edit(id, |l| l.locked = true).unwrap();
    assert!(h.stroke(Stroke::new(id, tool.clone(), Brush::default(), pts.clone())).is_err());
    h.edit(id, |l| l.locked = false).unwrap();
    // endless strokes: too many dabs, too much work, too many points
    let mut tiny = Brush::round(0.0);
    tiny.spacing = 0.01;
    let long = vec![StrokePoint::new(0.0, 0.0), StrokePoint::new(1e7, 0.0)];
    let e = h.stroke(Stroke::new(id, tool.clone(), tiny, long)).unwrap_err();
    assert!(e.message.contains("2^24 dabs"), "{}", e.message);
    let mut huge = Brush::round(4096.0);
    huge.spacing = 0.01;
    let e = h
        .stroke(Stroke::new(id, tool.clone(), huge, vec![StrokePoint::new(0.0, 0.0), StrokePoint::new(1e5, 0.0)]))
        .unwrap_err();
    assert!(e.message.contains("2^34"), "{}", e.message);
    let many = vec![StrokePoint::new(5.0, 5.0); (1 << 20) + 1];
    assert!(h.stroke(Stroke::new(id, tool.clone(), Brush::default(), many)).is_err());
    // live: a bad add leaves the stroke as it was
    h.stroke_begin(id, false, tool.clone(), Brush::default()).unwrap();
    h.stroke_add(&[StrokePoint::new(5.0, 5.0)]).unwrap();
    let mid = h.document().clone();
    assert!(h.stroke_add(&[StrokePoint::with_pressure(6.0, 6.0, -1.0)]).is_err());
    assert_eq!(*h.document(), mid);
    assert!(h.stroke_begin(id, false, tool.clone(), Brush::default()).is_err());
    h.stroke_end().unwrap();
    assert!(h.stroke_add(&pts).is_err() && h.stroke_end().is_err() && h.stroke_cancel().is_err());
    assert_eq!(h.undo_name(), Some("brush"));
    assert_ne!(*h.document(), doc);
}

#[test]
fn a_hard_round_dab_covers_its_disc() {
    // a 10-pixel hard dab centred on pixel (10, 10): 1 up to 4 pixels away, 0 from 6, S(0.5) at 5
    let mut doc = Document::new(20, 20, Depth::U8).unwrap();
    let id = doc.push(Layer::pixels("p", Raster::new(20, 20, doc.format()).unwrap())).unwrap();
    let mut h = History::new(doc, Default::default());
    h.stroke(Stroke::new(
        id,
        StrokeTool::paint([1.0, 1.0, 1.0, 1.0]),
        Brush::round(10.0),
        vec![StrokePoint::new(10.5, 10.5)],
    ))
    .unwrap();
    let Content::Pixels { raster, .. } = &h.document().layer(id).unwrap().content else { panic!() };
    let a = |x: u32, y: u32| raster.to_bytes()[((y * raster.width() + x) * 4 + 3) as usize];
    assert_eq!((a(10, 10), a(6, 10), a(14, 10), a(10, 6)), (255, 255, 255, 255));
    assert_eq!((a(4, 10), a(16, 10), a(0, 0)), (0, 0, 0)); // 6 away: the ramp ends at R + 0.5
    assert_eq!((a(5, 10), a(15, 10)), (128, 128)); // 5 away: S(0.5) = 0.5
}

#[test]
fn the_hash_check_names_the_step_that_changed() {
    let start = Document::new(16, 16, Depth::U8).unwrap();
    let mut h = History::new(start.clone(), Default::default());
    h.record_hashed();
    let id = h.push(Layer::pixels("p", Raster::new(16, 16, PixelFormat::RGBA8).unwrap())).unwrap();
    let red = StrokeTool::paint([1.0, 0.0, 0.0, 1.0]);
    h.stroke(Stroke::new(id, red, Brush::round(6.0), vec![StrokePoint::new(4.0, 4.0), StrokePoint::new(12.0, 4.0)]))
        .unwrap();
    h.stroke(Stroke::new(id, StrokeTool::Erase, Brush::round(3.0), vec![StrokePoint::new(8.0, 4.0)])).unwrap();
    let text = h.take_script().unwrap().to_text().unwrap();
    assert_eq!(text.matches("\"hash\"").count(), 3, "{text}");
    let s = Script::from_text(&text, &Default::default()).unwrap();
    let mut doc = start.clone();
    s.play_document(&mut doc, &Default::default()).unwrap();
    assert_eq!(doc, *h.document());
    // a brightkiln painting the brush otherwise: here, another size in the script
    let changed = text.replace("\"size\": 6", "\"size\": 7");
    assert_ne!(changed, text);
    let s = Script::from_text(&changed, &Default::default()).unwrap();
    let mut doc = start.clone();
    let e = s.play_document(&mut doc, &Default::default()).unwrap_err().to_string();
    assert!(e.contains("step \"brush\"") && e.contains("entries[1]"), "{e}");
    assert_eq!(doc, start, "a failed play changes nothing");
}

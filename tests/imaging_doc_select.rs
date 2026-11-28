//! Selections (`imaging::doc`, 0.34 2b): every op checked against a whole-canvas reference of its documented rule
//! on `doc_fix` documents; the history (undo all the way, redo), scripts on any thread count, `.bkimage` files,
//! and hostile values.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{
    open, ColorRange, Combine, Command, DocFormat, Document, History, HistoryLimits, Layer, LayerSource, LoadOptions,
    PlayOptions, Sample, SaveOptions, Script, SelectOp, Wand,
};
use brightkiln::imaging::filter::{gaussian_blur, FilterOptions, GaussianBlur, Light};
use brightkiln::imaging::path::{coverage, Path};
use brightkiln::imaging::resample::{project, Affine, Frame, Projective, Sampler, Transform};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::Rect;
use doc_fix::{grey, picture, random_doc, select_op, Lcg};

fn top(d: Depth) -> u32 {
    if d == Depth::U16 {
        65535
    } else {
        255
    }
}

/// A grey raster's codes.
fn codes(r: &Raster) -> Vec<u32> {
    let m = if r.format().depth == Depth::U16 { 65535.0 } else { 255.0 };
    let mut v = Vec::new();
    for y in 0..r.height() {
        for x in 0..r.width() {
            v.push((r.get_pixel(x, y).unwrap()[0] * m).round() as u32);
        }
    }
    v
}

fn grey_of(v: &[u32], w: u32, h: u32, d: Depth) -> Raster {
    let fmt = if d == Depth::U16 { PixelFormat::GREY16 } else { PixelFormat::GREY8 };
    let m = top(d) as f32;
    let mut r = Raster::new(w, h, fmt).unwrap();
    for y in 0..h {
        for x in 0..w {
            let c = v[(y * w + x) as usize] as f32 / m;
            r.set_pixel(x, y, [c, c, c, 1.0]);
        }
    }
    r
}

fn sel(d: &Document) -> Vec<u32> {
    match d.selection() {
        Some(s) => codes(s),
        None => vec![0; (d.width() * d.height()) as usize],
    }
}

/// The colours a sample reads, as codes (alpha 0 all zero), by plain public calls.
fn sampled(d: &Document, s: Sample) -> Vec<[u32; 4]> {
    let (w, h) = (d.width(), d.height());
    let m = top(d.depth()) as f32;
    let mut out = vec![[0u32; 4]; (w * h) as usize];
    let (r, ox, oy) = match s {
        Sample::Merged => (d.flatten(&Default::default()).unwrap(), 0, 0),
        Sample::Layer(id) => match &d.layer(id).unwrap().content {
            brightkiln::imaging::doc::Content::Pixels { raster, x, y } => (raster.clone(), *x, *y),
            _ => unreachable!(),
        },
        _ => unreachable!(),
    };
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (sx, sy) = (x - ox, y - oy);
            if sx < 0 || sy < 0 || sx >= r.width() as i32 || sy >= r.height() as i32 {
                continue;
            }
            let p = r.get_pixel(sx as u32, sy as u32).unwrap();
            let c = p.map(|v| (v * m).round() as u32);
            out[(y * w as i32 + x) as usize] = if c[3] == 0 { [0; 4] } else { c };
        }
    }
    out
}

fn dist(a: &[u32; 4], b: &[u32; 4], d: Depth) -> f32 {
    let m = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
    if d == Depth::U16 {
        m as f32 / 257.0
    } else {
        m as f32
    }
}

/// The documented rule of an op, on the whole canvas (codes), from the selection before it.
fn reference(d: &Document, op: &SelectOp, how: Combine) -> Option<Vec<u32>> {
    let (w, h, depth) = (d.width() as usize, d.height() as usize, d.depth());
    let m = top(depth);
    let old = d.selection().map(codes);
    let shape = |p: Path, aa: bool| -> Vec<u32> {
        let c = coverage(&p, d.bounds(), aa).unwrap();
        let mut v = Vec::new();
        for y in 0..h as u32 {
            for x in 0..w as u32 {
                v.push((c.get_pixel(x, y).unwrap()[0] as f64 * m as f64 + 0.5).floor() as u32);
            }
        }
        v
    };
    let made: Vec<u32> = match op {
        SelectOp::Rect { x, y, w: rw, h: rh, antialias } => {
            let mut p = Path::new();
            p.rect(*x, *y, *rw, *rh);
            shape(p, *antialias)
        }
        SelectOp::Ellipse { x, y, w: rw, h: rh, antialias } => {
            let mut p = Path::new();
            p.ellipse(*x, *y, *rw, *rh);
            shape(p, *antialias)
        }
        SelectOp::Polygon { points, antialias } | SelectOp::Lasso { points, antialias } => {
            shape(Path::polygon(points), *antialias)
        }
        SelectOp::Wand(wd) => {
            let px = sampled(d, wd.sample);
            let seed = px[wd.y as usize * w + wd.x as usize];
            let near: Vec<bool> = px.iter().map(|p| dist(p, &seed, depth) <= wd.tolerance).collect();
            let mut v = vec![0u32; w * h];
            if !wd.contiguous {
                for (o, n) in v.iter_mut().zip(&near) {
                    if *n {
                        *o = m;
                    }
                }
            } else {
                let mut todo = vec![(wd.x as i64, wd.y as i64)];
                while let Some((x, y)) = todo.pop() {
                    if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                        continue;
                    }
                    let i = y as usize * w + x as usize;
                    if v[i] != 0 || !near[i] {
                        continue;
                    }
                    v[i] = m;
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        todo.push((x + dx, y + dy));
                    }
                    if wd.diagonal {
                        for (dx, dy) in [(1, 1), (-1, 1), (1, -1), (-1, -1)] {
                            todo.push((x + dx, y + dy));
                        }
                    }
                }
            }
            v
        }
        SelectOp::ColorRange(cr) => {
            let px = sampled(d, cr.sample);
            let mut col = cr.color.map(|c| (c as f64 * m as f64 + 0.5).floor() as u32);
            if col[3] == 0 {
                col = [0; 4];
            }
            px.iter()
                .map(|p| {
                    let dd = dist(p, &col, depth);
                    if dd <= cr.tolerance {
                        m
                    } else if cr.softness > 0.0 && dd < cr.tolerance + cr.softness {
                        ((1.0 - (dd - cr.tolerance) / cr.softness) as f64 * m as f64 + 0.5).floor() as u32
                    } else {
                        0
                    }
                })
                .collect()
        }
        SelectOp::FromLayer { id, source } => {
            let l = d.layer(*id).unwrap();
            let mut v = vec![0u32; w * h];
            match source {
                LayerSource::Alpha => {
                    let brightkiln::imaging::doc::Content::Pixels { raster, x, y } = &l.content else { unreachable!() };
                    for cy in 0..h as i32 {
                        for cx in 0..w as i32 {
                            let (sx, sy) = (cx - x, cy - y);
                            if sx >= 0 && sy >= 0 && sx < raster.width() as i32 && sy < raster.height() as i32 {
                                let a = raster.get_pixel(sx as u32, sy as u32).unwrap()[3];
                                v[cy as usize * w + cx as usize] = (a * m as f32).round() as u32;
                            }
                        }
                    }
                }
                _ => {
                    let mk = l.mask.as_ref().unwrap();
                    let mc = codes(&mk.raster);
                    for cy in 0..h as i32 {
                        for cx in 0..w as i32 {
                            let (sx, sy) = (cx - mk.x, cy - mk.y);
                            let inside =
                                sx >= 0 && sy >= 0 && sx < mk.raster.width() as i32 && sy < mk.raster.height() as i32;
                            v[cy as usize * w + cx as usize] = if inside {
                                mc[sy as usize * mk.raster.width() as usize + sx as usize]
                            } else if mk.reveal_outside {
                                m
                            } else {
                                0
                            };
                        }
                    }
                }
            }
            v
        }
        SelectOp::Set(Some(r)) => codes(&r.convert(d.mask_format(), &Default::default()).unwrap()),
        SelectOp::Set(None) | SelectOp::None => return None,
        SelectOp::All => vec![m; w * h],
        SelectOp::Invert => return Some(old.map_or(vec![m; w * h], |o| o.iter().map(|v| m - v).collect())),
        SelectOp::Grow(r) => return old.map(|o| disc(&o, w, h, *r, true, m)),
        SelectOp::Shrink(r) => return old.map(|o| disc(&o, w, h, *r, false, m)),
        SelectOp::Feather(r) => {
            let s = d.selection()?;
            if *r == 0.0 {
                return Some(codes(s));
            }
            let base = FilterOptions { light: Light::Stored, ..FilterOptions::default() };
            let mut g = GaussianBlur::new(r / 2.0);
            g.base = base;
            return Some(codes(&gaussian_blur(s, &g).unwrap()));
        }
        SelectOp::Border(bw) => {
            let o = old?;
            let g = disc(&o, w, h, bw.div_ceil(2), true, m);
            let s = disc(&o, w, h, bw / 2, false, m);
            return Some(g.iter().zip(&s).map(|(a, b)| sub(*a, *b, m)).collect());
        }
        // 2d2: moved by whole pixels, or the selected bounds mapped onto the canvas
        SelectOp::Translate { dx, dy } => {
            let o = old?;
            let mut v = vec![0; w * h];
            for y in 0..h as i64 {
                for x in 0..w as i64 {
                    let (sx, sy) = (x - *dx as i64, y - *dy as i64);
                    if sx >= 0 && sy >= 0 && sx < w as i64 && sy < h as i64 {
                        v[y as usize * w + x as usize] = o[sy as usize * w + sx as usize];
                    }
                }
            }
            return Some(v);
        }
        SelectOp::Transform { map, nearest } => {
            let s = d.selection()?;
            let Some(b) = d.selection_bounds() else { return Some(codes(s)) };
            let local = Projective::from(Affine::translate(b.x as f64, b.y as f64)).then(map);
            let t = Transform {
                sampler: if *nearest { Sampler::Nearest } else { Sampler::Bilinear },
                frame: Frame::Rect(d.bounds()),
                base: FilterOptions {
                    edge: brightkiln::imaging::Edge::Transparent,
                    light: Light::Stored,
                    ..FilterOptions::default()
                },
            };
            return project(&s.crop(b).unwrap(), &local, &t).ok().map(|r| codes(&r));
        }
        _ => unreachable!(),
    };
    let Some(o) = old else {
        return Some(match how {
            Combine::Replace | Combine::Add => made,
            _ => vec![0; w * h],
        });
    };
    Some(
        o.iter()
            .zip(&made)
            .map(|(&a, &b)| match how {
                Combine::Replace => b,
                Combine::Add => a.max(b),
                Combine::Subtract => sub(a, b, m),
                _ => a.min(b),
            })
            .collect(),
    )
}

fn sub(a: u32, b: u32, m: u32) -> u32 {
    ((2 * a as u64 * (m - b) as u64 + m as u64) / (2 * m as u64)) as u32
}

/// The largest (or smallest) value within a disc of radius `r`, inside the canvas, the slow way.
fn disc(v: &[u32], w: usize, h: usize, r: u32, grow: bool, m: u32) -> Vec<u32> {
    let r = r as i64;
    let mut out = vec![0u32; w * h];
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let mut best = if grow { 0 } else { m };
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy > r * r {
                        continue;
                    }
                    let (sx, sy) = (x + dx, y + dy);
                    if sx < 0 || sy < 0 || sx >= w as i64 || sy >= h as i64 {
                        continue;
                    }
                    let s = v[sy as usize * w + sx as usize];
                    best = if grow { best.max(s) } else { best.min(s) };
                }
            }
            out[y as usize * w + x as usize] = best;
        }
    }
    out
}

#[test]
fn every_op_follows_its_rule() {
    let mut checked = 0;
    for seed in 0..40u64 {
        let depth = if seed % 3 == 1 { Depth::U16 } else { Depth::U8 };
        let mut d = random_doc(seed, 61, 45, depth, 4);
        let mut rng = Lcg(seed + 100);
        for k in 0..12 {
            let (op, how) = select_op(&mut rng, &d);
            let want = reference(&d, &op, how);
            let before = d.clone();
            match d.select(op.clone(), how) {
                Ok(()) => {
                    match want {
                        None => assert!(d.selection().is_none(), "seed {seed} op {k}: {op:?}"),
                        Some(v) => assert_eq!(sel(&d), v, "seed {seed} op {k}: {op:?} {how:?}"),
                    }
                    checked += 1;
                }
                Err(e) => {
                    assert!(d == before, "seed {seed} op {k}: a failing op changed the document ({e})");
                }
            }
        }
    }
    assert!(checked > 300, "{checked}");
}

#[test]
fn grow_and_shrink_of_hard_selections_use_the_exact_distance() {
    // values 0 and the top only: the fast path; compared with the slow disc on many radii
    for seed in 0..8u64 {
        let mut rng = Lcg(seed);
        let (w, h) = (70usize, 50usize);
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let m = top(depth);
        let v: Vec<u32> = (0..w * h).map(|_| if rng.below(9) == 0 { m } else { 0 }).collect();
        for r in [1, 2, 3, 5, 8, 13] {
            let mut d = Document::new(w as u32, h as u32, depth).unwrap();
            d.select(SelectOp::Set(Some(grey_of(&v, w as u32, h as u32, depth))), Combine::Replace).unwrap();
            let mut e = d.clone();
            d.select(SelectOp::Grow(r), Combine::Replace).unwrap();
            assert_eq!(sel(&d), disc(&v, w, h, r, true, m), "seed {seed} grow {r}");
            e.select(SelectOp::Shrink(r), Combine::Replace).unwrap();
            assert_eq!(sel(&e), disc(&v, w, h, r, false, m), "seed {seed} shrink {r}");
        }
    }
}

#[test]
fn selections_go_through_the_history_and_back() {
    for seed in 0..10u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let start = random_doc(seed, 120, 90, depth, 4);
        let mut h = History::new(start.clone(), HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
        let mut rng = Lcg(seed * 3 + 7);
        let mut states = vec![start.clone()];
        for _ in 0..14 {
            let c = if rng.below(4) == 0 {
                doc_fix::command(&mut rng, h.document())
            } else {
                let (op, combine) = select_op(&mut rng, h.document());
                Command::Select { op, combine }
            };
            let before = h.document().clone();
            let n0 = h.undo_count();
            let stamp = h.document().selection_stamp();
            match h.apply(c) {
                Ok(_) if h.undo_count() > n0 => states.push(h.document().clone()),
                Ok(_) => {
                    assert!(*h.document() == before);
                    assert_eq!(h.document().selection_stamp(), stamp, "a change of nothing gave a new stamp");
                }
                Err(_) => assert!(*h.document() == before, "seed {seed}: a failing command changed the document"),
            }
        }
        let end = h.document().clone();
        for i in (0..states.len() - 1).rev() {
            assert!(h.undo().unwrap());
            assert!(*h.document() == states[i], "seed {seed}: undo to {i}");
        }
        assert!(*h.document() == start);
        for s in &states[1..] {
            assert!(h.redo().unwrap());
            assert!(h.document() == s);
        }
        assert!(*h.document() == end);
    }
}

#[test]
fn selection_steps_have_names_and_mark_no_tiles() {
    let doc = random_doc(1, 80, 60, Depth::U8, 3);
    let mut h = History::new(doc, Default::default());
    let s = h.document().stamp();
    let t = h.document().selection_stamp();
    h.select(SelectOp::Ellipse { x: 3.5, y: 2.0, w: 40.0, h: 30.0, antialias: true }, Combine::Replace).unwrap();
    h.select(SelectOp::Rect { x: 30.0, y: 20.0, w: 20.0, h: 20.0, antialias: false }, Combine::Add).unwrap();
    h.select(SelectOp::Feather(3.0), Combine::Replace).unwrap();
    h.select(SelectOp::Invert, Combine::Replace).unwrap();
    h.select(SelectOp::None, Combine::Replace).unwrap();
    assert!(h.document().changed_since(s).is_empty());
    assert!(h.document().selection_stamp() > t);
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    assert_eq!(
        names,
        ["select ellipse", "select rectangle", "feather selection", "invert selection", "deselect"].map(String::from)
    );
    // deselecting with nothing selected makes no step
    h.select(SelectOp::None, Combine::Replace).unwrap();
    assert_eq!(h.steps().len(), 5);
    // a modifier takes no combine
    assert!(h.select(SelectOp::Invert, Combine::Add).is_err());
    // nothing selected: grow and feather change nothing, invert selects everything
    h.select(SelectOp::Grow(3), Combine::Replace).unwrap();
    assert_eq!(h.steps().len(), 5);
    h.select(SelectOp::Invert, Combine::Replace).unwrap();
    assert!(codes(h.document().selection().unwrap()).iter().all(|&v| v == 255));
}

#[test]
fn a_selection_becomes_a_mask_or_an_alpha() {
    let mut d = Document::new(40, 30, Depth::U8).unwrap();
    let mut rng = Lcg(4);
    let id = d.push(Layer::pixels_at("p", picture(&mut rng, 30, 20, Depth::U8, false), 15, 12)).unwrap();
    assert!(d.selection_to_mask(id).is_err(), "nothing selected");
    d.select(SelectOp::Ellipse { x: 5.0, y: 5.0, w: 30.0, h: 20.0, antialias: true }, Combine::Replace).unwrap();
    let s = d.selection().unwrap().clone();
    let mut e = d.clone();
    d.selection_to_mask(id).unwrap();
    let m = d.layer(id).unwrap().mask.clone().unwrap();
    assert!(m.raster == s && (m.x, m.y, m.reveal_outside, m.enabled) == (0, 0, false, true));
    e.selection_to_alpha(id).unwrap();
    let brightkiln::imaging::doc::Content::Pixels { raster, .. } = &e.layer(id).unwrap().content else { panic!() };
    let sc = codes(&s);
    let before = match &d.layer(id).unwrap().content {
        brightkiln::imaging::doc::Content::Pixels { raster, .. } => raster.clone(),
        _ => unreachable!(),
    };
    for y in 0..20u32 {
        for x in 0..30u32 {
            let (cx, cy) = (x + 15, y + 12);
            let want = if cx < 40 && cy < 30 { sc[(cy * 40 + cx) as usize] } else { 0 };
            let p = raster.get_pixel(x, y).unwrap();
            assert_eq!((p[3] * 255.0).round() as u32, want);
            let q = before.get_pixel(x, y).unwrap();
            assert_eq!(&p[..3], &q[..3], "colour kept");
        }
    }
    // the lock is respected
    let mut f = e.clone();
    f.edit(id, |l| l.locked = true).unwrap();
    assert!(f.selection_to_mask(id).is_err() && f.selection_to_alpha(id).is_err());
    let g = f.push(Layer::group("g")).unwrap();
    assert!(f.selection_to_alpha(g).is_err(), "a group has no alpha");
    f.selection_to_mask(g).unwrap();
}

#[test]
fn depth_changes_convert_the_selection_and_undo_it() {
    let doc = Document::new(30, 20, Depth::U8).unwrap();
    let mut h = History::new(doc, Default::default());
    h.select(SelectOp::Ellipse { x: 1.0, y: 1.0, w: 20.0, h: 15.0, antialias: true }, Combine::Replace).unwrap();
    let s8 = h.document().clone();
    h.set_depth(Depth::U16).unwrap();
    let s = h.document().selection().unwrap();
    assert_eq!(s.format(), PixelFormat::GREY16);
    assert_eq!(codes(s).iter().map(|v| v / 257).collect::<Vec<_>>(), codes(s8.selection().unwrap()));
    h.undo().unwrap();
    assert!(*h.document() == s8);
}

#[test]
fn files_keep_the_selection() {
    let dir = std::env::temp_dir().join(format!("bk_select_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for depth in [Depth::U8, Depth::U16] {
        let mut d = random_doc(7, 300, 270, depth, 3);
        let plain = d.to_bkimage(&SaveOptions::default()).unwrap();
        assert!(!plain.windows(4).any(|w| w == b"SELN"), "no selection, no chunk");
        d.select(SelectOp::Ellipse { x: 20.0, y: 10.0, w: 200.0, h: 150.0, antialias: true }, Combine::Replace)
            .unwrap();
        d.select(SelectOp::Feather(4.0), Combine::Replace).unwrap();
        let bytes = d.to_bkimage(&SaveOptions::default()).unwrap();
        let p = dir.join("s.bkimage");
        std::fs::write(&p, &bytes).unwrap();
        let back = open(&p, &LoadOptions::default()).unwrap();
        assert_eq!(back.format, DocFormat::BkImage);
        assert!(back.document == d, "{depth:?}");
        assert!(back.warnings.is_empty());
        // an empty selection is still a selection
        d.select(SelectOp::Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0, antialias: true }, Combine::Replace).unwrap();
        let empty = d.to_bkimage(&SaveOptions::default()).unwrap();
        std::fs::write(&p, &empty).unwrap();
        let back = open(&p, &LoadOptions::default()).unwrap();
        assert!(back.document.selection().is_some() && back.document == d);
        // the chunk is optional: a damaged one is a warning when parts may be kept
        let at = bytes.windows(4).position(|w| w == b"SELN").unwrap();
        let mut bad = bytes.clone();
        bad[at + 14] ^= 0x55;
        std::fs::write(&p, &bad).unwrap();
        assert!(open(&p, &LoadOptions::default()).is_err());
        let mut lo = LoadOptions::default();
        lo.open.allow_partial = true;
        let back = open(&p, &lo).unwrap();
        assert!(back.document.selection().is_none() && !back.warnings.is_empty());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn scripts_record_selections_and_play_on_any_thread_count() {
    for seed in 0..6u64 {
        let start = random_doc(seed, 140, 100, Depth::U8, 4);
        let mut h = History::new(start.clone(), Default::default());
        h.record();
        let mut rng = Lcg(seed + 40);
        for _ in 0..12 {
            let (op, combine) = select_op(&mut rng, h.document());
            let _ = h.select(op, combine);
            if rng.below(5) == 0 {
                let _ = h.undo();
            }
            if rng.below(6) == 0 {
                let c = doc_fix::command(&mut rng, h.document());
                let _ = h.apply(c);
            }
        }
        let script = h.take_script().unwrap();
        let text = script.to_text().unwrap();
        let back = Script::from_text(&text, &brightkiln::imaging::batch::LoadOptions::default()).unwrap();
        for threads in [1, 3] {
            let mut p = History::new(start.clone(), Default::default());
            p.set_threads(threads);
            back.play(&mut p, &PlayOptions::default()).unwrap();
            assert!(*p.document() == *h.document(), "seed {seed}, {threads} threads");
        }
    }
}

#[test]
fn hostile_values_fail_cleanly() {
    let mut d = random_doc(2, 50, 40, Depth::U8, 3);
    d.select(SelectOp::All, Combine::Replace).unwrap();
    let before = d.clone();
    let mut wand = Wand::at(60, 3);
    let mut bad_range = ColorRange::default();
    bad_range.color = [f32::NAN, 0.0, 0.0, 1.0];
    let bad = vec![
        SelectOp::Grow(501),
        SelectOp::Shrink(10_000),
        SelectOp::Feather(f32::NAN),
        SelectOp::Feather(-1.0),
        SelectOp::Feather(1001.0),
        SelectOp::Border(0),
        SelectOp::Border(201),
        SelectOp::Wand(wand.clone()),
        SelectOp::ColorRange(bad_range),
        SelectOp::Polygon { points: vec![[0.0, 0.0], [f32::INFINITY, 1.0], [3.0, 3.0]], antialias: true },
        SelectOp::Rect { x: f32::NAN, y: 0.0, w: 1.0, h: 1.0, antialias: true },
        SelectOp::Ellipse { x: 0.0, y: 0.0, w: 1e30, h: 1.0, antialias: false },
        SelectOp::Set(Some(grey(&mut Lcg(1), 49, 40, Depth::U8))),
        SelectOp::FromLayer { id: brightkiln::imaging::doc::LayerId::from_u64(999), source: LayerSource::Alpha },
    ];
    for op in bad {
        assert!(d.select(op.clone(), Combine::Add).is_err() || !op.combines(), "{op:?}");
        assert!(d.select(op.clone(), Combine::Replace).is_err(), "{op:?}");
        assert!(d == before, "{op:?}");
    }
    wand.x = 3;
    wand.tolerance = 256.0;
    assert!(d.select(SelectOp::Wand(wand), Combine::Replace).is_err());
    // degenerate shapes select nothing
    for pts in [vec![], vec![[3.0, 3.0]], vec![[1.0, 1.0], [9.0, 9.0], [5.0, 5.0]]] {
        d.select(SelectOp::Lasso { points: pts, antialias: true }, Combine::Replace).unwrap();
        assert!(sel(&d).iter().all(|&v| v == 0));
    }
    // a huge ellipse over the canvas selects it all
    d.select(SelectOp::Ellipse { x: -1e6, y: -1e6, w: 2e6, h: 2e6, antialias: true }, Combine::Replace).unwrap();
    assert!(sel(&d).iter().all(|&v| v == 255));
}

#[test]
fn magic_wand_and_color_range_on_a_known_picture() {
    // two red squares, one joined to the seed, on blue
    let mut d = Document::new(12, 6, Depth::U8).unwrap();
    let mut r = Raster::new(12, 6, PixelFormat::RGBA8).unwrap();
    r.fill([0.0, 0.0, 1.0, 1.0]);
    for (x0, x1) in [(1, 4), (8, 11)] {
        for y in 1..4 {
            for x in x0..x1 {
                r.set_pixel(x, y, [1.0, 0.0, 0.0, 1.0]);
            }
        }
    }
    r.set_pixel(4, 4, [1.0, 0.0, 0.0, 1.0]); // diagonal to (3, 3)
    d.push(Layer::pixels("p", r)).unwrap();
    d.select(SelectOp::Wand(Wand::at(2, 2)), Combine::Replace).unwrap();
    assert_eq!(sel(&d).iter().filter(|&&v| v == 255).count(), 9);
    let mut w = Wand::at(2, 2);
    w.diagonal = true;
    d.select(SelectOp::Wand(w.clone()), Combine::Replace).unwrap();
    assert_eq!(sel(&d).iter().filter(|&&v| v == 255).count(), 10);
    w.contiguous = false;
    d.select(SelectOp::Wand(w), Combine::Replace).unwrap();
    assert_eq!(sel(&d).iter().filter(|&&v| v == 255).count(), 19);
    let mut cr = ColorRange::default();
    cr.color = [0.0, 0.0, 1.0, 1.0];
    cr.tolerance = 0.0;
    d.select(SelectOp::ColorRange(cr), Combine::Subtract).unwrap();
    assert_eq!(sel(&d).iter().filter(|&&v| v == 255).count(), 19);
    d.select(SelectOp::Rect { x: 0.0, y: 0.0, w: 6.0, h: 6.0, antialias: false }, Combine::Intersect).unwrap();
    assert_eq!(sel(&d).iter().filter(|&&v| v == 255).count(), 10);
    let _ = Rect { x: 0, y: 0, w: 1, h: 1 };
}

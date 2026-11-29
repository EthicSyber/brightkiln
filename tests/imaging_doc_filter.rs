//! Filters on layers inside the selection (0.34 2e): against a slow reference of the documented rule (the steps
//! run on the layer's whole image by 0.33's own pipeline, then mixed with the old pixels by the selection's
//! coverage pixel by pixel) at both depths, on pixels and masks, with hard, soft, empty and no selections and
//! selections past the layer's edges; refusals; sessions with undo, redo and marks; scripts with hashes on any
//! thread count; hostile values.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::adjust::AdjustOptions;
use brightkiln::imaging::batch::{ApplyOptions, CustomStep, Pipeline, Size, Step};
use brightkiln::imaging::composite::{composite, Composite, Mask, MaskChannel, PorterDuff};
use brightkiln::imaging::doc::{
    Combine, Command, Content, Document, Filter, History, Layer, LayerId, LayerMask, Script, SelectOp,
};
use brightkiln::imaging::filter::{AddNoise, BoxBlur, GaussianBlur, Median};
use brightkiln::imaging::{ColorSpace, ConvertOptions, Depth, ErrorKind, ImageMeta, Mode, PixelFormat, Raster, TILE};
use brightkiln::Rect;
use doc_fix::Lcg;

// ------------------------------------------------------------------ the reference

/// A target: its format, raster with offset, outside value.
fn target(d: &Document, id: LayerId, mask: bool) -> (PixelFormat, Raster, i32, i32, Vec<u8>) {
    let l = d.layer(id).unwrap();
    if mask {
        let m = l.mask.as_ref().unwrap();
        let f = d.mask_format();
        let out = if m.reveal_outside {
            if f.depth == Depth::U16 {
                vec![255, 255]
            } else {
                vec![255]
            }
        } else {
            vec![0; f.bytes_per_pixel()]
        };
        (f, m.raster.clone(), m.x, m.y, out)
    } else {
        let Content::Pixels { raster, x, y } = &l.content else { panic!("not pixels") };
        let f = d.format();
        (f, raster.clone(), *x, *y, vec![0u8; f.bytes_per_pixel()])
    }
}

/// Rectangle `(x0, y0, x1, y1)` of a raster placed at `(x, y)` (`fill` where it has no pixels), as bytes.
fn read_area(r: &Raster, x: i32, y: i32, a: (i64, i64, i64, i64), fill: &[u8]) -> Vec<u8> {
    let bpp = fill.len();
    let (w, h) = ((a.2 - a.0) as usize, (a.3 - a.1) as usize);
    let mut out: Vec<u8> = fill.repeat(w * h);
    let b = r.to_bytes();
    for ry in 0..r.height() as i64 {
        let cy = y as i64 + ry - a.1;
        if cy < 0 || cy >= h as i64 {
            continue;
        }
        for rx in 0..r.width() as i64 {
            let cx = x as i64 + rx - a.0;
            if cx < 0 || cx >= w as i64 {
                continue;
            }
            let s = (ry as usize * r.width() as usize + rx as usize) * bpp;
            let d = (cy as usize * w + cx as usize) * bpp;
            out[d..d + bpp].copy_from_slice(&b[s..s + bpp]);
        }
    }
    out
}

/// E: the union of the canvas and the target's rectangle.
fn e_of(d: &Document, r: &Raster, x: i32, y: i32) -> (i64, i64, i64, i64) {
    let mut e = (0i64, 0i64, d.width() as i64, d.height() as i64);
    if r.width() > 0 && r.height() > 0 {
        e = (
            e.0.min(x as i64),
            e.1.min(y as i64),
            e.2.max(x as i64 + r.width() as i64),
            e.3.max(y as i64 + r.height() as i64),
        );
    }
    e
}

/// The documented rule, written again with public calls: what the target reads over E after the filter (`None`
/// when the filter fails).
fn reference(d: &Document, f: &Filter) -> Result<Vec<u8>, String> {
    let (fmt, r, x, y, fill) = target(d, f.id, f.mask);
    let e = e_of(d, &r, x, y);
    let (ew, eh) = ((e.2 - e.0) as u32, (e.3 - e.1) as u32);
    let old = read_area(&r, x, y, e, &fill);
    let run_fmt = if f.mask { PixelFormat { space: ColorSpace::Linear, ..fmt } } else { fmt };
    let img = Raster::from_bytes(ew, eh, run_fmt, &old).unwrap();
    let o = ApplyOptions { threads: 1, ..ApplyOptions::default() };
    let mut out = f.steps.apply(&img, &ImageMeta::default(), &o).map_err(|e| e.message)?.raster;
    if out.format() != run_fmt {
        out = out.convert(run_fmt, &ConvertOptions::default()).unwrap();
    }
    let filt = out.to_bytes();
    let bpp = fmt.bytes_per_pixel();
    let (cw, ch) = (d.width() as usize, d.height() as usize);
    let top: u16 = if fmt.depth == Depth::U16 { 65535 } else { 255 };
    let codes: Vec<u16> = match d.selection() {
        None => vec![top; cw * ch],
        Some(s) => {
            let b = s.to_bytes();
            if bpp == fmt.bytes_per_pixel() && fmt.depth == Depth::U16 {
                b.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c)).collect()
            } else {
                b.iter().map(|&v| v as u16).collect()
            }
        }
    };
    // the canvas part of the old and filtered images
    let canvas = |src: &[u8]| -> Vec<u8> {
        let mut v = Vec::with_capacity(cw * ch * bpp);
        for cy in 0..ch {
            let row = (cy as i64 - e.1) as usize * ew as usize;
            let s = (row + (-e.0) as usize) * bpp;
            v.extend_from_slice(&src[s..s + cw * bpp]);
        }
        v
    };
    let (oc, fc) = (canvas(&old), canvas(&filt));
    let vals: Vec<u8> = codes.iter().flat_map(|&c| (c as f32 / top as f32).to_ne_bytes()).collect();
    let mf = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
    let m = Raster::from_bytes(cw as u32, ch as u32, mf, &vals).unwrap();
    let co = Composite {
        op: PorterDuff::Source,
        mask: Some(Mask { raster: m, offset: Some((0, 0)), channel: MaskChannel::Grey }),
        base: AdjustOptions { threads: 1, ..AdjustOptions::default() },
        ..Composite::default()
    };
    let a = Raster::from_bytes(cw as u32, ch as u32, fmt, &oc).unwrap();
    let b = Raster::from_bytes(cw as u32, ch as u32, fmt, &fc).unwrap();
    let mut mixed = composite(&a, &b, &co).unwrap().to_bytes();
    for (i, &c) in codes.iter().enumerate() {
        if c == top {
            mixed[i * bpp..(i + 1) * bpp].copy_from_slice(&fc[i * bpp..(i + 1) * bpp]);
        }
    }
    let mut want = old;
    for cy in 0..ch {
        let row = (cy as i64 - e.1) as usize * ew as usize;
        let s = (row + (-e.0) as usize) * bpp;
        want[s..s + cw * bpp].copy_from_slice(&mixed[cy * cw * bpp..(cy + 1) * cw * bpp]);
    }
    Ok(want)
}

/// Checks a filter applied to `before` against the reference.
fn check(before: &Document, f: &Filter, threads: usize, what: &str) {
    let mut h = History::new(before.clone(), Default::default());
    h.set_threads(threads);
    let want = reference(before, f);
    let got = h.filter(f.clone());
    match (want, got) {
        (Ok(want), Ok(())) => {
            let (_, r0, x0, y0, fill) = target(before, f.id, f.mask);
            let e = e_of(before, &r0, x0, y0);
            let (_, r, x, y, _) = target(h.document(), f.id, f.mask);
            let got = read_area(&r, x, y, e, &fill);
            assert!(got == want, "{what}: the filtered target differs from the rule");
            let changed = got != read_area(&r0, x0, y0, e, &fill);
            assert_eq!(h.undo_count(), changed as usize, "{what}: a step only when something changes");
            if changed {
                assert_eq!(h.undo_name(), Some(f.name()), "{what}");
            }
            // growth stays on the target's own tile grid and within the canvas (or where it was)
            if (r.width(), r.height()) != (r0.width(), r0.height()) && r0.width() > 0 {
                assert_eq!((x - x0).rem_euclid(TILE as i32), 0, "{what}: grown off the grid");
                assert_eq!((y - y0).rem_euclid(TILE as i32), 0, "{what}: grown off the grid");
            }
        }
        (Err(_), Err(_)) => assert_eq!(h.undo_count(), 0, "{what}"),
        (Ok(_), Err(e)) => panic!("{what}: the filter failed ({e}) where the rule does not"),
        (Err(e), Ok(())) => panic!("{what}: the filter ran where the rule fails ({e})"),
    }
}

/// A document with a pixel layer and a masked one, both unlocked, some layers small and off the canvas's edges.
fn doc_with_targets(seed: u64, w: u32, h: u32, depth: Depth) -> Document {
    let mut rng = Lcg(seed);
    let mut doc = doc_fix::random_doc(seed, w, h, depth, 1 + rng.below(3));
    let (pw, ph) = (1 + rng.below(w + 40), 1 + rng.below(h + 40));
    let sparse = rng.below(3) == 0;
    let pic = doc_fix::picture(&mut rng, pw, ph, depth, sparse);
    let id =
        doc.push(Layer::pixels_at("paint", pic, rng.below(w + 20) as i32 - 30, rng.below(h + 20) as i32 - 30)).unwrap();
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

/// A selection of one of the kinds the tests cover: none, hard, soft, empty, past the edges.
fn select(doc: &mut Document, rng: &mut Lcg) {
    let (w, h) = (doc.width() as f32, doc.height() as f32);
    let mut h2 = History::new(doc.clone(), Default::default());
    let r = |rng: &mut Lcg, m: f32| rng.unit() * m;
    let rect = |rng: &mut Lcg, aa: bool| SelectOp::Rect {
        x: r(rng, w) - 10.0,
        y: r(rng, h) - 10.0,
        w: 5.0 + r(rng, w),
        h: 5.0 + r(rng, h),
        antialias: aa,
    };
    match rng.below(6) {
        0 => {}
        1 => h2.select(rect(rng, false), Combine::Replace).unwrap(),
        2 => {
            h2.select(rect(rng, true), Combine::Replace).unwrap();
            let _ = h2.select(SelectOp::Feather(1.0 + r(rng, 6.0)), Combine::Replace);
        }
        3 => {
            // an ellipse past the canvas's corner, soft
            let op = SelectOp::Ellipse { x: -w / 2.0, y: -h / 2.0, w, h: h * 1.2, antialias: true };
            h2.select(op, Combine::Replace).unwrap();
        }
        4 => {
            // empty: a rectangle off the canvas
            let op = SelectOp::Rect { x: w + 5.0, y: 0.0, w: 4.0, h: 4.0, antialias: false };
            h2.select(op, Combine::Replace).unwrap();
        }
        _ => {
            let (op, c) = doc_fix::select_op(rng, h2.document());
            let _ = h2.select(op, c);
        }
    }
    *doc = h2.into_document();
}

#[test]
fn filters_follow_the_documented_rule() {
    let mut n = 0;
    for seed in 0..48u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) = match seed % 4 {
            0 => (300, 270),
            1 => (40, 30),
            2 => (20, 530),
            _ => (90, 61),
        };
        let mut doc = doc_with_targets(seed + 1000, w, h, depth);
        let mut rng = Lcg(seed * 7 + 3);
        select(&mut doc, &mut rng);
        for k in 0..4 {
            let Some(f) = doc_fix::filter(&mut rng, &doc) else { continue };
            let threads = [1, 2, 5][k % 3];
            check(&doc, &f, threads, &format!("seed {seed} filter {k} ({:?}, mask {})", f.steps.steps, f.mask));
            n += 1;
        }
    }
    assert!(n > 100, "only {n} filters checked");
}

#[test]
fn every_kind_of_step_on_pixels_and_masks() {
    // each step kind on both targets, a soft selection reaching past a small layer's edges
    for depth in [Depth::U8, Depth::U16] {
        let mut doc = Document::new(70, 300, depth).unwrap();
        let mut rng = Lcg(5);
        let pic = doc_fix::picture(&mut rng, 30, 280, depth, false);
        let id = doc.push(Layer::pixels_at("p", pic, 10, -5)).unwrap();
        let g = doc_fix::grey(&mut rng, 50, 40, depth);
        doc.edit(id, |l| l.mask = Some(LayerMask::new(g, 5, 100))).unwrap();
        let mut h = History::new(doc, Default::default());
        h.select(SelectOp::Ellipse { x: 0.0, y: 20.0, w: 60.0, h: 270.0, antialias: true }, Combine::Replace).unwrap();
        h.select(SelectOp::Feather(3.0), Combine::Replace).unwrap();
        let doc = h.into_document();
        for k in 0..60u64 {
            let mut rng = Lcg(k);
            let mut f = Filter::step(id, doc_fix::filter_step(&mut rng));
            f.mask = k % 2 == 1;
            check(&doc, &f, 3, &format!("{depth:?} step {k} {:?} mask {}", f.steps.steps, f.mask));
        }
    }
}

#[test]
fn refused_layers_and_steps() {
    let mut doc = doc_fix::random_doc(3, 40, 30, Depth::U8, 0);
    let mut rng = Lcg(9);
    let px = doc.push(Layer::pixels("p", doc_fix::picture(&mut rng, 40, 30, Depth::U8, false))).unwrap();
    let mut g = Layer::group("g");
    g.mask = Some(LayerMask::new(doc_fix::grey(&mut rng, 20, 20, Depth::U8), 0, 0));
    let grp = doc.push(g).unwrap();
    let adj = doc.push(Layer::adjustment("a", Step::Invert(Default::default()))).unwrap();
    let txt = doc.push(Layer::text("t", doc_fix::text_layer(&mut rng, 40, 30))).unwrap();
    let locked = doc.push(Layer::pixels("l", doc_fix::picture(&mut rng, 10, 10, Depth::U8, false))).unwrap();
    doc.edit(locked, |l| l.locked = true).unwrap();
    let blur = || Step::GaussianBlur(GaussianBlur::new(1.5));
    let mut h = History::new(doc, Default::default());
    let refuse = |h: &mut History, f: Filter, what: &str| {
        let e = h.filter(f).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid, "{what}: {e}");
        assert_eq!(h.undo_count(), 0, "{what}");
    };
    refuse(&mut h, Filter::step(grp, blur()), "a group's pixels");
    refuse(&mut h, Filter::step(adj, blur()), "an adjustment's pixels");
    refuse(&mut h, Filter::step(txt, blur()), "a text layer's pixels");
    refuse(&mut h, Filter::step(locked, blur()), "a locked layer");
    refuse(&mut h, Filter::step(LayerId::from_u64(999), blur()), "no layer");
    let mut f = Filter::step(px, blur());
    f.mask = true;
    refuse(&mut h, f, "a mask that is not there");
    refuse(&mut h, Filter::new(px, Pipeline::default()), "no steps");
    for s in [
        Step::Resize { size: Size::Exact(10, 10), only_shrink: false, options: Default::default() },
        Step::Convert { format: PixelFormat::GREY8, options: Default::default() },
        Step::Quantize(Default::default()),
        Step::Custom(CustomStep::new("x", |r: Raster, m: ImageMeta| Ok((r, m)))),
        Step::AutoOrient,
    ] {
        refuse(&mut h, Filter::step(px, s.clone()), s.name());
    }
    // a group's mask is filtered
    let mut f = Filter::step(grp, blur());
    f.mask = true;
    h.filter(f).unwrap();
    assert_eq!(h.undo_name(), Some("gaussian blur"));
    // a step changing nothing makes no step
    let n = h.undo_count();
    let twice = Pipeline { steps: vec![Step::Invert(Default::default()); 2], ..Pipeline::default() };
    h.filter(Filter::new(px, twice)).unwrap();
    assert_eq!(h.undo_count(), n);
    // two steps are named "filter"
    let p = Pipeline { steps: vec![blur(), Step::Invert(Default::default())], ..Pipeline::default() };
    h.filter(Filter::new(px, p)).unwrap();
    assert_eq!(h.undo_name(), Some("filter"));
}

#[test]
fn a_blur_spreads_into_transparency_and_grows_the_layer_by_tiles() {
    let mut doc = Document::new(600, 300, Depth::U8).unwrap();
    let px = [200u8, 40, 40, 255].repeat(10 * 10);
    let id = doc
        .push(Layer::pixels_at("dot", Raster::from_bytes(10, 10, PixelFormat::RGBA8, &px).unwrap(), 250, 140))
        .unwrap();
    let mut h = History::new(doc, Default::default());
    let st = h.document().stamp();
    h.filter(Filter::step(id, Step::GaussianBlur(GaussianBlur::new(4.0)))).unwrap();
    let Content::Pixels { raster, x, y } = &h.document().layer(id).unwrap().content else { panic!() };
    // grown by whole tiles of its own grid, inside the canvas
    assert_eq!(((x - 250).rem_euclid(256), (y - 140).rem_euclid(256)), (0, 0));
    assert!(raster.width() > 10 && *x < 250);
    assert!(raster.get_pixel((248 - x) as u32, (145 - y) as u32).unwrap()[3] > 0.0, "the blur reached out");
    let marks = h.document().changed_since(st);
    assert!(!marks.is_empty() && marks.len() <= 6);
    h.undo().unwrap();
    let Content::Pixels { raster, .. } = &h.document().layer(id).unwrap().content else { panic!() };
    assert_eq!(raster.width(), 10);
}

#[test]
fn a_layer_covering_what_changes_keeps_its_size() {
    for (w, h) in [(60, 40), (300, 280)] {
        let mut doc = Document::new(w, h, Depth::U8).unwrap();
        let mut rng = Lcg(4);
        let id = doc.push(Layer::pixels("p", doc_fix::picture(&mut rng, w, h, Depth::U8, false))).unwrap();
        let mut hst = History::new(doc, Default::default());
        hst.filter(Filter::step(id, Step::GaussianBlur(GaussianBlur::new(2.0)))).unwrap();
        let Content::Pixels { raster, x, y } = &hst.document().layer(id).unwrap().content else { panic!() };
        assert_eq!((raster.width(), raster.height(), *x, *y), (w, h, 0, 0));
    }
}

#[test]
fn sessions_with_filters_undo_redo_and_play_back() {
    for seed in 0..10u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) = if seed % 3 == 0 { (280, 300) } else { (40, 30) };
        let start = doc_with_targets(seed + 300, w, h, depth);
        let mut hst = History::new(start.clone(), Default::default());
        hst.record_hashed();
        let mut rng = Lcg(seed + 11);
        for _ in 0..14 {
            let c = match rng.below(2) {
                0 => doc_fix::filter(&mut rng, hst.document()).map(Command::Filter),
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
        for threads in [1, 2, 7] {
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

#[test]
fn script_text_of_a_filter() {
    let mut doc = Document::new(20, 10, Depth::U8).unwrap();
    let mut rng = Lcg(1);
    let id = doc.push(Layer::pixels("p", doc_fix::picture(&mut rng, 20, 10, Depth::U8, false))).unwrap();
    doc.edit(id, |l| l.mask = Some(LayerMask::new(doc_fix::grey(&mut rng, 20, 10, Depth::U8), 0, 0))).unwrap();
    let mut h = History::new(doc.clone(), Default::default());
    h.record();
    let mut f = Filter::step(id, Step::Median(Median { radius: 1, ..Median::default() }));
    f.mask = true;
    h.filter(f).unwrap();
    let noise = AddNoise { seed: 4, ..AddNoise::default() };
    let p = Pipeline { steps: vec![Step::AddNoise(noise), Step::Invert(Default::default())], ..Pipeline::default() };
    h.filter(Filter::new(id, p)).unwrap();
    let text = h.take_script().unwrap().to_text().unwrap();
    assert!(text.contains("\"filter\""), "{text}");
    assert!(text.contains("\"mask\": true"), "{text}");
    assert!(text.contains("\"add_noise\""), "{text}");
    let back = Script::from_text(&text, &Default::default()).unwrap();
    let mut p = History::new(doc, Default::default());
    back.play(&mut p, &Default::default()).unwrap();
    assert_eq!(p.document(), h.document());
    assert_eq!(p.undo_name(), Some("filter"));
}

fn tile_rects(w: u32, h: u32) -> Vec<Rect> {
    let mut out = Vec::new();
    for ty in 0..h.div_ceil(TILE) {
        for tx in 0..w.div_ceil(TILE) {
            let (x, y) = (tx * TILE, ty * TILE);
            out.push(Rect { x: x as i32, y: y as i32, w: (w - x).min(TILE) as i32, h: (h - y).min(TILE) as i32 });
        }
    }
    out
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
            assert!(
                marks.iter().any(|m| m.x <= r.x && m.y <= r.y && m.x + m.w >= r.x + r.w && m.y + m.h >= r.y + r.h),
                "tile {r:?} changed but is not marked"
            );
        }
    }
}

#[test]
fn hostile_values_fail_cleanly() {
    let mut doc = Document::new(50, 40, Depth::U16).unwrap();
    let mut rng = Lcg(2);
    let id = doc.push(Layer::pixels("p", doc_fix::picture(&mut rng, 50, 40, Depth::U16, false))).unwrap();
    let empty = doc.push(Layer::pixels("e", Raster::new(0, 0, PixelFormat::RGBA16).unwrap())).unwrap();
    let far =
        doc.push(Layer::pixels_at("far", Raster::new(4, 4, PixelFormat::RGBA16).unwrap(), i32::MAX - 2, 0)).unwrap();
    let mut h = History::new(doc.clone(), Default::default());
    let bad = [
        Step::GaussianBlur(GaussianBlur::new(f32::NAN)),
        Step::GaussianBlur(GaussianBlur::new(f32::INFINITY)),
        Step::GaussianBlur(GaussianBlur::new(1e9)),
        Step::BoxBlur(BoxBlur { radius_x: u32::MAX, radius_y: 3, ..BoxBlur::default() }),
        Step::Median(Median { radius: 100_000, ..Median::default() }),
        Step::Gamma(brightkiln::imaging::adjust::Gamma { gamma: f32::NAN, ..Default::default() }),
    ];
    for s in bad {
        let r = h.filter(Filter::step(id, s.clone()));
        assert!(r.is_err(), "{s:?} should fail");
        assert_eq!(h.document(), &doc, "{s:?} changed the document");
    }
    // an empty layer: the blur of nothing is nothing, no step
    h.filter(Filter::step(empty, Step::GaussianBlur(GaussianBlur::new(2.0)))).unwrap();
    assert_eq!(h.undo_count(), 0);
    // a layer whose whole image would not fit
    let e = h.filter(Filter::step(far, Step::Invert(Default::default()))).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit, "{e}");
    assert_eq!(h.document(), &doc);
}

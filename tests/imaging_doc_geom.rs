//! A document's geometry (`imaging::doc`, 0.34 2d1): crop, canvas size, image size, orientations and rotations
//! checked against whole-canvas references of their documented rules on random documents (both depths, every
//! kind of layer, masks, with and without a selection), in random sessions undone and redone with every changed
//! tile marked, recorded as scripts played on several thread counts, and with hostile values.

#[path = "support/doc_fix.rs"]
mod doc_fix;
#[path = "support/icc_ref.rs"]
mod icc_ref;
#[path = "support/lin_ref.rs"]
mod lin_ref;

use brightkiln::imaging::batch::Anchor;
use brightkiln::imaging::doc::{
    Combine, Command, Content, Document, History, HistoryLimits, Layer, PlayOptions, Renderer, Resampling, Script,
    SelectOp,
};
use brightkiln::imaging::filter::{FilterOptions, Light};
use brightkiln::imaging::resample::{transform, Affine, Frame, Sampler, Transform};
use brightkiln::imaging::{Depth, Edge, Orientation, Raster};
use brightkiln::Rect;
use doc_fix::{command, geometry, random_doc, Lcg, ANCHORS, SAMPLERS};

const TILE: u32 = 256;

const ORIENTATIONS: [Orientation; 8] = [
    Orientation::Normal,
    Orientation::MirrorHorizontal,
    Orientation::Rotate180,
    Orientation::MirrorVertical,
    Orientation::Transpose,
    Orientation::Rotate90,
    Orientation::Transverse,
    Orientation::Rotate270,
];

/// A random document, with a soft selection on odd seeds.
fn doc(seed: u64, w: u32, h: u32) -> Document {
    let depth = if seed % 4 >= 2 { Depth::U16 } else { Depth::U8 };
    let mut d = random_doc(seed, w, h, depth, 5);
    if seed % 2 == 1 {
        let (fw, fh) = (w as f32, h as f32);
        let op = SelectOp::Ellipse { x: fw * 0.2, y: fh * 0.1, w: fw * 0.5, h: fh * 0.7, antialias: true };
        d.select(op, Combine::Replace).unwrap();
        let op = SelectOp::Rect { x: 1.5, y: 2.0, w: fw * 0.3, h: 3.25, antialias: true };
        d.select(op, Combine::Add).unwrap();
    }
    d
}

/// The `w` x `h` part of `img` at `(x, y)`, transparent outside it.
fn region(img: &Raster, x: i64, y: i64, w: u32, h: u32) -> Raster {
    let (l, t) = ((-x).max(0) as u32, (-y).max(0) as u32);
    let r = (x + w as i64 - img.width() as i64).max(0) as u32;
    let b = (y + h as i64 - img.height() as i64).max(0) as u32;
    let padded = img.pad(l, t, r, b, Edge::Transparent).unwrap();
    padded.crop(Rect { x: (x + l as i64) as i32, y: (y + t as i64) as i32, w: w as i32, h: h as i32 }).unwrap()
}

/// Every raster of a layer tree (pixels, masks) changed by `f(raster, x, y, is_mask, reveal)`.
/// A raster at its place.
type Placed = (Raster, i32, i32);

/// Text layers' placements are followed by `text` (the canvas's map: text is drawn again, not resampled).
fn each(s: &[Layer], f: &mut dyn FnMut(&Raster, i32, i32, bool, bool) -> Placed, text: &Affine) -> Vec<Layer> {
    s.iter()
        .map(|l| {
            let mut l = l.clone();
            match &mut l.content {
                Content::Pixels { raster, x, y } => (*raster, *x, *y) = f(raster, *x, *y, false, false),
                Content::Group { children, .. } => *children = each(children, f, text),
                Content::Text(t) => t.placement = t.placement.then(text),
                _ => {}
            }
            if let Some(m) = &mut l.mask {
                (m.raster, m.x, m.y) = f(&m.raster, m.x, m.y, true, m.reveal_outside);
            }
            l
        })
        .collect()
}

/// The reference of a crop: everything moved by `(-x, -y)`, cut to the canvas with `delete`.
fn ref_crop(d: &Document, r: Rect, delete: bool) -> (Vec<Layer>, Option<Raster>) {
    let (cw, ch) = (r.w as i64, r.h as i64);
    let shift = Affine::translate(-(r.x as i64) as f64, -(r.y as i64) as f64);
    let layers = each(
        d.layers(),
        &mut |ras, x, y, _, _| {
            let (nx, ny) = (x as i64 - r.x as i64, y as i64 - r.y as i64);
            if !delete {
                return (ras.clone(), nx as i32, ny as i32);
            }
            let (x0, y0) = (nx.max(0), ny.max(0));
            let (x1, y1) = ((nx + ras.width() as i64).min(cw), (ny + ras.height() as i64).min(ch));
            if nx >= 0 && ny >= 0 && x1 == nx + ras.width() as i64 && y1 == ny + ras.height() as i64 {
                (ras.clone(), nx as i32, ny as i32)
            } else if x1 <= x0 || y1 <= y0 {
                (Raster::new(0, 0, ras.format()).unwrap(), 0, 0)
            } else {
                let part = Rect { x: (x0 - nx) as i32, y: (y0 - ny) as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 };
                (ras.crop(part).unwrap(), x0 as i32, y0 as i32)
            }
        },
        &shift,
    );
    let sel = d.selection().map(|s| region(s, r.x as i64, r.y as i64, r.w as u32, r.h as u32));
    (layers, sel)
}

/// The map of orientation `o` on a `w` x `h` canvas, from turns, mirrors and moves.
fn orient_map(o: Orientation, w: f64, h: f64) -> Affine {
    match o {
        Orientation::Normal => Affine::IDENTITY,
        Orientation::MirrorHorizontal => Affine::flip_h(w),
        Orientation::MirrorVertical => Affine::flip_v(h),
        Orientation::Rotate180 => Affine::rotate(180.0).then(&Affine::translate(w, h)),
        Orientation::Rotate90 => Affine::rotate(90.0).then(&Affine::translate(h, 0.0)),
        Orientation::Rotate270 => Affine::rotate(270.0).then(&Affine::translate(0.0, w)),
        Orientation::Transpose => Affine::rotate(270.0).then(&Affine::flip_v(0.0)),
        Orientation::Transverse => Affine::rotate(90.0).then(&Affine::flip_v(0.0)).then(&Affine::translate(h, w)),
    }
}

/// The same map with whole numbers only (what text placements are mapped by).
fn exact_orient(o: Orientation, w: f64, h: f64) -> Affine {
    let m = |a, b, c, d, e, f| Affine { a, b, c, d, e, f };
    match o {
        Orientation::Normal => Affine::IDENTITY,
        Orientation::MirrorHorizontal => m(-1.0, 0.0, w, 0.0, 1.0, 0.0),
        Orientation::Rotate180 => m(-1.0, 0.0, w, 0.0, -1.0, h),
        Orientation::MirrorVertical => m(1.0, 0.0, 0.0, 0.0, -1.0, h),
        Orientation::Transpose => m(0.0, 1.0, 0.0, 1.0, 0.0, 0.0),
        Orientation::Rotate90 => m(0.0, -1.0, h, 1.0, 0.0, 0.0),
        Orientation::Transverse => m(0.0, -1.0, h, -1.0, 0.0, w),
        Orientation::Rotate270 => m(0.0, 1.0, 0.0, -1.0, 0.0, w),
    }
}

/// The reference of an orientation: each raster turned, placed where the map puts its rectangle.
fn ref_orient(d: &Document, o: Orientation) -> (Vec<Layer>, Option<Raster>) {
    let m = orient_map(o, d.width() as f64, d.height() as f64);
    let layers = each(
        d.layers(),
        &mut |ras, x, y, _, _| {
            if ras.width() == 0 || ras.height() == 0 {
                // an empty raster has no rectangle: it goes where its corner goes
                let (px, py) = m.apply(x as f64, y as f64);
                return (ras.clone(), px as i32, py as i32);
            }
            let b = Affine::translate(x as f64, y as f64).then(&m).bounds(ras.width(), ras.height()).unwrap();
            (ras.orient(o).unwrap(), b.x, b.y)
        },
        &exact_orient(o, d.width() as f64, d.height() as f64),
    );
    (layers, d.selection().map(|s| s.orient(o).unwrap()))
}

fn opts(sampler: Sampler, edge: Edge, frame: Frame) -> Transform {
    Transform { sampler, frame, base: FilterOptions { edge, light: Light::Stored, threads: 1, ..Default::default() } }
}

/// The reference of a resampling map `m` onto a `w` x `h` canvas: each raster through `transform` into the
/// rectangle `Affine::bounds` gives, masks with their outside value as the edge, the selection bilinear.
fn ref_map(d: &Document, m: &Affine, w: u32, h: u32, sampler: Sampler) -> (Vec<Layer>, Option<Raster>) {
    // linear light: pixels decoded, resampled and encoded (not with the nearest sampler, which only picks)
    let lin = (d.linear_light() && sampler != Sampler::Nearest).then(|| lin_ref::LinRef::new(&d.profile().unwrap()));
    let layers = each(
        d.layers(),
        &mut |ras, x, y, mask, reveal| {
            if ras.width() == 0 || ras.height() == 0 {
                return (ras.clone(), 0, 0);
            }
            let local = Affine::translate(x as f64, y as f64).then(m);
            let b = local.bounds(ras.width(), ras.height()).unwrap();
            let edge = if mask && reveal { Edge::Constant([1.0; 4]) } else { Edge::Transparent };
            let o = opts(sampler, edge, Frame::Rect(Rect { x: b.x, y: b.y, ..b }));
            let t = match &lin {
                Some(l) if !mask => l.encode(&transform(&l.decode(ras), &local, &o).unwrap(), ras.format().depth),
                _ => transform(ras, &local, &o).unwrap(),
            };
            (t, b.x, b.y)
        },
        m,
    );
    let ss = if sampler == Sampler::Nearest { Sampler::Nearest } else { Sampler::Bilinear };
    let frame = Frame::Rect(Rect { x: 0, y: 0, w: w as i32, h: h as i32 });
    let sel = d.selection().map(|s| transform(s, m, &opts(ss, Edge::Transparent, frame)).unwrap());
    (layers, sel)
}

fn same(d: &Document, w: u32, h: u32, (layers, sel): (Vec<Layer>, Option<Raster>), what: &str) {
    assert_eq!((d.width(), d.height()), (w, h), "{what}: canvas");
    assert!(d.layers() == &layers[..], "{what}: layers");
    assert!(d.selection() == sel.as_ref(), "{what}: selection");
}

fn flat(d: &Document) -> Raster {
    d.flatten(&Default::default()).unwrap()
}

fn has_text(d: &Document) -> bool {
    d.ids().iter().any(|&i| matches!(d.layer(i).unwrap().content, Content::Text(_)))
}

/// Two flattenings: equal, but where text layers are drawn again (a turned placement need not round alike in
/// every pixel), each sample within 2 codes.
fn drawn_alike(a: &Raster, b: &Raster, text: bool) -> bool {
    if !text || a.bounds() != b.bounds() {
        return a == b;
    }
    let (x, y) = (a.to_bytes(), b.to_bytes());
    if a.format().depth == Depth::U16 {
        let s = |v: &[u8]| v.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c) as i32).collect::<Vec<_>>();
        s(&x).iter().zip(s(&y)).all(|(p, q)| (p - q).abs() <= 2)
    } else {
        x.iter().zip(&y).all(|(p, q)| (*p as i32 - *q as i32).abs() <= 2)
    }
}

/// Equal documents, but text placements may be a rounding apart (an inverse map undoes one to within 1e-9).
fn alike(a: &Document, b: &Document) -> bool {
    let mut b = b.clone();
    for id in a.ids() {
        if let (Content::Text(ta), Some(Content::Text(tb))) =
            (&a.layer(id).unwrap().content, b.layer(id).map(|l| &l.content))
        {
            let (p, q) = (ta.placement, tb.placement);
            let near =
                [p.a - q.a, p.b - q.b, p.c - q.c, p.d - q.d, p.e - q.e, p.f - q.f].iter().all(|v| v.abs() < 1e-9);
            if !near {
                return false;
            }
            b.edit(id, |l| {
                if let Content::Text(t) = &mut l.content {
                    t.placement = p;
                }
            })
            .unwrap();
        }
    }
    *a == b
}

#[test]
fn crops_and_canvas_sizes_follow_their_rule() {
    for seed in 0..24u64 {
        let d0 = doc(seed, 70, 50);
        let mut rng = Lcg(seed + 100);
        for k in 0..4 {
            let delete = k % 2 == 1;
            let r = Rect {
                x: rng.below(90) as i32 - 10,
                y: rng.below(70) as i32 - 10,
                w: 1 + rng.below(90) as i32,
                h: 1 + rng.below(70) as i32,
            };
            let mut d = d0.clone();
            d.crop(r, delete).unwrap();
            let what = format!("seed {seed} crop {r:?} delete {delete}");
            same(&d, r.w as u32, r.h as u32, ref_crop(&d0, r, delete), &what);
            // inside the old canvas, the canvas seen is the old canvas's part
            if r.x >= 0 && r.y >= 0 && r.x + r.w <= 70 && r.y + r.h <= 50 {
                let part = region(&flat(&d0), r.x as i64, r.y as i64, r.w as u32, r.h as u32);
                assert!(drawn_alike(&flat(&d), &part, has_text(&d0)), "{what}");
            }

            let (cw, ch) = (1 + rng.below(100), 1 + rng.below(80));
            let a = ANCHORS[rng.below(9) as usize];
            let mut d = d0.clone();
            d.canvas_size(cw, ch, a, delete).unwrap();
            let (dx, dy) = a.place((cw, ch), (70, 50));
            let r = Rect { x: -dx, y: -dy, w: cw as i32, h: ch as i32 };
            let what = format!("seed {seed} canvas {cw} x {ch} {a:?} delete {delete}");
            same(&d, cw, ch, ref_crop(&d0, r, delete), &what);
        }
        if d0.selection().is_some() {
            let b = d0.selection_bounds().unwrap();
            let mut d = d0.clone();
            d.crop_to_selection(false).unwrap();
            same(&d, b.w as u32, b.h as u32, ref_crop(&d0, b, false), &format!("seed {seed} to selection"));
        }
    }
}

#[test]
fn selection_bounds_hold_every_selected_pixel() {
    for seed in [1u64, 3, 5, 7] {
        let d = doc(seed, 300, 270);
        let s = d.selection().unwrap();
        let px = s.to_bytes();
        let bpp = s.format().bytes_per_pixel();
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, -1, -1);
        for (i, p) in px.chunks(bpp).enumerate() {
            if p.iter().any(|&b| b != 0) {
                let (x, y) = ((i % 300) as i32, (i / 300) as i32);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
        assert_eq!(d.selection_bounds(), Some(Rect { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 }));
    }
    let mut d = doc(0, 20, 20);
    assert_eq!(d.selection_bounds(), None);
    assert!(d.crop_to_selection(false).is_err());
    d.select(SelectOp::Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0, antialias: true }, Combine::Replace).unwrap();
    assert_eq!(d.selection_bounds(), None);
}

#[test]
fn orientations_move_every_pixel_exactly() {
    for seed in 0..16u64 {
        let d0 = doc(seed, 60 + seed as u32, 41);
        for o in ORIENTATIONS {
            let mut d = d0.clone();
            d.orient(o).unwrap();
            let (w, h) = if o.swaps_size() { (41, 60 + seed as u32) } else { (60 + seed as u32, 41) };
            let what = format!("seed {seed} {o:?}");
            same(&d, w, h, ref_orient(&d0, o), &what);
            assert!(drawn_alike(&flat(&d), &flat(&d0).orient(o).unwrap(), has_text(&d0)), "{what}: drawn");
            let mut back = d.clone();
            let inv = match o {
                Orientation::Rotate90 => Orientation::Rotate270,
                Orientation::Rotate270 => Orientation::Rotate90,
                o => o,
            };
            back.orient(inv).unwrap();
            assert!(alike(&d0, &back), "{what}: the inverse gives the document back");
        }
        for (deg, o) in
            [(90.0, Orientation::Rotate90), (-90.0, Orientation::Rotate270), (540.0, Orientation::Rotate180)]
        {
            let (mut a, mut b) = (d0.clone(), d0.clone());
            a.rotate(deg, &Resampling::default()).unwrap();
            b.orient(o).unwrap();
            assert!(a == b, "seed {seed}: rotating by {deg} is {o:?}");
        }
    }
}

#[test]
fn image_size_and_rotation_resample_every_raster() {
    for seed in 0..16u64 {
        let d0 = doc(seed, 50, 36);
        let mut rng = Lcg(seed + 9);
        let s = SAMPLERS[seed as usize % 6];
        let how = Resampling::with(s);
        let (w, h) = (1 + rng.below(90), 1 + rng.below(70));
        let mut d = d0.clone();
        d.image_size(w, h, &how).unwrap();
        let m = Affine::scale(w as f64 / 50.0, h as f64 / 36.0);
        same(&d, w, h, ref_map(&d0, &m, w, h, s), &format!("seed {seed} image size {w} x {h} {s:?}"));
        assert_eq!(d.meta(), d0.meta());

        let deg = [12.5, -33.0, 45.0, 179.0][seed as usize % 4];
        let mut d = d0.clone();
        d.rotate(deg, &how).unwrap();
        let turn = Affine::rotate_about(deg.rem_euclid(360.0), 25.0, 18.0);
        let b = turn.bounds(50, 36).unwrap();
        let m = turn.then(&Affine::translate(-b.x as f64, -b.y as f64));
        let what = format!("seed {seed} rotate {deg} {s:?}");
        same(&d, b.w as u32, b.h as u32, ref_map(&d0, &m, b.w as u32, b.h as u32, s), &what);
    }
}

#[test]
fn image_size_and_rotation_resample_in_linear_light() {
    for seed in 0..12u64 {
        let mut d0 = doc(seed + 40, 50, 36);
        let mut prng = icc_ref::Rng(seed + 2);
        d0.assign_profile(Some(&lin_ref::random_profile(&mut prng))).unwrap();
        d0.set_linear_light(true);
        let mut rng = Lcg(seed + 19);
        let s = SAMPLERS[seed as usize % 6];
        let how = Resampling::with(s);
        let (w, h) = (1 + rng.below(90), 1 + rng.below(70));
        let mut d = d0.clone();
        d.image_size(w, h, &how).unwrap();
        let m = Affine::scale(w as f64 / 50.0, h as f64 / 36.0);
        same(&d, w, h, ref_map(&d0, &m, w, h, s), &format!("linear seed {seed} image size {w} x {h} {s:?}"));
        let deg = [12.5, -33.0, 45.0, 179.0][seed as usize % 4];
        let mut d = d0.clone();
        d.rotate(deg, &how).unwrap();
        let turn = Affine::rotate_about(deg.rem_euclid(360.0), 25.0, 18.0);
        let b = turn.bounds(50, 36).unwrap();
        let m = turn.then(&Affine::translate(-b.x as f64, -b.y as f64));
        let what = format!("linear seed {seed} rotate {deg} {s:?}");
        same(&d, b.w as u32, b.h as u32, ref_map(&d0, &m, b.w as u32, b.h as u32, s), &what);
    }
}

#[test]
fn a_canvas_sized_layer_stays_canvas_sized() {
    let mut d = Document::new(40, 30, Depth::U8).unwrap();
    let mut rng = Lcg(5);
    d.push(Layer::pixels("full", doc_fix::picture(&mut rng, 40, 30, Depth::U8, false))).unwrap();
    for (w, h) in [(17, 9), (80, 61), (40, 31), (3, 300)] {
        let mut e = d.clone();
        e.image_size(w, h, &Resampling::with(Sampler::Bilinear)).unwrap();
        match &e.layers()[0].content {
            Content::Pixels { raster, x, y } => assert_eq!((raster.width(), raster.height(), *x, *y), (w, h, 0, 0)),
            _ => unreachable!(),
        }
    }
}

#[test]
fn changes_of_nothing_make_no_step() {
    let d = doc(1, 30, 20);
    let mut h = History::new(d.clone(), Default::default());
    h.crop(Rect { x: 0, y: 0, w: 30, h: 20 }, true).unwrap();
    h.canvas_size(30, 20, Anchor::BottomRight, false).unwrap();
    h.image_size(30, 20, &Resampling::default()).unwrap();
    h.orient(Orientation::Normal).unwrap();
    h.rotate(720.0, &Resampling::default()).unwrap();
    assert_eq!(h.undo_count(), 0);
    assert!(*h.document() == d);
}

#[test]
fn steps_are_named_and_lossless_ones_keep_no_pixels() {
    let d = doc(3, 600, 300);
    let mut h = History::new(d.clone(), Default::default());
    h.orient(Orientation::Rotate90).unwrap();
    h.orient(Orientation::MirrorHorizontal).unwrap();
    h.crop(Rect { x: 10, y: -5, w: 100, h: 700 }, false).unwrap();
    h.canvas_size(400, 900, Anchor::Centre, false).unwrap();
    h.rotate(270.0, &Resampling::default()).unwrap();
    h.crop(Rect { x: 0, y: 0, w: 50, h: 50 }, true).unwrap();
    h.image_size(120, 100, &Resampling::default()).unwrap();
    h.rotate(10.0, &Resampling::default()).unwrap();
    let steps = h.steps();
    let names: Vec<&str> = steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "rotate canvas 90",
            "flip canvas horizontal",
            "crop",
            "canvas size",
            "rotate canvas",
            "crop",
            "image size",
            "rotate canvas"
        ]
    );
    // turns and crops that drop nothing keep at most the old selection (here a few of its tiles)
    for s in &steps[..5] {
        assert!(s.bytes < 4 * 65536 * 2, "{}: {} bytes", s.name, s.bytes);
    }
    for s in &steps[5..] {
        assert!(s.bytes > 0);
    }
    while h.can_undo() {
        h.undo().unwrap();
    }
    assert!(*h.document() == d);
}

/// Every tile whose pixels differ between two flattenings of one size is marked; a new size marks every tile.
fn marked(before: &Raster, d: &Document, since: u64, what: &str) {
    let after = flat(d);
    let marks = d.changed_since(since);
    if before.bounds() != after.bounds() || before.format() != after.format() {
        let tiles = (d.width().div_ceil(TILE) * d.height().div_ceil(TILE)) as usize;
        assert_eq!(marks.len(), tiles, "{what}: a new canvas marks every tile");
        return;
    }
    for t in 0..tiles_of(d) {
        let tx = d.width().div_ceil(TILE);
        let (x, y) = ((t as u32 % tx) * TILE, (t as u32 / tx) * TILE);
        let r = Rect {
            x: x as i32,
            y: y as i32,
            w: (d.width() - x).min(TILE) as i32,
            h: (d.height() - y).min(TILE) as i32,
        };
        if before.crop(r).unwrap() != after.crop(r).unwrap() {
            assert!(marks.contains(&r), "{what}: tile {r:?} changed but is not marked");
        }
    }
}

fn tiles_of(d: &Document) -> usize {
    (d.width().div_ceil(TILE) * d.height().div_ceil(TILE)) as usize
}

#[test]
fn random_sessions_undo_to_the_start_and_redo_to_the_end() {
    for seed in 0..10u64 {
        let start = doc(seed, if seed % 3 == 0 { 300 } else { 64 }, 40);
        let mut h = History::new(start.clone(), HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
        h.record_hashed();
        let mut rng = Lcg(seed * 5 + 3);
        let mut states = vec![start.clone()];
        let mut view = Renderer::new();
        for _ in 0..16 {
            let c = if rng.below(2) == 0 { geometry(&mut rng, h.document()) } else { command(&mut rng, h.document()) };
            let before = h.document().clone();
            let (f0, s0, n0) = (flat(&before), before.stamp(), h.undo_count());
            match h.apply(c.clone()) {
                Ok(_) if h.undo_count() > n0 => {
                    marked(&f0, h.document(), s0, &format!("seed {seed} {}", c.name()));
                    states.push(h.document().clone());
                }
                Ok(_) => assert!(*h.document() == before, "seed {seed}: {} made no step but changed", c.name()),
                Err(_) => assert!(*h.document() == before, "seed {seed}: a failing {} changed the document", c.name()),
            }
            if rng.below(6) == 0 && h.undo().unwrap() {
                states.pop();
            }
        }
        let end = h.document().clone();
        let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
        view.render(&end, end.bounds(), &Default::default()).unwrap();
        for i in (0..states.len() - 1).rev() {
            let (f0, s0) = (flat(h.document()), h.document().stamp());
            assert!(h.undo().unwrap());
            marked(&f0, h.document(), s0, &format!("seed {seed} undo to {i}"));
            assert!(*h.document() == states[i], "seed {seed}: undo to {i}");
            let seen = view.render(h.document(), h.document().bounds(), &Default::default()).unwrap();
            assert!(seen == flat(h.document()), "seed {seed}: the renderer after undo to {i}");
        }
        assert!(*h.document() == start);
        for (i, s) in states.iter().enumerate().skip(1) {
            let (f0, s0) = (flat(h.document()), h.document().stamp());
            assert!(h.redo().unwrap());
            marked(&f0, h.document(), s0, &format!("seed {seed} redo to {i}"));
            assert!(h.document() == s, "seed {seed}: redo to {i}");
        }
        assert!(*h.document() == end);

        // the session as a hashed script plays back to the same document and steps on any thread count
        let script = h.take_script().unwrap();
        let text = script.to_text().unwrap();
        let back = Script::from_text(&text, &Default::default()).unwrap();
        for threads in [1, 3] {
            let mut p = History::new(start.clone(), Default::default());
            p.set_threads(threads);
            back.play(&mut p, &PlayOptions::default()).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            assert!(*p.document() == end, "seed {seed}, {threads} threads");
            let got: Vec<String> = p.steps().iter().map(|s| s.name.clone()).collect();
            assert_eq!(got, names, "seed {seed}, {threads} threads");
        }
    }
}

#[test]
fn scripts_write_the_geometry_commands() {
    let start = doc(1, 40, 30);
    let mut h = History::new(start.clone(), Default::default());
    h.record();
    h.crop(Rect { x: -3, y: 2, w: 30, h: 25 }, true).unwrap();
    h.crop_to_selection(false).unwrap();
    h.canvas_size(50, 40, Anchor::BottomLeft, false).unwrap();
    h.image_size(60, 33, &Resampling::with(Sampler::Box)).unwrap();
    h.orient(Orientation::Transverse).unwrap();
    h.rotate(-17.5, &Resampling::with(Sampler::CatmullRom)).unwrap();
    let text = h.take_script().unwrap().to_text().unwrap();
    for part in [
        r#"{"crop": {"x": -3, "y": 2, "w": 30, "h": 25, "delete": true}}"#,
        r#"{"crop": {"selection": true}}"#,
        r#"{"canvas_size": {"w": 50, "h": 40, "anchor": "bottom_left"}}"#,
        r#"{"image_size": {"w": 60, "h": 33, "sampler": "box"}}"#,
        r#"{"orient": {"orientation": "transverse"}}"#,
        r#"{"rotate": {"degrees": -17.5, "sampler": "catmull_rom"}}"#,
    ] {
        assert!(text.replace(['\n', ' '], "").contains(&part.replace(' ', "")), "{part} in\n{text}");
    }
    let back = Script::from_text(&text, &Default::default()).unwrap();
    let mut p = History::new(start, Default::default());
    back.play(&mut p, &Default::default()).unwrap();
    assert!(*p.document() == *h.document());
    for bad in [
        r#"{"orient": {"orientation": "rotate90"}}"#,
        r#"{"crop": {"x": 0, "y": 0, "w": 0, "h": 5}}"#,
        r#"{"rotate": {"degrees": 1e999}}"#,
        r#"{"orient": {"orientation": "sideways"}}"#,
        r#"{"canvas_size": {"w": 5, "h": 5, "anchor": "middle"}}"#,
        r#"{"image_size": {"w": 5, "h": 5, "sampler": "cubic"}}"#,
        r#"{"crop": {"selection": true, "x": 3}}"#,
    ] {
        let head = r#""format": "brightkiln_session", "version": 1"#;
        let canvas = r#""canvas": {"width": 4, "height": 4, "depth": 8}"#;
        let t = format!(r#"{{{head}, {canvas}, "entries": [{{"step": {{"name": "x", "commands": [{bad}]}}}}]}}"#);
        let good = bad.contains("rotate90");
        assert_eq!(Script::from_text(&t, &Default::default()).is_ok(), good, "{bad}");
    }
}

#[test]
fn hostile_values_fail_cleanly() {
    let mut d = doc(1, 30, 20);
    let before = d.clone();
    let how = Resampling::default();
    assert!(d.crop(Rect { x: 0, y: 0, w: 0, h: 4 }, false).is_err());
    assert!(d.crop(Rect { x: 0, y: 0, w: 4, h: -1 }, false).is_err());
    assert!(d.crop(Rect { x: 0, y: 0, w: i32::MAX, h: i32::MAX }, false).is_err());
    assert!(d.crop(Rect { x: i32::MIN, y: 0, w: 5, h: 5 }, false).is_ok() || d == before);
    d = before.clone();
    assert!(d.canvas_size(0, 5, Anchor::Centre, false).is_err());
    assert!(d.canvas_size(1 << 20, 1 << 20, Anchor::Centre, false).is_err());
    assert!(d.image_size(0, 5, &how).is_err());
    assert!(d.image_size(u32::MAX, u32::MAX, &how).is_err());
    assert!(d.image_size(200_000, 200_000, &how).is_err());
    for deg in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(d.rotate(deg, &how).is_err());
    }
    assert!(d == before, "failures changed the document");

    // layers near the end of the offset range cannot move past it
    let mut d = Document::new(10, 10, Depth::U8).unwrap();
    d.push(Layer::pixels_at("far", Raster::new(4, 4, doc_fix::fmt_of(Depth::U8)).unwrap(), i32::MAX - 5, 0)).unwrap();
    let before = d.clone();
    assert!(d.crop(Rect { x: -10, y: 0, w: 5, h: 5 }, false).is_err());
    assert!(d.canvas_size(50, 10, Anchor::Right, false).is_err());
    assert!(d == before);
    let mut d = Document::new(10, 10, Depth::U8).unwrap();
    d.push(Layer::pixels_at("far", Raster::new(4, 4, doc_fix::fmt_of(Depth::U8)).unwrap(), i32::MIN + 2, 0)).unwrap();
    let before = d.clone();
    assert!(d.orient(Orientation::MirrorHorizontal).is_err());
    assert!(d.orient(Orientation::Rotate270).is_err());
    assert!(d == before);
    let mut h = History::new(d.clone(), Default::default());
    assert!(h.apply(Command::Crop { rect: None, delete: false }).is_err());
    assert!(h.apply(Command::Rotate { degrees: f64::NAN, how }).is_err());
    assert_eq!(h.undo_count(), 0);

    // a huge canvas from a rotation is refused before anything is made
    let mut d = Document::new(1 << 15, 1 << 13, Depth::U8).unwrap();
    assert!(d.rotate(45.0, &how).is_err());
    assert_eq!((d.width(), d.height()), (1 << 15, 1 << 13));
}

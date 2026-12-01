//! The canvas view (`imaging::doc::View`, 0.34 3a2): its pixels at many zooms, pans and device scales against a
//! slow reference of its documented rule (the document flattened, the levels halved by the reference, then the
//! sampling, checkerboard, edge, grids, outline, bounds and guides written again pixel by pixel), at both depths on
//! random documents of every kind of layer; chunks drawn again only where the document changed, after random
//! sessions; coordinate round trips; threads, cancelling and progress; bad values.

#[path = "support/doc_fix.rs"]
mod doc_fix;
#[path = "support/icc_ref.rs"]
mod icc_ref;
#[path = "support/lin_ref.rs"]
mod lin_ref;
#[path = "support/pyramid_ref.rs"]
mod pyramid_ref;

use brightkiln::imaging::doc::{
    Combine, Document, Grid, Guide, History, HistoryLimits, Layer, Outline, SelectOp, View, ViewSettings, ViewState,
};
use brightkiln::imaging::{Depth, Raster};
use brightkiln::Rect;
use doc_fix::{command, random_doc, Lcg};
use pyramid_ref::codes;

/// The reference: what the view's documentation says each physical pixel shows.
struct Ref<'a> {
    doc: &'a Document,
    flat: Vec<u32>,
    levels: Vec<(u32, u32, Vec<u32>)>,
    sel: Option<Vec<u32>>,
    zoom: f64,
    scale: f64,
    origin: (i64, i64),
    s: &'a ViewSettings,
    guides: &'a [Guide],
    phase: u8,
}

fn display(num: u128, m: u128, wt: u128) -> u8 {
    // num / (m² wt) of 255, rounded halves up
    let d = m * m * wt;
    ((2 * num * 255 + d) / (2 * d)) as u8
}

fn mix(c: [u8; 3], l: [u8; 4]) -> [u8; 3] {
    let a = l[3] as u32;
    let f = |v: u8, lv: u8| ((2 * (lv as u32 * a + v as u32 * (255 - a)) + 255) / 510) as u8;
    [f(c[0], l[0]), f(c[1], l[1]), f(c[2], l[2])]
}

impl Ref<'_> {
    fn new<'a>(doc: &'a Document, v: &'a View, guides: &'a [Guide]) -> Ref<'a> {
        let flat = doc.flatten(&Default::default()).unwrap();
        // linear light: the levels halve in linear values (the view's mix between levels stays on stored ones)
        let lv = if doc.linear_light() {
            lin_ref::LinRef::new(&doc.profile().unwrap()).levels(&flat)
        } else {
            pyramid_ref::levels(&flat)
        };
        let levels = lv.iter().map(|l| (l.width(), l.height(), codes(l))).collect();
        Ref {
            doc,
            flat: codes(&flat),
            levels,
            sel: doc.selection().map(codes),
            zoom: v.zoom(),
            scale: v.scale(),
            origin: v.origin(),
            s: v.settings(),
            guides,
            phase: v.ants_phase(),
        }
    }

    fn zs(&self) -> f64 {
        self.zoom * self.scale
    }

    fn e(&self) -> i64 {
        (self.scale.round() as i64).max(1)
    }

    fn extent(&self, n: u32) -> i64 {
        ((n as f64 * self.zs() - 0.5).ceil() as i64).max(1)
    }

    fn nearest(&self, q: i64, n: u32) -> i64 {
        (((q as f64 + 0.5) / self.zs()).floor() as i64).clamp(0, n as i64 - 1)
    }

    fn plane(&self, x: f64) -> i64 {
        (x * self.zs() - 0.5).ceil() as i64
    }

    fn on(&self, qx: i64, qy: i64) -> bool {
        (0..self.extent(self.doc.width())).contains(&qx) && (0..self.extent(self.doc.height())).contains(&qy)
    }

    /// One axis's level pixels and weights below 100%.
    fn taps(&self, q: i64, len: u32, r: f64) -> Vec<(i64, u64)> {
        let a = (q as f64 / r).max(0.0);
        let b = ((q + 1) as f64 / r).min(len as f64);
        let mut v = Vec::new();
        let mut k = a.floor() as i64;
        while (k as f64) < b {
            v.push(k);
            k += 1;
        }
        let mut out = Vec::new();
        let mut sum = 0;
        for (i, &k) in v.iter().enumerate() {
            let w = if i + 1 == v.len() {
                4096 - sum
            } else {
                let ov = ((k + 1) as f64).min(b) - (k as f64).max(a);
                ((ov / (b - a) * 4096.0).floor() as u64).min(4096 - sum)
            };
            sum += w;
            out.push((k, w));
        }
        out
    }

    /// The canvas over the checkerboard at plane pixel q.
    fn canvas(&self, qx: i64, qy: i64) -> [u8; 3] {
        let m: u128 = if self.doc.depth() == Depth::U16 { 65535 } else { 255 };
        let side = ((self.s.checker_size * self.scale).round() as i64).max(1);
        let dark = (qx.div_euclid(side) + qy.div_euclid(side)) & 1 == 1;
        let k = if dark { self.s.checker_dark } else { self.s.checker_light }.map(|v| v as u128 * m / 255);
        let (w, h) = (self.doc.width(), self.doc.height());
        let mut out = [0u8; 3];
        if self.zs() >= 1.0 {
            let (nx, ny) = (self.nearest(qx, w), self.nearest(qy, h));
            let p = &self.flat[((ny * w as i64 + nx) * 4) as usize..][..4];
            let a = p[3] as u128;
            for ((o, &c), &kc) in out.iter_mut().zip(&p[..3]).zip(&k) {
                *o = display(c as u128 * a + kc * (m - a), m, 1);
            }
        } else {
            let mut l = 0usize;
            while self.zs() * f64::powi(2.0, l as i32 + 1) <= 1.0 && l + 1 < self.levels.len() {
                l += 1;
            }
            let r = self.zs() * f64::powi(2.0, l as i32);
            let (lw, lh, px) = &self.levels[l];
            let (tx, ty) = (self.taps(qx, *lw, r), self.taps(qy, *lh, r));
            let wt = 4096u128 * 4096;
            let (mut p, mut al) = ([0u128; 3], 0u128);
            for &(y, wy) in &ty {
                for &(x, wx) in &tx {
                    let q = &px[((y * *lw as i64 + x) * 4) as usize..][..4];
                    let wa = (wx * wy) as u128 * q[3] as u128;
                    al += wa;
                    for (v, &c) in p.iter_mut().zip(&q[..3]) {
                        *v += wa * c as u128;
                    }
                }
            }
            for ((o, &c), &kc) in out.iter_mut().zip(&p).zip(&k) {
                *o = display(c + kc * (m * wt - al), m, wt);
            }
        }
        out
    }

    fn grid_line(&self, g: &Grid, q: i64, n: u32) -> Option<bool> {
        // every line position, slowly
        let hit = |step: f64| {
            let mut k = 1i64;
            while (k as f64 * step) < n as f64 {
                if self.plane(k as f64 * step) == q {
                    return Some(k);
                }
                if self.plane(k as f64 * step) > q + 1 {
                    return None;
                }
                k += 1;
            }
            None
        };
        if g.spacing * self.zoom >= 8.0 && hit(g.spacing).is_some() {
            return Some(true);
        }
        let step = g.spacing / g.subdivisions as f64;
        if g.subdivisions > 1 && step * self.zoom >= 8.0 {
            return hit(step).map(|k| (k as u64).is_multiple_of(g.subdivisions as u64));
        }
        None
    }

    fn inside(&self, qx: i64, qy: i64) -> bool {
        let Some(sel) = &self.sel else { return false };
        if !self.on(qx, qy) {
            return false;
        }
        let w = self.doc.width() as i64;
        let v = sel[(self.nearest(qy, self.doc.height()) * w + self.nearest(qx, self.doc.width())) as usize];
        v >= if self.doc.depth() == Depth::U16 { 32768 } else { 128 }
    }

    /// Physical view pixel `(vx, vy)`.
    fn pixel(&self, vx: i64, vy: i64) -> [u8; 3] {
        let (qx, qy) = (vx - self.origin.0, vy - self.origin.1);
        let (w, h) = (self.doc.width(), self.doc.height());
        let (ex, ey) = (self.extent(w), self.extent(h));
        let e = self.e();
        let mut c = if self.on(qx, qy) {
            let mut c = self.canvas(qx, qy);
            if let Some(z) = self.s.pixel_grid {
                if self.zoom >= z {
                    let first = |q: i64, n: u32| q > 0 && self.nearest(q, n) != self.nearest(q - 1, n);
                    if first(qx, w) || first(qy, h) {
                        c = mix(c, self.s.pixel_grid_color);
                    }
                }
            }
            if let Some(g) = &self.s.grid {
                let (a, b) = (self.grid_line(g, qx, w), self.grid_line(g, qy, h));
                let line = match (a, b) {
                    (Some(true), _) | (_, Some(true)) => Some(g.color),
                    (Some(false), _) | (_, Some(false)) => Some([g.color[0], g.color[1], g.color[2], g.color[3] / 2]),
                    _ => None,
                };
                if let Some(l) = line {
                    c = mix(c, l);
                }
            }
            c
        } else if self.s.edge.is_some() && (-e..ex + e).contains(&qx) && (-e..ey + e).contains(&qy) {
            self.s.edge.unwrap()
        } else {
            self.s.background
        };
        // the outline
        if self.s.outline != Outline::None && self.inside(qx, qy) {
            let edge = (1..=e).any(|d| {
                !self.inside(qx - d, qy)
                    || !self.inside(qx + d, qy)
                    || !self.inside(qx, qy - d)
                    || !self.inside(qx, qy + d)
            });
            if edge {
                c = match self.s.outline {
                    Outline::Static(s) => s,
                    _ => {
                        if (qx + qy + self.phase as i64 * e).div_euclid(4 * e) & 1 == 0 {
                            [0; 3]
                        } else {
                            [255; 3]
                        }
                    }
                };
            }
        }
        // the bounds
        if let Some(b) = self.s.bounds.and_then(|id| bounds_of(self.doc, id)) {
            let (p0, mut p1) = (self.plane(b.x as f64), self.plane((b.x + b.w) as f64));
            let (q0, mut q1) = (self.plane(b.y as f64), self.plane((b.y + b.h) as f64));
            p1 = p1.max(p0 + 1);
            q1 = q1.max(q0 + 1);
            let inside = (p0..p1).contains(&qx) && (q0..q1).contains(&qy);
            let border = qx < p0 + e || qx >= p1 - e || qy < q0 + e || qy >= q1 - e;
            if inside && border && b.w > 0 && b.h > 0 {
                c = self.s.bounds_color;
            }
        }
        for g in self.guides {
            let on = match *g {
                Guide::Vertical(x) => (self.plane(x)..self.plane(x) + e).contains(&qx),
                Guide::Horizontal(y) => (self.plane(y)..self.plane(y) + e).contains(&qy),
            };
            if on {
                c = self.s.guide_color;
            }
        }
        c
    }
}

/// A layer's rectangle (pixels and text: their raster; groups: the union of their layers'), as the view
/// outlines it.
fn bounds_of(doc: &Document, id: brightkiln::imaging::doc::LayerId) -> Option<Rect> {
    fn of(l: &Layer) -> Option<(i64, i64, i64, i64)> {
        use brightkiln::imaging::doc::Content;
        match &l.content {
            Content::Pixels { raster, x, y } => {
                Some((*x as i64, *y as i64, *x as i64 + raster.width() as i64, *y as i64 + raster.height() as i64))
            }
            Content::Text(t) => {
                let (r, x, y) = t.drawn()?;
                Some((x as i64, y as i64, x as i64 + r.width() as i64, y as i64 + r.height() as i64))
            }
            Content::Group { children, .. } => {
                children.iter().filter_map(of).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
            }
            _ => None,
        }
    }
    let r = of(doc.layer(id)?)?;
    Some(Rect { x: r.0 as i32, y: r.1 as i32, w: (r.2 - r.0) as i32, h: (r.3 - r.1) as i32 })
}

/// Checks a view's render of `doc` against the reference, every pixel.
fn check(v: &mut View, doc: &Document, guides: &[Guide], what: &str) {
    let got = v.render(doc).unwrap();
    assert_eq!(v.state(), ViewState::Current, "{what}");
    let (w, h) = v.size();
    assert_eq!((got.width(), got.height()), (w, h));
    let r = Ref::new(doc, v, guides);
    let b = got.to_bytes();
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let want = r.pixel(x, y);
            let k = ((y * w as i64 + x) * 4) as usize;
            assert_eq!(
                [b[k], b[k + 1], b[k + 2], b[k + 3]],
                [want[0], want[1], want[2], 255],
                "{what}: pixel ({x}, {y}), zoom {} scale {} origin {:?}",
                v.zoom(),
                v.scale(),
                v.origin()
            );
        }
    }
}

fn selected(doc: &mut Document, seed: u64) {
    let mut rng = Lcg(seed);
    let (w, h) = (doc.width() as f32, doc.height() as f32);
    let op = SelectOp::Ellipse {
        x: rng.unit() * w / 2.0,
        y: rng.unit() * h / 2.0,
        w: w / 2.0 + rng.unit() * w / 3.0,
        h: h / 3.0 + rng.unit() * h / 3.0,
        antialias: true,
    };
    doc.select(op, Combine::Replace).unwrap();
}

#[test]
fn the_view_shows_the_documented_pixels_at_every_zoom() {
    let zooms = [1.0 / 128.0, 1.0 / 13.0, 0.25, 0.3, 0.5, 0.61, 2.0 / 3.0, 1.0, 1.37, 2.0, 3.0, 8.0, 11.5, 40.0];
    for seed in 0..6u64 {
        let depth = if seed % 2 == 1 { Depth::U16 } else { Depth::U8 };
        let mut doc = random_doc(seed + 300, 330 + seed as u32 * 50, 210 + seed as u32 * 31, depth, 5);
        if seed % 3 != 2 {
            selected(&mut doc, seed);
        }
        let scale = [1.0, 2.0, 1.5][seed as usize % 3];
        let mut v = View::new(180 + seed as u32 * 13, 120, scale).unwrap();
        v.set_threads(1 + seed as usize % 3);
        let mut s = ViewSettings::default();
        if seed % 2 == 0 {
            s.grid = Some(Grid::new(50.0, 5));
        }
        if seed == 4 {
            s.outline = Outline::Static([255, 0, 0]);
            s.edge = None;
            s.checker_size = 3.0;
        }
        s.bounds = doc
            .ids()
            .into_iter()
            .find(|&id| matches!(doc.layer(id).unwrap().content, brightkiln::imaging::doc::Content::Pixels { .. }));
        v.set_settings(s).unwrap();
        let guides = [Guide::Vertical(40.5), Guide::Horizontal(77.0)];
        v.set_guides(guides.to_vec()).unwrap();
        v.set_ants_phase(seed as u8 * 3);
        let mut rng = Lcg(seed);
        for &z in &zooms {
            v.set_zoom(z, None).unwrap();
            v.update(&doc); // learns the canvas, so the pan clamps
            let dx = rng.below(400) as f64 - 200.0;
            v.pan_by(dx, rng.below(300) as f64 - 150.0).unwrap();
            check(&mut v, &doc, &guides, &format!("seed {seed} zoom {z}"));
        }
        v.fit(&doc);
        check(&mut v, &doc, &guides, &format!("seed {seed} fit"));
    }
}

#[test]
fn a_linear_light_document_shows_its_levels_at_every_zoom() {
    let zooms = [1.0 / 13.0, 0.25, 0.3, 0.5, 0.61, 1.0, 2.0, 3.0];
    for seed in 0..3u64 {
        let depth = if seed == 1 { Depth::U16 } else { Depth::U8 };
        let mut doc = random_doc(seed + 600, 300 + seed as u32 * 50, 200, depth, 5);
        let mut prng = icc_ref::Rng(seed + 3);
        doc.assign_profile(Some(&lin_ref::random_profile(&mut prng))).unwrap();
        doc.set_linear_light(true);
        let mut v = View::new(170, 110, 1.0).unwrap();
        v.set_threads(2);
        let mut rng = Lcg(seed);
        for &z in &zooms {
            v.set_zoom(z, None).unwrap();
            v.update(&doc);
            v.pan_by(rng.below(200) as f64 - 100.0, rng.below(100) as f64 - 50.0).unwrap();
            check(&mut v, &doc, &[], &format!("linear seed {seed} zoom {z}"));
        }
        // turning it off shows the stored levels again (every chunk keyed anew)
        doc.set_linear_light(false);
        check(&mut v, &doc, &[], &format!("linear seed {seed} off"));
    }
}

#[test]
fn chunks_are_drawn_again_only_where_the_document_changed() {
    for seed in 0..4u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let start = random_doc(seed + 500, 600, 520, depth, 5);
        let mut hist = History::new(start, HistoryLimits { max_bytes: u64::MAX, max_steps: 100 });
        let mut v = View::new(300, 260, 1.0).unwrap();
        v.set_cache(hist.render_cache().clone());
        v.set_zoom([0.5, 1.0, 2.0, 0.3][seed as usize], None).unwrap();
        let mut rng = Lcg(seed + 9);
        for k in 0..10 {
            let before = hist.document().clone();
            v.render(&before).unwrap();
            match rng.below(4) {
                0 => {
                    let _ = hist.undo();
                }
                _ => {
                    let c = command(&mut rng, hist.document());
                    let _ = hist.apply(c);
                }
            }
            let d = hist.document();
            v.update(d);
            let (_, total) = v.progress();
            // chunks to draw: those whose canvas tiles changed, and all of them when the selection did
            v.wait();
            let changed = d.changed_since(before.stamp());
            if changed.is_empty() && d.selection_stamp() == before.selection_stamp() && d.width() == before.width() {
                assert_eq!(total, 0, "seed {seed} step {k}: nothing changed, nothing drawn");
            }
            check(&mut v, d, &[], &format!("seed {seed} step {k}"));
        }
    }
}

#[test]
fn panning_draws_only_new_chunks() {
    let doc = random_doc(17, 900, 700, Depth::U8, 4);
    let mut v = View::new(400, 300, 1.0).unwrap();
    v.render(&doc).unwrap();
    // 400 x 300 from the corner: 2 x 2 chunks shown, 3 x 3 with the ring (those below 0 are off the canvas too)
    v.pan_by(-256.0, 0.0).unwrap();
    v.update(&doc);
    let (_, total) = v.progress();
    assert_eq!(total, 4 * 2, "one new column of chunks (four with the ring), base and outline each");
    v.wait();
    check(&mut v, &doc, &[], "panned");
    v.update(&doc);
    assert_eq!(v.progress(), (0, 0));
    assert_eq!(v.state(), ViewState::Current);
}

#[test]
fn coordinates_round_trip() {
    let doc = Document::new(5000, 3000, Depth::U8).unwrap();
    let mut rng = Lcg(3);
    for scale in [0.25, 1.0, 1.5, 2.0, 3.0, 16.0] {
        let mut v = View::new(1000, 700, scale).unwrap();
        v.update(&doc);
        for &z in View::zoom_steps().iter().chain(&[0.013, 0.77, 1.3, 9.9]) {
            v.set_zoom(z, Some((rng.below(1000) as f64 / scale, rng.below(700) as f64 / scale))).unwrap();
            v.pan_by(rng.below(2000) as f64 - 1000.0, rng.below(2000) as f64 - 1000.0).unwrap();
            for _ in 0..50 {
                let (px, py) = (rng.below(1000) as i64, rng.below(700) as i64);
                // a physical pixel's centre to the canvas and back lands in the same pixel
                let (cx, cy) = v.to_canvas_px(px as f64 + 0.5, py as f64 + 0.5);
                let (sx, sy) = v.to_screen_px(cx, cy);
                assert_eq!((sx.floor() as i64, sy.floor() as i64), (px, py), "scale {scale} zoom {z}");
                // and the pixel it shows is the canvas pixel under that centre
                assert_eq!(v.pixel_at(px, py), (cx.floor() as i64, cy.floor() as i64));
                // logical points
                let (lx, ly) = (px as f64 / scale, py as f64 / scale);
                let (cx, cy) = v.to_canvas(lx, ly);
                let (bx, by) = v.to_screen(cx, cy);
                assert!((bx - lx).abs() < 1e-6 && (by - ly).abs() < 1e-6);
            }
            // the view's centre stays over the canvas
            let (cx, cy) = v.to_canvas_px(500.0, 350.0);
            assert!((-1.0..5001.0).contains(&cx) && (-1.0..3001.0).contains(&cy), "{cx} {cy}");
        }
    }
}

#[test]
fn zooming_keeps_the_anchor_and_steps() {
    let doc = Document::new(800, 600, Depth::U8).unwrap();
    let mut v = View::new(400, 300, 2.0).unwrap();
    v.update(&doc);
    v.set_zoom(1.0, None).unwrap();
    let anchor = (77.0, 55.0);
    let before = v.to_canvas(anchor.0, anchor.1);
    v.set_zoom(3.0, Some(anchor)).unwrap();
    let after = v.to_canvas(anchor.0, anchor.1);
    assert!((before.0 - after.0).abs() < 1.0 / 6.0 && (before.1 - after.1).abs() < 1.0 / 6.0);
    v.set_zoom(1.0, None).unwrap();
    v.zoom_step(1, None).unwrap();
    assert_eq!(v.zoom(), 2.0);
    v.zoom_step(-2, None).unwrap();
    assert_eq!(v.zoom(), 2.0 / 3.0);
    v.zoom_step(-100, None).unwrap();
    assert_eq!(v.zoom(), 1.0 / 128.0);
    v.zoom_step(100, None).unwrap();
    assert_eq!(v.zoom(), 128.0);
    v.set_zoom(1e9, None).unwrap();
    assert_eq!(v.zoom(), 128.0);
    v.set_zoom(1e-9, None).unwrap();
    assert_eq!(v.zoom(), 1.0 / 128.0);
    v.actual_pixels(None).unwrap();
    assert_eq!(v.zoom(), 0.5);
    v.actual_size(None).unwrap();
    assert_eq!(v.zoom(), 1.0);
    // fitting
    v.fit(&doc);
    assert_eq!(v.zoom(), 0.25); // 400 / (800 · 2)
    assert_eq!(v.origin(), (0, 0));
    let mut d = doc.clone();
    d.select(SelectOp::Rect { x: 100.0, y: 100.0, w: 50.0, h: 20.0, antialias: false }, Combine::Replace).unwrap();
    assert!(v.fit_selection(&d));
    assert_eq!(v.zoom(), 4.0); // 400 / (50 · 2)
    let (x, y) = v.to_canvas(100.0, 75.0);
    assert!((x - 125.0).abs() < 0.5 && (y - 110.0).abs() < 0.5);
    assert!(!v.fit_selection(&doc));
}

#[test]
fn thread_counts_give_the_same_pixels() {
    for seed in 0..3u64 {
        let mut doc = random_doc(seed + 40, 700, 520, if seed == 1 { Depth::U16 } else { Depth::U8 }, 6);
        selected(&mut doc, seed);
        let mut outs = Vec::new();
        for threads in [1, 2, 9] {
            let mut v = View::new(333, 222, 1.5).unwrap();
            v.set_threads(threads);
            let mut px = Vec::new();
            for z in [0.2, 0.7, 1.0, 5.0] {
                v.set_zoom(z, Some((10.0, 20.0))).unwrap();
                px.push(v.render(&doc).unwrap());
            }
            outs.push(px);
        }
        assert!(outs[0] == outs[1] && outs[1] == outs[2], "seed {seed}");
    }
}

#[test]
fn cancelled_and_replaced_work_leaves_nothing_half_drawn() {
    let doc = random_doc(91, 1500, 1100, Depth::U8, 6);
    let mut v = View::new(800, 600, 1.0).unwrap();
    v.set_threads(2);
    let mut rng = Lcg(5);
    for k in 0..12u64 {
        v.set_zoom([0.1, 0.4, 1.0, 2.5][k as usize % 4], None).unwrap();
        v.update(&doc);
        std::thread::sleep(std::time::Duration::from_micros(rng.below(3000) as u64));
        let (done, total) = v.progress();
        assert!(done <= total);
        if k % 2 == 0 {
            v.cancel();
            // whatever was put in is whole: a fresh view's chunks there are the same
        } else {
            v.update(&doc); // a newer update replaces the work
        }
        let _ = v.pixels();
    }
    check(&mut v, &doc, &[], "after cancelling");
    // progress rises to the end
    v.set_zoom(0.33, None).unwrap();
    v.update(&doc);
    let mut last = 0;
    loop {
        let st = v.wait_for(std::time::Duration::from_millis(2));
        let (done, total) = v.progress();
        assert!(done >= last && done <= total);
        last = done;
        if st != ViewState::Working {
            assert_eq!(st, ViewState::Current);
            break;
        }
    }
}

#[test]
fn changing_documents_meanwhile_is_safe() {
    let mut doc = random_doc(23, 800, 600, Depth::U8, 5);
    let mut v = View::new(500, 400, 1.0).unwrap();
    v.set_zoom(0.6, None).unwrap();
    v.update(&doc);
    // the document changes while the view draws the copy it took
    let mut rng = Lcg(1);
    let mut h = History::new(doc.clone(), Default::default());
    for _ in 0..4 {
        let c = command(&mut rng, h.document());
        let _ = h.apply(c);
    }
    doc = h.document().clone();
    check(&mut v, &doc, &[], "after the document changed");
}

#[test]
fn bad_values_fail_cleanly() {
    assert!(View::new(40000, 10, 1.0).is_err());
    assert!(View::new(20000, 20000, 1.0).is_err());
    for s in [0.0, 0.1, 17.0, f64::NAN, f64::INFINITY, -1.0] {
        assert!(View::new(10, 10, s).is_err(), "{s}");
    }
    let mut v = View::new(100, 100, 1.0).unwrap();
    for z in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(v.set_zoom(z, None).is_err(), "{z}");
    }
    assert!(v.set_zoom(2.0, Some((f64::NAN, 0.0))).is_err());
    assert!(v.pan_by(f64::INFINITY, 0.0).is_err());
    assert!(v.pan_by(1e300, -1e300).is_ok()); // clamped
    assert!(v.set_guides(vec![Guide::Vertical(f64::NAN)]).is_err());
    let bad: Vec<ViewSettings> = (0..5)
        .map(|k| {
            let mut s = ViewSettings::default();
            match k {
                0 => s.checker_size = 0.0,
                1 => s.checker_size = f64::NAN,
                2 => s.pixel_grid = Some(-1.0),
                3 => s.grid = Some(Grid::new(0.0, 4)),
                _ => s.grid = Some(Grid::new(10.0, 0)),
            }
            s
        })
        .collect();
    for s in bad {
        assert!(v.set_settings(s).is_err());
    }
    assert!(v.fit_rect(&Document::new(10, 10, Depth::U8).unwrap(), Rect { x: 0, y: 0, w: 0, h: 5 }).is_err());
    // a view of no pixels renders nothing
    let doc = random_doc(2, 50, 40, Depth::U8, 3);
    let mut z = View::new(0, 0, 1.0).unwrap();
    let r = z.render(&doc).unwrap();
    assert_eq!((r.width(), r.height()), (0, 0));
    z.set_size(0, 30, 2.0).unwrap();
    assert_eq!(z.render(&doc).unwrap().width(), 0);
    // extreme scales and zooms on a large canvas clamp and draw
    let big = Document::new(16384, 16384, Depth::U8).unwrap();
    let mut v = View::new(64, 48, 16.0).unwrap();
    v.set_zoom(128.0, None).unwrap();
    let r = v.render(&big).unwrap();
    assert_eq!((r.width(), r.height()), (64, 48));
    let wide = Document::new(4096, 4096, Depth::U8).unwrap();
    let mut v = View::new(64, 48, 0.25).unwrap();
    v.set_zoom(1e-9, None).unwrap();
    assert_eq!(v.render(&wide).unwrap().width(), 64);
    check(&mut v, &wide, &[], "the smallest zoom");
    assert!(View::new(10, 10, 1.0).unwrap().set_size(10, 10, f64::NAN).is_err());
    // extreme origins and screen pixels (3a3: `pixel_at` overflowed, an origin far out overflowed drawing)
    let mut v = View::new(64, 48, 1.0).unwrap();
    v.set_origin(i64::MIN, i64::MAX);
    assert_eq!(v.origin(), (-1_000_000_000_000_000, 1_000_000_000_000_000));
    assert_eq!(v.pixel_at(i64::MAX, i64::MIN).0, i64::MAX);
    assert_eq!(v.pixel_at(3, 4), (1_000_000_000_000_003, -1_000_000_000_000_000 + 4));
    let px = v.pixels();
    assert_eq!(px.len(), 64 * 48 * 4);
    assert_eq!(v.render(&doc).unwrap().width(), 64);
}

#[test]
fn a_ui_viewport_and_a_surface_show_the_same_pixels() {
    use brightkiln::ui::Ui;
    use brightkiln::Surface;
    let doc = random_doc(4, 300, 200, Depth::U8, 4);
    let mut v = View::new(120, 90, 1.0).unwrap();
    let want = v.render(&doc).unwrap();
    let mut s = Surface::new(1, 1);
    v.draw(&mut s);
    assert_eq!(s.as_bytes(), &want.to_bytes()[..]);
    let mut ui = Ui::new(200, 200);
    let img = ui.register_image(&Surface::new(120, 90)).unwrap();
    v.show(&mut ui, img).unwrap();
}

#[test]
fn raster_helpers_agree() {
    // the reference's own halving agrees with the view's levels through the pyramid (a cheap cross-check)
    let doc = random_doc(8, 260, 270, Depth::U16, 4);
    let flat = doc.flatten(&Default::default()).unwrap();
    let l1 = pyramid_ref::halve(&flat);
    let mut r = brightkiln::imaging::doc::Renderer::new();
    let got: Raster = r.render_level(&doc, 1, Rect { x: 0, y: 0, w: 130, h: 135 }, &Default::default()).unwrap();
    assert!(got == l1);
}

#[cfg(feature = "gpu")]
#[test]
fn the_gpu_shows_the_same_pixels() {
    use brightkiln::gpu::{Canvas, GpuContext};
    let Ok(ctx) = GpuContext::new_headless() else {
        assert!(std::env::var("BRIGHTKILN_REQUIRE_GPU").is_err(), "GPU required but unavailable");
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    for seed in 0..3u64 {
        let mut doc = random_doc(seed + 800, 520, 400, if seed == 1 { Depth::U16 } else { Depth::U8 }, 5);
        selected(&mut doc, seed);
        let mut v = View::new(300, 200, [1.0, 2.0, 1.5][seed as usize]).unwrap();
        v.set_guides(vec![Guide::Vertical(33.0)]).unwrap();
        let mut s = ViewSettings::default();
        s.bounds = doc.ids().first().copied();
        v.set_settings(s).unwrap();
        for (k, z) in [0.3, 1.0, 6.0].into_iter().enumerate() {
            v.set_zoom(z, Some((40.0, 30.0))).unwrap();
            v.set_ants_phase(k as u8 * 3);
            let want = v.render(&doc).unwrap();
            let mut canvas = Canvas::new(&ctx, 320, 230).unwrap();
            v.draw_gpu(&mut canvas, 10, 20).unwrap();
            let got = canvas.read_pixels().unwrap();
            let b = want.to_bytes();
            for y in 0..200usize {
                for x in 0..300usize {
                    let c = got.get(x as i32 + 10, y as i32 + 20).unwrap();
                    let k = (y * 300 + x) * 4;
                    assert_eq!(
                        [c.r, c.g, c.b, c.a],
                        [b[k], b[k + 1], b[k + 2], b[k + 3]],
                        "seed {seed} zoom {z} ({x}, {y})"
                    );
                }
            }
            // again (chunks already uploaded), the ants moved
            v.set_ants_phase(k as u8 * 3 + 1);
            let want = v.pixels();
            v.draw_gpu(&mut canvas, 10, 20).unwrap();
            let got = canvas.read_pixels().unwrap();
            for y in (0..200usize).step_by(7) {
                for x in 0..300usize {
                    let c = got.get(x as i32 + 10, y as i32 + 20).unwrap();
                    let k = (y * 300 + x) * 4;
                    assert_eq!([c.r, c.g, c.b], [want[k], want[k + 1], want[k + 2]], "seed {seed} zoom {z} again");
                }
            }
        }
    }
}

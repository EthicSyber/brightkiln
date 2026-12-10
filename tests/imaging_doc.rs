//! Layered documents (`imaging::doc`): drawing is defined by `composite` calls (checked against a straightforward
//! whole-canvas reference of the rules), any rectangle of a render is that rectangle of the whole, the thread count
//! changes nothing, and the renderer, change records and checks behave as documented.

use brightkiln::imaging::adjust::{Curve, Curves, Hsl, Level, Levels};
use brightkiln::imaging::batch::{Pipeline, Size, Step};
use brightkiln::imaging::color::{Primaries, Profile};
use brightkiln::imaging::composite::{composite, BlendMode, Composite, Mask, MaskChannel, PorterDuff};
use brightkiln::imaging::doc::{Content, Document, Layer, LayerId, LayerMask, RenderOptions, Renderer};
use brightkiln::imaging::{ColorSpace, Depth, Dither, ErrorKind, Mode, PixelFormat, Raster};
use brightkiln::Rect;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[path = "support/icc_ref.rs"]
mod icc_ref;
#[path = "support/lin_ref.rs"]
mod lin_ref;
use lin_ref::{LinRef, LIN};

// ------------------------------------------------------------------ test pictures

struct Lcg(u64);

impl Lcg {
    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next_u32() % n
    }

    fn unit(&mut self) -> f32 {
        self.below(1001) as f32 / 1000.0
    }
}

fn fmt_of(depth: Depth) -> PixelFormat {
    PixelFormat { mode: Mode::Rgba, depth, space: ColorSpace::Srgb }
}

/// A `w` x `h` picture of noisy colour with alpha from 0 to opaque (some pixels fully transparent or opaque).
fn picture(rng: &mut Lcg, w: u32, h: u32, depth: Depth) -> Raster {
    let mut r = Raster::new(w, h, fmt_of(depth)).unwrap();
    let (a, b) = (rng.below(5), rng.below(7));
    for y in 0..h {
        for x in 0..w {
            let alpha = match (x * 7 + y * 3 + a) % 5 {
                0 => 0.0,
                1 | 2 => 1.0,
                _ => rng.unit(),
            };
            let v = ((x + y * b) % 17) as f32 / 16.0;
            r.set_pixel(x, y, [v, rng.unit(), 1.0 - v, alpha]);
        }
    }
    r
}

fn grey(rng: &mut Lcg, w: u32, h: u32, depth: Depth) -> Raster {
    let f = PixelFormat { mode: Mode::Grey, depth, space: ColorSpace::Srgb };
    let mut r = Raster::new(w, h, f).unwrap();
    for y in 0..h {
        for x in 0..w {
            let v = match (x + 2 * y) % 4 {
                0 => 0.0,
                1 => 1.0,
                _ => rng.unit(),
            };
            r.set_pixel(x, y, [v, v, v, 1.0]);
        }
    }
    r
}

fn mode(rng: &mut Lcg) -> BlendMode {
    BlendMode::ALL[rng.below(19) as usize]
}

fn opacity(rng: &mut Lcg) -> f32 {
    if rng.below(2) == 0 {
        1.0
    } else {
        rng.unit()
    }
}

fn adjustment(rng: &mut Lcg) -> Step {
    match rng.below(4) {
        0 => Step::Hsl(Hsl { hue: 40.0, saturation: 1.4, ..Default::default() }),
        1 => Step::Levels(Levels {
            master: Level { in_black: 0.1, gamma: 1.3, ..Default::default() },
            ..Default::default()
        }),
        2 => Step::Curves(Curves { red: Curve::new(vec![[0.0, 0.2], [1.0, 0.8]]), ..Default::default() }),
        _ => Step::Invert(Default::default()),
    }
}

/// A random layer (groups up to `depth` levels more).
fn layer(rng: &mut Lcg, w: u32, h: u32, d: Depth, depth: u32) -> Layer {
    let kind = rng.below(if depth == 0 { 5 } else { 7 });
    let mut l = match kind {
        0..=3 => {
            let (lw, lh) = (1 + rng.below(w), 1 + rng.below(h));
            let (x, y) = (rng.below(w + 20) as i32 - 10, rng.below(h + 20) as i32 - 10);
            Layer::pixels_at("p", picture(rng, lw, lh, d), x, y)
        }
        4 => Layer::adjustment("a", adjustment(rng)),
        _ => {
            let mut g = Layer::group("g");
            let n = 1 + rng.below(3);
            let kids = (0..n).map(|_| layer(rng, w, h, d, depth - 1)).collect();
            g.content = Content::Group { children: kids, pass_through: rng.below(2) == 0 };
            g
        }
    };
    l.blend = mode(rng);
    l.opacity = opacity(rng);
    l.clip = rng.below(4) == 0;
    l.visible = rng.below(8) != 0;
    if rng.below(3) == 0 {
        let (mw, mh) = (1 + rng.below(w), 1 + rng.below(h));
        let mut m = LayerMask::new(grey(rng, mw, mh, d), rng.below(w) as i32 - 5, rng.below(h) as i32 - 5);
        m.reveal_outside = rng.below(2) == 0;
        m.enabled = rng.below(6) != 0;
        l.mask = Some(m);
    }
    l
}

fn random_doc(seed: u64, w: u32, h: u32, d: Depth, layers: u32) -> Document {
    let mut rng = Lcg(seed);
    let mut doc = Document::new(w, h, d).unwrap();
    for _ in 0..layers {
        doc.push(layer(&mut rng, w, h, d, 2)).unwrap();
    }
    doc
}

// ------------------------------------------------------------------ the reference: the rules, whole canvas

struct Ref {
    w: u32,
    h: u32,
    /// The working format (linear floats in linear light) and the document's.
    fmt: PixelFormat,
    out: PixelFormat,
    mask_fmt: PixelFormat,
    /// The curves in linear light.
    lin: Option<LinRef>,
}

fn rect64(x: i64, y: i64, w: i64, h: i64) -> (i64, i64, i64, i64) {
    (x, y, x + w, y + h)
}

fn meet(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> Option<(i64, i64, i64, i64)> {
    let r = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    (r.0 < r.2 && r.1 < r.3).then_some(r)
}

fn extent(l: &Layer) -> Option<Option<(i64, i64, i64, i64)>> {
    // None: the whole canvas; Some(None): nothing
    match &l.content {
        Content::Pixels { raster, x, y } => {
            Some(Some(rect64(*x as i64, *y as i64, raster.width() as i64, raster.height() as i64)))
        }
        Content::Group { children, .. } => {
            let mut r: Option<(i64, i64, i64, i64)> = None;
            for c in children {
                match extent(c) {
                    None => return None,
                    Some(None) => {}
                    Some(Some(e)) => {
                        r = Some(r.map_or(e, |r| (r.0.min(e.0), r.1.min(e.1), r.2.max(e.2), r.3.max(e.3))))
                    }
                }
            }
            Some(r)
        }
        Content::Adjustment(_) => None,
        _ => unreachable!(),
    }
}

impl Ref {
    /// A layer's pixels in the working format.
    fn dec(&self, r: &Raster) -> Raster {
        match &self.lin {
            Some(l) => l.decode(r),
            None => r.clone(),
        }
    }

    /// The working format back to the document's.
    fn enc(&self, r: Raster) -> Raster {
        match &self.lin {
            Some(l) => l.encode(&r, self.out.depth),
            None => r,
        }
    }

    fn blank(&self) -> Raster {
        Raster::new(self.w, self.h, self.fmt).unwrap()
    }

    fn mask(&self, m: &LayerMask) -> Raster {
        let mut r = Raster::new(self.w, self.h, self.mask_fmt).unwrap();
        if m.reveal_outside {
            r.fill([1.0; 4]);
        }
        let canvas = rect64(0, 0, self.w as i64, self.h as i64);
        let at = rect64(m.x as i64, m.y as i64, m.raster.width() as i64, m.raster.height() as i64);
        if let Some(c) = meet(canvas, at) {
            for y in c.1..c.3 {
                for x in c.0..c.2 {
                    let v = m.raster.get_pixel((x - m.x as i64) as u32, (y - m.y as i64) as u32).unwrap();
                    r.set_pixel(x as u32, y as u32, v);
                }
            }
        }
        r
    }

    fn layer_mask(&self, l: &Layer) -> Option<Mask> {
        match &l.mask {
            Some(m) if m.enabled => {
                Some(Mask { raster: self.mask(m), offset: Some((0, 0)), channel: MaskChannel::Grey })
            }
            _ => None,
        }
    }

    fn coverage(&self, l: &Layer) -> Mask {
        let f = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
        let n = (self.w * self.h) as usize;
        let vals: Vec<f32> = match &l.mask {
            Some(m) if m.enabled => {
                let b = self.mask(m).to_bytes();
                if self.mask_fmt.depth == Depth::U8 {
                    b.iter().map(|&v| l.opacity * (v as f32 / 255.0)).collect()
                } else {
                    b.chunks(2).map(|c| l.opacity * (u16::from_ne_bytes([c[0], c[1]]) as f32 / 65535.0)).collect()
                }
            }
            _ => vec![l.opacity; n],
        };
        let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_ne_bytes()).collect();
        Mask {
            raster: Raster::from_bytes(self.w, self.h, f, &bytes).unwrap(),
            offset: Some((0, 0)),
            channel: MaskChannel::Grey,
        }
    }

    fn settings(x: i32, y: i32) -> Composite {
        Composite {
            x,
            y,
            base: brightkiln::imaging::adjust::AdjustOptions { threads: 1, ..Default::default() },
            ..Default::default()
        }
    }

    fn stack(&self, s: &[Layer], mut b: Raster) -> Raster {
        let mut i = 0;
        while i < s.len() {
            let l = &s[i];
            let mut j = i + 1;
            while j < s.len() && s[j].clip {
                j += 1;
            }
            let run = &s[i + 1..j];
            if matches!(l.content, Content::Adjustment(_)) {
                if l.visible {
                    b = self.one(l, b, PorterDuff::Over);
                }
                for c in run.iter().filter(|c| c.visible) {
                    b = self.one(c, b, PorterDuff::Over);
                }
            } else if l.visible {
                if run.iter().any(|c| c.visible) {
                    let mut alone = l.clone();
                    alone.opacity = 1.0;
                    alone.blend = BlendMode::Normal;
                    if let Content::Group { pass_through, .. } = &mut alone.content {
                        *pass_through = false;
                    }
                    let mut r = self.one(&alone, self.blank(), PorterDuff::Over);
                    for c in run.iter().filter(|c| c.visible) {
                        r = self.one(c, r, PorterDuff::Atop);
                    }
                    let o = Composite { blend: l.blend, opacity: l.opacity, ..Ref::settings(0, 0) };
                    b = composite(&b, &r, &o).unwrap();
                } else {
                    b = self.one(l, b, PorterDuff::Over);
                }
            }
            i = j;
        }
        b
    }

    fn one(&self, l: &Layer, b: Raster, op: PorterDuff) -> Raster {
        match &l.content {
            Content::Pixels { raster, x, y } => {
                let o = Composite {
                    op,
                    blend: l.blend,
                    opacity: l.opacity,
                    mask: self.layer_mask(l),
                    ..Ref::settings(*x, *y)
                };
                composite(&b, &self.dec(raster), &o).unwrap()
            }
            Content::Group { children, pass_through } if *pass_through && op == PorterDuff::Over => {
                let a = self.stack(children, b.clone());
                if l.opacity == 1.0 && !l.mask.as_ref().is_some_and(|m| m.enabled) {
                    return a;
                }
                let canvas = rect64(0, 0, self.w as i64, self.h as i64);
                let within = match extent(l) {
                    None => Some(canvas),
                    Some(e) => e.and_then(|e| meet(e, canvas)),
                };
                let Some(c) = within else { return b };
                let part = a
                    .crop(Rect { x: c.0 as i32, y: c.1 as i32, w: (c.2 - c.0) as i32, h: (c.3 - c.1) as i32 })
                    .unwrap();
                let o = Composite {
                    op: PorterDuff::Source,
                    mask: Some(self.coverage(l)),
                    ..Ref::settings(c.0 as i32, c.1 as i32)
                };
                composite(&b, &part, &o).unwrap()
            }
            Content::Group { children, .. } => {
                let g = self.stack(children, self.blank());
                let o = Composite {
                    op,
                    blend: l.blend,
                    opacity: l.opacity,
                    mask: self.layer_mask(l),
                    ..Ref::settings(0, 0)
                };
                composite(&b, &g, &o).unwrap()
            }
            Content::Adjustment(step) => {
                // linear light: the step runs on stored values at the document's depth
                let a = Pipeline::new()
                    .then(step.clone())
                    .apply(&self.enc(b.clone()), &Default::default(), &Default::default())
                    .unwrap()
                    .raster;
                let a = if a.format() == self.out { a } else { a.convert(self.out, &Default::default()).unwrap() };
                let a = self.dec(&a);
                if l.blend == BlendMode::Normal && l.opacity == 1.0 && !l.mask.as_ref().is_some_and(|m| m.enabled) {
                    return a;
                }
                let o = Composite {
                    op: PorterDuff::Source,
                    blend: l.blend,
                    mask: Some(self.coverage(l)),
                    ..Ref::settings(0, 0)
                };
                composite(&b, &a, &o).unwrap()
            }
            _ => unreachable!(),
        }
    }
}

fn reference(doc: &Document) -> Raster {
    let lin = doc.linear_light().then(|| LinRef::new(&doc.profile().unwrap()));
    let fmt = if lin.is_some() { LIN } else { doc.format() };
    let r = Ref { w: doc.width(), h: doc.height(), fmt, out: doc.format(), mask_fmt: doc.mask_format(), lin };
    r.enc(r.stack(doc.layers(), r.blank()))
}

fn one_thread() -> RenderOptions {
    RenderOptions { threads: 1, ..Default::default() }
}

fn cut(r: &Raster, rect: Rect) -> Vec<u8> {
    r.crop(rect).unwrap().to_bytes()
}

// ------------------------------------------------------------------ tests

#[test]
fn pixel_layers_flatten_to_the_chain_of_composites() {
    for (seed, d) in [(1u64, Depth::U8), (2, Depth::U16), (3, Depth::U8)] {
        let mut rng = Lcg(seed);
        let (w, h) = (300u32, 270u32);
        let mut doc = Document::new(w, h, d).unwrap();
        let mut expect = Raster::new(w, h, fmt_of(d)).unwrap();
        for _ in 0..6 {
            let (lw, lh) = (1 + rng.below(w), 1 + rng.below(h));
            let (x, y) = (rng.below(w) as i32 - 20, rng.below(h) as i32 - 20);
            let mut l = Layer::pixels_at("p", picture(&mut rng, lw, lh, d), x, y);
            l.blend = mode(&mut rng);
            l.opacity = opacity(&mut rng);
            let mut o = Composite { x, y, blend: l.blend, opacity: l.opacity, ..Default::default() };
            if rng.below(2) == 0 {
                // a mask covering the layer (outside it the composite's coverage is 0 too)
                let m = grey(&mut rng, lw + 4, lh + 4, d);
                o.mask = Some(Mask { raster: m.clone(), offset: Some((x - 2, y - 2)), channel: MaskChannel::Grey });
                l.mask = Some(LayerMask::new(m, x - 2, y - 2));
            }
            expect = composite(
                &expect,
                match &l.content {
                    Content::Pixels { raster, .. } => raster,
                    _ => unreachable!(),
                },
                &o,
            )
            .unwrap();
            doc.push(l).unwrap();
        }
        let flat = doc.flatten(&one_thread()).unwrap();
        assert!(flat.to_bytes() == expect.to_bytes(), "seed {seed}");
        assert!(doc.flatten(&Default::default()).unwrap().to_bytes() == expect.to_bytes(), "seed {seed}, all threads");
    }
}

#[test]
fn every_kind_of_layer_draws_by_the_rules() {
    for seed in 0..24u64 {
        let d = if seed % 3 == 2 { Depth::U16 } else { Depth::U8 };
        let doc = random_doc(100 + seed, 70 + (seed as u32 % 5) * 7, 50, d, 5);
        let flat = doc.flatten(&one_thread()).unwrap();
        assert!(flat.to_bytes() == reference(&doc).to_bytes(), "seed {seed}");
    }
}

#[test]
fn a_rectangle_of_a_render_is_that_rectangle_of_the_whole() {
    for seed in 0..6u64 {
        let doc = random_doc(500 + seed, 530, 300, if seed.is_multiple_of(2) { Depth::U8 } else { Depth::U16 }, 6);
        let whole = doc.flatten(&one_thread()).unwrap();
        assert!(whole.to_bytes() == reference(&doc).to_bytes(), "seed {seed}");
        assert!(doc.flatten(&Default::default()).unwrap().to_bytes() == whole.to_bytes());
        let mut rng = Lcg(seed);
        for rect in [
            Rect { x: 250, y: 250, w: 20, h: 20 },
            Rect { x: 0, y: 0, w: 530, h: 1 },
            Rect { x: 256, y: 0, w: 274, h: 300 },
            Rect { x: 529, y: 299, w: 1, h: 1 },
        ]
        .into_iter()
        .chain((0..4).map(|_| {
            let (x, y) = (rng.below(500) as i32, rng.below(280) as i32);
            Rect { x, y, w: 1 + rng.below(530 - x as u32) as i32, h: 1 + rng.below(300 - y as u32) as i32 }
        })) {
            let part = doc.render(rect, &RenderOptions { threads: 2, ..Default::default() }).unwrap();
            assert_eq!((part.width(), part.height()), (rect.w as u32, rect.h as u32));
            assert!(part.to_bytes() == cut(&whole, rect), "seed {seed}, {rect:?}");
        }
    }
}

#[test]
fn an_opaque_normal_layer_gives_its_own_bytes() {
    let mut rng = Lcg(9);
    let mut doc = Document::new(40, 30, Depth::U16).unwrap();
    doc.push(Layer::pixels("under", picture(&mut rng, 40, 30, Depth::U16))).unwrap();
    let mut top = Raster::new(40, 30, PixelFormat::RGBA16).unwrap();
    for y in 0..30 {
        for x in 0..40 {
            top.set_pixel(x, y, [x as f32 / 39.0, y as f32 / 29.0, 0.25, 1.0]);
        }
    }
    doc.push(Layer::pixels("top", top.clone())).unwrap();
    assert_eq!(doc.flatten(&Default::default()).unwrap().to_bytes(), top.to_bytes());
}

#[test]
fn pixels_and_masks_are_converted_to_the_document_formats() {
    let mut doc = Document::new(2, 1, Depth::U8).unwrap();
    let rgb = Raster::from_bytes(2, 1, PixelFormat::RGB8, &[10, 20, 30, 40, 50, 60]).unwrap();
    let mut l = Layer::pixels("rgb", rgb);
    l.mask = Some(LayerMask::new(Raster::from_bytes(2, 1, PixelFormat::RGBA8, &[255; 8]).unwrap(), 0, 0));
    let id = doc.push(l).unwrap();
    let l = doc.layer(id).unwrap();
    match &l.content {
        Content::Pixels { raster, .. } => {
            assert_eq!(raster.format(), PixelFormat::RGBA8);
            assert_eq!(raster.to_bytes(), [10, 20, 30, 255, 40, 50, 60, 255]);
        }
        _ => unreachable!(),
    }
    assert_eq!(l.mask.as_ref().unwrap().raster.format(), PixelFormat::GREY8);
    doc.set_depth(Depth::U16).unwrap();
    assert_eq!(doc.format(), PixelFormat::RGBA16);
    assert_eq!(doc.layer(id).unwrap().mask.as_ref().unwrap().raster.format(), PixelFormat::GREY16);
    doc.set_depth(Depth::U8).unwrap();
    match &doc.layer(id).unwrap().content {
        Content::Pixels { raster, .. } => assert_eq!(raster.to_bytes(), [10, 20, 30, 255, 40, 50, 60, 255]),
        _ => unreachable!(),
    }
    assert!(doc.set_depth(Depth::F32).is_err());
}

#[test]
fn clipping_shows_layers_only_where_the_base_has_alpha() {
    let mut doc = Document::new(4, 1, Depth::U8).unwrap();
    let base = Raster::from_bytes(2, 1, PixelFormat::RGBA8, &[0, 0, 255, 255, 0, 0, 255, 255]).unwrap();
    let base = doc.push(Layer::pixels_at("base", base, 1, 0)).unwrap();
    let red = Raster::from_bytes(4, 1, PixelFormat::RGBA8, &[255, 0, 0, 255].repeat(4)).unwrap();
    let mut c = Layer::pixels("clipped", red);
    c.clip = true;
    let clipped = doc.push(c).unwrap();
    let px = doc.flatten(&Default::default()).unwrap().to_bytes();
    assert_eq!(px, [0, 0, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0]);
    // a hidden base hides what is clipped to it
    doc.edit(base, |l| l.visible = false).unwrap();
    assert_eq!(doc.flatten(&Default::default()).unwrap().to_bytes(), [0; 16]);
    // at the bottom of the stack a clipped layer is drawn as if not clipped
    doc.remove(base).unwrap();
    assert!(doc.layer(clipped).unwrap().clip);
    assert_eq!(doc.flatten(&Default::default()).unwrap().to_bytes(), [255, 0, 0, 255].repeat(4));
}

#[test]
fn an_adjustment_changes_what_is_below_it() {
    let mut doc = Document::new(2, 1, Depth::U8).unwrap();
    let px = Raster::from_bytes(2, 1, PixelFormat::RGBA8, &[10, 100, 200, 255, 0, 0, 0, 0]).unwrap();
    doc.push(Layer::pixels("px", px)).unwrap();
    let inv = doc.push(Layer::adjustment("invert", Step::Invert(Default::default()))).unwrap();
    assert_eq!(doc.flatten(&Default::default()).unwrap().to_bytes(), [245, 155, 55, 255, 255, 255, 255, 0]);
    // half opacity mixes the adjusted pixels with the ones below
    doc.edit(inv, |l| l.opacity = 0.5).unwrap();
    let half = doc.flatten(&Default::default()).unwrap().to_bytes();
    assert_eq!(&half[..4], [128, 128, 128, 255]);
    // a layer above it is not adjusted
    let top = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[1, 2, 3, 255]).unwrap();
    doc.push(Layer::pixels("top", top)).unwrap();
    assert_eq!(&doc.flatten(&Default::default()).unwrap().to_bytes()[..4], [1, 2, 3, 255]);
}

#[test]
fn layers_are_checked_when_added_and_changed() {
    let mut doc = Document::new(8, 8, Depth::U8).unwrap();
    let px = || Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
    let a = doc.push(Layer::pixels("a", px())).unwrap();
    let mut bad = Layer::pixels("bad", px());
    bad.opacity = 1.5;
    assert_eq!(doc.push(bad).unwrap_err().kind, ErrorKind::Invalid);
    let e = doc
        .push(Layer::adjustment(
            "blur",
            Step::Resize { size: Size::Exact(1, 1), only_shrink: false, options: Default::default() },
        ))
        .unwrap_err();
    assert!(e.message.contains("not resize"), "{}", e.message);
    let mut gamma = brightkiln::imaging::adjust::Gamma::default();
    gamma.base.dither = Dither::Ordered { size: 4, amount: None };
    assert!(doc.push(Layer::adjustment("g", Step::Gamma(gamma))).unwrap_err().message.contains("dither"));
    assert!(doc.insert(Some(a), 0, Layer::pixels("x", px())).unwrap_err().message.contains("not a group"));
    assert!(doc.insert(None, 5, Layer::pixels("x", px())).is_err());
    assert!(doc.insert(Some(LayerId::from_u64(99)), 0, Layer::group("x")).is_err());
    // a failed edit changes nothing
    let before = doc.clone();
    assert!(doc.edit(a, |l| l.opacity = f32::NAN).is_err());
    assert!(doc == before);
    assert!(doc
        .edit_pixels(a, Rect { x: 0, y: 0, w: 1, h: 1 }, |_| Err(brightkiln::imaging::ImagingError {
            kind: ErrorKind::Invalid,
            message: "no".into(),
            offset: None
        }))
        .is_err());
    assert!(doc == before);
    // groups: not into themselves, at most 64 deep
    let g = doc.push(Layer::group("g")).unwrap();
    let inner = doc.insert(Some(g), 0, Layer::group("inner")).unwrap();
    assert!(doc.move_layer(g, Some(inner), 0).is_err());
    assert!(doc.move_layer(g, Some(g), 0).is_err());
    let mut deep = Layer::group("deep");
    for _ in 0..63 {
        let mut up = Layer::group("up");
        up.content = Content::Group { children: vec![deep], pass_through: false };
        deep = up;
    }
    assert!(doc.push(deep.clone()).is_ok()); // 64 levels
    assert!(doc.insert(Some(g), 0, deep).unwrap_err().message.contains("64"));
    // the canvas
    assert!(Document::new(0, 5, Depth::U8).is_err());
    assert!(Document::new(5, 5, Depth::F32).is_err());
    assert_eq!(Document::new(1 << 20, 1 << 20, Depth::U8).unwrap_err().kind, ErrorKind::Limit);
    assert!(doc.render(Rect { x: 4, y: 4, w: 5, h: 1 }, &Default::default()).is_err());
    assert_eq!(doc.render(Rect { x: 8, y: 8, w: 0, h: 0 }, &Default::default()).unwrap().width(), 0);
}

#[test]
fn ids_are_unique_and_never_reused() {
    let mut doc = Document::new(4, 4, Depth::U8).unwrap();
    let a = doc.push(Layer::group("a")).unwrap();
    let b = doc.insert(Some(a), 0, Layer::group("b")).unwrap();
    let c = doc.duplicate(a).unwrap();
    let ids = doc.ids();
    assert_eq!(ids.len(), 4);
    assert_eq!(ids[0], a);
    assert_eq!(ids[1], b);
    assert_eq!(ids[2], c);
    let copy_child = ids[3];
    assert!(copy_child != b);
    doc.remove(c).unwrap();
    let d = doc.push(Layer::group("d")).unwrap();
    assert!(d.get() > copy_child.get());
    assert_eq!(doc.location(b), Some((Some(a), 0)));
    doc.move_layer(b, None, 0).unwrap();
    assert_eq!(doc.location(b), Some((None, 0)));
    assert_eq!(doc.location(c), None);
    assert!(doc.layer(LayerId::from_u64(0)).is_none());
}

#[test]
fn changes_are_recorded_by_canvas_tile() {
    let mut doc = Document::new(600, 300, Depth::U8).unwrap();
    let start = doc.stamp();
    assert_eq!(doc.changed_since(0).len(), 6);
    let small = Raster::new(10, 10, PixelFormat::RGBA8).unwrap();
    let a = doc.push(Layer::pixels_at("a", small.clone(), 250, 5)).unwrap();
    assert_eq!(doc.changed_since(start), [Rect { x: 0, y: 0, w: 256, h: 256 }, Rect { x: 256, y: 0, w: 256, h: 256 }]);
    let s = doc.stamp();
    doc.edit(a, |l| l.opacity = 0.5).unwrap();
    assert_eq!(doc.changed_since(s).len(), 2);
    let s = doc.stamp();
    doc.edit(a, |l| {
        if let Content::Pixels { x, y, .. } = &mut l.content {
            (*x, *y) = (590, 290);
        }
    })
    .unwrap();
    assert_eq!(doc.changed_since(s).len(), 3); // the old place (two tiles) and the new
    let s = doc.stamp();
    doc.edit_pixels(a, Rect { x: 0, y: 0, w: 1, h: 1 }, |r| {
        r.set_pixel(0, 0, [1.0; 4]);
        Ok(())
    })
    .unwrap();
    assert_eq!(doc.changed_since(s), [Rect { x: 512, y: 256, w: 88, h: 44 }]);
    // a layer clipped to `a`: removing `a` changes where it shows
    let mut c = Layer::pixels_at("c", small, 0, 0);
    c.clip = true;
    doc.push(c).unwrap();
    let s = doc.stamp();
    doc.remove(a).unwrap();
    assert_eq!(doc.changed_since(s).len(), 2);
    // an adjustment changes everything
    let s = doc.stamp();
    doc.push(Layer::adjustment("inv", Step::Invert(Default::default()))).unwrap();
    assert_eq!(doc.changed_since(s).len(), 6);
    let s = doc.stamp();
    doc.set_meta(Default::default());
    assert!(doc.changed_since(s).is_empty());
}

#[test]
fn the_renderer_redraws_only_changed_tiles() {
    let mut doc = random_doc(77, 700, 520, Depth::U8, 0);
    let mut rng = Lcg(3);
    let mut ids = Vec::new();
    for _ in 0..3 {
        let (x, y) = (rng.below(600) as i32, rng.below(400) as i32);
        ids.push(doc.push(Layer::pixels_at("p", picture(&mut rng, 90, 80, Depth::U8), x, y)).unwrap());
    }
    let mut view = Renderer::new();
    let all = doc.bounds();
    let o = RenderOptions { threads: 2, ..Default::default() };
    assert!(view.render(&doc, all, &o).unwrap().to_bytes() == doc.flatten(&o).unwrap().to_bytes());
    assert_eq!((view.tiles_drawn(), view.tiles_kept()), (9, 9));
    view.render(&doc, all, &o).unwrap();
    assert_eq!(view.tiles_drawn(), 9);
    // a part of the canvas
    let part = Rect { x: 100, y: 300, w: 200, h: 100 };
    assert!(view.render(&doc, part, &o).unwrap().to_bytes() == doc.render(part, &o).unwrap().to_bytes());
    assert_eq!(view.tiles_drawn(), 9);
    // a clone (an earlier state in a history) shares the renderer's tiles where they are the same
    let earlier = doc.clone();
    doc.edit_pixels(ids[0], Rect { x: 0, y: 0, w: 1, h: 1 }, |r| {
        r.set_pixel(0, 0, [1.0, 0.0, 0.0, 1.0]);
        Ok(())
    })
    .unwrap();
    let changed = doc.changed_since(earlier.stamp()).len() as u64;
    assert_eq!(changed, 1);
    assert!(view.render(&doc, all, &o).unwrap().to_bytes() == doc.flatten(&o).unwrap().to_bytes());
    assert_eq!(view.tiles_drawn(), 9 + changed);
    assert!(view.render(&earlier, all, &o).unwrap().to_bytes() == earlier.flatten(&o).unwrap().to_bytes());
    assert_eq!(view.tiles_drawn(), 9 + 2 * changed);
    // another size starts afresh
    let other = Document::new(10, 10, Depth::U8).unwrap();
    view.render(&other, other.bounds(), &o).unwrap();
    assert_eq!(view.tiles_kept(), 1);
    view.clear();
    assert_eq!(view.tiles_kept(), 0);
}

#[test]
fn drawing_can_be_cancelled() {
    let doc = random_doc(5, 600, 600, Depth::U8, 4);
    let stop = Arc::new(AtomicBool::new(true));
    let o = RenderOptions { threads: 2, cancel: Some(stop) };
    assert_eq!(doc.flatten(&o).unwrap_err().kind, ErrorKind::Cancelled);
    let mut view = Renderer::new();
    assert_eq!(view.render(&doc, doc.bounds(), &o).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(view.tiles_kept(), 0);
}

#[test]
fn a_pass_through_group_draws_as_if_not_grouped() {
    let mut rng = Lcg(42);
    let mut flat = Document::new(80, 60, Depth::U8).unwrap();
    let mut grouped = flat.clone();
    flat.push(Layer::pixels("under", picture(&mut rng, 80, 60, Depth::U8))).unwrap();
    grouped.push(flat.layers()[0].clone()).unwrap();
    let mut g = Layer::group("g");
    let mut kids = Vec::new();
    for _ in 0..3 {
        let mut l =
            Layer::pixels_at("p", picture(&mut rng, 40, 30, Depth::U8), rng.below(50) as i32, rng.below(40) as i32);
        l.blend = mode(&mut rng);
        kids.push(l.clone());
        flat.push(l).unwrap();
    }
    g.content = Content::Group { children: kids, pass_through: true };
    g.blend = BlendMode::Difference; // not used when passing through
    grouped.push(g).unwrap();
    assert_eq!(
        grouped.flatten(&Default::default()).unwrap().to_bytes(),
        flat.flatten(&Default::default()).unwrap().to_bytes()
    );
}

// ------------------------------------------------------------------ linear light (0.34)

fn linear_doc(seed: u64, w: u32, h: u32, d: Depth, layers: u32) -> Document {
    let mut doc = random_doc(seed, w, h, d, layers);
    let mut rng = icc_ref::Rng(seed * 7919 + 1);
    doc.assign_profile(Some(&lin_ref::random_profile(&mut rng))).unwrap();
    doc.set_linear_light(true);
    doc
}

#[test]
fn every_kind_of_layer_draws_by_the_rules_in_linear_light() {
    for seed in 0..30u64 {
        let d = if seed % 3 == 2 { Depth::U16 } else { Depth::U8 };
        let doc = linear_doc(300 + seed, 70 + (seed as u32 % 5) * 7, 50, d, 5);
        let want = reference(&doc).to_bytes();
        assert!(doc.flatten(&one_thread()).unwrap().to_bytes() == want, "seed {seed}");
        assert!(doc.flatten(&Default::default()).unwrap().to_bytes() == want, "seed {seed}, all threads");
    }
}

#[test]
fn a_rectangle_of_a_linear_render_is_that_rectangle_of_the_whole() {
    for seed in 0..4u64 {
        let d = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let doc = linear_doc(500 + seed, 600, 330, d, 6);
        let whole = doc.flatten(&RenderOptions { threads: 3, ..Default::default() }).unwrap();
        assert!(whole.to_bytes() == reference(&doc).to_bytes(), "seed {seed}");
        let mut rng = Lcg(seed);
        for _ in 0..4 {
            let (x, y) = (rng.below(590) as i32, rng.below(320) as i32);
            let r = Rect { x, y, w: 1 + rng.below(600 - x as u32) as i32, h: 1 + rng.below(330 - y as u32) as i32 };
            assert!(doc.render(r, &one_thread()).unwrap().to_bytes() == cut(&whole, r), "seed {seed} {r:?}");
        }
    }
}

#[test]
fn linear_light_is_opt_in_and_changes_no_layer() {
    for seed in 0..6u64 {
        let d = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let mut doc = random_doc(700 + seed, 90, 70, d, 5);
        assert!(!doc.linear_light());
        let before = doc.flatten(&one_thread()).unwrap().to_bytes();
        let layers = doc.layers().to_vec();
        let s = doc.stamp();
        doc.set_linear_light(true);
        assert_eq!(doc.changed_since(s), [doc.bounds()]);
        assert!(doc.layers() == &layers[..]);
        doc.set_linear_light(true); // no change, nothing marked
        let s = doc.stamp();
        doc.set_linear_light(true);
        assert!(doc.changed_since(s).is_empty());
        doc.set_linear_light(false);
        assert!(doc.flatten(&one_thread()).unwrap().to_bytes() == before, "seed {seed}");
        assert!(reference(&doc).to_bytes() == before);
    }
}

#[test]
fn an_opaque_layer_keeps_its_codes_in_linear_light() {
    // decoding then encoding gives every code back for the built-in profiles, at both depths
    for p in [Profile::srgb(), Profile::display_p3(), Profile::linear_srgb()] {
        for d in [Depth::U8, Depth::U16] {
            let n: u32 = if d == Depth::U8 { 256 } else { 65536 };
            let (w, h) = (256u32, n / 256);
            let codes: Vec<u32> = (0..n).flat_map(|k| [k, n - 1 - k, k, 255.min(n - 1)]).collect();
            let fmt = PixelFormat::new(Mode::Rgba, d);
            let bytes: Vec<u8> = if d == Depth::U8 {
                codes.iter().map(|&v| v as u8).collect()
            } else {
                codes
                    .iter()
                    .map(|&v| if v == 255 { 65535u16 } else { v as u16 })
                    .flat_map(|v| v.to_ne_bytes())
                    .collect()
            };
            let px = Raster::from_bytes(w, h, fmt, &bytes).unwrap();
            let mut doc = Document::new(w, h, d).unwrap();
            doc.push(Layer::pixels("p", px.clone())).unwrap();
            doc.assign_profile(Some(&p)).unwrap();
            doc.set_linear_light(true);
            assert!(doc.flatten(&one_thread()).unwrap().to_bytes() == px.to_bytes(), "{} {d:?}", p.name());
        }
    }
}

#[test]
fn half_white_over_black_is_half_the_light() {
    let mut doc = Document::new(1, 1, Depth::U16).unwrap();
    doc.push(Layer::pixels("black", Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 0, 255]).unwrap())).unwrap();
    let mut white = Layer::pixels("white", Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[255; 4]).unwrap());
    white.opacity = 0.5;
    doc.push(white).unwrap();
    doc.set_linear_light(true);
    let v = doc.flatten(&one_thread()).unwrap().get_pixel(0, 0).unwrap();
    let l = Curve_eval_srgb(v[0] as f64);
    assert!((l - 0.5).abs() < 1e-4, "{v:?} {l}");
    // a gamma 1.0 working profile: linear light changes nothing there
    doc.assign_profile(Some(&Profile::linear_srgb())).unwrap();
    let lin = doc.flatten(&one_thread()).unwrap().to_bytes();
    doc.set_linear_light(false);
    assert!(doc.flatten(&one_thread()).unwrap().to_bytes() == lin);
}

#[allow(non_snake_case)]
fn Curve_eval_srgb(v: f64) -> f64 {
    brightkiln::imaging::color::Curve::srgb().eval(v)
}

#[test]
fn assigning_in_linear_light_marks_every_tile() {
    let mut doc = random_doc(17, 600, 300, Depth::U8, 3);
    let s = doc.stamp();
    doc.assign_profile(Some(&Profile::display_p3())).unwrap();
    assert!(doc.changed_since(s).is_empty(), "stored: nothing drawn changes");
    doc.set_linear_light(true);
    // the same curves (sRGB's and Display P3's are equal): nothing marked
    let s = doc.stamp();
    doc.assign_profile(Some(&Profile::srgb())).unwrap();
    assert!(doc.changed_since(s).is_empty());
    let s = doc.stamp();
    doc.assign_profile(Some(&Profile::linear_srgb())).unwrap();
    assert_eq!(doc.changed_since(s).len(), 6);
    let s = doc.stamp();
    let mut m = doc.meta().clone();
    m.icc = None;
    doc.set_meta(m);
    assert_eq!(doc.changed_since(s).len(), 6);
    assert!(doc.flatten(&one_thread()).unwrap().to_bytes() == reference(&doc).to_bytes());
}

#[test]
fn a_cached_renderer_follows_linear_light_and_the_curves() {
    use brightkiln::imaging::doc::RenderCache;
    let mut rng = Lcg(91);
    let mut doc = Document::new(300, 280, Depth::U8).unwrap();
    // groups of several layers, so their tiles are cached
    for _ in 0..2 {
        let mut kids = Vec::new();
        for _ in 0..3 {
            let mut l = Layer::pixels_at("p", picture(&mut rng, 200, 150, Depth::U8), rng.below(100) as i32, 30);
            l.opacity = opacity(&mut rng);
            l.blend = mode(&mut rng);
            kids.push(l);
        }
        let mut g = Layer::group("g");
        g.content = Content::Group { children: kids, pass_through: false };
        doc.push(g).unwrap();
    }
    let cache = RenderCache::default();
    let mut view = Renderer::with_cache(cache.clone());
    let all = doc.bounds();
    let o = one_thread();
    let mut states = Vec::new();
    let check = |view: &mut Renderer, doc: &Document| {
        let got = view.render(doc, all, &o).unwrap().to_bytes();
        assert!(got == doc.flatten(&o).unwrap().to_bytes());
        assert!(got == reference(doc).to_bytes());
    };
    check(&mut view, &doc);
    states.push(doc.clone());
    doc.set_linear_light(true);
    check(&mut view, &doc);
    states.push(doc.clone());
    doc.assign_profile(Some(&Profile::linear_srgb())).unwrap();
    check(&mut view, &doc);
    states.push(doc.clone());
    let p = Profile::rgb(&Primaries::SRGB, brightkiln::imaging::color::Curve::Gamma(1.8), "g18").unwrap();
    doc.assign_profile(Some(&p)).unwrap();
    check(&mut view, &doc);
    // every earlier state again, through the same cache (group tiles of other curves are never taken)
    for s in &states {
        check(&mut view, s);
    }
    assert!(cache.stats().groups > 0);
}

#[test]
fn text_layers_draw_in_linear_light() {
    use brightkiln::imaging::doc::TextLayer;
    let mut doc = Document::new(120, 50, Depth::U8).unwrap();
    let mut rng = Lcg(5);
    doc.push(Layer::pixels("under", picture(&mut rng, 120, 50, Depth::U8))).unwrap();
    let mut t = TextLayer::new("Light");
    t.set_size(30.0);
    t.set_color([0.9, 0.2, 0.1, 1.0]);
    let id = doc.push(Layer::text("t", t)).unwrap();
    doc.set_linear_light(true);
    let (drawn, x, y) = match &doc.layer(id).unwrap().content {
        Content::Text(t) => {
            let (r, x, y) = t.drawn().unwrap();
            (r.clone(), x, y)
        }
        _ => unreachable!(),
    };
    let l = LinRef::new(&Profile::srgb());
    let under = match &doc.layers()[0].content {
        Content::Pixels { raster, .. } => raster.clone(),
        _ => unreachable!(),
    };
    let blank = Raster::new(120, 50, LIN).unwrap();
    let b = composite(&blank, &l.decode(&under), &Ref::settings(0, 0)).unwrap();
    let r = composite(&b, &l.decode(&drawn), &Composite { x, y, ..Ref::settings(x, y) }).unwrap();
    let got = doc.flatten(&one_thread()).unwrap().to_bytes();
    let want = l.encode(&r, Depth::U8).to_bytes();
    let bad = got.iter().zip(&want).position(|(a, b)| a != b);
    assert!(
        bad.is_none(),
        "{bad:?} {x} {y} {:?} {:?}",
        &got[bad.unwrap() / 4 * 4..][..4],
        &want[bad.unwrap() / 4 * 4..][..4]
    );
}

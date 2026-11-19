//! Pipelines (`imaging::batch`): every step against its operation called by hand, the size / region / anchor
//! helpers, animations, `auto_orient` and `probe`.

use brightkiln::imaging::adjust::{self, AdjustOptions, AutoLevels, Equalize, EqualizeBy};
use brightkiln::imaging::batch::{
    Anchor, ApplyOptions, CustomStep, MetaEdit, MetaParts, Overlay, OverlayScale, Pipeline, Region, Size, Step,
};
use brightkiln::imaging::composite::{self, BlendMode, Composite};
use brightkiln::imaging::filter::{self, Light};
use brightkiln::imaging::resample::{self, Sampler, Transform};
use brightkiln::imaging::{
    self, auto_orient, quantize, AnimFrame, AnimatedRaster, ComposeOptions, ConvertOptions, Delay, Density,
    DensityUnit, Depth, Edge, EncodeOptions, ErrorKind, Format, ImageMeta, Mode, OpenOptions, Orientation, PixelFormat,
    QuantizeOptions, Raster, TextEntry,
};
use brightkiln::Rect;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// A deterministic image: gradients, a hard square, noise, and (for alpha formats) varied alpha.
fn image(w: u32, h: u32, fmt: PixelFormat) -> Raster {
    let mut img = Raster::new(w, h, fmt).unwrap();
    for y in 0..h {
        for x in 0..w {
            let n = ((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 24) as f32 / 255.0;
            let sq = if (w / 4..w / 2).contains(&x) && (h / 4..3 * h / 4).contains(&y) { 1.0 } else { 0.0 };
            let a = ((x + 2 * y) % 7) as f32 / 6.0;
            img.set_pixel(x, y, [x as f32 / w as f32, 0.6 * sq + 0.3 * n, y as f32 / h as f32 * (1.0 - sq), a]);
        }
    }
    img
}

fn meta() -> ImageMeta {
    let mut m = ImageMeta {
        exif: Some(b"II*\0\x08\0\0\0\0\0\0\0\0\0".to_vec()),
        density: Some(Density { x: 72, y: 72, unit: DensityUnit::Inch }),
        gamma: Some(45_455),
        ..ImageMeta::default()
    };
    m.text.push(TextEntry::new("Title", "kiln"));
    m.text.push(TextEntry::new("Author", "me"));
    m.text.push(TextEntry::new("Title", "again"));
    m
}

fn run(p: &Pipeline, r: &Raster) -> Raster {
    p.apply(r, &meta(), &ApplyOptions::default()).unwrap().raster
}

fn one(step: Step, r: &Raster) -> Raster {
    run(&Pipeline::new().then(step), r)
}

/// Every pixel step against its operation by hand, on 8-bit RGBA and 16-bit RGB images.
#[test]
fn steps_equal_hand_calls() {
    for fmt in [PixelFormat::RGBA8, PixelFormat::new(Mode::Rgb, Depth::U16)] {
        let img = image(61, 37, fmt);
        let fo = filter::FilterOptions::default();
        let ao = AdjustOptions::default();
        let tr = Transform { sampler: Sampler::Bilinear, ..Transform::default() };
        let rs = resample::Resize { sampler: Sampler::CatmullRom, ..Default::default() };
        let gb = filter::GaussianBlur { sigma_x: 1.5, sigma_y: 0.7, ..Default::default() };
        let sh = filter::Sharpen { amount: 0.8, ..Default::default() };
        let um = filter::UnsharpMask::default();
        let bb = filter::BoxBlur::default();
        let md = filter::Median { radius: 1, ..Default::default() };
        let mo = filter::Morphology::default();
        let an = filter::AddNoise { seed: 7, ..Default::default() };
        let ed = filter::EdgeDetect::default();
        let kernel = filter::Kernel::separable(vec![1.0, 2.0, 1.0], vec![1.0, 2.0, 1.0]).unwrap().normalized().unwrap();
        let cv = filter::Convolve { kernel, ..Default::default() };
        let bc = adjust::BrightnessContrast { brightness: 0.1, contrast: 0.2, ..Default::default() };
        let ex = adjust::Exposure { stops: 0.5, ..Default::default() };
        let ga = adjust::Gamma { gamma: 1.4, ..Default::default() };
        let po = adjust::Posterize { levels: 5, ..Default::default() };
        let th = adjust::Threshold { level: 0.4, ..Default::default() };
        let hs = adjust::Hsl { hue: 30.0, saturation: 0.2, lightness: -0.1, ..Default::default() };
        let vi = adjust::Vibrance { amount: 0.3, ..Default::default() };
        let gr = adjust::Greyscale::default();
        let al = AutoLevels { clip: 0.01, ..Default::default() };
        let eq = Equalize { by: EqualizeBy::Luma, ..Default::default() };
        let co = ConvertOptions::default();
        let q = QuantizeOptions { colors: 16, ..Default::default() };
        let cases: Vec<(Step, Raster)> = vec![
            (Step::Orient(Orientation::Rotate90), img.orient(Orientation::Rotate90).unwrap()),
            (Step::Orient(Orientation::MirrorHorizontal), img.flip_horizontal().unwrap()),
            (Step::Rotate { degrees: 17.0, transform: tr.clone() }, resample::rotate(&img, 17.0, &tr).unwrap()),
            (
                Step::Crop(Region::Rect(Rect { x: 3, y: 4, w: 20, h: 10 })),
                img.crop(Rect { x: 3, y: 4, w: 20, h: 10 }).unwrap(),
            ),
            (
                Step::Pad { left: 1, top: 2, right: 3, bottom: 4, edge: Edge::Reflect },
                img.pad(1, 2, 3, 4, Edge::Reflect).unwrap(),
            ),
            (
                Step::Resize { size: Size::Width(30), only_shrink: false, options: rs.clone() },
                resample::resize(&img, 30, 18, &rs).unwrap(),
            ),
            (Step::GaussianBlur(gb.clone()), filter::gaussian_blur(&img, &gb).unwrap()),
            (Step::BoxBlur(bb.clone()), filter::box_blur(&img, &bb).unwrap()),
            (Step::Sharpen(sh.clone()), filter::sharpen(&img, &sh).unwrap()),
            (Step::UnsharpMask(um.clone()), filter::unsharp_mask(&img, &um).unwrap()),
            (Step::Convolve(cv.clone()), filter::convolve(&img, &cv).unwrap()),
            (Step::Median(md.clone()), filter::median(&img, &md).unwrap()),
            (Step::Morphology(mo.clone()), filter::morphology(&img, &mo).unwrap()),
            (Step::AddNoise(an.clone()), filter::add_noise(&img, &an).unwrap()),
            (Step::DetectEdges(ed.clone()), filter::detect_edges(&img, &ed).unwrap().magnitude),
            (Step::BrightnessContrast(bc.clone()), adjust::brightness_contrast(&img, &bc).unwrap()),
            (Step::Exposure(ex.clone()), adjust::exposure(&img, &ex).unwrap()),
            (Step::Gamma(ga.clone()), adjust::gamma(&img, &ga).unwrap()),
            (Step::Invert(ao.clone()), adjust::invert(&img, &ao).unwrap()),
            (Step::Posterize(po.clone()), adjust::posterize(&img, &po).unwrap()),
            (Step::Threshold(th.clone()), adjust::threshold(&img, &th).unwrap()),
            (Step::Hsl(hs.clone()), adjust::hsl(&img, &hs).unwrap()),
            (Step::Vibrance(vi.clone()), adjust::vibrance(&img, &vi).unwrap()),
            (Step::Greyscale(gr.clone()), adjust::greyscale(&img, &gr).unwrap()),
            (Step::AutoLevels(al.clone()), adjust::auto_levels(&img, &al).unwrap()),
            (Step::AutoContrast(al.clone()), adjust::auto_contrast(&img, &al).unwrap()),
            (Step::Equalize(eq.clone()), adjust::equalize(&img, &eq).unwrap()),
            (Step::Equalize(Equalize::default()), adjust::equalize(&img, &Equalize::default()).unwrap()),
            (Step::SetAlpha { value: 0.5, base: ao.clone() }, adjust::set_alpha(&img, 0.5, &ao).unwrap()),
            (Step::MultiplyAlpha { factor: 0.5, base: ao.clone() }, adjust::multiply_alpha(&img, 0.5, &ao).unwrap()),
            (
                Step::Convert { format: PixelFormat::GREY8, options: co.clone() },
                img.convert(PixelFormat::GREY8, &co).unwrap(),
            ),
            (Step::Quantize(q.clone()), img.to_indexed(&q).unwrap()),
        ];
        let _ = fo;
        for (step, want) in cases {
            let name = step.name().to_string();
            let got = one(step.clone(), &img);
            assert_eq!(got, want, "{name} on {fmt:?}");
            // the thread count never changes a result
            let o = ApplyOptions { threads: 3, ..ApplyOptions::default() };
            let p = Pipeline::new().then(step);
            assert_eq!(p.apply(&img, &meta(), &o).unwrap().raster, want, "{name} on 3 threads");
            let o = ApplyOptions { threads: 1, ..ApplyOptions::default() };
            assert_eq!(p.apply(&img, &meta(), &o).unwrap().raster, want, "{name} on 1 thread");
        }
    }
}

/// Levels, curves and the colour steps that need settings built in code.
#[test]
fn more_adjustments_equal_hand_calls() {
    let img = image(40, 30, PixelFormat::RGBA8);
    let lv = adjust::auto_levels_settings(&img, &AutoLevels::default()).unwrap();
    assert_eq!(one(Step::Levels(lv.clone()), &img), adjust::levels(&img, &lv).unwrap());
    let cb = adjust::ColorBalance::default();
    assert_eq!(one(Step::ColorBalance(cb.clone()), &img), adjust::color_balance(&img, &cb).unwrap());
    let wb = adjust::WhiteBalance::default();
    assert_eq!(one(Step::WhiteBalance(wb.clone()), &img), adjust::white_balance(&img, &wb).unwrap());
    let cm = adjust::ChannelMixer::default();
    assert_eq!(one(Step::ChannelMixer(cm.clone()), &img), adjust::channel_mixer(&img, &cm).unwrap());
    let cu = adjust::Curves::default();
    assert_eq!(one(Step::Curves(cu.clone()), &img), adjust::curves(&img, &cu).unwrap());
}

/// A pipeline of several steps equals the chain of calls, metadata included.
#[test]
fn chain_equals_hand_chain() {
    let img = image(90, 60, PixelFormat::RGB8);
    let m = ImageMeta { orientation: Orientation::Rotate270, ..meta() };
    let sh = filter::Sharpen { amount: 0.6, ..Default::default() };
    let p = Pipeline::new()
        .then(Step::AutoOrient)
        .then(Step::Resize { size: Size::LongEdge(40), only_shrink: true, options: Default::default() })
        .then(Step::Sharpen(sh.clone()))
        .then(Step::Meta(MetaEdit::Strip(MetaParts { exif: true, ..MetaParts::default() })));
    let got = p.apply(&img, &m, &ApplyOptions::default()).unwrap();
    let (r, mut hm) = auto_orient(&img, &m).unwrap();
    let (w, h) = Size::LongEdge(40).resolve(r.width(), r.height()).unwrap();
    assert_eq!((w, h), (27, 40));
    let r = resample::resize(&r, w, h, &Default::default()).unwrap();
    let r = filter::sharpen(&r, &sh).unwrap();
    hm.exif = None;
    assert_eq!(got.raster, r);
    assert_eq!(got.meta, hm);
    assert_eq!(got.meta.orientation, Orientation::Normal);
    // an empty pipeline gives its input back
    let same = Pipeline::new().apply(&img, &m, &ApplyOptions::default()).unwrap();
    assert_eq!((same.raster, same.meta), (img, m));
}

#[test]
fn resize_only_shrink() {
    let img = image(20, 10, PixelFormat::RGB8);
    let grow = Step::Resize { size: Size::Fit(40, 40), only_shrink: true, options: Default::default() };
    assert_eq!(one(grow, &img), img);
    // wider but not taller is still growing
    let wide = Step::Resize { size: Size::Exact(30, 5), only_shrink: true, options: Default::default() };
    assert_eq!(one(wide, &img), img);
    let shrink = Step::Resize { size: Size::Fit(10, 10), only_shrink: true, options: Default::default() };
    assert_eq!(one(shrink, &img), resample::resize(&img, 10, 5, &Default::default()).unwrap());
    let grow = Step::Resize { size: Size::Scale(2.0), only_shrink: false, options: Default::default() };
    assert_eq!(one(grow, &img).width(), 40);
}

#[test]
fn sizes() {
    let cases = [
        (Size::Exact(5, 7), (100, 50), (5, 7)),
        (Size::Width(10), (100, 50), (10, 5)),
        (Size::Width(3), (100, 50), (3, 2)), // 1.5 rounds up
        (Size::Height(1), (1000, 3), (333, 1)),
        (Size::Width(1), (3, 1000), (1, 333)),
        (Size::Width(1), (1000, 1), (1, 1)), // at least 1
        (Size::Fit(100, 100), (100, 100), (100, 100)),
        (Size::Fit(100, 100), (50, 200), (25, 100)),
        (Size::Fill(100, 100), (50, 200), (100, 400)),
        (Size::Fit(64, 48), (640, 480), (64, 48)), // same aspect: both exact
        (Size::Fill(64, 48), (640, 480), (64, 48)),
        (Size::LongEdge(10), (7, 7), (10, 10)),
        (Size::ShortEdge(10), (40, 20), (20, 10)),
        (Size::ShortEdge(10), (20, 40), (10, 20)),
        (Size::Scale(1.0), (7, 9), (7, 9)),
        (Size::Scale(0.001), (7, 9), (1, 1)),
    ];
    for (s, (w, h), want) in cases {
        assert_eq!(s.resolve(w, h).unwrap(), want, "{s:?} of {w} x {h}");
    }
    for s in [Size::Exact(0, 1), Size::Width(0), Size::Fit(0, 5), Size::Scale(f64::NAN), Size::Scale(0.0)] {
        assert_eq!(s.resolve(10, 10).unwrap_err().kind, ErrorKind::Invalid, "{s:?}");
    }
    assert!(Size::Width(5).resolve(0, 10).is_err());
    assert_eq!(Size::Width(u32::MAX).resolve(1, u32::MAX).unwrap_err().kind, ErrorKind::Limit);
    assert_eq!(Size::Scale(1e30).resolve(10, 10).unwrap_err().kind, ErrorKind::Limit);
}

#[test]
fn regions_and_anchors() {
    let r = |x, y, w, h| Rect { x, y, w, h };
    assert_eq!(Region::Rect(r(0, 0, 300, 200)).resolve(300, 200).unwrap(), r(0, 0, 300, 200));
    assert_eq!(Region::Rect(r(-5, -5, 1000, 1000)).resolve(30, 20).unwrap(), r(0, 0, 30, 20));
    assert_eq!(Region::Rect(r(i32::MAX, 0, i32::MAX, 5)).resolve(30, 20).unwrap_err().kind, ErrorKind::Invalid);
    assert!(Region::Rect(r(0, 0, 0, 5)).resolve(30, 20).is_err());
    assert!(Region::Rect(r(30, 0, 5, 5)).resolve(30, 20).is_err());
    assert_eq!(Region::Fraction([0.0, 0.0, 1.0, 1.0]).resolve(33, 7).unwrap(), r(0, 0, 33, 7));
    assert_eq!(Region::Fraction([-1.0, -1.0, 9.0, 9.0]).resolve(33, 7).unwrap(), r(0, 0, 33, 7));
    assert_eq!(Region::Fraction([0.5, 0.5, 0.5, 0.5]).resolve(3, 3).unwrap(), r(2, 2, 1, 1));
    assert!(Region::Fraction([0.5, 0.5, 0.0, 0.5]).resolve(30, 30).is_err());
    assert!(Region::Fraction([f64::INFINITY, 0.0, 1.0, 1.0]).resolve(30, 30).is_err());
    assert!(Region::Fraction([1e300, 0.0, 1e300, 1.0]).resolve(30, 30).is_err());
    let asp = |w, h, a| Region::Aspect { w, h, anchor: a };
    assert_eq!(asp(16, 9, Anchor::Centre).resolve(1600, 1600).unwrap(), r(0, 350, 1600, 900));
    assert_eq!(asp(1, 1, Anchor::TopLeft).resolve(30, 20).unwrap(), r(0, 0, 20, 20));
    assert_eq!(asp(1, 1, Anchor::Right).resolve(30, 20).unwrap(), r(10, 0, 20, 20));
    assert_eq!(asp(1, 1000, Anchor::Bottom).resolve(30, 20).unwrap(), r(14, 0, 1, 20));
    assert!(asp(0, 1, Anchor::Centre).resolve(30, 20).is_err());
    let all = [
        (Anchor::TopLeft, (0, 0)),
        (Anchor::Top, (3, 0)),
        (Anchor::TopRight, (6, 0)),
        (Anchor::Left, (0, 3)),
        (Anchor::Centre, (3, 3)),
        (Anchor::Right, (6, 3)),
        (Anchor::BottomLeft, (0, 7)),
        (Anchor::Bottom, (3, 7)),
        (Anchor::BottomRight, (6, 7)),
    ];
    for (a, want) in all {
        assert_eq!(a.place((10, 10), (4, 3)), want, "{a:?}");
    }
    assert_eq!(Anchor::Centre.place((5, 5), (8, 8)), (-2, -2));
    assert_eq!(Anchor::BottomRight.place((0, 0), (u32::MAX, u32::MAX)), (i32::MIN, i32::MIN));
    // crop through the step
    let img = image(30, 20, PixelFormat::RGB8);
    let got = one(Step::Crop(asp(1, 1, Anchor::Right)), &img);
    assert_eq!(got, img.crop(r(10, 0, 20, 20)).unwrap());
}

/// PadTo is pad by the uncovered sides, then crop, for every anchor, growing and shrinking.
#[test]
fn pad_to_equals_pad_then_crop() {
    let img = image(9, 6, PixelFormat::RGBA8);
    let anchors = [Anchor::TopLeft, Anchor::Centre, Anchor::BottomRight, Anchor::Top, Anchor::Left];
    for a in anchors {
        for (w, h) in [(15, 10), (5, 4), (12, 3), (9, 6), (1, 1)] {
            for edge in [Edge::Transparent, Edge::Clamp, Edge::Constant([1.0, 0.0, 0.0, 1.0])] {
                let got = one(Step::PadTo { width: w, height: h, anchor: a, edge }, &img);
                let (x, y) = a.place((w, h), (9, 6));
                let (l, t) = (x.max(0) as u32, y.max(0) as u32);
                let r = (w as i64 - (x as i64 + 9)).max(0) as u32;
                let b = (h as i64 - (y as i64 + 6)).max(0) as u32;
                let padded = img.pad(l, t, r, b, edge).unwrap();
                let cx = (-x).max(0);
                let cy = (-y).max(0);
                let want = padded.crop(Rect { x: cx, y: cy, w: w as i32, h: h as i32 }).unwrap();
                assert_eq!(got, want, "{a:?} {w} x {h} {edge:?}");
            }
        }
    }
    let e = Pipeline::new().then(Step::PadTo { width: 0, height: 3, anchor: Anchor::Centre, edge: Edge::Clamp });
    assert!(e.apply(&img, &meta(), &ApplyOptions::default()).is_err());
    // an indexed image padded with a colour comes back as RGB(A), as pad does
    let ix = img.to_indexed(&QuantizeOptions::default()).unwrap();
    let got = one(Step::PadTo { width: 12, height: 8, anchor: Anchor::Centre, edge: Edge::Transparent }, &ix);
    assert_eq!(got, ix.pad(1, 1, 2, 1, Edge::Transparent).unwrap());
}

#[test]
fn overlay_equals_composite_by_hand() {
    let img = image(50, 40, PixelFormat::RGB8);
    let logo = image(12, 6, PixelFormat::RGBA8);
    let anchors = [Anchor::TopLeft, Anchor::Top, Anchor::Centre, Anchor::BottomRight, Anchor::Left];
    for a in anchors {
        for scale in [OverlayScale::None, OverlayScale::Width(0.5), OverlayScale::Fixed(7, 9)] {
            let c = Composite { x: 2, y: -1, opacity: 0.7, blend: BlendMode::Multiply, ..Composite::default() };
            let ov = Overlay { image: logo.clone(), anchor: a, margin: (3, 4), scale, composite: c.clone() };
            let got = one(Step::Overlay(Box::new(ov.clone())), &img);
            let sized = match scale {
                OverlayScale::None => logo.clone(),
                OverlayScale::Width(_) => resample::resize(&logo, 25, 13, &Default::default()).unwrap(),
                OverlayScale::Fixed(w, h) => resample::resize(&logo, w, h, &Default::default()).unwrap(),
            };
            let (ax, ay) = a.place((50, 40), (sized.width(), sized.height()));
            let (hp, vp) = match a {
                Anchor::TopLeft => (3, 4),
                Anchor::Top => (0, 4),
                Anchor::Centre => (0, 0),
                Anchor::BottomRight => (-3, -4),
                _ => (3, 0),
            };
            let (placed, x, y) = ov.place(50, 40, &Default::default()).unwrap();
            assert_eq!((placed.clone(), x, y), (sized.clone(), ax + hp + 2, ay + vp - 1), "{a:?} {scale:?}");
            let want = composite::composite(&img, &sized, &Composite { x, y, ..c }).unwrap();
            assert_eq!(got, want, "{a:?} {scale:?}");
        }
    }
    let bad = Overlay { scale: OverlayScale::Width(-1.0), ..Overlay::new(logo, Anchor::Centre) };
    let e = Pipeline::new().then(Step::Overlay(Box::new(bad))).apply(&img, &meta(), &ApplyOptions::default());
    assert_eq!(e.unwrap_err().message, "step 0 (overlay): an overlay's width fraction is finite and above 0");
}

#[test]
fn meta_edits() {
    let img = image(4, 4, PixelFormat::RGB8);
    let m = |e: MetaEdit| {
        let a = Pipeline::new().then(Step::Meta(e)).apply(&img, &meta(), &ApplyOptions::default()).unwrap();
        assert_eq!(a.raster, img);
        a.meta
    };
    let base = meta();
    let set = m(MetaEdit::SetText { key: "Title".into(), value: "new".into() });
    let keys: Vec<(&str, &str)> = set.text.iter().map(|t| (t.key.as_str(), t.value.as_str())).collect();
    assert_eq!(keys, [("Title", "new"), ("Author", "me")]);
    let add = m(MetaEdit::SetText { key: "Software".into(), value: "bk".into() });
    assert_eq!(add.text.len(), 4);
    assert_eq!(add.text[3].key, "Software");
    let rm = m(MetaEdit::RemoveText("Title".into()));
    assert_eq!(rm.text.len(), 1);
    let all = m(MetaEdit::StripAll);
    assert_eq!(all, ImageMeta::default());
    let oriented = ImageMeta { orientation: Orientation::Rotate90, ..base.clone() };
    let a = Pipeline::new().then(Step::Meta(MetaEdit::StripAll));
    assert_eq!(a.apply(&img, &oriented, &ApplyOptions::default()).unwrap().meta.orientation, Orientation::Rotate90);
    let keep = m(MetaEdit::KeepOnly(MetaParts { density: true, ..MetaParts::default() }));
    assert_eq!(keep, ImageMeta { density: base.density, ..ImageMeta::default() });
    let strip = m(MetaEdit::Strip(MetaParts { text: true, colour: true, ..MetaParts::default() }));
    assert_eq!(strip, ImageMeta { text: Vec::new(), gamma: None, ..base.clone() });
    let d = Density { x: 300, y: 300, unit: DensityUnit::Inch };
    assert_eq!(m(MetaEdit::SetDensity(d)).density, Some(d));
    assert_eq!(MetaParts::all().complement(), MetaParts::default());
}

#[test]
fn errors_name_steps_and_cancel_stops() {
    let img = image(10, 10, PixelFormat::RGB8);
    let p = Pipeline::new()
        .then(Step::Orient(Orientation::Rotate180))
        .then(Step::Posterize(adjust::Posterize { levels: 1, ..Default::default() }));
    let e = p.apply(&img, &meta(), &ApplyOptions::default()).unwrap_err();
    assert_eq!(e.message, "step 1 (posterize): posterize levels are 2..=65536");
    assert_eq!(e.kind, ErrorKind::Invalid);
    let custom = CustomStep::new("broken", |_, _| Err(imaging::ImagingError::new(ErrorKind::Invalid, "no")));
    let e = Pipeline::new().then(Step::Custom(custom)).apply(&img, &meta(), &ApplyOptions::default());
    assert_eq!(e.unwrap_err().message, "step 0 (broken): no");
    let stop = Arc::new(AtomicBool::new(true));
    let o = ApplyOptions { cancel: Some(stop), ..ApplyOptions::default() };
    let e = Pipeline::new().then(Step::Invert(Default::default())).apply(&img, &meta(), &o).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Cancelled, "cancelled"));
}

// ----- animations -----

fn animation(fmt: PixelFormat) -> AnimatedRaster {
    let mut anim = AnimatedRaster::new(32, 24);
    anim.plays = 3;
    anim.background = Some([1, 2, 3, 4]);
    anim.meta = meta();
    for i in 0..4u32 {
        let mut f = image(14 + 3 * i, 10 + i, fmt);
        if i == 2 {
            f.fill([0.9, 0.1, 0.2, 0.5]);
        }
        let mut fr = AnimFrame::new(f, Delay::from_ms(40 + 10 * i));
        fr.x = 2 * i;
        fr.y = i;
        fr.blend = if i.is_multiple_of(2) { imaging::Blend::Over } else { imaging::Blend::Source };
        fr.dispose = if i == 1 { imaging::Dispose::Background } else { imaging::Dispose::None };
        anim.frames.push(fr);
    }
    anim
}

fn canvases(a: &AnimatedRaster, fmt: PixelFormat) -> Vec<Raster> {
    let co = ComposeOptions { format: fmt, ..ComposeOptions::default() };
    a.canvases(&co).unwrap().map(|c| c.unwrap()).collect()
}

fn rebuild(a: &AnimatedRaster, pics: Vec<Raster>, meta: ImageMeta) -> AnimatedRaster {
    let delays = a.frames.iter().map(|f| f.delay);
    let mut out = AnimatedRaster::from_canvases(pics.into_iter().zip(delays), true).unwrap();
    (out.plays, out.background, out.meta) = (a.plays, a.background, meta);
    out
}

/// Every steps-by-frame pipeline equals the steps on each composed canvas by hand, rebuilt.
#[test]
fn animation_equals_canvases_by_hand() {
    let anim = animation(PixelFormat::RGBA8);
    let sh = filter::Sharpen { amount: 0.5, ..Default::default() };
    let rs = resample::Resize::default();
    let p = Pipeline::new()
        .then(Step::Resize { size: Size::Width(20), only_shrink: false, options: rs.clone() })
        .then(Step::Sharpen(sh.clone()))
        .then(Step::Meta(MetaEdit::RemoveText("Author".into())));
    let got = p.apply_animated(&anim, &ApplyOptions::default()).unwrap();
    let pics: Vec<Raster> = canvases(&anim, PixelFormat::RGBA8)
        .iter()
        .map(|c| filter::sharpen(&resample::resize(c, 20, 15, &rs).unwrap(), &sh).unwrap())
        .collect();
    let mut m = meta();
    m.text.retain(|t| t.key != "Author");
    let want = rebuild(&anim, pics.clone(), m);
    assert_eq!(got, want);
    assert_eq!((got.width, got.height, got.plays, got.background), (20, 15, 3, Some([1, 2, 3, 4])));
    let delays: Vec<Delay> = got.frames.iter().map(|f| f.delay).collect();
    assert_eq!(delays, anim.frames.iter().map(|f| f.delay).collect::<Vec<_>>());
    // the composed result is each processed canvas
    let back = canvases(&got, PixelFormat::RGBA8);
    assert_eq!(back, pics);
    // threads never change it
    let o = ApplyOptions { threads: 1, ..ApplyOptions::default() };
    assert_eq!(p.apply_animated(&anim, &o).unwrap(), got);
}

/// The automatic tools measure over every canvas together; quantizing makes one palette.
#[test]
fn animation_joint_steps() {
    let anim = animation(PixelFormat::RGBA8);
    let cs = canvases(&anim, PixelFormat::RGBA8);
    // a tall image of every canvas, one under another
    let (w, h) = (cs[0].width(), cs[0].height());
    let mut tall = Raster::new(w, h * cs.len() as u32, PixelFormat::RGBA8).unwrap();
    for (i, c) in cs.iter().enumerate() {
        let r = Rect { x: 0, y: (h * i as u32) as i32, w: w as i32, h: h as i32 };
        tall.write_rect(r, PixelFormat::RGBA8, &c.to_bytes(), w as usize * 4).unwrap();
    }
    let piece = |r: &Raster, i: u32| r.crop(Rect { x: 0, y: (h * i) as i32, w: w as i32, h: h as i32 }).unwrap();
    let al = AutoLevels { clip: 0.02, ..Default::default() };
    for (step, joint) in [(Step::AutoContrast(al.clone()), true), (Step::AutoLevels(al.clone()), false)] {
        let got = Pipeline::new().then(step).apply_animated(&anim, &ApplyOptions::default()).unwrap();
        let l = if joint {
            adjust::auto_contrast_settings(&tall, &al).unwrap()
        } else {
            adjust::auto_levels_settings(&tall, &al).unwrap()
        };
        let pics: Vec<Raster> = cs.iter().map(|c| adjust::levels(c, &l).unwrap()).collect();
        assert_eq!(canvases(&got, PixelFormat::RGBA8), pics, "joint {joint}");
        // and that differs from measuring frame by frame here
        let own: Vec<Raster> = cs.iter().map(|c| adjust::auto_levels(c, &al).unwrap()).collect();
        assert_ne!(pics, own);
    }
    for eq in [Equalize::default(), Equalize { by: EqualizeBy::Luma, ..Default::default() }] {
        let got = Pipeline::new().then(Step::Equalize(eq.clone())).apply_animated(&anim, &ApplyOptions::default());
        let all = adjust::equalize(&tall, &eq).unwrap();
        let pics: Vec<Raster> = (0..cs.len() as u32).map(|i| piece(&all, i)).collect();
        assert_eq!(canvases(&got.unwrap(), PixelFormat::RGBA8), pics, "{:?}", eq.by);
    }
    let q = QuantizeOptions { colors: 32, ..Default::default() };
    let got = Pipeline::new().then(Step::Quantize(q.clone())).apply_animated(&anim, &ApplyOptions::default()).unwrap();
    let pal = quantize(&tall, &q).unwrap();
    let co = ConvertOptions { palette: Some(pal.clone()), ..ConvertOptions::default() };
    let ix = PixelFormat::new(Mode::Indexed, Depth::U8);
    let pics: Vec<Raster> = cs.iter().map(|c| c.convert(ix, &co).unwrap()).collect();
    for f in &got.frames {
        assert_eq!(f.raster.palette(), &pal[..]);
    }
    assert_eq!(got, rebuild(&anim, pics, meta()));
}

#[test]
fn animation_special_cases() {
    // metadata steps only: the frames are left as stored
    let anim = animation(PixelFormat::RGBA8);
    let p = Pipeline::new().then(Step::Meta(MetaEdit::StripAll));
    let got = p.apply_animated(&anim, &ApplyOptions::default()).unwrap();
    assert_eq!(got.frames, anim.frames);
    assert_eq!(got.meta, ImageMeta::default());
    // 16-bit frames are composed as 16-bit canvases
    let deep = animation(PixelFormat::new(Mode::Rgba, Depth::U16));
    let got = Pipeline::new().then(Step::Invert(Default::default())).apply_animated(&deep, &ApplyOptions::default());
    assert_eq!(got.unwrap().frames[0].raster.format(), PixelFormat::RGBA16);
    let co = ComposeOptions { format: PixelFormat::RGBA8, ..ComposeOptions::default() };
    let o = ApplyOptions { compose: Some(co), ..ApplyOptions::default() };
    let got = Pipeline::new().then(Step::Invert(Default::default())).apply_animated(&deep, &o).unwrap();
    assert_eq!(got.frames[0].raster.format(), PixelFormat::RGBA8);
    // auto orient turns every frame and the canvas
    let mut turned = anim.clone();
    turned.meta.orientation = Orientation::Rotate90;
    let got = Pipeline::new().then(Step::AutoOrient).apply_animated(&turned, &ApplyOptions::default()).unwrap();
    assert_eq!((got.width, got.height, got.meta.orientation), (24, 32, Orientation::Normal));
    let pics: Vec<Raster> =
        canvases(&anim, PixelFormat::RGBA8).iter().map(|c| c.orient(Orientation::Rotate90).unwrap()).collect();
    assert_eq!(canvases(&got, PixelFormat::RGBA8), pics);
    // the still default image goes through the pipeline on its own
    let mut with_still = anim.clone();
    with_still.still = Some(image(32, 24, PixelFormat::RGB8));
    let p = Pipeline::new().then(Step::Invert(Default::default()));
    let got = p.apply_animated(&with_still, &ApplyOptions::default()).unwrap();
    let want = adjust::invert(with_still.still.as_ref().unwrap(), &Default::default()).unwrap();
    assert_eq!(got.still, Some(want));
    // errors name the step and the frame
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let c2 = calls.clone();
    let odd = CustomStep::new("odd", move |r: Raster, m| {
        if c2.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 2 {
            Err(imaging::ImagingError::new(ErrorKind::Invalid, "not here"))
        } else {
            Ok((r, m))
        }
    });
    let e = Pipeline::new().then(Step::Invert(Default::default())).then(Step::Custom(odd));
    let e = e.apply_animated(&anim, &ApplyOptions::default()).unwrap_err();
    assert_eq!(e.message, "step 1 (odd), frame 2: not here");
    // frames changed into different formats cannot be rebuilt
    let mixed = CustomStep::new("mixed", |r: Raster, m| {
        let f = if r.get_pixel(5, 5).is_some_and(|p| p[0] > 0.5) { PixelFormat::RGB8 } else { PixelFormat::RGBA8 };
        Ok((r.convert(f, &Default::default())?, m))
    });
    let mut two = AnimatedRaster::new(8, 8);
    for v in [0.0, 1.0] {
        let mut f = Raster::new(8, 8, PixelFormat::RGBA8).unwrap();
        f.fill([v, v, v, 1.0]);
        two.frames.push(AnimFrame::new(f, Delay::from_ms(10)));
    }
    let e = Pipeline::new().then(Step::Custom(mixed)).apply_animated(&two, &ApplyOptions::default()).unwrap_err();
    assert!(e.message.starts_with("the steps gave frames of different sizes or formats"), "{}", e.message);
    // the canvases held are bounded
    let o = ApplyOptions {
        limits: imaging::Limits { max_animation_bytes: 32 * 24 * 4 * 2, ..Default::default() },
        ..ApplyOptions::default()
    };
    let e = Pipeline::new().then(Step::Invert(Default::default())).apply_animated(&anim, &o).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    // an animation that cannot be composed is refused
    assert!(Pipeline::new()
        .then(Step::AutoOrient)
        .apply_animated(&AnimatedRaster::new(4, 4), &ApplyOptions::default())
        .is_err());
}

// ----- auto_orient and probe -----

/// Loading without the orientation and then `auto_orient` gives what loading with it gives, pixels and
/// metadata, for every orientation in PNG, WebP and TIFF files.
#[test]
fn auto_orient_equals_orientation_on_load() {
    let img = image(7, 4, PixelFormat::RGB8);
    let all = [
        Orientation::Normal,
        Orientation::MirrorHorizontal,
        Orientation::Rotate180,
        Orientation::MirrorVertical,
        Orientation::Transpose,
        Orientation::Rotate90,
        Orientation::Transverse,
        Orientation::Rotate270,
    ];
    for f in [Format::Png, Format::WebP, Format::Tiff] {
        for o in all {
            let m = ImageMeta { orientation: o, ..ImageMeta::default() };
            let file = imaging::encode(&img, &m, &EncodeOptions::for_format(f).unwrap()).unwrap();
            let on = imaging::decode(&file, &OpenOptions::default()).unwrap();
            let raw = OpenOptions { apply_orientation: false, ..OpenOptions::default() };
            let off = imaging::decode(&file, &raw).unwrap();
            assert_eq!(off.meta.orientation, o, "{f:?} {o:?}");
            let (r, m) = auto_orient(&off.raster, &off.meta).unwrap();
            assert_eq!(r, on.raster, "{f:?} {o:?}");
            assert_eq!(m, on.meta, "{f:?} {o:?}");
            let p = Pipeline::new().then(Step::AutoOrient).apply(&off.raster, &off.meta, &Default::default()).unwrap();
            assert_eq!((p.raster, p.meta), (r, m));
        }
    }
}

#[test]
fn probe_every_format() {
    let rgba = image(37, 21, PixelFormat::RGBA8);
    let rgb = image(37, 21, PixelFormat::RGB8);
    let grey16 = image(37, 21, PixelFormat::new(Mode::Grey, Depth::U16));
    let files: Vec<(Vec<u8>, Format, u8)> = vec![
        (
            imaging::encode(
                &rgba,
                &Default::default(),
                &EncodeOptions::Png(imaging::png::EncodeOptions { reduce: false, ..Default::default() }),
            )
            .unwrap(),
            Format::Png,
            4,
        ),
        (
            imaging::encode(&grey16, &Default::default(), &EncodeOptions::for_format(Format::Png).unwrap()).unwrap(),
            Format::Png,
            2,
        ),
        (
            imaging::encode(&rgba, &Default::default(), &EncodeOptions::for_format(Format::WebP).unwrap()).unwrap(),
            Format::WebP,
            4,
        ),
        (
            imaging::encode(&rgb, &Default::default(), &EncodeOptions::for_format(Format::WebP).unwrap()).unwrap(),
            Format::WebP,
            3,
        ),
        (
            imaging::encode(&rgb, &Default::default(), &EncodeOptions::for_format(Format::Tiff).unwrap()).unwrap(),
            Format::Tiff,
            3,
        ),
        (
            imaging::encode(&rgba, &Default::default(), &EncodeOptions::for_format(Format::Bmp).unwrap()).unwrap(),
            Format::Bmp,
            4,
        ),
        (imaging::encode(&rgb, &Default::default(), &EncodeOptions::Qoi).unwrap(), Format::Qoi, 3),
        (imaging::encode(&rgb, &Default::default(), &EncodeOptions::Pnm).unwrap(), Format::Pnm, 3),
        (imaging::encode(&grey16, &Default::default(), &EncodeOptions::Pnm).unwrap(), Format::Pnm, 2),
        (imaging::encode(&rgb, &Default::default(), &EncodeOptions::Pfm).unwrap(), Format::Pnm, 12),
        (
            imaging::encode(&rgb, &Default::default(), &EncodeOptions::for_format(Format::Gif).unwrap()).unwrap(),
            Format::Gif,
            4,
        ),
    ];
    for (file, f, bpp) in &files {
        let p = imaging::probe(file).unwrap();
        assert_eq!((p.format, p.width, p.height, p.bytes_per_pixel), (*f, 37, 21, *bpp), "{f:?}");
        assert!(!p.animated);
        assert_eq!(p.decoded_bytes(), 37 * 21 * *bpp as u64);
        let d = imaging::decode(file, &OpenOptions::default()).unwrap();
        assert!(d.raster.byte_size() <= p.decoded_bytes(), "{f:?}");
        // never panics on any prefix
        for n in 0..file.len().min(400) {
            let _ = imaging::probe(&file[..n]);
        }
    }
    let anim = animation(PixelFormat::RGBA8);
    for f in [Format::Gif, Format::WebP, Format::Png] {
        let file = imaging::encode_animated(&anim, &EncodeOptions::for_format(f).unwrap()).unwrap();
        let p = imaging::probe(&file).unwrap();
        assert!(p.animated, "{f:?}");
        assert_eq!((p.width, p.height), (32, 24));
        let frames = if f == Format::Png { None } else { Some(4) };
        assert_eq!(p.frames, frames, "{f:?}");
    }
    let e = imaging::probe(b"what is this").unwrap_err();
    assert_eq!(e.to_string(), "not an image file of a known format at byte 0");
    assert!(imaging::probe(b"P6\n99999999999999 1\n255\n").is_err());
    assert!(imaging::probe(b"").is_err());
}

#[test]
fn light_options_pass_through() {
    // a step's own light setting is kept (only threads and cancel are replaced)
    let img = image(20, 20, PixelFormat::RGB8);
    let base = filter::FilterOptions { light: Light::Stored, threads: 99, ..Default::default() };
    let gb = filter::GaussianBlur { sigma_x: 2.0, sigma_y: 2.0, base, ..Default::default() };
    let stored = one(Step::GaussianBlur(gb.clone()), &img);
    let hand = filter::gaussian_blur(
        &img,
        &filter::GaussianBlur { base: filter::FilterOptions { threads: 0, ..gb.base.clone() }, ..gb.clone() },
    );
    assert_eq!(stored, hand.unwrap());
    let linear =
        one(Step::GaussianBlur(filter::GaussianBlur { sigma_x: 2.0, sigma_y: 2.0, ..Default::default() }), &img);
    assert_ne!(stored, linear);
}

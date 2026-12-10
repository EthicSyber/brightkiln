//! Documents and colour profiles (0.34): the working profile, assigning and converting (with history and
//! scripts), loading and exporting with profiles, the view's display transform and the picker's display map.

use brightkiln::imaging::color::{Curve, Profile, Transform};
use brightkiln::imaging::doc::{
    self, Content, Document, ExportOptions, History, HistoryLimits, Layer, LayerExportOptions, LoadOptions,
    RenderOptions, Script, TextLayer, View, ViewSettings,
};
use brightkiln::imaging::{
    self, batch::Step, Depth, EncodeOptions, IccProfile, ImageMeta, PixelFormat, Raster, Runner,
};
use std::sync::Arc;

fn noise(w: u32, h: u32, fmt: PixelFormat, seed: u64, opaque: bool) -> Raster {
    let mut s = seed;
    let n = (w * h) as usize * fmt.mode.channels();
    let mut px = Vec::with_capacity(n * fmt.depth.bytes());
    for i in 0..n {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let alpha = fmt.mode.has_alpha() && i % fmt.mode.channels() == fmt.mode.channels() - 1;
        let v = if alpha && opaque { 65535 } else { 20 * 257 + ((s >> 33) % (65536 - 40 * 257)) as u32 };
        match fmt.depth {
            Depth::U8 => px.push((v >> 8) as u8),
            _ => px.extend_from_slice(&(v as u16).to_ne_bytes()),
        }
    }
    Raster::from_bytes(w, h, fmt, &px).unwrap()
}

fn p3_doc(depth: Depth) -> Document {
    let mut d = Document::new(40, 30, depth).unwrap();
    let fmt = d.format();
    d.push(Layer::pixels("base", noise(40, 30, fmt, 1, true))).unwrap();
    let mut top = Layer::pixels_at("half", noise(12, 9, fmt, 2, false), 5, 4);
    top.mask = None;
    d.push(top).unwrap();
    d.push(Layer::adjustment("invert", Step::Invert(Default::default()))).unwrap();
    let mut t = TextLayer::new("Kiln");
    t.set_color([1.0, 0.0, 0.0, 1.0]);
    d.push(Layer::text("title", t)).unwrap();
    d
}

#[test]
fn the_working_profile() {
    let mut d = Document::new(4, 4, Depth::U8).unwrap();
    assert_eq!(d.profile().unwrap(), Profile::srgb());
    d.set_meta(ImageMeta { gamma: Some(100_000), ..ImageMeta::default() });
    assert_eq!(d.profile().unwrap(), Profile::linear_srgb());
    // a grey profile stands as an RGB one of its curve, and is assigned as one
    let g = Profile::grey(Curve::Gamma(2.2), "grey").unwrap();
    d.assign_profile(Some(&g)).unwrap();
    let p = d.profile().unwrap();
    assert!(!p.is_grey());
    assert_eq!(p.curves()[0], g.curves()[0]);
    assert_eq!(p.matrix(), Profile::srgb().matrix());
    assert_eq!(d.meta().gamma, None);
    // unusable profiles are kept and reported
    let cmyk = {
        let mut b = Profile::srgb().icc().to_vec();
        b[16..20].copy_from_slice(b"CMYK");
        b
    };
    d.set_meta(ImageMeta { icc: Some(IccProfile { name: "print".into(), data: cmyk }), ..ImageMeta::default() });
    assert!(d.profile().is_err());
    assert!(d.convert_profile(&Profile::srgb(), 1).is_err());
    assert_eq!(d.meta().icc.as_ref().unwrap().name, "print");
    d.assign_profile(None).unwrap();
    assert_eq!((d.meta().icc.is_none(), d.profile().unwrap()), (true, Profile::srgb()));
}

#[test]
fn converting_pixels_text_and_nothing_else() {
    for depth in [Depth::U8, Depth::U16] {
        let mut d = p3_doc(depth);
        let before = d.clone();
        let stamp = d.stamp();
        d.convert_profile(&Profile::display_p3(), 2).unwrap();
        let t = Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap();
        let ids = before.ids();
        for (a, b) in ids.iter().map(|&i| (before.layer(i).unwrap(), d.layer(i).unwrap())) {
            match (&a.content, &b.content) {
                (Content::Pixels { raster: ra, .. }, Content::Pixels { raster: rb, .. }) => {
                    assert_eq!(t.apply(ra, &Runner::new(1)).unwrap(), *rb);
                }
                (Content::Text(ta), Content::Text(tb)) => {
                    let mut px: Vec<u8> =
                        ta.root().color.iter().flat_map(|v| ((v * 65535.0).round() as u16).to_ne_bytes()).collect();
                    t.apply_pixels(PixelFormat::RGBA16, &mut px).unwrap();
                    let want: Vec<f32> =
                        px.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c) as f32 / 65535.0).collect();
                    assert_eq!(tb.root().color.to_vec(), want);
                    assert!(tb.drawn().is_some(), "text drawn again");
                }
                (x, y) => assert_eq!(x, y, "other layers unchanged"),
            }
            assert_eq!(a.mask, b.mask);
        }
        assert_eq!(d.profile().unwrap(), Profile::display_p3());
        let marked = d.changed_since(stamp);
        let area: i64 = marked.iter().map(|r| r.w as i64 * r.h as i64).sum();
        assert!(area >= 40 * 30, "every tile marked: {marked:?}");
        // converting to the profile it has changes nothing but stays a step
        let again = d.clone();
        d.convert_profile(&Profile::display_p3(), 1).unwrap();
        assert_eq!(d, again);
    }
}

#[test]
fn history_and_scripts() {
    let mut h = History::new(p3_doc(Depth::U8), HistoryLimits::default());
    h.record();
    h.assign_profile(Some(&Profile::linear_srgb())).unwrap();
    h.convert_profile(&Profile::srgb()).unwrap();
    h.assign_profile(None).unwrap();
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    assert_eq!(names, ["assign profile", "convert to profile", "assign profile"]);
    let done = h.document().clone();
    h.undo().unwrap();
    h.undo().unwrap();
    assert_eq!(h.document().profile().unwrap(), Profile::linear_srgb());
    h.undo().unwrap();
    assert_eq!(*h.document(), p3_doc(Depth::U8));
    h.redo().unwrap();
    h.redo().unwrap();
    h.redo().unwrap();
    assert_eq!(*h.document(), done);
    let script = h.take_script().unwrap();
    let text = script.to_text().unwrap();
    let flat: String = text.split_whitespace().collect();
    assert!(flat.contains("{\"assign_profile\":{\"profile\":\"linear_srgb\"}}"), "{text}");
    assert!(
        flat.contains("{\"convert_profile\":{\"to\":\"srgb\"}}") && flat.contains("{\"assign_profile\":{}}"),
        "{text}"
    );
    let back = Script::from_text(&text, &Default::default()).unwrap();
    let mut h2 = History::new(p3_doc(Depth::U8), HistoryLimits::default());
    back.play(&mut h2, &Default::default()).unwrap();
    assert_eq!(*h2.document(), done);
    // a profile not built in goes inline
    let g = Profile::grey(Curve::Gamma(1.8), "g18").unwrap();
    let mut h3 = History::new(p3_doc(Depth::U8), HistoryLimits::default());
    h3.record();
    h3.convert_profile(&g).unwrap();
    let t = h3.take_script().unwrap().to_text().unwrap();
    let flat: String = t.split_whitespace().collect();
    assert!(flat.contains("{\"convert_profile\":{\"to\":{\"icc\":\""), "{t}");
    let mut h4 = History::new(p3_doc(Depth::U8), HistoryLimits::default());
    Script::from_text(&t, &Default::default()).unwrap().play(&mut h4, &Default::default()).unwrap();
    assert_eq!(h4.document(), h3.document());
}

fn png_with(raster: &Raster, meta: &ImageMeta) -> Vec<u8> {
    imaging::encode(
        raster,
        meta,
        &EncodeOptions::Png(imaging::png::EncodeOptions { reduce: false, ..Default::default() }),
    )
    .unwrap()
}

#[test]
fn loading_keeps_or_converts() {
    let img = noise(9, 7, PixelFormat::RGBA8, 3, false);
    let meta = ImageMeta { icc: Some(Profile::display_p3().to_meta()), ..ImageMeta::default() };
    let file = png_with(&img, &meta);
    let kept = doc::load(&file, &LoadOptions::default()).unwrap();
    assert!(kept.warnings.is_empty());
    assert_eq!(kept.document.profile().unwrap(), Profile::display_p3());
    let flat = kept.document.flatten(&RenderOptions::default()).unwrap();
    assert_eq!(flat.to_bytes(), img.to_bytes());
    let o = LoadOptions { profile: Some(Profile::srgb()), ..LoadOptions::default() };
    let conv = doc::load(&file, &o).unwrap();
    assert_eq!(conv.document.profile().unwrap(), Profile::srgb());
    let want = Transform::new(&Profile::display_p3(), &Profile::srgb()).unwrap().apply(&img, &Runner::new(1)).unwrap();
    assert_eq!(conv.document.flatten(&RenderOptions::default()).unwrap().to_bytes(), want.to_bytes());
    // the option's text
    let t = LoadOptions::from_text(r#"{"profile": "display_p3"}"#).unwrap();
    assert_eq!(t.profile, Some(Profile::display_p3()));
    // a grey profile: kept as an RGB profile of its curve, or converted from
    let grey = noise(5, 4, PixelFormat::GREY8, 4, true);
    let g = Profile::grey(Curve::Gamma(2.2), "grey 2.2").unwrap();
    let gfile = png_with(&grey, &ImageMeta { icc: Some(g.to_meta()), ..ImageMeta::default() });
    let gd = doc::load(&gfile, &LoadOptions::default()).unwrap().document;
    assert!(!gd.profile().unwrap().is_grey());
    assert_eq!(gd.profile().unwrap().curves()[0], g.curves()[0]);
    let gc = doc::load(&gfile, &o).unwrap().document;
    let gt = Transform::new(&g, &Profile::srgb()).unwrap().apply(&grey, &Runner::new(1)).unwrap();
    let gt = gt.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
    assert_eq!(gc.flatten(&RenderOptions::default()).unwrap().to_bytes(), gt.to_bytes());
    // a profile that cannot be applied: kept, with a warning, converting or not
    let mut cmyk = Profile::srgb().icc().to_vec();
    cmyk[16..20].copy_from_slice(b"CMYK");
    let bad = png_with(
        &img,
        &ImageMeta { icc: Some(IccProfile { name: "x".into(), data: cmyk.clone() }), ..ImageMeta::default() },
    );
    for o in [LoadOptions::default(), o.clone()] {
        let l = doc::load(&bad, &o).unwrap();
        assert_eq!(l.warnings.len(), 1, "{:?}", l.warnings);
        assert!(l.warnings[0].message.contains("cannot be applied"));
        assert_eq!(l.document.meta().icc.as_ref().unwrap().data, cmyk);
        assert_eq!(l.document.flatten(&RenderOptions::default()).unwrap().to_bytes(), img.to_bytes());
    }
    // .bkimage keeps the profile
    let b = kept.document.to_bkimage(&Default::default()).unwrap();
    assert_eq!(doc::load(&b, &LoadOptions::default()).unwrap().document.profile().unwrap(), Profile::display_p3());
}

#[test]
fn tiff_pages_with_other_profiles() {
    let a = noise(6, 5, PixelFormat::RGB8, 5, true);
    let b = noise(6, 5, PixelFormat::RGB8, 6, true);
    let pm = ImageMeta { icc: Some(Profile::display_p3().to_meta()), ..ImageMeta::default() };
    let none = ImageMeta::default();
    let file = imaging::tiff::encode_pages(&[(&a, &none), (&b, &pm)], &Default::default()).unwrap();
    let kept = doc::load(&file, &LoadOptions::default()).unwrap();
    assert!(
        kept.warnings.iter().any(|w| w.message.contains("page 2 has another colour profile")),
        "{:?}",
        kept.warnings
    );
    let o = LoadOptions { profile: Some(Profile::srgb()), ..LoadOptions::default() };
    let conv = doc::load(&file, &o).unwrap().document;
    let ids = conv.ids();
    let Content::Pixels { raster, .. } = &conv.layer(ids[1]).unwrap().content else { panic!() };
    let want = Transform::new(&Profile::display_p3(), &Profile::srgb()).unwrap().apply(&b, &Runner::new(1)).unwrap();
    assert_eq!(*raster, want.convert(PixelFormat::RGBA8, &Default::default()).unwrap());
}

#[test]
fn exporting_converts_and_embeds() {
    let mut d = p3_doc(Depth::U16);
    d.assign_profile(Some(&Profile::display_p3())).unwrap();
    let flat = d.flatten(&RenderOptions::default()).unwrap();
    let o =
        ExportOptions { profile: Some(Profile::srgb()), background: Some([255, 255, 255]), ..ExportOptions::default() };
    let back = imaging::decode(&d.export(&o).unwrap(), &Default::default()).unwrap();
    assert_eq!(Profile::from_meta(&back.meta).unwrap(), Some(Profile::srgb()));
    let mut white = Raster::new(40, 30, flat.format()).unwrap();
    white.fill([1.0; 4]);
    let onto = imaging::composite::composite(&white, &flat, &Default::default()).unwrap();
    let want = Transform::new(&Profile::display_p3(), &Profile::srgb()).unwrap().apply(&onto, &Runner::new(1)).unwrap();
    // flattened onto white: PNG writes it without alpha
    let want = want.convert(back.raster.format(), &Default::default()).unwrap();
    assert_eq!(back.raster.to_bytes(), want.to_bytes());
    // without the option: the document's profile as it is
    let plain = imaging::decode(&d.export(&ExportOptions::default()).unwrap(), &Default::default()).unwrap();
    assert_eq!(Profile::from_meta(&plain.meta).unwrap(), Some(Profile::display_p3()));
    // layer files too, and the text forms
    let lo = LayerExportOptions { profile: Some(Profile::linear_srgb()), ..LayerExportOptions::default() };
    for f in d.export_layers(&lo).unwrap() {
        let m = imaging::decode(&f.data, &Default::default()).unwrap().meta;
        assert_eq!(Profile::from_meta(&m).unwrap(), Some(Profile::linear_srgb()));
    }
    let t = ExportOptions::from_text(r#"{"format": "qoi", "profile": "linear_srgb"}"#).unwrap();
    assert_eq!(t.profile, Some(Profile::linear_srgb()));
    let inline =
        format!(r#"{{"profile": {{"icc": "{}"}}}}"#, brightkiln::data::base64_encode(Profile::display_p3().icc()));
    assert_eq!(LayerExportOptions::from_text(&inline).unwrap().profile, Some(Profile::display_p3()));
    assert_eq!(
        ExportOptions { profile: Some(Profile::display_p3()), ..Default::default() }.to_text().unwrap(),
        r#"{"profile": "display_p3"}"#
    );
    // a document whose profile cannot be applied refuses to convert on export
    let mut cmyk = Profile::srgb().icc().to_vec();
    cmyk[16..20].copy_from_slice(b"CMYK");
    d.set_meta(ImageMeta { icc: Some(IccProfile { name: "x".into(), data: cmyk }), ..ImageMeta::default() });
    assert!(d.export(&o).is_err());
}

#[test]
fn the_view_draws_through_the_display_profile() {
    let mut d = Document::new(300, 200, Depth::U8).unwrap();
    d.push(Layer::pixels("base", noise(300, 200, PixelFormat::RGBA8, 9, true))).unwrap();
    d.assign_profile(Some(&Profile::display_p3())).unwrap();
    let mut settings = ViewSettings::default();
    (settings.background, settings.edge, settings.pixel_grid) = ([1, 2, 3], None, None);
    let t = Transform::new(&Profile::display_p3(), &Profile::srgb()).unwrap();
    // Whole levels (a level pixel per view pixel): between levels the view averages level pixels already
    // transformed, not the average transformed, so it is not this simple rule there.
    for zoom in [1.0, 3.0, 0.5, 0.25] {
        let mut plain = View::new(256, 160, 1.0).unwrap();
        plain.set_settings(settings.clone()).unwrap();
        plain.set_zoom(zoom, None).unwrap();
        let mut shown = View::new(256, 160, 1.0).unwrap();
        shown.set_settings(settings.clone()).unwrap();
        shown.set_zoom(zoom, None).unwrap();
        shown.set_display_profile(Some(Profile::srgb()));
        let (a, b) = (plain.render(&d).unwrap().to_bytes(), shown.render(&d).unwrap().to_bytes());
        let mut canvas = 0;
        for (p, q) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
            if p[..3] == [1, 2, 3] {
                assert_eq!(p, q);
            } else {
                let mut m = *p;
                t.apply_pixels(PixelFormat::RGBA8, &mut m).unwrap();
                assert_eq!(m, *q, "zoom {zoom}");
                canvas += 1;
            }
        }
        assert!(canvas > 1000);
        // the same profile as the document's: as stored
        shown.set_display_profile(Some(Profile::display_p3()));
        assert_eq!(shown.render(&d).unwrap().to_bytes(), a);
        // assigning another profile redraws (the pixels' values are the same, their meaning not)
        shown.set_display_profile(Some(Profile::srgb()));
        let mut d2 = d.clone();
        d2.assign_profile(Some(&Profile::linear_srgb())).unwrap();
        assert_ne!(shown.render(&d2).unwrap().to_bytes(), b);
    }
    let mut v = View::new(8, 8, 1.0).unwrap();
    assert_eq!(v.display_color(&d, [10, 200, 30, 128]), [10, 200, 30, 128]);
    v.set_display_profile(Some(Profile::srgb()));
    let mut px = [10u8, 200, 30, 128];
    t.apply_pixels(PixelFormat::RGBA8, &mut px).unwrap();
    assert_eq!(v.display_color(&d, [10, 200, 30, 128]), px);
}

#[test]
fn the_picker_shows_through_a_display_map() {
    use brightkiln::ui::{ColorMap, DrawCmd, PickerPart, Ui};
    let mut ui = Ui::new(400, 400);
    let p = ui.add_color_picker(ui.root(), [200, 30, 40, 255], 8).unwrap();
    ui.layout();
    let new_sw = ui.color_picker_part(p, PickerPart::New).unwrap();
    let image_of = |ui: &mut Ui| -> Vec<[u8; 4]> {
        let r = ui.rect(new_sw).unwrap();
        let id = ui
            .draw_list()
            .iter()
            .find_map(|c| match c {
                DrawCmd::Image { image, rect, .. } if *rect == r => Some(*image),
                _ => None,
            })
            .unwrap();
        let s = ui.image_pixels(id).unwrap();
        (0..s.height() as i32)
            .flat_map(|y| (0..s.width() as i32).map(move |x| (x, y)))
            .map(|(x, y)| {
                let c = s.get(x, y).unwrap();
                [c.r, c.g, c.b, c.a]
            })
            .collect()
    };
    let before = image_of(&mut ui);
    let t = Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap();
    ui.set_color_picker_display(p, Some(Arc::new(t.clone()))).unwrap();
    assert!(ui.color_picker_has_display(p));
    ui.layout();
    let after = image_of(&mut ui);
    assert_ne!(before, after);
    // the opaque half of the swatch is the mapped colour
    let mut c = [200u8, 30, 40, 255];
    t.map_rgba8(&mut c);
    assert_eq!(after[0], c);
    assert_eq!(ui.color_picker_value(p), Some([200, 30, 40, 255]));
    ui.set_color_picker_display(p, None).unwrap();
    ui.layout();
    assert_eq!(image_of(&mut ui), before);
}

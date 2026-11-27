//! OpenRaster files (`imaging::doc`, 0.34 1b2b): documents OpenRaster holds come back equal; what it cannot hold
//! is baked into pixels that flatten as the document does; files from other writers are read with warnings, and
//! hostile ones fail cleanly.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::compress::zip::{EntryOptions, ZipLimits, ZipReader, ZipWriter};
use brightkiln::imaging::adjust::AdjustOptions;
use brightkiln::imaging::batch::Step;
use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{self, Content, DocFormat, Document, Layer, LayerMask, LoadOptions, OraOptions};
use brightkiln::imaging::{
    self, ColorSpace, Density, DensityUnit, Depth, EncodeOptions, ErrorKind, ImageMeta, Limits, Mode, PixelFormat,
    Raster,
};
use doc_fix::{ora_doc, random_doc, Lcg};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_doc_ora_{tag}_{}_{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ora(d: &Document) -> doc::OraFile {
    d.to_ora(&OraOptions::default()).unwrap()
}

fn load(b: &[u8]) -> doc::Loaded {
    doc::load(b, &LoadOptions::default()).unwrap()
}

fn flat(d: &Document) -> Raster {
    d.flatten(&Default::default()).unwrap()
}

/// The largest difference between two flattened documents' samples, counting pixels both fully transparent as
/// equal (their colour is not drawn).
fn diff(a: &Raster, b: &Raster) -> u32 {
    assert_eq!((a.width(), a.height(), a.format()), (b.width(), b.height(), b.format()));
    let (x, y) = (a.to_bytes(), b.to_bytes());
    let wide = a.format().depth == Depth::U16;
    let n = 4;
    let s = |v: &[u8], i: usize| -> u32 {
        if wide {
            u16::from_ne_bytes([v[2 * i], v[2 * i + 1]]) as u32
        } else {
            v[i] as u32
        }
    };
    let px = (a.width() * a.height()) as usize;
    let mut worst = 0;
    for p in 0..px {
        if s(&x, p * n + 3) == 0 && s(&y, p * n + 3) == 0 {
            continue;
        }
        for c in 0..n {
            worst = worst.max(s(&x, p * n + c).abs_diff(s(&y, p * n + c)));
        }
    }
    worst
}

fn solid(w: u32, h: u32, d: Depth, c: [f32; 4]) -> Raster {
    let mut r = Raster::new(w, h, doc_fix::fmt_of(d)).unwrap();
    r.fill(c);
    r
}

fn has(warnings: &[imaging::ImagingError], s: &str) -> bool {
    warnings.iter().any(|w| w.message.contains(s))
}

// ------------------------------------------------------------------ round trips

#[test]
fn documents_openraster_holds_come_back_equal() {
    for seed in 0..40u64 {
        let d = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (w, h) = (20 + (seed as u32 * 7) % 60, 10 + (seed as u32 * 13) % 50);
        let doc = ora_doc(seed, w, h, d, (seed % 6) as u32);
        let f = ora(&doc);
        assert!(f.warnings.is_empty(), "seed {seed}: {:?}", f.warnings);
        let three = doc.to_ora(&OraOptions { threads: 3, ..Default::default() }).unwrap();
        assert_eq!(three.data, f.data, "seed {seed}: the bytes depend on the thread count");
        let back = load(&f.data);
        assert_eq!(back.format, DocFormat::OpenRaster);
        assert!(back.warnings.is_empty(), "seed {seed}: {:?}", back.warnings);
        assert_eq!(back.document, doc, "seed {seed}");
        // and the file written again is the same
        assert_eq!(ora(&back.document).data, f.data, "seed {seed}");
    }
}

#[test]
fn files_have_the_spec_layout() {
    let doc = ora_doc(3, 40, 30, Depth::U16, 4);
    let f = ora(&doc);
    assert_eq!(&f.data[30..38], b"mimetype");
    assert_eq!(&f.data[38..54], b"image/openraster");
    let mut z = ZipReader::from_bytes(&f.data, &ZipLimits::default()).unwrap();
    let names: Vec<String> = z.entries().iter().map(|e| e.name.clone()).collect();
    assert_eq!(names[..2], ["mimetype", "stack.xml"]);
    assert!(names.contains(&"mergedimage.png".to_string()) && names.contains(&"Thumbnails/thumbnail.png".to_string()));
    let merged = imaging::decode(&z.read_name("mergedimage.png").unwrap(), &Default::default()).unwrap();
    assert_eq!(merged.raster.format().depth, Depth::U16);
    let thumb = imaging::decode(&z.read_name("Thumbnails/thumbnail.png").unwrap(), &Default::default()).unwrap();
    assert!(thumb.raster.width() <= 256 && thumb.raster.height() <= 256);
    let xml = String::from_utf8(z.read_name("stack.xml").unwrap()).unwrap();
    assert!(xml.starts_with("<?xml") && xml.contains("version=\"0.0.6\""), "{xml}");
}

#[test]
fn a_big_canvas_gets_a_small_thumbnail_and_16_bits_stay_with_no_layers() {
    let doc = Document::new(600, 300, Depth::U16).unwrap();
    let f = ora(&doc);
    let mut z = ZipReader::from_bytes(&f.data, &ZipLimits::default()).unwrap();
    let thumb = imaging::decode(&z.read_name("Thumbnails/thumbnail.png").unwrap(), &Default::default()).unwrap();
    assert_eq!((thumb.raster.width(), thumb.raster.height()), (256, 128));
    let back = load(&f.data).document;
    assert_eq!(back, doc);
}

#[test]
fn save_ora_writes_a_file_that_opens() {
    let t = Tmp::new("save");
    let doc = ora_doc(11, 30, 20, Depth::U8, 3);
    let p = t.0.join("pic.ora");
    let w = doc.save_ora(&p, &OraOptions::default()).unwrap();
    assert!(w.is_empty());
    let back = doc::open(&p, &LoadOptions::default()).unwrap();
    assert_eq!((back.document, back.format), (doc, DocFormat::OpenRaster));
    assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 1);
    let e = Document::new(2, 2, Depth::U8).unwrap().to_ora(&OraOptions { level: 10, ..Default::default() });
    assert_eq!(e.unwrap_err().kind, ErrorKind::Invalid);
}

// ------------------------------------------------------------------ baking

#[test]
fn baking_flattens_as_the_document_does() {
    let mut worst_mask = 0;
    for seed in 0..60u64 {
        let d = if seed % 3 == 0 { Depth::U16 } else { Depth::U8 };
        let (w, h) = (16 + (seed as u32 * 5) % 40, 12 + (seed as u32 * 11) % 36);
        let doc = random_doc(seed, w, h, d, 2 + (seed % 5) as u32);
        let f = ora(&doc);
        let back = load(&f.data);
        for x in &back.warnings {
            assert!(x.message.contains("svg:plus read as Add"), "seed {seed}: {}", x.message);
        }
        let k = diff(&flat(&doc), &flat(&back.document));
        if has(&f.warnings, "mask") {
            worst_mask = worst_mask.max(if d == Depth::U16 { k / 257 } else { k });
            assert!(k <= if d == Depth::U16 { 257 } else { 1 }, "seed {seed}: off by {k} with a mask baked");
        } else {
            assert_eq!(k, 0, "seed {seed}: {:?}", f.warnings);
        }
        // nothing is left to bake the second time
        let again = ora(&back.document);
        assert!(again.warnings.iter().all(|w| w.message.contains("Add")), "seed {seed}: {:?}", again.warnings);
    }
    eprintln!("masks baked differ by at most {worst_mask} (8-bit steps)");
}

fn names(s: &[Layer]) -> Vec<String> {
    s.iter().map(|l| l.name.clone()).collect()
}

#[test]
fn a_mask_is_multiplied_into_its_layer() {
    let mut doc = Document::new(4, 1, Depth::U8).unwrap();
    let mut l = Layer::pixels("m", solid(4, 1, Depth::U8, [1.0, 0.0, 0.0, 1.0]));
    let mut g = Raster::new(2, 1, PixelFormat { mode: Mode::Grey, depth: Depth::U8, space: ColorSpace::Srgb }).unwrap();
    g.set_pixel(0, 0, [0.5, 0.5, 0.5, 1.0]);
    g.set_pixel(1, 0, [0.0, 0.0, 0.0, 1.0]);
    let mut m = LayerMask::new(g, 1, 0);
    m.reveal_outside = true;
    l.mask = Some(m);
    doc.push(l).unwrap();
    let f = ora(&doc);
    assert!(has(&f.warnings, "its mask was multiplied into its pixels"), "{:?}", f.warnings);
    let back = load(&f.data).document;
    let Content::Pixels { raster, .. } = &back.layers()[0].content else { panic!() };
    let a: Vec<u8> = raster.to_bytes().iter().skip(3).step_by(4).copied().collect();
    assert_eq!(a, [255, 128, 0, 255]);
    assert!(back.layers()[0].mask.is_none());
}

#[test]
fn a_clipped_run_becomes_one_layer_and_hidden_clipped_layers_are_kept() {
    let d = Depth::U8;
    let mut doc = Document::new(8, 8, d).unwrap();
    let mut base = Layer::pixels_at("base", solid(4, 4, d, [0.0, 0.0, 1.0, 1.0]), 2, 2);
    base.opacity = 0.5;
    base.blend = BlendMode::Multiply;
    doc.push(Layer::pixels("paper", solid(8, 8, d, [0.9, 0.9, 0.2, 1.0]))).unwrap();
    doc.push(base).unwrap();
    let mut c = Layer::pixels("clipped", solid(8, 8, d, [1.0, 0.0, 0.0, 1.0]));
    c.clip = true;
    doc.push(c).unwrap();
    let mut h = Layer::pixels("hidden clip", solid(8, 8, d, [0.0, 1.0, 0.0, 1.0]));
    h.clip = true;
    h.visible = false;
    doc.push(h).unwrap();
    let f = ora(&doc);
    assert!(has(&f.warnings, "it and the layers clipped to it were merged"), "{:?}", f.warnings);
    let back = load(&f.data).document;
    assert_eq!(names(back.layers()), ["paper", "base", "hidden clip"]);
    let (b, k) = (&back.layers()[1], &back.layers()[2]);
    assert_eq!((b.opacity, b.blend, k.visible, k.clip), (0.5, BlendMode::Multiply, false, false));
    assert_eq!(diff(&flat(&doc), &flat(&back)), 0);
}

#[test]
fn an_adjustment_bakes_what_it_changes_in_its_isolated_stack() {
    let d = Depth::U8;
    let mut doc = Document::new(6, 6, d).unwrap();
    doc.push(Layer::pixels("A", solid(6, 6, d, [0.2, 0.4, 0.6, 1.0]))).unwrap();
    let mut pt = Layer::group("pass");
    let mut hidden = Layer::pixels("H", solid(2, 2, d, [1.0; 4]));
    hidden.visible = false;
    pt.content = Content::Group {
        children: vec![
            Layer::pixels_at("B", solid(3, 3, d, [1.0, 0.0, 0.0, 1.0]), 1, 1),
            hidden,
            Layer::adjustment("inv", Step::Invert(AdjustOptions::default())),
            Layer::pixels_at("C", solid(2, 2, d, [0.0, 1.0, 0.0, 1.0]), 3, 3),
        ],
        pass_through: true,
    };
    doc.push(pt).unwrap();
    doc.push(Layer::pixels("D", solid(1, 1, d, [0.0, 0.0, 0.0, 1.0]))).unwrap();
    let f = ora(&doc);
    assert!(has(&f.warnings, "an adjustment layer: it and everything below it"), "{:?}", f.warnings);
    assert!(has(&f.warnings, "kept above them, hidden"));
    let back = load(&f.data).document;
    assert_eq!(names(back.layers()), ["inv", "H", "pass", "D"]);
    assert_eq!(names(back.layers()[2].children()), ["C"]);
    assert_eq!(diff(&flat(&doc), &flat(&back)), 0);
}

#[test]
fn modes_openraster_lacks_and_pass_through_opacity_are_baked() {
    let d = Depth::U16;
    for (what, l) in [
        ("lacks", {
            let mut l = Layer::pixels("x", solid(4, 4, d, [0.3, 0.6, 0.9, 1.0]));
            l.blend = BlendMode::Exclusion;
            l
        }),
        ("pass-through group", {
            let mut g = Layer::group("g");
            g.content = Content::Group {
                children: vec![Layer::pixels("x", solid(3, 3, d, [0.3, 0.6, 0.9, 0.7]))],
                pass_through: true,
            };
            g.opacity = 0.4;
            g
        }),
    ] {
        let mut doc = Document::new(5, 5, d).unwrap();
        doc.push(Layer::pixels("bottom", solid(5, 5, d, [0.5, 0.1, 0.1, 0.8]))).unwrap();
        doc.push(l).unwrap();
        let f = ora(&doc);
        assert!(has(&f.warnings, what), "{:?}", f.warnings);
        let back = load(&f.data).document;
        assert_eq!(back.layers().len(), 1);
        assert_eq!(diff(&flat(&doc), &flat(&back)), 0, "{what}");
    }
}

#[test]
fn add_is_svg_plus_only_where_exact() {
    let d = Depth::U8;
    let mut doc = Document::new(6, 6, d).unwrap();
    doc.push(Layer::pixels("paper", solid(6, 6, d, [0.5, 0.25, 0.75, 1.0]))).unwrap();
    let mut add = Layer::pixels_at("add", solid(3, 3, d, [0.25, 0.5, 0.5, 1.0]), 1, 1);
    add.blend = BlendMode::Add;
    doc.push(add.clone()).unwrap();
    let f = ora(&doc);
    assert!(f.warnings.is_empty(), "{:?}", f.warnings);
    let z = ZipReader::from_bytes(&f.data, &ZipLimits::default()).unwrap().read_name("stack.xml").unwrap();
    assert!(String::from_utf8(z).unwrap().contains("svg:plus"));
    let back = load(&f.data);
    assert!(has(&back.warnings, "svg:plus read as Add"));
    assert_eq!(back.document.layers()[1].blend, BlendMode::Add);
    assert_eq!(diff(&flat(&doc), &flat(&back.document)), 0);

    // over a transparent part, or partly transparent itself: baked
    for (shift, alpha) in [(4, 1.0), (1, 0.5)] {
        let mut doc = Document::new(6, 6, d).unwrap();
        doc.push(Layer::pixels("paper", solid(5, 5, d, [0.5, 0.25, 0.75, 1.0]))).unwrap();
        let mut add = Layer::pixels_at("add", solid(2, 2, d, [0.25, 0.5, 0.5, alpha]), shift, shift);
        add.blend = BlendMode::Add;
        doc.push(add).unwrap();
        let f = ora(&doc);
        assert!(has(&f.warnings, "svg:plus would differ"), "{:?}", f.warnings);
        let back = load(&f.data).document;
        assert_eq!(back.layers().len(), 1);
        assert_eq!(diff(&flat(&doc), &flat(&back)), 0);
    }
}

#[test]
fn what_changes_nothing_drawn_is_left_out() {
    let d = Depth::U8;
    let mut doc = Document::new(4, 4, d).unwrap();
    let mut l = Layer::pixels("p", solid(4, 4, d, [0.5; 4]));
    let mut m = LayerMask::new(Raster::new(4, 4, doc.mask_format()).unwrap(), 0, 0);
    m.enabled = false;
    l.mask = Some(m);
    doc.push(l).unwrap();
    let mut a = Layer::adjustment("adj", Step::Invert(AdjustOptions::default()));
    a.visible = false;
    doc.push(a).unwrap();
    let mut c = Layer::pixels("bottom clip", solid(1, 1, d, [1.0; 4]));
    c.clip = true;
    let mut g = Layer::group("g");
    g.content = Content::Group { children: vec![c], pass_through: false };
    doc.push(g).unwrap();
    let f = ora(&doc);
    for w in ["a disabled mask: left out", "a hidden adjustment layer: left out", "clipped at the bottom"] {
        assert!(has(&f.warnings, w), "{w}: {:?}", f.warnings);
    }
    let back = load(&f.data).document;
    assert_eq!(names(back.layers()), ["p", "g"]);
    assert_eq!(diff(&flat(&doc), &flat(&back)), 0);
}

#[test]
fn names_xml_cannot_hold_and_empty_layers_warn() {
    let d = Depth::U8;
    let mut doc = Document::new(4, 4, d).unwrap();
    doc.push(Layer::pixels("bell\u{7}", Raster::new(0, 0, PixelFormat::RGBA8).unwrap())).unwrap();
    let f = ora(&doc);
    assert!(has(&f.warnings, "U+FFFD") && has(&f.warnings, "one transparent pixel"), "{:?}", f.warnings);
    let back = load(&f.data).document;
    assert_eq!(back.layers()[0].name, "bell\u{FFFD}");
}

// ------------------------------------------------------------------ files from other writers

fn png(r: &Raster) -> Vec<u8> {
    imaging::encode(r, &ImageMeta::default(), &EncodeOptions::Png(Default::default())).unwrap()
}

/// An archive of `(name, bytes)` entries, stored.
fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = ZipWriter::new(Vec::new());
    for (n, b) in entries {
        z.add(n, b, &EntryOptions::stored()).unwrap();
    }
    z.finish().unwrap()
}

/// An OpenRaster file with this `stack.xml` and files (a transparent `mergedimage.png` added when not given).
fn with_stack(xml: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let merged = png(&Raster::new(4, 4, PixelFormat::RGBA8).unwrap());
    let mut e: Vec<(&str, &[u8])> = vec![("mimetype", b"image/openraster"), ("stack.xml", xml.as_bytes())];
    e.extend_from_slice(files);
    if !files.iter().any(|f| f.0 == "mergedimage.png") {
        e.push(("mergedimage.png", &merged));
    }
    archive(&e)
}

fn image(inner: &str) -> String {
    format!("<?xml version='1.0' encoding='UTF-8'?>\n<image version=\"0.0.3\" w=\"4\" h=\"4\"><stack>{inner}</stack></image>")
}

#[test]
fn auto_stacks_carry_their_opacity_into_their_layers() {
    let p = png(&solid(2, 2, Depth::U8, [1.0, 0.0, 0.0, 1.0]));
    let xml = image(
        r#"<stack isolation="auto" opacity="0.5" name="g" x="3" y="9" selected="true">
             <layer src="data/a.png" opacity="0.5" name="a" x="1"/>
             <stack opacity="0.5" name="inner"><layer src="data/a.png" name="b"/></stack>
           </stack>"#,
    );
    let l = load(&with_stack(&xml, &[("data/a.png", &p)]));
    assert!(l.warnings.is_empty(), "{:?}", l.warnings);
    let g = &l.document.layers()[0];
    assert!(matches!(g.content, Content::Group { pass_through: true, .. }));
    assert_eq!(g.opacity, 1.0);
    let k = g.children();
    assert_eq!(names(k), ["inner", "a"]);
    assert_eq!((k[0].opacity, k[1].opacity), (0.25, 0.25));
    assert_eq!(k[0].children()[0].opacity, 1.0);
    let Content::Pixels { x, y, .. } = &k[1].content else { panic!() };
    assert_eq!((*x, *y), (1, 0));
}

#[test]
fn unknown_operations_and_elements_warn() {
    let p = png(&solid(2, 2, Depth::U8, [1.0; 4]));
    let xml = image(
        r#"<layer src="a.png" composite-op="svg:dst-in" foo="bar"/>
           <layer src="a.png" composite-op="krita:dissolve" visibility="maybe"/>
           <layer src="a.png" composite-op="svg:plus" opacity="7" x="1.5"/>
           <text>hello</text><thing/>
           <stack isolation="weird"/>"#,
    );
    let l = load(&with_stack(&xml, &[("a.png", &p)]));
    for w in [
        "svg:dst-in",
        "krita:dissolve",
        "visibility \"maybe\"",
        "svg:plus read as Add",
        "opacity 7 is outside 0 to 1",
        "x \"1.5\"",
        "a text element",
        "<thing>",
        "isolation \"weird\"",
    ] {
        assert!(has(&l.warnings, w), "{w}: {:?}", l.warnings);
    }
    assert!(!has(&l.warnings, "foo"));
    let s = l.document.layers(); // bottom first: the stack, then the layers in reverse
    assert_eq!((s[1].blend, s[2].blend, s[3].blend), (BlendMode::Add, BlendMode::Normal, BlendMode::Normal));
    assert_eq!(s[1].opacity, 1.0);
}

#[test]
fn layer_files_of_other_formats_and_missing_ones() {
    let jpeg = imaging::encode(
        &solid(4, 4, Depth::U8, [0.5, 0.5, 0.5, 1.0]).convert(PixelFormat::RGB8, &Default::default()).unwrap(),
        &ImageMeta::default(),
        &EncodeOptions::for_format(imaging::Format::Jpeg).unwrap(),
    )
    .unwrap();
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
    let xml = image(r#"<layer src="j.jpg" name="j"/><layer src="v.svg" name="v"/><layer src="u.bin" name="u"/>"#);
    let l = load(&with_stack(&xml, &[("j.jpg", &jpeg), ("v.svg", svg), ("u.bin", b"\x00\x01")]));
    assert_eq!(names(l.document.layers()), ["j"]);
    assert!(has(&l.warnings, "an SVG file") && has(&l.warnings, "not an image file of a known format"));

    let e = doc::load(&with_stack(&image(r#"<layer src="gone.png"/>"#), &[]), &LoadOptions::default()).unwrap_err();
    assert!(e.message.contains("gone.png"), "{e}");
    let e = doc::load(&with_stack(&image(r#"<layer/>"#), &[]), &LoadOptions::default()).unwrap_err();
    assert!(e.message.contains("a layer without src"), "{e}");
    let missing = with_stack(&image(r#"<layer src="gone.png" name="g"/><layer name="no src"/>"#), &[]);
    let mut o = LoadOptions::default();
    o.open.allow_partial = true;
    let l = doc::load(&missing, &o).unwrap();
    assert_eq!(l.document.layers().len(), 2);
    assert!(has(&l.warnings, "read as an empty layer"));
}

#[test]
fn the_depth_and_metadata_come_from_the_files() {
    let wide = png(&solid(2, 2, Depth::U16, [0.1, 0.2, 0.3, 1.0]));
    let narrow = png(&solid(2, 2, Depth::U8, [1.0; 4]));
    let xml = image(r#"<layer src="a.png"/><layer src="b.png"/>"#);
    let l = load(&with_stack(&xml, &[("a.png", &narrow), ("b.png", &wide)]));
    assert_eq!(l.document.depth(), Depth::U16);

    let meta = ImageMeta {
        density: Some(Density { x: 2835, y: 2835, unit: DensityUnit::Meter }),
        text: vec![imaging::TextEntry::new("Title", "t")],
        ..ImageMeta::default()
    };
    let merged =
        imaging::encode(&solid(4, 4, Depth::U8, [0.0; 4]), &meta, &EncodeOptions::Png(Default::default())).unwrap();
    let res = |x: &str| format!("<image version=\"0.0.6\" w=\"4\" h=\"4\" {x}><stack/></image>");
    // the PNG's exact density where stack.xml agrees, stack.xml's where it does not
    let l = load(&with_stack(&res(r#"xres="72" yres="72""#), &[("mergedimage.png", &merged)]));
    assert_eq!(l.document.meta().density, meta.density);
    assert_eq!(l.document.meta().text_value("Title"), Some("t"));
    let l = load(&with_stack(&res(r#"xres="300" yres="150""#), &[("mergedimage.png", &merged)]));
    assert_eq!(l.document.meta().density, Some(Density { x: 300, y: 150, unit: DensityUnit::Inch }));
    let bare = archive(&[("mimetype", b"image/openraster"), ("stack.xml", res(r#"xres="300""#).as_bytes())]);
    let l = load(&bare);
    assert!(has(&l.warnings, "only one of xres") && has(&l.warnings, "no mergedimage.png"));
    assert_eq!(l.document.meta().density, None);
}

#[test]
fn the_archive_layout_is_checked() {
    let xml = image("");
    let late = archive(&[("stack.xml", xml.as_bytes()), ("mimetype", b"image/openraster")]);
    let l = load(&late);
    assert!(has(&l.warnings, "the mimetype entry is not the first entry"), "{:?}", l.warnings);
    let other = archive(&[("mimetype", b"image/x-krita"), ("stack.xml", xml.as_bytes())]);
    assert_eq!(doc::load(&other, &LoadOptions::default()).unwrap_err().kind, ErrorKind::Format);
    for bad in [
        archive(&[("mimetype", b"image/openraster")]),
        with_stack("<picture/>", &[]),
        with_stack("<image w=\"0\" h=\"4\"><stack/></image>", &[]),
        with_stack("<image w=\"4\" h=\"4\"/>", &[]),
        with_stack("<image w=\"4\" h=\"4\"><stack>", &[]),
    ] {
        assert_eq!(doc::load(&bad, &LoadOptions::default()).unwrap_err().kind, ErrorKind::Format);
    }
}

#[test]
fn limits_hold() {
    let p = png(&solid(3, 3, Depth::U8, [1.0; 4]));
    let xml = image(r#"<layer src="a.png"/><layer src="a.png"/><stack><layer src="a.png"/></stack>"#);
    let file = with_stack(&xml, &[("a.png", &p)]);
    assert_eq!(load(&file).document.layers().len(), 3);
    let lim = |f: &dyn Fn(&mut LoadOptions)| {
        let mut o = LoadOptions::default();
        f(&mut o);
        doc::load(&file, &o).unwrap_err().kind
    };
    assert_eq!(lim(&|o| o.max_layers = 3), ErrorKind::Limit);
    assert_eq!(lim(&|o| o.max_document_bytes = 100), ErrorKind::Limit);
    assert_eq!(lim(&|o| o.zip.max_total = 200), ErrorKind::Limit);
    assert_eq!(lim(&|o| o.open.limits = Limits { max_width: 3, ..Limits::default() }), ErrorKind::Limit);
    let deep = image(&format!("{}{}", "<stack>".repeat(70), "</stack>".repeat(70)));
    let e = doc::load(&with_stack(&deep, &[]), &LoadOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit, "{e}");
}

#[test]
fn damaged_files_never_panic() {
    let doc = ora_doc(5, 12, 9, Depth::U8, 3);
    let f = ora(&doc).data;
    let mut rng = Lcg(9);
    for i in (0..f.len()).step_by(3) {
        let mut b = f.clone();
        b[i] ^= 1 << rng.below(8);
        let _ = doc::load(&b, &LoadOptions::default());
        let _ = doc::load(&b[..i], &LoadOptions::default());
    }
}

#[test]
fn metadata_png_cannot_hold_is_changed_or_left_out() {
    let mut doc = Document::new(4, 4, Depth::U8).unwrap();
    doc.set_meta(ImageMeta { srgb_intent: None, ..doc_fix::full_meta(3) });
    let f = ora(&doc);
    assert!(has(&f.warnings, "JPEG application segments: left out"), "{:?}", f.warnings);
    assert!(has(&f.warnings, "ICC profile renamed"), "{:?}", f.warnings);
    let m = load(&f.data).document.meta().clone();
    assert_eq!(m.icc.as_ref().unwrap().data, doc.meta().icc.as_ref().unwrap().data);
    assert_eq!((m.text, m.exif, m.density), (doc.meta().text.clone(), doc.meta().exif.clone(), doc.meta().density));
}

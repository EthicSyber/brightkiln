//! Writing documents as PSD files (0.34 1b3b): what PSD holds round-trips equal (and writes the same bytes
//! again, whatever the thread count); what it cannot hold is baked and flattens as the document does; the layout,
//! options, greyscale, metadata and limits.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::adjust::{Curve, Curves, Hsl, Level, Levels};
use brightkiln::imaging::batch::Step;
use brightkiln::imaging::doc::{
    self, Content, DocFormat, Document, Layer, LayerMask, LoadOptions, PsdCompression, PsdGrey, PsdOptions,
};
use brightkiln::imaging::{self, Depth, ErrorKind, ImagingError, Mode, OpenOptions, Raster};
use doc_fix::{full_meta, psd_doc, psd_meta, random_doc, Lcg};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn psd(d: &Document) -> doc::PsdFile {
    d.to_psd(&PsdOptions::default()).unwrap()
}

fn load(b: &[u8]) -> doc::Loaded {
    doc::load(b, &LoadOptions::default()).unwrap()
}

/// Writing warnings that are notes on Photoshop's own formulas, not changes to the document.
fn notes_only(w: &[ImagingError]) -> bool {
    w.iter().all(|e| e.message.contains("Photoshop"))
}

fn has(w: &[ImagingError], s: &str) -> bool {
    w.iter().any(|e| e.message.contains(s))
}

/// The largest difference between two rasters of the same format, in codes, pixels transparent in both left out
/// (their colour is not drawn).
fn max_diff(a: &Raster, b: &Raster) -> u32 {
    assert_eq!((a.format(), a.width(), a.height()), (b.format(), b.width(), b.height()));
    let (mut x, mut y) = (a.to_bytes(), b.to_bytes());
    let bpp = a.format().bytes_per_pixel();
    for (p, q) in x.chunks_mut(bpp).zip(y.chunks_mut(bpp)) {
        let clear = |s: &[u8]| s[bpp - bpp / 4..].iter().all(|&v| v == 0);
        if clear(p) && clear(q) {
            p.fill(0);
            q.fill(0);
        }
    }
    if a.format().depth == Depth::U16 {
        x.chunks(2)
            .zip(y.chunks(2))
            .map(|(p, q)| u16::from_ne_bytes([p[0], p[1]]).abs_diff(u16::from_ne_bytes([q[0], q[1]])) as u32)
            .max()
            .unwrap_or(0)
    } else {
        x.iter().zip(&y).map(|(p, q)| p.abs_diff(*q) as u32).max().unwrap_or(0)
    }
}

#[test]
fn what_psd_holds_round_trips_equal() {
    for seed in 0..60u64 {
        let d = if seed % 3 == 0 { Depth::U16 } else { Depth::U8 };
        let (w, h) = (5 + (seed % 23) as u32, 4 + (seed % 17) as u32);
        let doc = psd_doc(seed, w, h, d, (seed % 7) as u32);
        let f = psd(&doc);
        assert!(notes_only(&f.warnings), "seed {seed}: {:?}", f.warnings);
        let three = doc.to_psd(&PsdOptions { threads: 3, ..Default::default() }).unwrap();
        assert_eq!(three.data, f.data, "seed {seed}: the bytes depend on the thread count");
        let back = load(&f.data);
        assert_eq!(back.format, DocFormat::Psd);
        assert!(back.warnings.iter().all(|e| e.message.contains("Photoshop")), "seed {seed}: {:?}", back.warnings);
        assert_eq!(back.document, doc, "seed {seed}");
        assert_eq!(psd(&back.document).data, f.data, "seed {seed}");
        // every compression reads back the same
        for c in [PsdCompression::Raw, PsdCompression::Zip] {
            let g = doc.to_psd(&PsdOptions { compression: c, ..Default::default() }).unwrap();
            assert_eq!(load(&g.data).document, doc, "seed {seed} {c:?}");
        }
    }
}

#[test]
fn the_composite_is_the_flattened_document() {
    for seed in 0..12u64 {
        let d = if seed % 2 == 0 { Depth::U16 } else { Depth::U8 };
        let doc = psd_doc(seed + 100, 19, 13, d, 5);
        let f = psd(&doc);
        let dec = imaging::decode(&f.data, &OpenOptions::default()).unwrap();
        assert_eq!(dec.format, imaging::Format::Psd);
        let flat = doc.flatten(&Default::default()).unwrap();
        let full = if d == Depth::U16 { 65535u32 } else { 255 };
        let (a, b) = (dec.raster.to_bytes(), flat.to_bytes());
        let sb = if d == Depth::U16 { 2 } else { 1 };
        let s = |v: &[u8], i: usize| {
            if sb == 2 {
                u16::from_ne_bytes([v[2 * i], v[2 * i + 1]]) as u32
            } else {
                v[i] as u32
            }
        };
        for p in 0..(19 * 13) {
            let al = s(&b, p * 4 + 3);
            assert_eq!(s(&a, p * 4 + 3), al, "seed {seed}");
            if al == 0 {
                continue;
            }
            // over white and back: within half a code scaled by 1/alpha, and one for rounding
            let tol = full / (2 * al) + 1;
            for c in 0..3 {
                assert!(s(&a, p * 4 + c).abs_diff(s(&b, p * 4 + c)) <= tol, "seed {seed} pixel {p}");
            }
        }
        if !doc.meta().is_empty() {
            assert_eq!(&dec.meta, doc.meta());
        }
    }
}

/// `random_doc` with opacities on PSD's grid (rounding them would move the look by more than a code).
fn snapped(seed: u64, d: Depth) -> Document {
    fn snap(s: &mut [Layer]) {
        for l in s {
            l.opacity = (l.opacity * 255.0).round() / 255.0;
            if let Content::Group { children, .. } = &mut l.content {
                snap(children);
            }
        }
    }
    let doc = random_doc(seed, 21, 15, d, 6);
    let mut layers = doc.layers().to_vec();
    snap(&mut layers);
    let mut out = Document::new(21, 15, d).unwrap();
    for l in layers {
        out.push(l).unwrap();
    }
    out.set_meta(doc.meta().clone());
    out
}

#[test]
fn what_psd_cannot_hold_is_baked_and_flattens_alike() {
    let mut baked = 0;
    for seed in 0..40u64 {
        let d = if seed % 4 == 0 { Depth::U16 } else { Depth::U8 };
        let doc = snapped(seed, d);
        let f = psd(&doc);
        baked += f.warnings.iter().filter(|e| e.message.contains("merged into one")).count();
        let back = load(&f.data).document;
        let (a, b) = (doc.flatten(&Default::default()).unwrap(), back.flatten(&Default::default()).unwrap());
        let tol = if d == Depth::U16 { 257 } else { 1 };
        assert!(max_diff(&a, &b) <= tol, "seed {seed}: {} {:?}", max_diff(&a, &b), f.warnings);
    }
    assert!(baked > 0);
}

#[test]
fn baking_and_notes() {
    let mut doc = Document::new(6, 4, Depth::U8).unwrap();
    let px = Raster::from_bytes(6, 4, doc.format(), &[90u8, 160, 30, 255].repeat(24)).unwrap();
    doc.push(Layer::pixels("base", px)).unwrap();
    doc.push(Layer::adjustment("hsl", Step::Hsl(Hsl { hue: 30.0, ..Default::default() }))).unwrap();
    let off = Level { gamma: 1.234, ..Default::default() };
    doc.push(Layer::adjustment("off grid", Step::Levels(Levels { master: off, ..Default::default() }))).unwrap();
    let c = Curve::new(vec![[0.0, 0.0], [128.0 / 255.0, 140.0 / 255.0], [1.0, 1.0]]);
    doc.push(Layer::adjustment("curves", Step::Curves(Curves { master: c, ..Default::default() }))).unwrap();
    let mut half = Layer::adjustment("hidden hsl", Step::Hsl(Hsl::default()));
    half.visible = false;
    doc.push(half).unwrap();
    let mut o = Layer::adjustment("odd opacity", Step::Invert(Default::default()));
    o.opacity = 0.3;
    doc.push(o).unwrap();
    let f = psd(&doc);
    assert!(has(&f.warnings, "\"off grid\": an adjustment PSD cannot hold exactly"), "{:?}", f.warnings);
    assert!(has(&f.warnings, "\"hidden hsl\": a hidden adjustment layer: left out"));
    assert!(has(&f.warnings, "\"curves\": curves of more than two points"));
    assert!(has(&f.warnings, "\"odd opacity\": opacity 0.3 rounded to 77/255"));
    let back = load(&f.data).document;
    let names: Vec<&str> = back.layers().iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["off grid", "curves", "odd opacity"]);
    assert!(matches!(back.layers()[0].content, Content::Pixels { .. }));
    assert!(matches!(back.layers()[1].content, Content::Adjustment(Step::Curves(_))));
    assert_eq!(back.layers()[2].opacity, 77.0 / 255.0);
}

#[test]
fn clipped_pass_through_groups_keep_their_blend_mode() {
    // a pass-through group clipped (or a clipping base) is drawn isolated with its blend mode: written isolated
    // (found by fuzzing psd_roundtrip)
    let mut doc = Document::new(8, 8, Depth::U8).unwrap();
    let fmt = doc.format();
    let px = |c: [u8; 4]| Raster::from_bytes(8, 8, fmt, &c.repeat(64)).unwrap();
    doc.push(Layer::pixels("base", px([200, 100, 50, 255]))).unwrap();
    let mut g = Layer::group("pass");
    g.content = Content::Group { children: vec![Layer::pixels("inner", px([20, 200, 90, 200]))], pass_through: true };
    g.blend = brightkiln::imaging::composite::BlendMode::Difference;
    g.clip = true;
    doc.push(g).unwrap();
    let f = psd(&doc);
    assert!(has(&f.warnings, "\"pass\": a pass-through group drawn isolated"), "{:?}", f.warnings);
    let back = load(&f.data).document;
    assert!(matches!(back.layers()[1].content, Content::Group { pass_through: false, .. }));
    assert_eq!(back.flatten(&Default::default()).unwrap(), doc.flatten(&Default::default()).unwrap());
}

#[test]
fn layout_and_options() {
    let doc = psd_doc(7, 30, 20, Depth::U16, 5);
    let f = psd(&doc);
    let b = &f.data;
    assert_eq!(&b[..6], b"8BPS\0\x01");
    assert_eq!(u16::from_be_bytes([b[12], b[13]]), 4); // RGB and the composite's transparency
    assert_eq!((u16::from_be_bytes([b[22], b[23]]), u16::from_be_bytes([b[24], b[25]])), (16, 3));
    // 16 bits: the layer info in Lr16
    assert!(b.windows(8).any(|w| w == b"8BIMLr16"));
    let f8 = psd(&psd_doc(7, 30, 20, Depth::U8, 5));
    assert!(!f8.data.windows(8).any(|w| w == b"8BIMLr16"));
    // the sizes of the compressions
    let raw = doc.to_psd(&PsdOptions { compression: PsdCompression::Raw, ..Default::default() }).unwrap();
    let zip = doc.to_psd(&PsdOptions { compression: PsdCompression::Zip, ..Default::default() }).unwrap();
    assert!(zip.data.len() < raw.data.len());
    // too large for PSD
    let big = Document::new(30_001, 1, Depth::U8).unwrap();
    assert_eq!(big.to_psd(&PsdOptions::default()).unwrap_err().kind, ErrorKind::Limit);
    // an empty document
    let empty = Document::new(3, 2, Depth::U8).unwrap();
    let e = load(&psd(&empty).data);
    assert_eq!(e.document, empty); // a layer info of no records: an empty document
    let dec = imaging::decode(&psd(&empty).data, &OpenOptions::default()).unwrap();
    assert!(dec.raster.to_bytes().chunks(4).all(|p| p[3] == 0));
    // cancelled
    let c = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let e = doc.to_psd(&PsdOptions { cancel: Some(c), ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
}

#[test]
fn greyscale_files() {
    let mut rng = Lcg(5);
    let mut doc = Document::new(8, 6, Depth::U8).unwrap();
    let g: Vec<u8> = (0..48)
        .flat_map(|_| {
            let v = rng.below(256) as u8;
            [v, v, v, rng.below(256) as u8]
        })
        .collect();
    let mut l = Layer::pixels_at("grey", Raster::from_bytes(8, 6, doc.format(), &g).unwrap(), -1, 2);
    let mraw = Raster::from_bytes(2, 2, imaging::PixelFormat::GREY8, &[0, 80, 160, 255]).unwrap();
    l.mask = Some(LayerMask::new(mraw, 1, 1));
    doc.push(l).unwrap();
    doc.push(Layer::adjustment(
        "lv",
        Step::Levels(Levels { master: Level { in_black: 10.0 / 255.0, ..Default::default() }, ..Default::default() }),
    ))
    .unwrap();
    let auto = doc.to_psd(&PsdOptions { grey: PsdGrey::Auto, ..Default::default() }).unwrap();
    assert_eq!(u16::from_be_bytes([auto.data[24], auto.data[25]]), 1);
    assert!(auto.warnings.is_empty(), "{:?}", auto.warnings);
    assert_eq!(load(&auto.data).document, doc);
    let dec = imaging::decode(&auto.data, &OpenOptions::default()).unwrap();
    assert_eq!(dec.raster.format().mode, Mode::GreyAlpha);
    // colour: auto stays RGB, grey makes it grey with a warning
    let mut c = doc.clone();
    c.push(Layer::pixels("red", Raster::from_bytes(1, 1, c.format(), &[255, 0, 0, 255]).unwrap())).unwrap();
    let a = c.to_psd(&PsdOptions { grey: PsdGrey::Auto, ..Default::default() }).unwrap();
    assert_eq!(u16::from_be_bytes([a.data[24], a.data[25]]), 3);
    let gr = c.to_psd(&PsdOptions { grey: PsdGrey::Grey, ..Default::default() }).unwrap();
    assert_eq!(u16::from_be_bytes([gr.data[24], gr.data[25]]), 1);
    assert!(has(&gr.warnings, "\"red\": colour pixels made grey"));
    let back = load(&gr.data).document;
    let Content::Pixels { raster, .. } = &back.layers()[2].content else { panic!() };
    let p = raster.to_bytes();
    assert!(p[0] == p[1] && p[1] == p[2] && p[3] == 255);
}

#[test]
fn metadata_both_ways_and_left_out() {
    let mut doc = psd_doc(3, 9, 9, Depth::U8, 2);
    doc.set_meta(psd_meta(3));
    let f = psd(&doc);
    assert!(notes_only(&f.warnings), "{:?}", f.warnings);
    assert_eq!(load(&f.data).document.meta(), &psd_meta(3));
    doc.set_meta(full_meta(3));
    let f = psd(&doc);
    for what in [
        "gamma",
        "chromaticities",
        "rendering intent",
        "modification time",
        "significant bits",
        "background",
        "PNG chunks",
        "JPEG segments",
        "is not kept (PSD holds XMP only)",
    ] {
        assert!(has(&f.warnings, what), "{what}: {:?}", f.warnings);
    }
}

#[test]
fn save_to_disk() {
    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    static N: AtomicUsize = AtomicUsize::new(0);
    let t = Tmp(std::env::temp_dir().join(format!(
        "bk_doc_psd_{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )));
    std::fs::create_dir_all(&t.0).unwrap();
    let doc = psd_doc(11, 12, 8, Depth::U8, 4);
    let p = t.0.join("a.psd");
    let w = doc.save_psd(&p, &PsdOptions::default()).unwrap();
    assert!(notes_only(&w));
    assert_eq!(std::fs::read(&p).unwrap(), psd(&doc).data);
    assert_eq!(doc::open(&p, &LoadOptions::default()).unwrap().document, doc);
}

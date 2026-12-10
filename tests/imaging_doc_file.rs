//! A document's files (`imaging::doc`, 0.34): `.bkimage` files read back equal, whatever the thread count,
//! and hostile ones fail cleanly; image files import as documents; documents export flattened or layer by layer.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::compress::crc32_update;
use brightkiln::imaging::doc::{
    self, DocFormat, Document, ExportOptions, Layer, LayerExportOptions, LayerMask, LoadOptions, Preview, SaveOptions,
};
use brightkiln::imaging::{
    self, AnimFrame, AnimatedRaster, Delay, Depth, EncodeOptions, ErrorKind, Format, ImageMeta, Limits, OpenOptions,
    Orientation, PixelFormat, Raster,
};
use doc_fix::{full_meta, picture, random_doc, Lcg};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_doc_file_{tag}_{}_{n}", std::process::id()));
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

fn save(d: &Document) -> Vec<u8> {
    d.to_bkimage(&SaveOptions::default()).unwrap()
}

fn load(b: &[u8]) -> Result<doc::Loaded, imaging::ImagingError> {
    doc::load(b, &LoadOptions::default())
}

// ------------------------------------------------------------------ chunks, for making damaged files

type Chunk = ([u8; 4], u8, Vec<u8>);

fn split(b: &[u8]) -> Vec<Chunk> {
    let mut at = 8;
    let mut out = Vec::new();
    while at < b.len() {
        let kind = [b[at], b[at + 1], b[at + 2], b[at + 3]];
        let len = u32::from_le_bytes([b[at + 8], b[at + 9], b[at + 10], b[at + 11]]) as usize;
        out.push((kind, b[at + 4], b[at + 12..at + 12 + len].to_vec()));
        at += 16 + len;
    }
    out
}

fn join(cs: &[Chunk]) -> Vec<u8> {
    let mut out = vec![0x89, b'B', b'K', b'I', 0x0D, 0x0A, 0x1A, 0x0A];
    for (k, f, body) in cs {
        let start = out.len();
        out.extend_from_slice(k);
        out.extend_from_slice(&[*f, 0, 0, 0]);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        let crc = crc32_update(0, &out[start..]);
        out.extend_from_slice(&crc.to_le_bytes());
    }
    out
}

fn manifest(cs: &[Chunk]) -> String {
    String::from_utf8(cs.iter().find(|c| &c.0 == b"MANI").unwrap().2.clone()).unwrap()
}

fn with_manifest(cs: &[Chunk], text: &str) -> Vec<u8> {
    let mut cs = cs.to_vec();
    cs.iter_mut().find(|c| &c.0 == b"MANI").unwrap().2 = text.as_bytes().to_vec();
    join(&cs)
}

fn sample() -> Document {
    random_doc(1, 300, 270, Depth::U8, 5)
}

// ------------------------------------------------------------------ round trips

#[test]
fn random_documents_read_back_equal() {
    for seed in 0..24u64 {
        for depth in [Depth::U8, Depth::U16] {
            let (w, h) = (1 + (seed as u32 * 37) % 300, 1 + (seed as u32 * 53) % 280);
            let d = random_doc(seed, w, h, depth, 1 + (seed % 6) as u32);
            let file = save(&d);
            let back = load(&file).unwrap();
            assert!(back.warnings.is_empty(), "{:?}", back.warnings);
            assert_eq!(back.format, DocFormat::BkImage);
            assert!(back.document == d, "seed {seed} {depth:?}");
            assert_eq!(back.document.ids(), d.ids());
            // the same render, and saving again gives the same bytes
            assert_eq!(back.document.flatten(&Default::default()).unwrap(), d.flatten(&Default::default()).unwrap());
            assert_eq!(save(&back.document), file, "seed {seed}");
        }
    }
}

#[test]
fn bytes_do_not_depend_on_threads() {
    let d = random_doc(3, 700, 600, Depth::U16, 6);
    let one = d.to_bkimage(&SaveOptions { threads: 1, ..Default::default() }).unwrap();
    let four = d.to_bkimage(&SaveOptions { threads: 4, ..Default::default() }).unwrap();
    assert_eq!(one, four);
    for t in [1, 3] {
        let o = LoadOptions { open: OpenOptions { threads: t, ..Default::default() }, ..Default::default() };
        assert!(doc::load(&one, &o).unwrap().document == d);
    }
}

#[test]
fn every_level_reads_back() {
    let d = sample();
    let mut sizes = Vec::new();
    for level in [0, 1, 6, 9] {
        let f = d.to_bkimage(&SaveOptions { level, preview: Preview::None, ..Default::default() }).unwrap();
        assert!(load(&f).unwrap().document == d);
        sizes.push(f.len());
    }
    assert!(sizes[0] > sizes[3], "{sizes:?}");
    assert!(d.to_bkimage(&SaveOptions { level: 10, ..Default::default() }).is_err());
}

#[test]
fn metadata_is_kept_whole() {
    let mut d = Document::new(4, 4, Depth::U8).unwrap();
    d.set_meta(full_meta(9));
    let back = load(&save(&d)).unwrap().document;
    assert_eq!(back.meta(), &full_meta(9));
}

#[test]
fn ids_are_never_reused_after_a_load() {
    let mut d = Document::new(4, 4, Depth::U8).unwrap();
    let a = d.push(Layer::group("a")).unwrap();
    let b = d.push(Layer::group("b")).unwrap();
    d.remove(b).unwrap();
    let mut back = load(&save(&d)).unwrap().document;
    let c = back.push(Layer::group("c")).unwrap();
    assert!(c.get() > b.get() && a.get() < b.get(), "{a:?} {b:?} {c:?}");
}

#[test]
fn empty_tiles_are_left_out_and_shared() {
    let mut d = Document::new(2000, 2000, Depth::U16).unwrap();
    let mut r = Raster::new(2000, 2000, PixelFormat::RGBA16).unwrap();
    r.set_pixel(1999, 1999, [1.0, 0.0, 0.0, 1.0]);
    d.push(Layer::pixels("almost nothing", r)).unwrap();
    let f = d.to_bkimage(&SaveOptions { preview: Preview::None, ..Default::default() }).unwrap();
    assert!(f.len() < 2000, "{} bytes", f.len());
    assert!(load(&f).unwrap().document == d);
}

#[test]
fn previews() {
    let d = sample();
    let flat = d.flatten(&Default::default()).unwrap();
    let full = d.to_bkimage(&SaveOptions { preview: Preview::Full, ..Default::default() }).unwrap();
    let p = doc::read_preview(&full, &Default::default()).unwrap().unwrap();
    assert_eq!(p.to_bytes(), flat.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes());
    let thumb = doc::read_preview(&save(&d), &Default::default()).unwrap().unwrap();
    assert_eq!((thumb.width(), thumb.height(), thumb.format()), (256, 230, PixelFormat::RGBA8));
    let small = d.to_bkimage(&SaveOptions { preview: Preview::Thumbnail(1000), ..Default::default() }).unwrap();
    let p = doc::read_preview(&small, &Default::default()).unwrap().unwrap();
    assert_eq!((p.width(), p.height()), (300, 270), "never grown");
    let none = d.to_bkimage(&SaveOptions { preview: Preview::None, ..Default::default() }).unwrap();
    assert!(doc::read_preview(&none, &Default::default()).unwrap().is_none());
    // the preview is the second chunk after the manifest: a browser reads no tiles
    let cs = split(&full);
    assert_eq!(cs.iter().map(|c| c.0).take(3).collect::<Vec<_>>(), [*b"HEAD", *b"MANI", *b"PREV"]);
}

#[test]
fn save_and_open_on_disk() {
    let t = Tmp::new("disk");
    let p = t.0.join("picture.bkimage");
    let d = sample();
    d.save(&p, &Default::default()).unwrap();
    let back = doc::open(&p, &Default::default()).unwrap();
    assert!(back.document == d);
    let names: Vec<_> = std::fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 1, "no temporary file left: {names:?}");
    let o = LoadOptions { open: OpenOptions { max_file_bytes: 100, ..Default::default() }, ..Default::default() };
    assert_eq!(doc::open(&p, &o).unwrap_err().kind, ErrorKind::Limit);
}

#[test]
fn the_manifest_is_readable_json() {
    let mut d = Document::new(10, 10, Depth::U8).unwrap();
    let mut l = Layer::pixels_at("Sky", Raster::new(3, 2, PixelFormat::RGBA8).unwrap(), -1, 2);
    l.mask = Some(LayerMask::new(Raster::new(2, 2, PixelFormat::GREY8).unwrap(), 0, 0));
    d.push(l).unwrap();
    d.push(Layer::adjustment("warm", doc_fix::adjustment(&mut Lcg(0)))).unwrap();
    let m = manifest(&split(&save(&d)));
    assert!(m.starts_with("{\n  \"format\": \"brightkiln_image\",\n  \"version\": 1,"), "{m}");
    assert!(m.contains("\"pixels\": {\"raster\": 0, \"x\": -1, \"y\": 2}"), "{m}");
    assert!(m.contains("\"adjustment\": {\"vibrance\": {\"amount\": 0.6}}"), "{m}");
    assert!(m.contains("\"rasters\": [\n    [3, 2],\n    [2, 2]\n  ],"), "{m}");
}

// ------------------------------------------------------------------ hostile files

#[test]
fn every_cut_and_every_flipped_byte_fails_cleanly() {
    let mut d = Document::new(20, 10, Depth::U8).unwrap();
    d.push(Layer::pixels("a", picture(&mut Lcg(1), 20, 10, Depth::U8, false))).unwrap();
    d.set_meta(full_meta(1));
    let f = d.to_bkimage(&SaveOptions { preview: Preview::Thumbnail(4), ..Default::default() }).unwrap();
    for n in 0..f.len() {
        assert!(load(&f[..n]).is_err(), "cut at {n}");
        let partial =
            LoadOptions { open: OpenOptions { allow_partial: true, ..Default::default() }, ..Default::default() };
        let _ = doc::load(&f[..n], &partial);
    }
    for i in 8..f.len() {
        let mut g = f.clone();
        g[i] ^= 0x10;
        match load(&g) {
            Err(_) => {}
            Ok(l) => assert!(l.document != d || !l.warnings.is_empty(), "byte {i} changed nothing"),
        }
    }
}

#[test]
fn damaged_tiles_with_allow_partial() {
    let d = sample();
    let mut f = save(&d);
    let cs = split(&f);
    // break the first tile's CRC
    let mut at = 8;
    for c in &cs {
        if &c.0 == b"TILE" {
            break;
        }
        at += 16 + c.2.len();
    }
    f[at + 20] ^= 1;
    let e = load(&f).unwrap_err();
    assert!(e.message.contains("TILE is damaged"), "{e}");
    let o = LoadOptions { open: OpenOptions { allow_partial: true, ..Default::default() }, ..Default::default() };
    let back = doc::load(&f, &o).unwrap();
    assert_eq!(back.warnings.len(), 1);
    assert!(back.document != d);
    // a file cut inside its tiles gives the tiles before the cut
    let cut = &save(&d)[..f.len() * 2 / 3];
    let back = doc::load(cut, &o).unwrap();
    assert_eq!(back.warnings.len(), 1, "{:?}", back.warnings);
    assert_eq!(back.document.ids(), d.ids());
}

#[test]
fn newer_and_unknown_parts() {
    let d = sample();
    let cs = split(&save(&d));
    // an optional chunk this version does not know: a warning (an error when strict)
    let mut extra = cs.clone();
    extra.insert(2, (*b"XTRA", 0, vec![1, 2, 3]));
    let f = join(&extra);
    let back = load(&f).unwrap();
    assert!(back.document == d);
    assert_eq!(back.warnings[0].message, "unknown chunk XTRA skipped");
    let strict = LoadOptions { open: OpenOptions { strict: true, ..Default::default() }, ..Default::default() };
    assert!(doc::load(&f, &strict).is_err());
    // a required one: refused, as made by a newer version
    extra[2].1 = 1;
    let e = load(&join(&extra)).unwrap_err();
    assert!(e.message.contains("newer brightkiln (chunk XTRA)"), "{e}");
    // a newer header or manifest version (2 is a document holding text layers, 2d3; 3 one in linear light, 4a3;
    // 4 one with guides, 5a1; 5 one holding rich text layers, 0.35 6a)
    let mut v6 = cs.clone();
    v6[0].2[0] = 6;
    assert!(load(&join(&v6)).unwrap_err().message.contains("newer brightkiln (version 6)"));
    let m =
        manifest(&cs).replace("\"version\": 1", "\"version\": 6").replace("\"next_id\"", "\"new_key\": 1, \"next_id\"");
    assert!(load(&with_manifest(&cs, &m)).unwrap_err().message.contains("newer brightkiln (manifest version 6)"));
    // an unknown key in a version 1 manifest is an error with its place
    let m = manifest(&cs).replace("\"next_id\"", "\"new_key\": 1, \"next_id\"");
    let e = load(&with_manifest(&cs, &m)).unwrap_err();
    assert!(e.message.starts_with("the manifest: line 7, column 14: "), "{e}");
    assert!(e.message.contains("unknown key \"new_key\""), "{e}");
    // data after the end: a warning
    let mut f = save(&d);
    f.extend_from_slice(b"trailing");
    assert_eq!(load(&f).unwrap().warnings[0].message, "data after the END chunk");
    assert!(doc::load(&f, &strict).is_err());
}

#[test]
fn inconsistent_files_are_refused() {
    let d = sample();
    let cs = split(&save(&d));
    let m = manifest(&cs);
    let bad = |text: String, what: &str| {
        let e = load(&with_manifest(&cs, &text)).unwrap_err();
        assert!(e.message.contains(what), "{what}: {e}");
    };
    assert!(m.contains("\"width\": 300"), "{m}");
    bad(m.replace("\"width\": 300", "\"width\": 301"), "differs from the header");
    bad(m.replace("\"format\": \"brightkiln_image\"", "\"format\": \"other\""), "format is \"other\"");
    bad(m.replace("\"raster\": 1,", "\"raster\": 0,"), "belongs to two layers");
    bad(m.replace("\"rasters\": [", "\"rasters\": [[1, 1], "), "raster");
    bad(m.replace("\"id\": 3,", "\"id\": 1,"), "same id");
    bad(m.replace("\"opacity\": 1.0,", "\"opacity\": 2,"), "opacity");
    // a tile given twice, and a tile of a raster that is not listed
    let tile = cs.iter().position(|c| &c.0 == b"TILE").unwrap();
    let mut twice = cs.clone();
    twice.insert(tile, cs[tile].clone());
    assert!(load(&join(&twice)).unwrap_err().message.contains("given twice"));
    let mut stray = cs.clone();
    stray[tile].2[0..4].copy_from_slice(&999u32.to_le_bytes());
    assert!(load(&join(&stray)).unwrap_err().message.contains("does not list"));
    // a tile that inflates to the wrong size
    let mut short = cs.clone();
    short[tile].2.truncate(20);
    assert!(load(&join(&short)).is_err());
    // no manifest
    let none: Vec<Chunk> = cs.iter().filter(|c| &c.0 != b"MANI").cloned().collect();
    assert!(load(&join(&none)).unwrap_err().message.contains("no MANI"));
}

#[test]
fn limits() {
    let d = random_doc(5, 300, 200, Depth::U8, 6);
    let f = save(&d);
    let lim = |l: Limits| LoadOptions { open: OpenOptions { limits: l, ..Default::default() }, ..Default::default() };
    let e = doc::load(&f, &lim(Limits { max_width: 299, ..Default::default() })).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    assert!(doc::load(&f, &lim(Limits { max_chunk: 100, ..Default::default() })).is_err());
    assert!(doc::load(&f, &lim(Limits { max_metadata: 100, ..Default::default() })).is_err());
    let e = doc::load(&f, &LoadOptions { max_layers: 2, ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    let e = doc::load(&f, &LoadOptions { max_document_bytes: 1000, ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    // groups nested past 64
    let cs = split(&save(&Document::new(1, 1, Depth::U8).unwrap()));
    let mut layer = String::from("{\"id\": 1, \"name\": \"\", \"visible\": true, \"locked\": false, \"opacity\": 1, \"blend\": \"normal\", \"clip\": false, \"group\": {\"pass_through\": false, \"layers\": []}}");
    for i in 2..70 {
        layer = format!("{{\"id\": {i}, \"name\": \"\", \"visible\": true, \"locked\": false, \"opacity\": 1, \"blend\": \"normal\", \"clip\": false, \"group\": {{\"pass_through\": false, \"layers\": [{layer}]}}}}");
    }
    let m = manifest(&cs).replace("\"next_id\": 1", &format!("\"next_id\": 100, \"layers\": [{layer}]"));
    let e = load(&with_manifest(&cs, &m)).unwrap_err();
    assert!(e.message.contains("nest") || e.message.contains("deep"), "{e}");
}

#[test]
fn not_a_document() {
    let e = load(b"hello there, not a file").unwrap_err();
    assert_eq!(e.message, "not a .bkimage file or an image file of a known format");
    assert!(load(&[0x89, b'B', b'K', b'I', 0x0D, 0x0A, 0x1A, 0x0A]).is_err());
}

// ------------------------------------------------------------------ importing

fn encode(r: &Raster, meta: &ImageMeta, e: EncodeOptions) -> Vec<u8> {
    imaging::encode(r, meta, &e).unwrap()
}

#[test]
fn a_still_image_imports_as_one_layer() {
    let r = picture(&mut Lcg(2), 30, 20, Depth::U8, false);
    for e in [EncodeOptions::Png(Default::default()), EncodeOptions::Qoi, EncodeOptions::WebP(Default::default())] {
        let f = encode(&r, &ImageMeta::default(), e.clone());
        let l = load(&f).unwrap();
        assert_eq!(l.format, DocFormat::Image(e.format()));
        let d = &l.document;
        assert_eq!((d.layers().len(), d.layers()[0].name.as_str(), d.depth()), (1, "Background", Depth::U8));
        let want = imaging::decode(&f, &Default::default()).unwrap().raster;
        let want = want.convert(d.format(), &Default::default()).unwrap();
        let brightkiln::imaging::doc::Content::Pixels { raster, .. } = &d.layers()[0].content else { panic!() };
        assert_eq!(raster, &want);
    }
    // 16 bits stay 16; float comes in as 16 bits with a warning
    let r16 = picture(&mut Lcg(2), 30, 20, Depth::U16, false);
    assert_eq!(
        load(&encode(&r16, &Default::default(), EncodeOptions::Png(Default::default()))).unwrap().document.depth(),
        Depth::U16
    );
    let l = load(&encode(&r, &Default::default(), EncodeOptions::Pfm)).unwrap();
    assert_eq!((l.document.depth(), l.warnings.len()), (Depth::U16, 1));
}

#[test]
fn an_upright_jpeg_comes_in_turned() {
    let r = picture(&mut Lcg(3), 16, 8, Depth::U8, false);
    let meta = ImageMeta { orientation: Orientation::Rotate90, ..Default::default() };
    let f = encode(&r, &meta, EncodeOptions::Jpeg(Default::default()));
    let d = load(&f).unwrap().document;
    assert_eq!((d.width(), d.height(), d.meta().orientation), (8, 16, Orientation::Normal));
    let o = LoadOptions { open: OpenOptions { apply_orientation: false, ..Default::default() }, ..Default::default() };
    assert_eq!(doc::load(&f, &o).unwrap().document.width(), 16);
}

#[test]
fn animation_frames_become_layers() {
    let mut a = AnimatedRaster::new(6, 4);
    for i in 0..3u32 {
        let mut f = Raster::new(3, 2, PixelFormat::RGBA8).unwrap();
        f.fill([i as f32 / 2.0, 0.5, 0.0, 1.0]);
        let mut fr = AnimFrame::new(f, Delay::from_ms(40 * (i + 1)));
        fr.x = i;
        a.frames.push(fr);
    }
    for e in [
        EncodeOptions::Gif(Default::default()),
        EncodeOptions::Png(Default::default()),
        EncodeOptions::WebP(Default::default()),
    ] {
        let f = imaging::encode_animated(&a, &e).unwrap();
        let back = imaging::decode_animated(&f, &Default::default()).unwrap().animation;
        let l = load(&f).unwrap();
        let d = &l.document;
        let names: Vec<&str> = d.layers().iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Frame 1 (40 ms)", "Frame 2 (80 ms)", "Frame 3 (120 ms)"], "{:?}", e.format());
        assert_eq!(d.layers().iter().map(|l| l.visible).collect::<Vec<_>>(), [true, false, false]);
        let canvases: Vec<Raster> = back.canvases(&Default::default()).unwrap().map(Result::unwrap).collect();
        for (layer, c) in d.layers().iter().zip(&canvases) {
            let brightkiln::imaging::doc::Content::Pixels { raster, .. } = &layer.content else { panic!() };
            assert_eq!(raster, c);
        }
        assert_eq!(d.flatten(&Default::default()).unwrap(), canvases[0]);
        let one = LoadOptions { frames_as_layers: false, ..Default::default() };
        assert_eq!(doc::load(&f, &one).unwrap().document.layers().len(), 1);
    }
}

#[test]
fn tiff_pages_become_layers() {
    let a = picture(&mut Lcg(4), 10, 8, Depth::U8, false);
    let b = picture(&mut Lcg(5), 5, 12, Depth::U16, false);
    let m = ImageMeta::default();
    let f = imaging::tiff::encode_pages(&[(&a, &m), (&b, &m)], &Default::default()).unwrap();
    let d = load(&f).unwrap().document;
    assert_eq!((d.width(), d.height(), d.depth()), (10, 8, Depth::U16));
    assert_eq!(
        d.layers().iter().map(|l| (l.name.as_str(), l.visible)).collect::<Vec<_>>(),
        [("Page 1", true), ("Page 2", false)]
    );
    let one = LoadOptions {
        frames_as_layers: false,
        open: OpenOptions { page: 1, ..Default::default() },
        ..Default::default()
    };
    let d = doc::load(&f, &one).unwrap().document;
    assert_eq!((d.width(), d.layers().len()), (5, 1));
}

#[test]
fn import_limits_and_cancel() {
    let mut a = AnimatedRaster::new(100, 100);
    for _ in 0..4 {
        a.frames.push(AnimFrame::new(Raster::new(100, 100, PixelFormat::RGBA8).unwrap(), Delay::from_ms(10)));
    }
    a.frames[1].raster.fill([1.0, 0.0, 0.0, 1.0]);
    let f = imaging::encode_animated(&a, &EncodeOptions::Gif(Default::default())).unwrap();
    let e = doc::load(&f, &LoadOptions { max_document_bytes: 100_000, ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let e = doc::load(&f, &LoadOptions { cancel: Some(stop), ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
}

// ------------------------------------------------------------------ exporting

#[test]
fn export_through_every_codec() {
    for depth in [Depth::U8, Depth::U16] {
        let d = random_doc(11, 40, 30, depth, 4);
        let flat = d.flatten(&Default::default()).unwrap();
        for &f in Format::all() {
            if !f.can_encode() {
                continue;
            }
            let o = ExportOptions { encode: EncodeOptions::for_format(f).unwrap(), ..Default::default() };
            let file = d.export(&o).unwrap();
            let upright = OpenOptions { apply_orientation: false, ..Default::default() };
            let back = imaging::decode(&file, &upright).unwrap();
            assert_eq!((back.format, back.raster.width(), back.raster.height()), (f, 40, 30));
        }
        // PNG keeps the flattened pixels exactly
        let png = d.export(&ExportOptions::default()).unwrap();
        let back = imaging::decode(&png, &Default::default()).unwrap().raster;
        assert_eq!(back.convert(flat.format(), &Default::default()).unwrap(), flat);
        // PFM has no alpha: flattened onto white
        let pfm = d.export(&ExportOptions { encode: EncodeOptions::Pfm, ..Default::default() }).unwrap();
        let white = d
            .export(&ExportOptions { encode: EncodeOptions::Pfm, background: Some([255; 3]), ..Default::default() })
            .unwrap();
        assert_eq!(pfm, white);
    }
}

#[test]
fn export_onto_a_background() {
    let mut d = Document::new(2, 1, Depth::U16).unwrap();
    let px = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 0, 0]).unwrap();
    d.push(Layer::pixels("clear", px)).unwrap();
    let o = ExportOptions { background: Some([10, 20, 30]), ..Default::default() };
    let back = imaging::decode(&d.export(&o).unwrap(), &Default::default()).unwrap().raster;
    assert_eq!(back.get_pixel(1, 0).unwrap(), [10.0 / 255.0, 20.0 / 255.0, 30.0 / 255.0, 1.0]);
    let t = Tmp::new("export");
    let p = t.0.join("flat.png");
    d.export_to(&p, &o).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), d.export(&o).unwrap());
}

#[test]
fn each_layer_to_its_own_file() {
    let mut d = Document::new(20, 10, Depth::U8).unwrap();
    let solid = |w, h| {
        let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
        r.fill([1.0, 0.0, 0.0, 1.0]);
        r
    };
    d.push(Layer::pixels("Sky", solid(20, 10))).unwrap();
    let g = d.push(Layer::group("Hills/far")).unwrap();
    let mut hidden = Layer::pixels_at("sky", solid(4, 4), -2, 8);
    hidden.visible = false;
    hidden.blend = imaging::composite::BlendMode::Multiply;
    d.insert(Some(g), 0, hidden).unwrap();
    d.insert(Some(g), 1, Layer::adjustment("warm", doc_fix::adjustment(&mut Lcg(1)))).unwrap();
    d.push(Layer::group("empty")).unwrap();

    let files = d.export_layers(&Default::default()).unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["001-Sky.png", "002-sky.png"]);
    let o = LayerExportOptions { names: "{index:3}_{name}_{id}".into(), ..Default::default() };
    let names: Vec<String> = d.export_layers(&o).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["001_Sky_1", "002_sky_3"].map(|s| format!("{s}.png")));
    // the hidden, multiplied layer drawn alone: visible, normal, cut to the canvas (or its own rectangle)
    let r = imaging::decode(&files[1].data, &Default::default()).unwrap().raster;
    assert_eq!((r.width(), r.height(), r.get_pixel(0, 9).unwrap()), (20, 10, [1.0, 0.0, 0.0, 1.0]));
    let trim = LayerExportOptions { trim: true, names: "{name}".into(), ..Default::default() };
    let files = d.export_layers(&trim).unwrap();
    let r = imaging::decode(&files[1].data, &Default::default()).unwrap().raster;
    assert_eq!((files[1].name.as_str(), r.width(), r.height()), ("sky-2.png", 4, 4));
    // groups as one file each; an empty group has no rectangle when trimmed
    let groups = LayerExportOptions { groups: true, names: "{name}".into(), ..Default::default() };
    let names: Vec<String> = d.export_layers(&groups).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["Sky.png", "Hills_far.png", "empty.png"]);
    let names: Vec<String> = d
        .export_layers(&LayerExportOptions { trim: true, ..groups.clone() })
        .unwrap()
        .into_iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(names, ["Sky.png", "Hills_far.png"]);
    let visible = LayerExportOptions { hidden: false, ..Default::default() };
    assert_eq!(d.export_layers(&visible).unwrap().len(), 1);
    // to a folder
    let t = Tmp::new("layers");
    let dir = t.0.join("out");
    let paths =
        d.export_layers_to(&dir, &LayerExportOptions { encode: EncodeOptions::Qoi, ..Default::default() }).unwrap();
    assert_eq!(paths, [dir.join("001-Sky.qoi"), dir.join("002-sky.qoi")]);
    assert!(paths.iter().all(|p| p.exists()));
    // templates are checked
    for bad in ["", "{nmae}", "a/b", "{index:0}", "{index", "x}"] {
        let o = LayerExportOptions { names: bad.into(), ..Default::default() };
        assert_eq!(d.export_layers(&o).unwrap_err().kind, ErrorKind::Invalid, "{bad}");
    }
}

#[test]
fn file_names_are_made_safe() {
    let mut d = Document::new(2, 2, Depth::U8).unwrap();
    for n in ["CON", "a:b*c?", " .dots. ", "", "…long".repeat(40).as_str()] {
        d.push(Layer::pixels(n, Raster::new(1, 1, PixelFormat::RGBA8).unwrap())).unwrap();
    }
    let o = LayerExportOptions { names: "{name}".into(), ..Default::default() };
    let names: Vec<String> = d.export_layers(&o).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(&names[..4], ["_CON.png", "a_b_c_.png", "dots.png", "layer.png"]);
    assert_eq!(names[4].chars().count(), 124);
}

#[test]
fn option_texts_round_trip() {
    let s = SaveOptions::from_text(r#"{"preview": 64, "level": 3}"#).unwrap();
    assert_eq!(SaveOptions::from_text(&s.to_text().unwrap()).unwrap().preview, Preview::Thumbnail(64));
    assert!(SaveOptions::from_text(r#"{"level": 12}"#).is_err());
    assert!(SaveOptions::from_text(r#"{"preview": 0}"#).is_err());
    let l = LoadOptions::from_text(r#"{"limits": {"max_width": 9}, "max_document_bytes": 5}"#).unwrap();
    assert_eq!((l.open.limits.max_width, l.max_document_bytes), (9, 5));
    let e = ExportOptions::from_text(r#"{"format": {"jpeg": {"quality": 50}}}"#).unwrap();
    assert_eq!(e.to_text().unwrap(), r#"{"format": {"jpeg": {"quality": 50}}}"#);
    let x = LayerExportOptions::from_text(r#"{"groups": true, "hidden": false}"#).unwrap();
    assert_eq!(x.to_text().unwrap(), r#"{"groups": true, "hidden": false}"#);
    assert_eq!(LayerExportOptions::default().to_text().unwrap(), "{}");
}

#[test]
fn an_adjustment_whose_values_its_step_refuses_is_refused_when_added() {
    // 1a let one in, and the document could then be neither drawn nor saved
    use brightkiln::imaging::adjust::WhiteBalance;
    use brightkiln::imaging::batch::Step;
    let mut d = Document::new(2, 2, Depth::U8).unwrap();
    let bad = Step::WhiteBalance(WhiteBalance { temperature: 0.3, ..Default::default() });
    let e = d.push(Layer::adjustment("wb", bad.clone())).unwrap_err();
    assert_eq!(e.message, "white balance temperatures are 1667..=25000 K and tint -1..=1");
    let id = d.push(Layer::adjustment("wb", Step::Invert(Default::default()))).unwrap();
    assert!(d.edit(id, |l| l.content = brightkiln::imaging::doc::Content::Adjustment(bad)).is_err());
    assert!(d.flatten(&Default::default()).is_ok());
}

//! The imaging operations through C against Rust: every step given as text to `bk_img_apply` gives the Rust
//! step's bytes, metadata and errors on rasters of several formats; pictures come from a sources handle only;
//! orient and auto_orient match; the control's cancel flag stops a long step while it runs; step text errors
//! carry their place; and every call checks its handles, pointers and lengths.

use brightkiln::imaging::batch::{LoadOptions, Pipeline, Sources, Step};
use brightkiln::imaging::{self, Depth, EncodeOptions, ImageMeta, Mode, Orientation, PixelFormat, Raster};
use brightkiln::*;
use proptest::prelude::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

fn grab(mut f: impl FnMut(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut n = 0;
    ok(f(null_mut(), 0, &mut n));
    let mut buf = vec![0u8; n];
    let mut m = 0;
    ok(f(buf.as_mut_ptr(), n, &mut m));
    assert_eq!(m, n);
    String::from_utf8(buf).unwrap()
}

fn error_kind() -> u32 {
    let (mut k, mut has, mut off) = (0, 0u8, 0u64);
    unsafe { bk_img_error(&mut k, &mut has, &mut off) };
    k
}

fn c_fmt(f: PixelFormat) -> BkImgPixelFormat {
    let mode = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed, Mode::Cmyk]
        .iter()
        .position(|m| *m == f.mode)
        .unwrap() as u32;
    let depth = [Depth::U8, Depth::U16, Depth::F32].iter().position(|d| *d == f.depth).unwrap() as u32;
    let space = if f.space == imaging::ColorSpace::Srgb { BK_IMG_SPACE_SRGB } else { BK_IMG_SPACE_LINEAR };
    BkImgPixelFormat { mode, depth, space }
}

fn pixel_format(f: &BkImgPixelFormat) -> PixelFormat {
    let mode = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed, Mode::Cmyk][f.mode as usize];
    let depth = [Depth::U8, Depth::U16, Depth::F32][f.depth as usize];
    let space = [imaging::ColorSpace::Srgb, imaging::ColorSpace::Linear][f.space as usize];
    PixelFormat { mode, depth, space }
}

fn c_raster(r: &Raster) -> *mut BkImgRaster {
    let f = c_fmt(r.format());
    let b = r.to_bytes();
    let mut h = null_mut();
    ok(unsafe { bk_img_raster_from_bytes(r.width(), r.height(), &f, b.as_ptr(), b.len(), 0, &mut h) });
    if !r.palette().is_empty() {
        let flat: Vec<u8> = r.palette().iter().flatten().copied().collect();
        ok(unsafe { bk_img_raster_set_palette(h, flat.as_ptr(), r.palette().len()) });
    }
    h
}

fn rust_raster(h: *const BkImgRaster) -> Raster {
    let (mut w, mut hh) = (0, 0);
    let mut f = BkImgPixelFormat { mode: 0, depth: 0, space: 0 };
    ok(unsafe { bk_img_raster_info(h, &mut w, &mut hh, &mut f) });
    let mut size = 0u64;
    ok(unsafe { bk_img_raster_byte_size(h, &mut size) });
    let mut b = vec![0u8; size as usize];
    ok(unsafe { bk_img_raster_read(h, null(), &f, b.as_mut_ptr(), b.len(), 0) });
    let mut r = Raster::from_bytes(w, hh, pixel_format(&f), &b).unwrap();
    let mut n = 0;
    ok(unsafe { bk_img_raster_palette(h, null_mut(), 0, &mut n) });
    if n > 0 {
        let mut p = vec![0u8; n * 4];
        ok(unsafe { bk_img_raster_palette(h, p.as_mut_ptr(), n, &mut n) });
        r.set_palette(p.as_chunks::<4>().0.to_vec()).unwrap();
    }
    r
}

/// Metadata compared through a PNG written with it (PNG keeps every field a step changes).
fn meta_png(m: *const BkImgMeta) -> Vec<u8> {
    let r = c_raster(&Raster::new(1, 1, PixelFormat::RGBA8).unwrap());
    let (p, n) = s(r#"{"png": {}}"#);
    let (mut d, mut len) = (null_mut(), 0usize);
    ok(unsafe { bk_img_encode(r, m, p, n, null(), &mut d, &mut len) });
    let v = unsafe { std::slice::from_raw_parts(d, len) }.to_vec();
    unsafe { bk_buffer_free(d, len) };
    ok(unsafe { bk_img_raster_free(r) });
    v
}

fn rust_meta_png(m: &ImageMeta) -> Vec<u8> {
    let o = EncodeOptions::from_text(r#"{"png": {}}"#).unwrap();
    imaging::encode(&Raster::new(1, 1, PixelFormat::RGBA8).unwrap(), m, &o).unwrap()
}

fn photo(w: u32, h: u32) -> Raster {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&[(x * 7 + y) as u8, (y * 11) as u8, (x * y) as u8, 255u8.wrapping_sub((x * 3) as u8)]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &v).unwrap()
}

fn grey16(w: u32, h: u32) -> Raster {
    let mut v = Vec::new();
    for i in 0..(w * h) {
        v.extend_from_slice(&((i * 257) as u16).to_ne_bytes());
    }
    Raster::from_bytes(w, h, PixelFormat::GREY16, &v).unwrap()
}

fn indexed(w: u32, h: u32) -> Raster {
    let data: Vec<u8> = (0..(w * h)).map(|i| (i % 5) as u8).collect();
    let mut r = Raster::from_bytes(w, h, PixelFormat::new(Mode::Indexed, Depth::U8), &data).unwrap();
    r.set_palette(vec![[0, 0, 0, 255], [255, 0, 0, 255], [0, 255, 0, 128], [0, 0, 255, 0], [9, 9, 9, 255]]).unwrap();
    r
}

/// One text for every step name (two for `meta`), naming the pictures `logo`, `mask`, `grey` and the bytes `icc`.
const STEPS: &[&str] = &[
    r#"{"auto_orient": {}}"#,
    r#"{"orient": {"orientation": "rotate90"}}"#,
    r#"{"rotate": {"degrees": 17.5, "sampler": "bilinear"}}"#,
    r#"{"crop": {"rect": [2, 3, 10, 8]}}"#,
    r#"{"pad": {"left": 1, "top": 2, "right": 3, "bottom": 4, "edge": {"constant": [1, 0, 0, 1]}}}"#,
    r#"{"pad_to": {"width": 40, "height": 30, "anchor": "top_left", "edge": "mirror"}}"#,
    r#"{"resize": {"long_edge": 20, "sampler": "mitchell"}}"#,
    r#"{"gaussian_blur": {"sigma_x": 1.5, "sigma_y": 0.5}}"#,
    r#"{"box_blur": {"radius_x": 2}}"#,
    r#"{"sharpen": {"amount": 0.7}}"#,
    r#"{"unsharp_mask": {"amount": 1.2, "sigma": 1.5, "threshold": 0.01}}"#,
    r#"{"convolve": {"kernel": {"width": 3, "height": 1, "weights": [0.25, 0.5, 0.25]}}}"#,
    r#"{"median": {"radius": 1, "shape": "disk"}}"#,
    r#"{"morphology": {"op": "erode", "radius": 2}}"#,
    r#"{"add_noise": {"kind": {"gaussian": {"sigma": 0.1}}, "seed": 7}}"#,
    r#"{"detect_edges": {"operator": "scharr"}}"#,
    r#"{"brightness_contrast": {"brightness": 0.1, "contrast": 1.3}}"#,
    r#"{"exposure": {"stops": 0.5}}"#,
    r#"{"gamma": {"gamma": 2.2}}"#,
    r#"{"levels": {"master": {"in_black": 0.1, "in_white": 0.9, "gamma": 1.2}}}"#,
    r#"{"curves": {"red": [[0, 0], [0.5, 0.6], [1, 1]]}}"#,
    r#"{"invert": {}}"#,
    r#"{"posterize": {"levels": 3}}"#,
    r#"{"threshold": {"level": 0.4}}"#,
    r#"{"hsl": {"hue": 30, "saturation": 1.2}}"#,
    r#"{"vibrance": {"amount": 0.5}}"#,
    r#"{"color_balance": {"midtones": [0.1, 0, -0.1]}}"#,
    r#"{"white_balance": {"temperature": 4500}}"#,
    r#"{"greyscale": {}}"#,
    r#"{"channel_mixer": {"matrix": [[0, 1, 0, 0, 0], [1, 0, 0, 0, 0], [0, 0, 1, 0, 0], [0, 0, 0, 1, 0]]}}"#,
    r#"{"auto_levels": {"clip": 0.01}}"#,
    r#"{"auto_contrast": {}}"#,
    r#"{"equalize": {"by": "luma"}}"#,
    r#"{"set_alpha": {"value": 0.5}}"#,
    r#"{"multiply_alpha": {"factor": 0.5}}"#,
    r#"{"overlay": {"image": "logo", "anchor": "bottom_right", "margin": [1, 1], "opacity": 0.7, "mask": {"image": "mask"}}}"#,
    r#"{"convert": {"format": {"mode": "grey", "depth": "u16"}}}"#,
    r#"{"quantize": {"colors": 8, "dither": {"diffusion": {"kernel": "atkinson", "serpentine": true}}}}"#,
    r#"{"transform": {"moves": [{"rotate": 15}, {"scale": [1.2, 0.8]}], "sampler": "catmull_rom"}}"#,
    r#"{"resize_by": {"sx": 0.6, "sy": 1.4}}"#,
    r#"{"crop_subpixel": {"x": 1.25, "y": 0.5, "width": 12, "height": 9}}"#,
    r#"{"alpha_to_grey": {}}"#,
    r#"{"alpha_from_grey": {"grey": "grey"}}"#,
    r#"{"meta": {"set_text": {"key": "Title", "value": "x"}}}"#,
    r#"{"meta": {"set_icc": {"file": "icc", "name": "mine"}}}"#,
    r#"{"project": {"matrix": [1, 0.1, 0, 0, 1, 0, 0.002, 0.001, 1], "sampler": "mitchell"}}"#,
    r#"{"convert_profile": {"to": "display_p3", "assume": "linear_srgb"}}"#,
    r#"{"convert_profile": {"to": "srgb", "source": "display_p3", "embed": false, "keep_unsupported": true}}"#,
];

struct Pics {
    logo: Raster,
    mask: Raster,
    grey: Raster,
    icc: Vec<u8>,
}

fn pics(w: u32, h: u32) -> Pics {
    let mut logo = Raster::new(5, 3, PixelFormat::RGBA8).unwrap();
    logo.fill([0.2, 0.4, 0.6, 0.8]);
    let mut mask = Raster::new(5, 3, PixelFormat::GREY8).unwrap();
    mask.set_pixel(1, 1, [1.0; 4]);
    let mut grey = Raster::new(w, h, PixelFormat::GREY8).unwrap();
    for y in 0..h {
        for x in 0..w {
            grey.set_pixel(x, y, [((x + y) % 4) as f32 / 3.0; 4]);
        }
    }
    let icc = (0..300u32).map(|v| (v * 13 % 256) as u8).collect();
    Pics { logo, mask, grey, icc }
}

fn c_sources(p: &Pics) -> *mut BkImgSources {
    let mut h = null_mut();
    ok(unsafe { bk_img_sources_new(&mut h) });
    for (name, r) in [("logo", &p.logo), ("mask", &p.mask), ("grey", &p.grey)] {
        let c = c_raster(r);
        let (n, l) = s(name);
        ok(unsafe { bk_img_sources_add_image(h, n, l, c) });
        ok(unsafe { bk_img_raster_free(c) });
    }
    let (n, l) = s("icc");
    ok(unsafe { bk_img_sources_add_bytes(h, n, l, p.icc.as_ptr(), p.icc.len()) });
    h
}

fn rust_sources(p: &Pics) -> Sources {
    let mut src = Sources::default();
    src.image("logo", &p.logo);
    src.image("mask", &p.mask);
    src.image("grey", &p.grey);
    src.bytes("icc", &p.icc);
    src
}

/// The Rust result of one step: the pipeline of that step, its error without the `step 0 (name): ` prefix.
fn rust_apply(text: &str, r: &Raster, m: &ImageMeta, src: &Sources) -> Result<(Raster, ImageMeta), String> {
    let mut src = src.clone();
    let st = Step::from_text(text, &LoadOptions::default(), &mut src).unwrap_or_else(|e| panic!("{text}: {e}"));
    let name = st.name().to_string();
    match Pipeline::new().then(st).apply(r, m, &Default::default()) {
        Ok(a) => Ok((a.raster, a.meta)),
        Err(e) => {
            let msg = e.to_string();
            Err(msg.strip_prefix(&format!("step 0 ({name}): ")).unwrap_or(&msg).to_string())
        }
    }
}

fn c_apply(
    r: *const BkImgRaster,
    m: *const BkImgMeta,
    text: &str,
    src: *const BkImgSources,
) -> Result<BkImgImage, (i32, String)> {
    let (p, n) = s(text);
    let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
    let code = unsafe { bk_img_apply(r, m, p, n, src, null(), &mut out) };
    if code == BK_OK {
        Ok(out)
    } else {
        assert!(out.raster.is_null() && out.meta.is_null());
        Err((code, message()))
    }
}

#[test]
fn every_step_through_c_is_the_rust_step() {
    let _g = serial();
    let (r0, m0, s0) = (bk_img_raster_live_handles(), bk_img_meta_live_handles(), bk_img_sources_live_handles());
    let mut names = std::collections::HashSet::new();
    let mut ran = 0;
    for img in [photo(23, 17), grey16(19, 13), indexed(16, 9)] {
        let p = pics(img.width(), img.height());
        let (csrc, rsrc) = (c_sources(&p), rust_sources(&p));
        let mut meta = ImageMeta { orientation: Orientation::Rotate90, ..ImageMeta::default() };
        meta.text.push(imaging::TextEntry::new("Title", "old"));
        let cr = c_raster(&img);
        // the metadata handle, made through decoding a PNG written with the Rust metadata
        let png = rust_meta_png(&meta);
        let mut dec = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
        let (op, on) = s(r#"{"apply_orientation": false}"#);
        ok(unsafe { bk_img_decode(png.as_ptr(), png.len(), op, on, null(), &mut dec) });
        ok(unsafe { bk_img_raster_free(dec.raster) });
        let rmeta = imaging::decode(&png, &imaging::OpenOptions::from_text(r#"{"apply_orientation": false}"#).unwrap())
            .unwrap()
            .meta;
        for text in STEPS {
            let want = rust_apply(text, &img, &rmeta, &rsrc);
            let got = c_apply(cr, dec.meta, text, csrc);
            match (want, got) {
                (Ok((wr, wm)), Ok(o)) => {
                    assert_eq!(rust_raster(o.raster), wr, "{text} on {:?}", img.format());
                    assert_eq!(meta_png(o.meta), rust_meta_png(&wm), "{text}");
                    ok(unsafe { bk_img_raster_free(o.raster) });
                    ok(unsafe { bk_img_meta_free(o.meta) });
                    ran += 1;
                }
                (Err(w), Err((code, msg))) => {
                    assert_eq!(msg, w, "{text}");
                    assert!(code < 0);
                }
                (w, g) => panic!("{text} on {:?}: Rust {:?}, C {:?}", img.format(), w.map(|_| ()), g.map(|_| ())),
            }
            names.insert(text.split('"').nth(1).unwrap().to_string());
        }
        // the input is unchanged
        assert_eq!(rust_raster(cr), img);
        ok(unsafe { bk_img_raster_free(cr) });
        ok(unsafe { bk_img_meta_free(dec.meta) });
        ok(unsafe { bk_img_sources_free(csrc) });
    }
    assert!(ran > 100, "{ran}");
    assert_eq!(names.len(), bk_img_step_count());
    for i in 0..bk_img_step_count() {
        let n = grab(|b, c, l| unsafe { bk_img_step_name(i, b, c, l) });
        assert!(names.contains(&n), "{n}");
    }
    assert_eq!(unsafe { bk_img_step_name(bk_img_step_count(), null_mut(), 0, null_mut()) }, BK_ERR_INVALID);
    assert_eq!((bk_img_raster_live_handles(), bk_img_meta_live_handles(), bk_img_sources_live_handles()), (r0, m0, s0));
}

#[test]
fn null_metadata_is_empty_and_auto_orient_and_orient_match() {
    let _g = serial();
    let img = photo(11, 7);
    let cr = c_raster(&img);
    for e in 1..=8u32 {
        let mut o = null_mut();
        ok(unsafe { bk_img_orient(cr, e, &mut o) });
        let want = img.orient(Orientation::from_exif(e as u16).unwrap()).unwrap();
        assert_eq!(rust_raster(o), want);
        ok(unsafe { bk_img_raster_free(o) });
        let m = ImageMeta { orientation: Orientation::from_exif(e as u16).unwrap(), ..ImageMeta::default() };
        let png = rust_meta_png(&m);
        let mut dec = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
        let (op, on) = s(r#"{"apply_orientation": false}"#);
        ok(unsafe { bk_img_decode(png.as_ptr(), png.len(), op, on, null(), &mut dec) });
        let rm = imaging::decode(&png, &imaging::OpenOptions::from_text(r#"{"apply_orientation": false}"#).unwrap())
            .unwrap()
            .meta;
        let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
        ok(unsafe { bk_img_auto_orient(cr, dec.meta, &mut out) });
        let (wr, wm) = imaging::auto_orient(&img, &rm).unwrap();
        assert_eq!(rust_raster(out.raster), wr);
        assert_eq!(meta_png(out.meta), rust_meta_png(&wm));
        for h in [out.raster, dec.raster] {
            ok(unsafe { bk_img_raster_free(h) });
        }
        for h in [out.meta, dec.meta] {
            ok(unsafe { bk_img_meta_free(h) });
        }
    }
    for bad in [0, 9, u32::MAX] {
        let mut o = null_mut();
        assert_eq!(unsafe { bk_img_orient(cr, bad, &mut o) }, BK_ERR_INVALID);
        assert!(o.is_null());
    }
    // null metadata: empty metadata in, the step's metadata out
    let o = c_apply(cr, null(), r#"{"auto_orient": {}}"#, null()).unwrap();
    assert_eq!(rust_raster(o.raster), img);
    assert_eq!(meta_png(o.meta), rust_meta_png(&imaging::auto_orient(&img, &ImageMeta::default()).unwrap().1));
    ok(unsafe { bk_img_raster_free(o.raster) });
    ok(unsafe { bk_img_meta_free(o.meta) });
    let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
    ok(unsafe { bk_img_auto_orient(cr, null(), &mut out) });
    ok(unsafe { bk_img_raster_free(out.raster) });
    ok(unsafe { bk_img_meta_free(out.meta) });
    ok(unsafe { bk_img_raster_free(cr) });
}

#[test]
fn pictures_come_from_the_sources_only() {
    let _g = serial();
    let img = photo(9, 6);
    let cr = c_raster(&img);
    // no sources: the name is an error naming it, of kind text, with its place
    let (code, msg) = c_apply(cr, null(), r#"{"alpha_from_grey": {"grey": "g.png"}}"#, null()).unwrap_err();
    assert_eq!(code, BK_ERR_INVALID);
    assert_eq!(error_kind(), BK_IMG_E_TEXT);
    assert!(msg.contains("no picture or data named \"g.png\" was given"), "{msg}");
    let (mut line, mut col) = (0u32, 0u32);
    assert!(unsafe { bk_data_error_position(&mut line, &mut col, null_mut()) } >= 0);
    assert_eq!((line, col), (1, 30));
    // a file that exists on disk is not read either
    let dir = std::env::temp_dir().join(format!("bk_ops_{}_{}", std::process::id(), line!()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("g.qoi");
    std::fs::write(&path, imaging::encode(&img, &ImageMeta::default(), &EncodeOptions::Qoi).unwrap()).unwrap();
    let t = format!(r#"{{"alpha_from_grey": {{"grey": {:?}}}}}"#, path.to_str().unwrap());
    assert!(c_apply(cr, null(), &t, null()).unwrap_err().1.contains("was given"));
    std::fs::remove_dir_all(&dir).unwrap();
    // added, replaced, counted, cleared
    let mut src = null_mut();
    ok(unsafe { bk_img_sources_new(&mut src) });
    let mut g1 = Raster::new(9, 6, PixelFormat::GREY8).unwrap();
    g1.fill([0.5; 4]);
    let mut g2 = g1.clone();
    g2.fill([0.25; 4]);
    let (n, l) = s("g.png");
    for g in [&g1, &g2] {
        let c = c_raster(g);
        ok(unsafe { bk_img_sources_add_image(src, n, l, c) });
        ok(unsafe { bk_img_raster_free(c) });
    }
    let mut count = 0;
    ok(unsafe { bk_img_sources_count(src, &mut count) });
    assert_eq!(count, 1);
    let o = c_apply(cr, null(), r#"{"alpha_from_grey": {"grey": "g.png"}}"#, src).unwrap();
    assert_eq!(rust_raster(o.raster), imaging::adjust::alpha_from_grey(&img, &g2, &Default::default()).unwrap());
    ok(unsafe { bk_img_raster_free(o.raster) });
    ok(unsafe { bk_img_meta_free(o.meta) });
    // normal form: pictures by their names
    let t = r#"{ "alpha_from_grey" : {"grey": "g.png", "light": "auto"} }"#;
    let (p, pl) = s(t);
    let norm = grab(|b, c, len| unsafe { bk_img_step_normalize(p, pl, src, b, c, len) });
    assert_eq!(norm, r#"{"alpha_from_grey": {"grey": "g.png"}}"#);
    ok(unsafe { bk_img_sources_clear(src) });
    ok(unsafe { bk_img_sources_count(src, &mut count) });
    assert_eq!(count, 0);
    // empty and bad names, bad handles
    assert_eq!(unsafe { bk_img_sources_add_image(src, n, 0, cr) }, BK_ERR_INVALID);
    let bad = [0xffu8, 0xfe];
    assert_eq!(
        unsafe { bk_img_sources_add_bytes(src, bad.as_ptr() as *const c_char, 2, bad.as_ptr(), 2) },
        BK_ERR_INVALID
    );
    assert_eq!(unsafe { bk_img_sources_add_image(src, n, l, null()) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_sources_add_bytes(src, n, l, null(), 3) }, BK_ERR_NULL);
    ok(unsafe { bk_img_sources_free(src) });
    assert_eq!(unsafe { bk_img_sources_count(src, &mut count) }, BK_ERR_HANDLE);
    assert_eq!(c_apply(cr, null(), r#"{"invert": {}}"#, src).unwrap_err().0, BK_ERR_HANDLE);
    ok(unsafe { bk_img_sources_free(null_mut()) });
    ok(unsafe { bk_img_raster_free(cr) });
}

#[test]
fn text_and_argument_errors() {
    let _g = serial();
    let cr = c_raster(&photo(5, 4));
    let r0 = bk_img_raster_live_handles();
    for (t, msg, line_col) in [
        (r#"{"gaussian_blur": {"sigma": 2}}"#, "unknown key \"sigma\"", (1, 29)),
        (r#"{"blur": {}}"#, "unknown step \"blur\"", (1, 1)),
        (r#"{"resize_by": {"sx": 0, "sy": 1}}"#, "scale factors must be finite and positive", (1, 22)),
        ("{\"crop\": {\n\"rect\": [0, 0, 0, 1]}}", "the crop region holds no part of the image", (2, 9)),
        ("[1, 2]", "a step", (1, 1)),
        ("{", "", (0, 0)),
    ] {
        let (code, m) = c_apply(cr, null(), t, null()).unwrap_err();
        assert_eq!(code, BK_ERR_INVALID, "{t}");
        assert_eq!(error_kind(), BK_IMG_E_TEXT, "{t}");
        assert!(m.contains(msg), "{t}: {m}");
        if line_col.0 > 0 {
            let (mut line, mut col) = (0u32, 0u32);
            assert!(unsafe { bk_data_error_position(&mut line, &mut col, null_mut()) } >= 0);
            assert_eq!((line, col), line_col, "{t}: {m}");
        }
    }
    // the operation's own errors: kind and message as in Rust
    let (code, m) = c_apply(cr, null(), r#"{"crop": {"rect": [50, 0, 5, 5]}}"#, null()).unwrap_err();
    assert_eq!((code, error_kind()), (BK_ERR_INVALID, BK_IMG_E_INVALID));
    assert_eq!(m, "the crop region holds no part of the image");
    let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
    let (p, n) = s(r#"{"invert": {}}"#);
    assert_eq!(unsafe { bk_img_apply(cr, null(), p, 0, null(), null(), &mut out) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_apply(cr, null(), null(), 5, null(), null(), &mut out) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_apply(cr, null(), p, n, null(), null(), null_mut()) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_apply(null(), null(), p, n, null(), null(), &mut out) }, BK_ERR_NULL);
    let bad = [b'{', 0xff, b'}'];
    assert_eq!(
        unsafe { bk_img_apply(cr, null(), bad.as_ptr() as *const c_char, 3, null(), null(), &mut out) },
        BK_ERR_INVALID
    );
    let mut dead = null_mut();
    ok(unsafe { bk_img_raster_clone(cr, &mut dead) });
    ok(unsafe { bk_img_raster_free(dead) });
    assert_eq!(unsafe { bk_img_apply(dead, null(), p, n, null(), null(), &mut out) }, BK_ERR_HANDLE);
    assert_eq!(
        unsafe { bk_img_apply(cr, DEAD_HANDLE as *const BkImgMeta, p, n, null(), null(), &mut out) },
        BK_ERR_HANDLE
    );
    assert_eq!(
        unsafe { bk_img_apply(cr, null(), p, n, null(), DEAD_HANDLE as *const BkControl, &mut out) },
        BK_ERR_HANDLE
    );
    assert_eq!(unsafe { bk_img_auto_orient(cr, null(), null_mut()) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_orient(cr, 1, null_mut()) }, BK_ERR_NULL);
    assert!(out.raster.is_null());
    assert_eq!(bk_img_raster_live_handles(), r0);
    let (p, n) = s("{");
    assert_eq!(unsafe { bk_img_step_normalize(p, n, null(), null_mut(), 0, null_mut()) }, BK_ERR_INVALID);
    ok(unsafe { bk_img_raster_free(cr) });
}

#[test]
fn cancel_stops_a_step_while_it_runs() {
    let _g = serial();
    let big = photo(1200, 1200);
    let cr = c_raster(&big);
    let mut c = null_mut();
    ok(unsafe { bk_control_new(&mut c) });
    ok(unsafe { bk_control_set_threads(c, 2) });
    let r0 = bk_img_raster_live_handles();
    // a flag set before: stopped before it starts
    ok(unsafe { bk_control_cancel(c) });
    let (p, n) = s(r#"{"gaussian_blur": {"sigma_x": 2}}"#);
    let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
    assert_eq!(unsafe { bk_img_apply(cr, null(), p, n, null(), c, &mut out) }, BK_ERR_CANCELLED);
    assert_eq!(error_kind(), BK_IMG_E_CANCELLED);
    ok(unsafe { bk_control_reset(c) });
    // Set from another thread while long steps run: each stops part way (blur, diffusion, resampling, quantize). Each
    // takes 2 seconds or more with a little optimisation, as a busy machine can wake the other thread 150 ms late.
    let ch = c as usize;
    let huge = c_raster(&photo(3000, 3000));
    for (img, t) in [
        (huge, r#"{"gaussian_blur": {"sigma_x": 60, "method": "exact"}}"#),
        (
            huge,
            r#"{"convert": {"format": {"mode": "indexed", "depth": "u8"}, "palette": [[0, 0, 0, 255], [255, 255, 255, 255], [255, 0, 0, 255]], "dither": {"diffusion": {"kernel": "stucki", "serpentine": false}}}}"#,
        ),
        (
            huge,
            r#"{"transform": {"matrix": [1.3, 0.1, 0, -0.1, 1.3, 0], "sampler": "lanczos3", "frame": {"rect": [0, 0, 4000, 4000]}}}"#,
        ),
        (huge, r#"{"quantize": {"colors": 200, "refine": 50}}"#),
    ] {
        let (p, n) = s(t);
        let start = std::time::Instant::now();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            ok(unsafe { bk_control_cancel(ch as *mut BkControl) });
        });
        let code = unsafe { bk_img_apply(img, null(), p, n, null(), c, &mut out) };
        stopper.join().unwrap();
        assert_eq!(code, BK_ERR_CANCELLED, "{t} ran to the end in {:?}", start.elapsed());
        assert!(out.raster.is_null());
        ok(unsafe { bk_control_reset(c) });
    }
    ok(unsafe { bk_img_raster_free(huge) });
    assert_eq!(bk_img_raster_live_handles(), r0);
    ok(unsafe { bk_control_free(c) });
    ok(unsafe { bk_img_raster_free(cr) });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Steps with random values: C gives Rust's bytes and errors.
    #[test]
    fn random_steps_match_rust(
        w in 1u32..24, h in 1u32..24, which in 0usize..6,
        a in -3.0f64..3.0, b in -3.0f64..3.0, k in 0u32..40,
    ) {
        let _g = serial();
        let img = photo(w, h);
        let text = match which {
            0 => format!(r#"{{"transform": {{"matrix": [{a}, {b}, {k}, {b}, {a}, 1.5]}}}}"#),
            1 => format!(r#"{{"resize_by": {{"sx": {}, "sy": {}}}}}"#, a.abs() + 0.01, b.abs() + 0.5),
            2 => format!(r#"{{"crop_subpixel": {{"x": {a}, "y": {b}, "width": {k}, "height": {}}}}}"#, k / 2),
            3 => format!(r#"{{"gaussian_blur": {{"sigma_x": {}, "sigma_y": {}}}}}"#, a.abs(), b.abs() / 2.0),
            4 => format!(r#"{{"rotate": {{"degrees": {}, "frame": "same"}}}}"#, a * 60.0),
            _ => format!(r#"{{"quantize": {{"colors": {}}}}}"#, k + 1),
        };
        let cr = c_raster(&img);
        let want = rust_apply(&text, &img, &ImageMeta::default(), &Sources::default());
        let got = c_apply(cr, null(), &text, null());
        match (want, got) {
            (Ok((r, _)), Ok(o)) => {
                prop_assert_eq!(rust_raster(o.raster), r);
                ok(unsafe { bk_img_raster_free(o.raster) });
                ok(unsafe { bk_img_meta_free(o.meta) });
            }
            (Err(e), Err((_, m))) => prop_assert_eq!(m, e),
            (w, g) => prop_assert!(false, "{}: Rust {:?}, C {:?}", text, w.map(|_| ()), g.map(|_| ())),
        }
        ok(unsafe { bk_img_raster_free(cr) });
    }
}

/// The steps `tests/c/imaging_ops_smoke.c` applies to its 37 x 23 picture (with a 4 x 4 logo of opaque red and
/// a grey image of the picture's size, value `(x + y) % 3` thirds) and the FNV-1a of each result's bytes.
const SMOKE: &[(&str, u64)] = &[
    (r#"{"gaussian_blur": {"sigma_x": 1.5}}"#, 0x5255_f06c_4629_801c),
    (r#"{"resize_by": {"sx": 0.5, "sy": 0.5}}"#, 0x7cda_a743_1cf3_00c6),
    (r#"{"transform": {"moves": [{"rotate": 30}], "sampler": "bilinear"}}"#, 0xeb89_a6dc_b83c_dafc),
    (r#"{"overlay": {"image": "logo", "anchor": "bottom_right", "margin": [2, 1]}}"#, 0x874c_1a3f_be62_dfd8),
    (r#"{"alpha_from_grey": {"grey": "grey"}}"#, 0x92e4_f3fc_3f76_98f3),
    (r#"{"quantize": {"colors": 16}}"#, 0xe98a_0ddd_2e3b_f427),
];

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3))
}

#[test]
fn the_c_smoke_test_values() {
    let _g = serial();
    let img = photo(37, 23);
    let mut logo = Raster::new(4, 4, PixelFormat::RGBA8).unwrap();
    logo.fill([1.0, 0.0, 0.0, 1.0]);
    let mut grey = Raster::new(37, 23, PixelFormat::GREY8).unwrap();
    for y in 0..23 {
        for x in 0..37 {
            let v = ((x + y) % 3) as f32 / 3.0;
            grey.set_pixel(x, y, [v, v, v, 1.0]);
        }
    }
    let mut src = Sources::default();
    src.image("logo", &logo);
    src.image("grey", &grey);
    let got: Vec<u64> = SMOKE
        .iter()
        .map(|(t, _)| fnv(&rust_apply(t, &img, &ImageMeta::default(), &src).unwrap().0.to_bytes()))
        .collect();
    let want: Vec<u64> = SMOKE.iter().map(|(_, h)| *h).collect();
    assert_eq!(got, want, "{:016x?}", got);
}

/// A handle freed between a failing call and the reading of its error (Python's garbage collector runs `__del__`
/// at any allocation) leaves the error as it was: frees do not clear the thread's error record.
#[test]
fn frees_keep_the_last_error() {
    let _g = serial();
    let cr = c_raster(&photo(5, 4));
    let mut spare = null_mut();
    ok(unsafe { bk_img_raster_clone(cr, &mut spare) });
    let mut m = null_mut();
    ok(unsafe { bk_img_meta_new(&mut m) });
    let mut src = null_mut();
    ok(unsafe { bk_img_sources_new(&mut src) });
    let mut c = null_mut();
    ok(unsafe { bk_control_new(&mut c) });
    let (code, msg) = c_apply(cr, null(), r#"{"gaussian_blur": {"sigma": 2}}"#, null()).unwrap_err();
    assert_eq!(code, BK_ERR_INVALID);
    ok(unsafe { bk_img_raster_free(spare) });
    ok(unsafe { bk_img_meta_free(m) });
    ok(unsafe { bk_img_sources_free(src) });
    ok(unsafe { bk_control_free(c) });
    assert_eq!(error_kind(), BK_IMG_E_TEXT);
    assert_eq!(message(), msg);
    let (mut line, mut col) = (0u32, 0u32);
    assert!(unsafe { bk_data_error_position(&mut line, &mut col, null_mut()) } >= 0);
    assert_eq!((line, col), (1, 29));
    // a failing free sets the error as before
    assert_eq!(unsafe { bk_img_raster_free(spare) }, BK_ERR_HANDLE);
    assert!(message().contains("freed twice"), "{}", message());
    ok(unsafe { bk_img_raster_free(cr) });
}

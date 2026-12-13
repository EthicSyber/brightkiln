//! The imaging C API against the Rust one: rasters made, read, written and converted through C match Rust byte
//! for byte; decoding, encoding and probing through C give the Rust results (the same bytes, pixels, metadata,
//! warnings and errors) for every format and a range of option texts; option text errors carry their place; and
//! every call checks its handles, pointers, numbers and lengths, also on hostile input.

use brightkiln::imaging::{
    self, ConvertOptions, Depth, EncodeOptions, ErrorKind, Format, ImageMeta, Mode, OpenOptions, PixelFormat, Raster,
};
use brightkiln::*;
use proptest::prelude::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::{surface_copy, surface_handle};

/// Every test takes this, so the live handle counts are only this test's.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn message() -> String {
    let mut buf = vec![0u8; 1024];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

/// Calls a text-out function twice (length, then bytes).
fn grab(mut f: impl FnMut(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut n = 0;
    assert!(f(null_mut(), 0, &mut n) >= 0, "{}", message());
    let mut buf = vec![0u8; n];
    let mut m = 0;
    assert!(f(buf.as_mut_ptr(), n, &mut m) >= 0, "{}", message());
    assert_eq!(m, n);
    String::from_utf8(buf).unwrap()
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3))
}

fn c_fmt(f: PixelFormat) -> BkImgPixelFormat {
    let mode = match f.mode {
        Mode::Grey => BK_IMG_MODE_GREY,
        Mode::GreyAlpha => BK_IMG_MODE_GREY_ALPHA,
        Mode::Rgb => BK_IMG_MODE_RGB,
        Mode::Rgba => BK_IMG_MODE_RGBA,
        Mode::Indexed => BK_IMG_MODE_INDEXED,
        Mode::Cmyk => BK_IMG_MODE_CMYK,
    };
    let depth = match f.depth {
        Depth::U8 => BK_IMG_DEPTH_U8,
        Depth::U16 => BK_IMG_DEPTH_U16,
        Depth::F32 => BK_IMG_DEPTH_F32,
    };
    let space = if f.space == imaging::ColorSpace::Srgb { BK_IMG_SPACE_SRGB } else { BK_IMG_SPACE_LINEAR };
    BkImgPixelFormat { mode, depth, space }
}

/// The pixels the C smoke test also makes: `w` x `h` RGBA8, more than 256 colours.
fn smoke_pixels(w: u32, h: u32) -> Vec<u8> {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&[(x * 7 + y) as u8, (y * 11) as u8, (x * y) as u8, (255 - x * 3) as u8]);
        }
    }
    v
}

fn photo() -> Raster {
    Raster::from_bytes(37, 23, PixelFormat::RGBA8, &smoke_pixels(37, 23)).unwrap()
}

fn grey16() -> Raster {
    let mut v = Vec::new();
    for i in 0..(19 * 13u32) {
        v.extend_from_slice(&((i * 257) as u16).to_ne_bytes());
    }
    Raster::from_bytes(19, 13, PixelFormat::GREY16, &v).unwrap()
}

fn indexed() -> Raster {
    let data: Vec<u8> = (0..(16 * 9u32)).map(|i| (i % 5) as u8).collect();
    let mut r = Raster::from_bytes(16, 9, PixelFormat::new(Mode::Indexed, Depth::U8), &data).unwrap();
    r.set_palette(vec![[0, 0, 0, 255], [255, 0, 0, 255], [0, 255, 0, 128], [0, 0, 255, 0], [9, 9, 9, 255]]).unwrap();
    r
}

/// A raster handle holding a copy of `r` (palette included).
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

/// The raster a handle holds, read back through C.
fn rust_raster(h: *const BkImgRaster) -> Raster {
    let (mut w, mut hh) = (0, 0);
    let mut f = BkImgPixelFormat { mode: 0, depth: 0, space: 0 };
    ok(unsafe { bk_img_raster_info(h, &mut w, &mut hh, &mut f) });
    let mut size = 0u64;
    ok(unsafe { bk_img_raster_byte_size(h, &mut size) });
    let mut b = vec![0u8; size as usize];
    ok(unsafe { bk_img_raster_read(h, null(), &f, b.as_mut_ptr(), b.len(), 0) });
    let fmt = pixel_format(&f);
    let mut r = Raster::from_bytes(w, hh, fmt, &b).unwrap();
    let mut n = 0;
    ok(unsafe { bk_img_raster_palette(h, null_mut(), 0, &mut n) });
    if n > 0 {
        let mut p = vec![0u8; n * 4];
        ok(unsafe { bk_img_raster_palette(h, p.as_mut_ptr(), n, &mut n) });
        r.set_palette(p.as_chunks::<4>().0.to_vec()).unwrap();
    }
    r
}

fn pixel_format(f: &BkImgPixelFormat) -> PixelFormat {
    let mode = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed, Mode::Cmyk][f.mode as usize];
    let depth = [Depth::U8, Depth::U16, Depth::F32][f.depth as usize];
    let space = [imaging::ColorSpace::Srgb, imaging::ColorSpace::Linear][f.space as usize];
    PixelFormat { mode, depth, space }
}

fn encode_c(r: *const BkImgRaster, m: *const BkImgMeta, opts: &str, control: *const BkControl) -> Result<Vec<u8>, i32> {
    let (p, n) = s(opts);
    let (mut d, mut len) = (null_mut(), 0usize);
    let code = unsafe { bk_img_encode(r, m, p, n, control, &mut d, &mut len) };
    if code != BK_OK {
        return Err(code);
    }
    let v = unsafe { std::slice::from_raw_parts(d, len) }.to_vec();
    unsafe { bk_buffer_free(d, len) };
    Ok(v)
}

struct Decoded {
    raster: Raster,
    meta: *mut BkImgMeta,
    format: u32,
}

fn decode_c(data: &[u8], opts: &str) -> Result<Decoded, i32> {
    let (p, n) = s(opts);
    let mut out = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
    let code = unsafe { bk_img_decode(data.as_ptr(), data.len(), p, n, null(), &mut out) };
    if code != BK_OK {
        return Err(code);
    }
    let raster = rust_raster(out.raster);
    ok(unsafe { bk_img_raster_free(out.raster) });
    Ok(Decoded { raster, meta: out.meta, format: out.format })
}

/// The C error kind and offset of the last call.
fn error_kind() -> (u32, Option<u64>) {
    let (mut k, mut has, mut off) = (0, 0u8, 0u64);
    unsafe { bk_img_error(&mut k, &mut has, &mut off) };
    (k, (has == 1).then_some(off))
}

fn kind_num(k: ErrorKind) -> u32 {
    match k {
        ErrorKind::Limit => BK_IMG_E_LIMIT,
        ErrorKind::Format => BK_IMG_E_FORMAT,
        ErrorKind::Io => BK_IMG_E_IO,
        ErrorKind::Invalid => BK_IMG_E_INVALID,
        ErrorKind::Cancelled => BK_IMG_E_CANCELLED,
    }
}

/// Encoding option texts tried for every raster (the format's defaults are tried too).
const ENCODE_CASES: &[&str] = &[
    r#""qoi""#,
    r#""pnm""#,
    r#""pfm""#,
    r#"{"png": {}}"#,
    r#"{"png": {"reduce": false, "filter": "paeth", "compression": "fast"}}"#,
    r#"{"png": {"interlace": true, "compression": "small"}}"#,
    r#"{"jpeg": {}}"#,
    r#"{"jpeg": {"quality": 90, "subsampling": "4:4:4", "progressive": true}}"#,
    r#"{"jpeg": {"quality": 40, "optimize": false}}"#,
    r#"{"bmp": {}}"#,
    r#"{"bmp": {"bits": "rgba"}}"#,
    r#"{"tiff": {}}"#,
    r#"{"tiff": {"compression": "lzw", "big_endian": true}}"#,
    r#"{"tiff": {"compression": "deflate"}}"#,
    r#"{"webp": {}}"#,
    r#"{"webp": {"effort": 0, "exact": true}}"#,
    r#"{"webp": {"lossy": {"quality": 60}}}"#,
    r#"{"gif": {}}"#,
];

fn rasters() -> Vec<Raster> {
    let mut v = vec![photo(), grey16(), indexed()];
    v.push(photo().convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap());
    v.push(photo().convert(PixelFormat::RGBA_F32, &ConvertOptions::default()).unwrap());
    v.push(photo().convert(PixelFormat::new(Mode::Cmyk, Depth::U8), &ConvertOptions::default()).unwrap());
    v
}

#[test]
fn encoding_matches_rust_for_every_format_and_option_text() {
    let _g = serial();
    let meta =
        ImageMeta { gamma: Some(45455), exif: Some(b"II*\0\x08\0\0\0\0\0\0\0\0\0".to_vec()), ..ImageMeta::default() };
    let mut c_meta = null_mut();
    ok(unsafe { bk_img_meta_new(&mut c_meta) });
    let mut f = BkImgMetaFields::default();
    ok(unsafe { bk_img_meta_fields(c_meta, &mut f) });
    f.has_gamma = 1;
    f.gamma = 45455;
    ok(unsafe { bk_img_meta_set_fields(c_meta, &f) });
    let exif = meta.exif.clone().unwrap();
    ok(unsafe { bk_img_meta_set_exif(c_meta, exif.as_ptr(), exif.len()) });
    let (mut tried, mut refused) = (0, 0);
    for r in rasters() {
        let h = c_raster(&r);
        let mut cases: Vec<String> = ENCODE_CASES.iter().map(|s| s.to_string()).collect();
        for &fm in Format::all() {
            if let Ok(o) = EncodeOptions::for_format(fm) {
                cases.push(o.to_text().unwrap());
            }
        }
        for text in &cases {
            let opts = EncodeOptions::from_text(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            let rust = imaging::encode(&r, &meta, &opts);
            let c = encode_c(h, c_meta, text, null());
            match (&rust, &c) {
                (Ok(a), Ok(b)) => assert!(a == b, "{text} on {:?}: different bytes", r.format()),
                (Err(e), Err(code)) => {
                    refused += 1;
                    assert_eq!(error_kind(), (kind_num(e.kind), e.offset), "{text}");
                    assert_eq!(message(), e.to_string());
                    assert!(*code < 0);
                }
                _ => panic!("{text} on {:?}: Rust {:?}, C {:?}", r.format(), rust.as_ref().map(|v| v.len()), c),
            }
            tried += 1;
            // with no metadata
            let a = imaging::encode(&r, &ImageMeta::default(), &opts).ok();
            assert_eq!(a, encode_c(h, null(), text, null()).ok(), "{text}");
        }
        ok(unsafe { bk_img_raster_free(h) });
    }
    assert!(tried > 100 && refused < tried / 2, "{tried} tried, {refused} refused");
    ok(unsafe { bk_img_meta_free(c_meta) });
}

#[test]
fn threads_never_change_the_bytes() {
    let _g = serial();
    let r = photo();
    let h = c_raster(&r);
    let mut ctl = null_mut();
    ok(unsafe { bk_control_new(&mut ctl) });
    for text in [r#"{"jpeg": {"quality": 85}}"#, r#"{"webp": {"lossy": {"quality": 70}}}"#, r#"{"tiff": {}}"#] {
        let all = encode_c(h, null(), text, null()).unwrap();
        for t in [1, 2, 3, 8] {
            ok(unsafe { bk_control_set_threads(ctl, t) });
            let mut got = 0;
            ok(unsafe { bk_control_threads(ctl, &mut got) });
            assert_eq!(got, t);
            assert!(encode_c(h, null(), text, ctl).unwrap() == all, "{text} on {t} threads");
            let d = decode_threads(&all, ctl);
            assert_eq!(d, decode_c(&all, "").unwrap().raster);
        }
    }
    ok(unsafe { bk_control_free(ctl) });
    ok(unsafe { bk_img_raster_free(h) });
}

fn decode_threads(data: &[u8], ctl: *const BkControl) -> Raster {
    let mut out = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
    ok(unsafe { bk_img_decode(data.as_ptr(), data.len(), null(), 0, ctl, &mut out) });
    let r = rust_raster(out.raster);
    ok(unsafe { bk_img_raster_free(out.raster) });
    ok(unsafe { bk_img_meta_free(out.meta) });
    r
}

#[test]
fn decoding_matches_rust() {
    let _g = serial();
    let mut files = Vec::new();
    for r in rasters() {
        for text in ENCODE_CASES {
            if let Ok(b) = imaging::encode(&r, &ImageMeta::default(), &EncodeOptions::from_text(text).unwrap()) {
                files.push(b);
            }
        }
    }
    // a JPEG with an EXIF orientation, a cut file and a damaged one
    let m = ImageMeta { orientation: imaging::Orientation::Rotate90, ..ImageMeta::default() };
    let turned = imaging::encode(&photo(), &m, &EncodeOptions::from_text(r#"{"jpeg": {}}"#).unwrap()).unwrap();
    files.push(turned.clone());
    let png =
        imaging::encode(&photo(), &ImageMeta::default(), &EncodeOptions::from_text(r#"{"png": {}}"#).unwrap()).unwrap();
    files.push(png[..png.len() * 2 / 3].to_vec());
    let mut bad = png.clone();
    bad[40] ^= 0xff;
    files.push(bad);
    files.push(b"not an image at all".to_vec());
    let opts = [
        "",
        r#"{"expand_palette": true}"#,
        r#"{"apply_orientation": false}"#,
        r#"{"allow_partial": true}"#,
        r#"{"strict": true}"#,
        r#"{"keep_metadata": false}"#,
        r#"{"limits": {"max_pixels": 100}}"#,
    ];
    let mut warned = 0;
    for f in &files {
        for text in opts {
            let o = if text.is_empty() { OpenOptions::default() } else { OpenOptions::from_text(text).unwrap() };
            let rust = imaging::decode(f, &o);
            let c = decode_c(f, text);
            match (rust, c) {
                (Ok(a), Ok(b)) => {
                    assert_eq!(a.raster, b.raster, "{text}");
                    assert_eq!(b.format, format_num(a.format));
                    let mut want = null_mut();
                    let mut ours = null_mut();
                    ok(unsafe { bk_img_meta_new(&mut want) });
                    ok(unsafe { bk_img_meta_clone(b.meta, &mut ours) });
                    assert_eq!(unsafe { bk_img_meta_equal(ours, b.meta) }, 1);
                    check_meta(b.meta, &a.meta);
                    let n = bk_img_warning_count();
                    assert_eq!(n, a.warnings.len(), "{text}");
                    warned += n;
                    for (i, w) in a.warnings.iter().enumerate() {
                        let (mut k, mut has, mut off) = (0, 0u8, 0u64);
                        let msg = grab(|b, c, l| unsafe { bk_img_warning(i, &mut k, &mut has, &mut off, b, c, l) });
                        assert_eq!((msg.as_str(), k), (w.message.as_str(), kind_num(w.kind)));
                        assert_eq!((has == 1).then_some(off), w.offset);
                    }
                    for h in [want, ours, b.meta] {
                        ok(unsafe { bk_img_meta_free(h) });
                    }
                }
                (Err(e), Err(code)) => {
                    assert_eq!(error_kind(), (kind_num(e.kind), e.offset), "{text}");
                    assert_eq!(message(), e.to_string());
                    let want = match e.kind {
                        ErrorKind::Limit => BK_ERR_LIMIT,
                        ErrorKind::Format => BK_ERR_DECODE,
                        ErrorKind::Io => BK_ERR_IO,
                        ErrorKind::Invalid => BK_ERR_INVALID,
                        ErrorKind::Cancelled => BK_ERR_CANCELLED,
                    };
                    assert_eq!(code, want);
                }
                (a, b) => panic!("{text}: Rust {:?}, C {:?}", a.map(|o| o.format), b.map(|d| d.format)),
            }
        }
    }
    assert!(warned > 0, "no case gave warnings");
    // the turned JPEG: upright by default, as stored without orientation
    let up = decode_c(&turned, "").unwrap();
    let raw = decode_c(&turned, r#"{"apply_orientation": false}"#).unwrap();
    assert_eq!((up.raster.width(), raw.raster.width()), (23, 37));
    for d in [up, raw] {
        ok(unsafe { bk_img_meta_free(d.meta) });
    }
}

/// Checks that the C metadata holds what the Rust metadata does, field by field.
fn check_meta(c: *const BkImgMeta, m: &ImageMeta) {
    let mut f = BkImgMetaFields::default();
    ok(unsafe { bk_img_meta_fields(c, &mut f) });
    assert_eq!(f.orientation, m.orientation.exif() as u32);
    assert_eq!((f.has_gamma == 1).then_some(f.gamma), m.gamma);
    let ch = m
        .chromaticities
        .map(|c| [c.white[0], c.white[1], c.red[0], c.red[1], c.green[0], c.green[1], c.blue[0], c.blue[1]]);
    assert_eq!((f.has_chromaticities == 1).then_some(f.chromaticities), ch);
    assert_eq!(f.has_srgb_intent == 1, m.srgb_intent.is_some());
    assert_eq!((f.has_density == 1).then_some((f.density_x, f.density_y)), m.density.map(|d| (d.x, d.y)));
    let t = f.modified;
    let tm = m.modified.map(|t| (t.year, t.month, t.day, t.hour, t.minute, t.second));
    assert_eq!((f.has_modified == 1).then_some((t.year, t.month, t.day, t.hour, t.minute, t.second)), tm);
    assert_eq!((f.has_significant_bits == 1).then_some(f.significant_bits), m.significant_bits);
    assert_eq!(f.background_kind != BK_IMG_BACKGROUND_NONE, m.background.is_some());
    let (mut nl, mut dl) = (0, 0);
    let has = unsafe { bk_img_meta_icc(c, null_mut(), 0, &mut nl, null_mut(), 0, &mut dl) };
    assert_eq!(has == 1, m.icc.is_some());
    if let Some(p) = &m.icc {
        let mut name = vec![0u8; nl];
        let mut data = vec![0u8; dl];
        unsafe { bk_img_meta_icc(c, name.as_mut_ptr(), nl, &mut nl, data.as_mut_ptr(), dl, &mut dl) };
        assert_eq!((name, data), (p.name.as_bytes().to_vec(), p.data.clone()));
    }
    let mut el = 0;
    let has = unsafe { bk_img_meta_exif(c, null_mut(), 0, &mut el) };
    assert_eq!(has == 1, m.exif.is_some());
    if let Some(e) = &m.exif {
        let mut data = vec![0u8; el];
        unsafe { bk_img_meta_exif(c, data.as_mut_ptr(), el, &mut el) };
        assert_eq!(&data, e);
    }
}

fn format_num(f: Format) -> u32 {
    Format::all().iter().position(|&g| g == f).unwrap() as u32 + 1
}

#[test]
fn metadata_written_through_c_reads_back() {
    let _g = serial();
    let mut m = null_mut();
    ok(unsafe { bk_img_meta_new(&mut m) });
    let mut f = BkImgMetaFields::default();
    ok(unsafe { bk_img_meta_fields(m, &mut f) });
    assert_eq!((f.orientation, f.has_gamma, f.background_kind), (1, 0, BK_IMG_BACKGROUND_NONE));
    f.orientation = 6;
    f.has_density = 1;
    f.density_x = 300;
    f.density_y = 150;
    f.density_unit = BK_IMG_DENSITY_INCH;
    f.has_modified = 1;
    f.modified = BkImgTimestamp { year: 2026, month: 11, day: 24, hour: 9, minute: 5, second: 7 };
    f.has_srgb_intent = 1;
    f.srgb_intent = BK_IMG_INTENT_SATURATION;
    f.has_chromaticities = 1;
    f.chromaticities = [31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000];
    f.has_significant_bits = 1;
    f.significant_bits = [5, 6, 5, 8];
    f.background_kind = BK_IMG_BACKGROUND_RGB;
    f.background = [1, 2, 3];
    ok(unsafe { bk_img_meta_set_fields(m, &f) });
    let mut g = BkImgMetaFields::default();
    ok(unsafe { bk_img_meta_fields(m, &mut g) });
    assert_eq!(format!("{f:?}"), format!("{g:?}"));
    // every field is checked before any is set
    for bad in [
        BkImgMetaFields { orientation: 9, ..f },
        BkImgMetaFields { has_gamma: 2, ..f },
        BkImgMetaFields { density_unit: 3, ..f },
        BkImgMetaFields { srgb_intent: 4, ..f },
        BkImgMetaFields { background_kind: 4, ..f },
        BkImgMetaFields { background_kind: BK_IMG_BACKGROUND_INDEX, background: [256, 0, 0], ..f },
    ] {
        let mut changed = bad;
        changed.gamma = 1;
        changed.has_gamma = changed.has_gamma.max(1);
        assert_eq!(unsafe { bk_img_meta_set_fields(m, &changed) }, BK_ERR_INVALID);
        assert_eq!(error_kind().0, BK_IMG_E_INVALID);
        ok(unsafe { bk_img_meta_fields(m, &mut g) });
        assert_eq!(format!("{f:?}"), format!("{g:?}"), "{}", message());
    }
    let (name, icc) = ("house", [0u8, 1, 2, 3, 4]);
    let (np, nl) = s(name);
    ok(unsafe { bk_img_meta_set_icc(m, np, nl, icc.as_ptr(), icc.len()) });
    let exif = b"MM\0*\0\0\0\x08\0\0";
    ok(unsafe { bk_img_meta_set_exif(m, exif.as_ptr(), exif.len()) });
    let (mut a, mut b) = ([0u8; 16], [0u8; 16]);
    let (mut al, mut bl) = (0, 0);
    assert_eq!(unsafe { bk_img_meta_icc(m, a.as_mut_ptr(), 16, &mut al, b.as_mut_ptr(), 16, &mut bl) }, 1);
    assert_eq!((&a[..al], &b[..bl]), (name.as_bytes(), &icc[..]));
    assert_eq!(unsafe { bk_img_meta_exif(m, a.as_mut_ptr(), 16, &mut al) }, 1);
    assert_eq!(&a[..al], exif);

    // through a PNG and back, as Rust gives it
    let r = c_raster(&photo());
    let png = encode_c(r, m, r#"{"png": {}}"#, null()).unwrap();
    let rust_meta = imaging::decode(&png, &OpenOptions::default()).unwrap().meta;
    let d = decode_c(&png, "").unwrap();
    ok(unsafe { bk_img_meta_fields(d.meta, &mut g) });
    let want = {
        let mut t = null_mut();
        ok(unsafe { bk_img_meta_new(&mut t) });
        t
    };
    // the decoded metadata equals Rust's, and the PNG kept what PNG holds
    check_meta(d.meta, &rust_meta);
    // 300 x 150 per inch, which PNG keeps as pixels per metre (6a)
    assert_eq!((g.density_x, g.density_y, g.density_unit), (11_811, 5_906, BK_IMG_DENSITY_METER));
    assert_eq!(rust_meta.modified.map(|t| t.year), Some(2026));

    // removing
    ok(unsafe { bk_img_meta_set_icc(m, null(), 0, null(), 0) });
    ok(unsafe { bk_img_meta_set_exif(m, null(), 0) });
    assert_eq!(unsafe { bk_img_meta_icc(m, null_mut(), 0, &mut al, null_mut(), 0, &mut bl) }, 0);
    assert_eq!(unsafe { bk_img_meta_exif(m, null_mut(), 0, &mut al) }, 0);
    assert_eq!(unsafe { bk_img_meta_set_exif(m, null(), 3) }, BK_ERR_NULL);
    let empty: [u8; 0] = [];
    ok(unsafe { bk_img_meta_set_exif(m, empty.as_ptr(), 0) });
    assert_eq!(unsafe { bk_img_meta_exif(m, null_mut(), 0, &mut al) }, 1);
    for h in [m, d.meta, want] {
        ok(unsafe { bk_img_meta_free(h) });
    }
    ok(unsafe { bk_img_raster_free(r) });
}

#[test]
fn rasters_through_c_match_rust() {
    let _g = serial();
    let before = bk_img_raster_live_handles();
    let formats = [
        PixelFormat::GREY8,
        PixelFormat::GREY16,
        PixelFormat::RGB8,
        PixelFormat::RGBA8,
        PixelFormat::RGBA16,
        PixelFormat::RGBA_F32,
        PixelFormat::new(Mode::GreyAlpha, Depth::F32),
        PixelFormat::new(Mode::Cmyk, Depth::U16),
        PixelFormat::RGB8.with_space(imaging::ColorSpace::Linear),
    ];
    for src in rasters() {
        let h = c_raster(&src);
        assert_eq!(rust_raster(h), src);
        // a padded stride makes the same raster
        let row = src.width() as usize * src.format().bytes_per_pixel();
        let mut padded = vec![0xaau8; (row + 5) * src.height() as usize];
        for (y, chunk) in src.to_bytes().chunks(row).enumerate() {
            padded[y * (row + 5)..y * (row + 5) + row].copy_from_slice(chunk);
        }
        let f = c_fmt(src.format());
        let mut h2 = null_mut();
        ok(unsafe {
            bk_img_raster_from_bytes(src.width(), src.height(), &f, padded.as_ptr(), padded.len(), row + 5, &mut h2)
        });
        if !src.palette().is_empty() {
            let flat: Vec<u8> = src.palette().iter().flatten().copied().collect();
            ok(unsafe { bk_img_raster_set_palette(h2, flat.as_ptr(), src.palette().len()) });
        }
        assert_eq!(unsafe { bk_img_raster_equal(h, h2) }, 1);
        for to in formats {
            let rect = BkImgRect { x: 3, y: 2, w: 9, h: 7 };
            let rr = Rect { x: 3, y: 2, w: 9, h: 7 };
            let n = 9 * to.bytes_per_pixel() * 7;
            let mut want = vec![0u8; n];
            src.read_rect(rr, to, &mut want, 9 * to.bytes_per_pixel()).unwrap();
            let mut got = vec![0u8; n];
            let cf = c_fmt(to);
            ok(unsafe { bk_img_raster_read(h, &rect, &cf, got.as_mut_ptr(), n, 0) });
            assert_eq!(got, want, "{:?} to {to:?}", src.format());
            // converting, with and without options
            for text in [
                "",
                r#"{"luma_linear": true}"#,
                r#"{"background": [1, 0, 0, 1]}"#,
                r#"{"dither": {"ordered": {"size": 4}}}"#,
            ] {
                let opts =
                    if text.is_empty() { ConvertOptions::default() } else { ConvertOptions::from_text(text).unwrap() };
                let rust = src.convert(to, &opts);
                let (p, l) = s(text);
                let mut out = null_mut();
                let code = unsafe { bk_img_raster_convert(h, &cf, p, l, null(), &mut out) };
                match rust {
                    Ok(r) => {
                        ok(code);
                        assert_eq!(rust_raster(out), r, "{text}");
                        ok(unsafe { bk_img_raster_free(out) });
                    }
                    Err(e) => {
                        assert!(code < 0);
                        assert_eq!(message(), e.to_string());
                    }
                }
            }
        }
        // writing in another format, then pixels and fill
        let mut mine = src.clone();
        let data: Vec<u8> = (0..(4 * 3 * 16)).map(|i| i as u8).collect();
        let rr = Rect { x: 1, y: 1, w: 4, h: 3 };
        let cr = BkImgRect { x: 1, y: 1, w: 4, h: 3 };
        let wf = PixelFormat::RGBA_F32;
        let fdata: Vec<u8> = data.chunks(4).flat_map(|c| (c[0] as f32 / 64.0).to_ne_bytes()).collect();
        let wf_c = c_fmt(wf);
        let rw = mine.write_rect(rr, wf, &fdata[..4 * 3 * 16], 4 * 16);
        let cw = unsafe { bk_img_raster_write(h, &cr, &wf_c, fdata.as_ptr(), 4 * 3 * 16, 0) };
        assert_eq!(rw.is_ok(), cw == BK_OK, "{}", message());
        assert_eq!(rust_raster(h), mine);
        let c = [0.25f32, 0.5, 0.75, 1.0];
        mine.set_pixel(2, 3, c);
        ok(unsafe { bk_img_raster_set_pixel(h, 2, 3, c.as_ptr()) });
        let mut px = [0f32; 4];
        ok(unsafe { bk_img_raster_get_pixel(h, 2, 3, px.as_mut_ptr()) });
        assert_eq!(Some(px), mine.get_pixel(2, 3));
        assert_eq!(unsafe { bk_img_raster_get_pixel(h, 999, 3, px.as_mut_ptr()) }, BK_ERR_INVALID);
        assert_eq!(unsafe { bk_img_raster_set_pixel(h, 2, 999, c.as_ptr()) }, BK_ERR_INVALID);
        mine.fill([0.1, 0.2, 0.3, 0.4]);
        ok(unsafe { bk_img_raster_fill(h, [0.1f32, 0.2, 0.3, 0.4].as_ptr()) });
        assert_eq!(rust_raster(h), mine);
        // a clone does not change with the original
        let mut cl = null_mut();
        ok(unsafe { bk_img_raster_clone(h, &mut cl) });
        ok(unsafe { bk_img_raster_fill(h, [0.0f32; 4].as_ptr()) });
        assert_eq!(rust_raster(cl), mine);
        for x in [h, h2, cl] {
            ok(unsafe { bk_img_raster_free(x) });
        }
    }
    assert_eq!(bk_img_raster_live_handles(), before);
}

#[test]
fn surfaces_both_ways() {
    let _g = serial();
    let mut sfc = Surface::new(5, 4);
    sfc.fill(Color::new(10, 20, 30, 200));
    let mut h = null_mut();
    let hs = unsafe { surface_handle(&sfc) };
    ok(unsafe { bk_img_raster_from_surface(hs, &mut h) });
    unsafe { bk_surface_free(hs) };
    assert_eq!(rust_raster(h), Raster::from_surface(&sfc).unwrap());
    let mut back = null_mut();
    ok(unsafe { bk_img_raster_to_surface(h, null(), 0, &mut back) });
    assert_eq!(unsafe { surface_copy(back) }.as_bytes(), sfc.as_bytes());
    unsafe { bk_surface_free(back) };
    let (p, l) = s(r#"{"dither": "none", "nope": 1}"#);
    assert_eq!(unsafe { bk_img_raster_to_surface(h, p, l, &mut back) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_raster_from_surface(null(), &mut h) }, BK_ERR_NULL);
    ok(unsafe { bk_img_raster_free(h) });
}

#[test]
fn probe_and_formats_match_rust() {
    let _g = serial();
    for r in rasters() {
        for text in ENCODE_CASES {
            let Ok(b) = imaging::encode(&r, &ImageMeta::default(), &EncodeOptions::from_text(text).unwrap()) else {
                continue;
            };
            let p = imaging::probe(&b).unwrap();
            let mut c = BkImgProbe::default();
            ok(unsafe { bk_img_probe(b.as_ptr(), b.len(), &mut c) });
            assert_eq!(
                (c.format, c.width, c.height, c.bytes_per_pixel),
                (format_num(p.format), p.width, p.height, p.bytes_per_pixel as u32)
            );
            assert_eq!((c.animated == 1, (c.has_frames == 1).then_some(c.frames)), (p.animated, p.frames));
            let mut f = 0;
            assert_eq!(unsafe { bk_img_format_detect(b.as_ptr(), b.len(), &mut f) }, 1);
            assert_eq!(f, c.format);
        }
    }
    let junk = b"nothing here at all";
    let mut c = BkImgProbe::default();
    assert_eq!(unsafe { bk_img_probe(junk.as_ptr(), junk.len(), &mut c) }, BK_ERR_DECODE);
    assert_eq!(error_kind(), (BK_IMG_E_FORMAT, Some(0)));
    let mut f = 9;
    assert_eq!(unsafe { bk_img_format_detect(junk.as_ptr(), junk.len(), &mut f) }, 0);
    assert_eq!(f, 0);
    for (i, &fm) in Format::all().iter().enumerate() {
        let n = i as u32 + 1;
        assert_eq!(grab(|b, c, l| unsafe { bk_img_format_name(n, b, c, l) }), fm.name());
        assert_eq!(grab(|b, c, l| unsafe { bk_img_format_key(n, b, c, l) }), fm.name().to_ascii_lowercase());
        let ext = grab(|b, c, l| unsafe { bk_img_format_extension(n, b, c, l) });
        assert_eq!(ext, fm.extension());
        let (p, l) = s(&ext);
        assert_eq!(unsafe { bk_img_format_from_extension(p, l, &mut f) }, 1);
        assert_eq!(f, n);
        assert_eq!(bk_img_format_can_decode(n), fm.can_decode() as i32);
        assert_eq!(bk_img_format_can_encode(n), fm.can_encode() as i32);
        assert_eq!(bk_img_format_can_animate(n), fm.can_animate() as i32);
        // every key is a format option text knows
        let key = grab(|b, c, l| unsafe { bk_img_format_key(n, b, c, l) });
        if fm.can_encode() {
            let def = grab(|b, c, l| unsafe { bk_img_options_default(BK_IMG_OPTIONS_ENCODE, n, b, c, l) });
            assert!(def.contains(&key), "{def}");
            assert_eq!(def, EncodeOptions::for_format(fm).unwrap().to_text().unwrap());
        }
    }
    let (p, l) = s("JPEG");
    assert_eq!(unsafe { bk_img_format_from_extension(p, l, &mut f) }, 1);
    let (p, l) = s("docx");
    assert_eq!(unsafe { bk_img_format_from_extension(p, l, &mut f) }, 0);
    for n in [0, Format::all().len() as u32 + 1, u32::MAX] {
        assert_eq!(bk_img_format_can_decode(n), BK_ERR_INVALID);
        assert_eq!(error_kind().0, BK_IMG_E_INVALID);
    }
}

#[test]
fn option_text_normalizes_and_reports_its_place() {
    let _g = serial();
    let norm = |kind: u32, t: &str| {
        let (p, l) = s(t);
        let mut n = 0;
        let code = unsafe { bk_img_options_normalize(kind, p, l, null_mut(), 0, &mut n) };
        if code != BK_OK {
            return Err(code);
        }
        Ok(grab(|b, c, len| unsafe { bk_img_options_normalize(kind, p, l, b, c, len) }))
    };
    assert_eq!(norm(BK_IMG_OPTIONS_OPEN, "").unwrap(), "{}");
    assert_eq!(norm(BK_IMG_OPTIONS_OPEN, r#"{ "page" : 1, "strict": false }"#).unwrap(), r#"{"page": 1}"#);
    assert_eq!(
        norm(BK_IMG_OPTIONS_ENCODE, r#"{"jpeg": {"progressive": true, "quality": 75}}"#).unwrap(),
        EncodeOptions::from_text(r#"{"jpeg": {"progressive": true}}"#).unwrap().to_text().unwrap()
    );
    assert_eq!(norm(BK_IMG_OPTIONS_CONVERT, r#"{"luma_linear": false}"#).unwrap(), "{}");
    assert_eq!(norm(BK_IMG_OPTIONS_ENCODE, ""), Err(BK_ERR_INVALID));
    assert_eq!(norm(99, "{}"), Err(BK_ERR_INVALID));
    // errors carry line, column and path, as in Rust
    for (kind, text) in [
        (BK_IMG_OPTIONS_ENCODE, "{\"jpeg\": {\n  \"quality\": 101}}"),
        (BK_IMG_OPTIONS_ENCODE, r#"{"jpge": {}}"#),
        (BK_IMG_OPTIONS_OPEN, r#"{"limits": {"max_width": -1}}"#),
        (BK_IMG_OPTIONS_OPEN, r#"{"threads": 2}"#),
        (BK_IMG_OPTIONS_CONVERT, r#"{"palette": [[1, 2, 3]]}"#),
        (BK_IMG_OPTIONS_CONVERT, "[1, 2"),
    ] {
        let want = match kind {
            BK_IMG_OPTIONS_ENCODE => EncodeOptions::from_text(text).map(|_| ()),
            BK_IMG_OPTIONS_OPEN => OpenOptions::from_text(text).map(|_| ()),
            _ => ConvertOptions::from_text(text).map(|_| ()),
        }
        .unwrap_err();
        assert_eq!(norm(kind, text), Err(BK_ERR_INVALID), "{text}");
        assert_eq!(message(), want.to_string());
        assert_eq!(error_kind(), (BK_IMG_E_TEXT, None));
        let (mut line, mut col, mut off) = (0, 0, 0);
        unsafe { bk_data_error_position(&mut line, &mut col, &mut off) };
        assert_eq!((line, col), (want.line, want.column), "{text}");
        assert_eq!(grab(|b, c, l| unsafe { bk_data_error_path(b, c, l) }), want.path);
        assert_eq!(grab(|b, c, l| unsafe { bk_data_error_text(b, c, l) }), want.message);
    }
    // a text error in a decode, an encode and a conversion
    let png =
        imaging::encode(&photo(), &ImageMeta::default(), &EncodeOptions::from_text(r#"{"png": {}}"#).unwrap()).unwrap();
    assert_eq!(decode_c(&png, r#"{"page": "one"}"#).err(), Some(BK_ERR_INVALID));
    assert_eq!(error_kind().0, BK_IMG_E_TEXT);
    let h = c_raster(&photo());
    assert_eq!(encode_c(h, null(), r#"{"png": {"filter": "best"}}"#, null()), Err(BK_ERR_INVALID));
    assert_eq!(error_kind().0, BK_IMG_E_TEXT);
    // the error clears on the next call
    ok(unsafe { bk_img_raster_info(h, null_mut(), null_mut(), null_mut()) });
    assert_eq!(error_kind(), (BK_IMG_E_NONE, None));
    let mut line = 9;
    assert_eq!(unsafe { bk_data_error_position(&mut line, null_mut(), null_mut()) }, 0);
    let bad = [0xffu8, 0xfe];
    assert_eq!(
        unsafe { bk_img_options_normalize(0, bad.as_ptr() as *const c_char, 2, null_mut(), 0, null_mut()) },
        BK_ERR_INVALID
    );
    ok(unsafe { bk_img_raster_free(h) });
}

#[test]
fn cancelled_controls_stop_calls() {
    let _g = serial();
    let mut ctl = null_mut();
    ok(unsafe { bk_control_new(&mut ctl) });
    let h = c_raster(&photo());
    assert_eq!(unsafe { bk_control_cancelled(ctl) }, 0);
    ok(unsafe { bk_control_cancel(ctl) });
    assert_eq!(unsafe { bk_control_cancelled(ctl) }, 1);
    assert_eq!(encode_c(h, null(), r#"{"png": {}}"#, ctl), Err(BK_ERR_CANCELLED));
    assert_eq!(error_kind().0, BK_IMG_E_CANCELLED);
    let f = c_fmt(PixelFormat::GREY8);
    let mut out = null_mut();
    assert_eq!(unsafe { bk_img_raster_convert(h, &f, null(), 0, ctl, &mut out) }, BK_ERR_CANCELLED);
    ok(unsafe { bk_control_reset(ctl) });
    ok(unsafe { bk_img_raster_convert(h, &f, null(), 0, ctl, &mut out) });
    // a control cancelled from another thread
    let addr = ctl as usize;
    std::thread::spawn(move || ok(unsafe { bk_control_cancel(addr as *mut BkControl) })).join().unwrap();
    assert_eq!(unsafe { bk_control_cancelled(ctl) }, 1);
    let before = bk_control_live_handles();
    ok(unsafe { bk_control_free(ctl) });
    assert_eq!(bk_control_live_handles(), before - 1);
    assert_eq!(unsafe { bk_control_cancel(ctl) }, BK_ERR_HANDLE);
    assert_eq!(encode_c(h, null(), r#"{"png": {}}"#, ctl), Err(BK_ERR_HANDLE));
    for x in [h, out] {
        ok(unsafe { bk_img_raster_free(x) });
    }
}

#[test]
fn saving_and_opening_files() {
    let _g = serial();
    let dir = std::env::temp_dir().join(format!("bk_ffi_imaging_{}_files", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let r = photo();
    let h = c_raster(&r);
    for (name, text) in [("a.png", ""), ("b.jpg", ""), ("c.webp", r#"{"webp": {"effort": 2}}"#), ("d.tif", "")] {
        let path = dir.join(name);
        let ps = path.to_str().unwrap();
        let (pp, pl) = s(ps);
        let (op, ol) = s(text);
        ok(unsafe { bk_img_save(pp, pl, h, null(), op, ol, null()) });
        let opts = if text.is_empty() {
            EncodeOptions::for_path(&path).unwrap()
        } else {
            EncodeOptions::from_text(text).unwrap()
        };
        assert!(std::fs::read(&path).unwrap() == imaging::encode(&r, &ImageMeta::default(), &opts).unwrap(), "{name}");
        let mut out = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
        ok(unsafe { bk_img_open(pp, pl, null(), 0, null(), &mut out) });
        let rust = imaging::open(&path, &OpenOptions::default()).unwrap();
        assert_eq!(rust_raster(out.raster), rust.raster);
        assert_eq!(out.format, format_num(rust.format));
        ok(unsafe { bk_img_raster_free(out.raster) });
        ok(unsafe { bk_img_meta_free(out.meta) });
    }
    let missing = dir.join("missing.png");
    let (pp, pl) = s(missing.to_str().unwrap());
    let mut out = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
    assert_eq!(unsafe { bk_img_open(pp, pl, null(), 0, null(), &mut out) }, BK_ERR_IO);
    assert_eq!(error_kind().0, BK_IMG_E_IO);
    let odd = dir.join("e.unknown");
    let (pp, pl) = s(odd.to_str().unwrap());
    assert!(unsafe { bk_img_save(pp, pl, h, null(), null(), 0, null()) } < 0);
    assert_eq!(unsafe { bk_img_save(null(), 0, h, null(), null(), 0, null()) }, BK_ERR_INVALID);
    ok(unsafe { bk_img_raster_free(h) });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn handles_and_pointers_are_checked() {
    let _g = serial();
    let (r0, m0, c0) = (bk_img_raster_live_handles(), bk_img_meta_live_handles(), bk_control_live_handles());
    let f = c_fmt(PixelFormat::RGBA8);
    let mut h = null_mut();
    ok(unsafe { bk_img_raster_new(4, 3, &f, &mut h) });
    let mut m = null_mut();
    ok(unsafe { bk_img_meta_new(&mut m) });
    assert_eq!(unsafe { bk_img_raster_new(4, 3, null(), &mut h) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_raster_new(4, 3, &f, null_mut()) }, BK_ERR_NULL);
    for bad in [
        BkImgPixelFormat { mode: 6, ..f },
        BkImgPixelFormat { depth: 3, ..f },
        BkImgPixelFormat { space: 2, ..f },
        BkImgPixelFormat { mode: BK_IMG_MODE_INDEXED, depth: BK_IMG_DEPTH_U16, space: 0 },
    ] {
        let mut x = null_mut();
        assert_eq!(unsafe { bk_img_raster_new(4, 3, &bad, &mut x) }, BK_ERR_INVALID);
        assert_eq!(error_kind().0, BK_IMG_E_INVALID);
        assert!(x.is_null());
    }
    let mut x = null_mut();
    assert_eq!(unsafe { bk_img_raster_new(1 << 20, 1 << 20, &f, &mut x) }, BK_ERR_LIMIT);
    assert_eq!(error_kind().0, BK_IMG_E_LIMIT);
    // wrong sizes
    let data = [0u8; 48];
    assert_eq!(unsafe { bk_img_raster_from_bytes(4, 3, &f, data.as_ptr(), 47, 0, &mut x) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_raster_from_bytes(4, 3, &f, data.as_ptr(), 49, 0, &mut x) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_raster_from_bytes(4, 3, &f, data.as_ptr(), 48, 15, &mut x) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_raster_from_bytes(4, 3, &f, null(), 48, 0, &mut x) }, BK_ERR_NULL);
    let mut buf = [0u8; 48];
    let rect = BkImgRect { x: 2, y: 0, w: 3, h: 1 };
    assert_eq!(unsafe { bk_img_raster_read(h, &rect, &f, buf.as_mut_ptr(), 48, 0) }, BK_ERR_INVALID);
    let rect = BkImgRect { x: u32::MAX, y: 0, w: 1, h: 1 };
    assert_eq!(unsafe { bk_img_raster_read(h, &rect, &f, buf.as_mut_ptr(), 48, 0) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_raster_read(h, null(), &f, buf.as_mut_ptr(), 47, 0) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_raster_read(h, null(), &f, null_mut(), 48, 0) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_raster_write(h, null(), &f, buf.as_ptr(), 48, 8) }, BK_ERR_INVALID);
    // indices into a colour raster, and too many palette colours
    let idx = c_fmt(PixelFormat::new(Mode::Indexed, Depth::U8));
    assert_eq!(unsafe { bk_img_raster_write(h, null(), &idx, buf.as_ptr(), 12, 0) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_raster_read(h, null(), &idx, buf.as_mut_ptr(), 12, 0) }, BK_ERR_INVALID);
    let big = vec![0u8; 257 * 4];
    assert_eq!(unsafe { bk_img_raster_set_palette(h, big.as_ptr(), 257) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_raster_set_palette(h, null(), 3) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_raster_set_palette(h, big.as_ptr(), 3) }, BK_ERR_INVALID);
    // a palette read cut to fit
    let ih = c_raster(&indexed());
    let mut n = 0;
    let mut two = [7u8; 8];
    ok(unsafe { bk_img_raster_palette(ih, two.as_mut_ptr(), 2, &mut n) });
    assert_eq!((n, two), (5, [0, 0, 0, 255, 255, 0, 0, 255]));
    ok(unsafe { bk_img_raster_free(ih) });
    // to converting to indexed without a palette
    let mut out = null_mut();
    assert_eq!(unsafe { bk_img_raster_convert(h, &idx, null(), 0, null(), &mut out) }, BK_ERR_INVALID);
    // dead and wrong handles
    let mut dead = null_mut();
    ok(unsafe { bk_img_raster_clone(h, &mut dead) });
    ok(unsafe { bk_img_raster_free(dead) });
    assert_eq!(unsafe { bk_img_raster_free(dead) }, BK_ERR_HANDLE);
    assert_eq!(unsafe { bk_img_raster_info(dead, null_mut(), null_mut(), null_mut()) }, BK_ERR_HANDLE);
    assert_eq!(error_kind(), (BK_IMG_E_NONE, None));
    assert_eq!(
        unsafe { bk_img_raster_info(m as *const BkImgRaster, null_mut(), null_mut(), null_mut()) },
        BK_ERR_HANDLE
    );
    assert_eq!(unsafe { bk_img_meta_fields(h as *const BkImgMeta, &mut BkImgMetaFields::default()) }, BK_ERR_HANDLE);
    assert_eq!(unsafe { bk_img_raster_info(null(), null_mut(), null_mut(), null_mut()) }, BK_ERR_NULL);
    assert_eq!(encode_c(h, h as *const BkImgMeta, r#"{"png": {}}"#, null()), Err(BK_ERR_HANDLE));
    assert_eq!(unsafe { bk_img_meta_clone(null(), &mut m) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_meta_equal(m, null()) }, BK_ERR_NULL);
    // null frees are fine
    ok(unsafe { bk_img_raster_free(null_mut()) });
    ok(unsafe { bk_img_meta_free(null_mut()) });
    ok(unsafe { bk_control_free(null_mut()) });
    // a raster the format cannot hold
    let cmyk16 = c_fmt(PixelFormat::new(Mode::Cmyk, Depth::U16));
    ok(unsafe { bk_img_raster_new(2, 2, &cmyk16, &mut x) });
    let rust = imaging::encode(
        &Raster::new(2, 2, PixelFormat::new(Mode::Cmyk, Depth::U16)).unwrap(),
        &ImageMeta::default(),
        &EncodeOptions::Qoi,
    );
    let c = encode_c(x, null(), r#""qoi""#, null());
    assert_eq!(rust.is_err(), c.is_err());
    // warnings out of range
    assert_eq!(
        unsafe { bk_img_warning(usize::MAX, null_mut(), null_mut(), null_mut(), null_mut(), 0, null_mut()) },
        BK_ERR_INVALID
    );
    for r in [h, x] {
        ok(unsafe { bk_img_raster_free(r) });
    }
    ok(unsafe { bk_img_meta_free(m) });
    assert_eq!((bk_img_raster_live_handles(), bk_img_meta_live_handles(), bk_control_live_handles()), (r0, m0, c0));
}

/// The FNV-1a values `tests/c/imaging_smoke.c` checks: its 37 x 23 picture encoded with these options.
#[test]
fn the_c_smoke_test_values() {
    let _g = serial();
    let r = photo();
    for (text, want) in
        [(r#"{"png": {}}"#, SMOKE_PNG), (r#""qoi""#, SMOKE_QOI), (r#"{"jpeg": {"quality": 80}}"#, SMOKE_JPEG)]
    {
        let b = imaging::encode(&r, &ImageMeta::default(), &EncodeOptions::from_text(text).unwrap()).unwrap();
        assert_eq!(fnv(&b), want, "{text}: {:016x}", fnv(&b));
    }
}

const SMOKE_PNG: u64 = 0x056e_ca1e_326a_5127;
const SMOKE_QOI: u64 = 0xeb14_3a44_1595_7f6f;
const SMOKE_JPEG: u64 = 0x9142_ec67_54f9_4477;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    /// Any rectangle, format, stride and buffer length reads through C exactly as through Rust (or fails the same).
    #[test]
    fn hostile_reads_and_writes(x in 0u32..40, y in 0u32..30, w in 0u32..45, h in 0u32..35, to in 0usize..9,
                                extra in 0usize..9, cut in 0usize..3) {
        let _g = serial();
        let formats = [PixelFormat::GREY8, PixelFormat::GREY16, PixelFormat::RGB8, PixelFormat::RGBA8, PixelFormat::RGBA16,
            PixelFormat::RGBA_F32, PixelFormat::new(Mode::GreyAlpha, Depth::U8), PixelFormat::new(Mode::Cmyk, Depth::U8),
            PixelFormat::new(Mode::Indexed, Depth::U8)];
        let src = photo();
        let hd = c_raster(&src);
        let f = formats[to];
        let stride = w as usize * f.bytes_per_pixel() + extra;
        let len = (stride * h as usize).saturating_sub(cut);
        let rr = Rect { x: x as i32, y: y as i32, w: w as i32, h: h as i32 };
        let mut want = vec![0u8; len];
        let rust = src.read_rect(rr, f, &mut want, stride);
        let mut got = vec![0u8; len];
        let cf = c_fmt(f);
        let code = unsafe { bk_img_raster_read(hd, &BkImgRect { x, y, w, h }, &cf, got.as_mut_ptr(), len, stride) };
        prop_assert_eq!(rust.is_ok(), code == BK_OK);
        if let Err(e) = rust {
            prop_assert_eq!(message(), e.to_string());
        }
        prop_assert_eq!(&got, &want);
        let mut mine = src.clone();
        let rw = mine.write_rect(rr, f, &want, stride);
        let cw = unsafe { bk_img_raster_write(hd, &BkImgRect { x, y, w, h }, &cf, want.as_ptr(), len, stride) };
        prop_assert_eq!(rw.is_ok(), cw == BK_OK);
        prop_assert_eq!(rust_raster(hd), mine);
        ok(unsafe { bk_img_raster_free(hd) });
    }

    /// Any bytes decode through C as through Rust: the same raster, or the same error.
    #[test]
    fn hostile_files(cut in 0usize..400, at in 0usize..400, val in any::<u8>(), which in 0usize..5) {
        let _g = serial();
        let texts = [r#"{"png": {}}"#, r#"{"jpeg": {}}"#, r#"{"webp": {}}"#, r#"{"tiff": {}}"#, r#"{"gif": {}}"#];
        let mut b = imaging::encode(&photo(), &ImageMeta::default(), &EncodeOptions::from_text(texts[which]).unwrap()).unwrap();
        if at < b.len() {
            b[at] = val;
        }
        b.truncate(b.len().saturating_sub(cut));
        let rust = imaging::decode(&b, &OpenOptions::default());
        let c = decode_c(&b, "");
        match (rust, c) {
            (Ok(a), Ok(d)) => {
                prop_assert_eq!(a.raster, d.raster);
                ok(unsafe { bk_img_meta_free(d.meta) });
            }
            (Err(e), Err(_)) => prop_assert_eq!(error_kind(), (kind_num(e.kind), e.offset)),
            (a, d) => prop_assert!(false, "Rust {:?}, C {:?}", a.is_ok(), d.is_ok()),
        }
    }
}

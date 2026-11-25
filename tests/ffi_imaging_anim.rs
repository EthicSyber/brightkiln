//! The imaging C API for animations, TIFF pages and metadata entries against the Rust one: animations built,
//! changed, composed, encoded and decoded through C match Rust byte for byte (GIF, APNG and WebP, both frame
//! layouts, every canvas option); TIFF pages written and listed through C match; text entries, PNG chunks and JPEG
//! segments set through C reach the files as in Rust; and every call checks its handles, indices and enums.

use brightkiln::imaging::{
    self, tiff, AnimFrame, AnimatedRaster, Blend, ChunkPlace, ComposeOptions, Delay, Depth, Dispose, EncodeOptions,
    ImageMeta, Mode, OpenOptions, PixelFormat, Raster, RawChunk, RawSegment, TextEntry, TextKind,
};
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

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

fn c_fmt(f: PixelFormat) -> BkImgPixelFormat {
    let mode = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed, Mode::Cmyk]
        .iter()
        .position(|&m| m == f.mode)
        .unwrap() as u32;
    let depth = [Depth::U8, Depth::U16, Depth::F32].iter().position(|&d| d == f.depth).unwrap() as u32;
    BkImgPixelFormat { mode, depth, space: (f.space != imaging::ColorSpace::Srgb) as u32 }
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

fn take_raster(h: *mut BkImgRaster) -> Raster {
    let r = rust_raster(h);
    ok(unsafe { bk_img_raster_free(h) });
    r
}

fn c_frame(f: &AnimFrame) -> BkImgFrame {
    BkImgFrame {
        x: f.x,
        y: f.y,
        delay_num: f.delay.num,
        delay_den: f.delay.den,
        dispose: [Dispose::None, Dispose::Background, Dispose::Previous].iter().position(|&d| d == f.dispose).unwrap()
            as u32,
        blend: (f.blend == Blend::Over) as u32,
    }
}

/// An animation built through C, field by field, from a Rust one.
fn c_anim(a: &AnimatedRaster) -> *mut BkImgAnim {
    let mut h = null_mut();
    ok(unsafe { bk_img_anim_new(a.width, a.height, &mut h) });
    let info = BkImgAnimInfo {
        width: a.width,
        height: a.height,
        frames: 99,
        plays: a.plays,
        has_background: a.background.is_some() as u8,
        background: a.background.unwrap_or_default(),
        has_still: 1,
    };
    ok(unsafe { bk_img_anim_set_info(h, &info) });
    for (i, f) in a.frames.iter().enumerate() {
        let r = c_raster(&f.raster);
        ok(unsafe { bk_img_anim_insert_frame(h, i, &c_frame(f), r) });
        ok(unsafe { bk_img_raster_free(r) });
    }
    if let Some(st) = &a.still {
        let r = c_raster(st);
        ok(unsafe { bk_img_anim_set_still(h, r) });
        ok(unsafe { bk_img_raster_free(r) });
    }
    let m = c_meta(&a.meta);
    ok(unsafe { bk_img_anim_set_meta(h, m) });
    ok(unsafe { bk_img_meta_free(m) });
    h
}

/// The animation a handle holds, read back through C.
fn rust_anim(h: *const BkImgAnim) -> AnimatedRaster {
    let mut info = BkImgAnimInfo::default();
    ok(unsafe { bk_img_anim_info(h, &mut info) });
    let mut a = AnimatedRaster::new(info.width, info.height);
    a.plays = info.plays;
    a.background = (info.has_background == 1).then_some(info.background);
    for i in 0..info.frames as usize {
        let mut f = BkImgFrame::default();
        let mut r = null_mut();
        ok(unsafe { bk_img_anim_frame(h, i, &mut f, &mut r) });
        a.frames.push(AnimFrame {
            raster: take_raster(r),
            x: f.x,
            y: f.y,
            delay: Delay { num: f.delay_num, den: f.delay_den },
            dispose: [Dispose::None, Dispose::Background, Dispose::Previous][f.dispose as usize],
            blend: [Blend::Source, Blend::Over][f.blend as usize],
        });
    }
    let mut st = null_mut();
    if unsafe { bk_img_anim_still(h, &mut st) } == 1 {
        a.still = Some(take_raster(st));
    }
    assert_eq!(info.has_still == 1, a.still.is_some());
    let mut m = null_mut();
    ok(unsafe { bk_img_anim_meta(h, &mut m) });
    a.meta = rust_meta(m);
    ok(unsafe { bk_img_meta_free(m) });
    a
}

/// A metadata handle holding the Rust metadata's fields, ICC, EXIF and entries (through C).
fn c_meta(m: &ImageMeta) -> *mut BkImgMeta {
    let mut h = null_mut();
    ok(unsafe { bk_img_meta_new(&mut h) });
    let mut f = BkImgMetaFields::default();
    ok(unsafe { bk_img_meta_fields(h, &mut f) });
    f.orientation = m.orientation.exif() as u32;
    if let Some(g) = m.gamma {
        f.has_gamma = 1;
        f.gamma = g;
    }
    if let Some(d) = m.density {
        f.has_density = 1;
        f.density_x = d.x;
        f.density_y = d.y;
        f.density_unit = [imaging::DensityUnit::Unknown, imaging::DensityUnit::Meter, imaging::DensityUnit::Inch]
            .iter()
            .position(|&u| u == d.unit)
            .unwrap() as u32;
    }
    ok(unsafe { bk_img_meta_set_fields(h, &f) });
    if let Some(p) = &m.icc {
        let (np, nl) = s(&p.name);
        ok(unsafe { bk_img_meta_set_icc(h, np, nl, p.data.as_ptr(), p.data.len()) });
    }
    if let Some(e) = &m.exif {
        ok(unsafe { bk_img_meta_set_exif(h, if e.is_empty() { [0u8].as_ptr() } else { e.as_ptr() }, e.len()) });
    }
    for (i, t) in m.text.iter().enumerate() {
        let c = BkImgText {
            key: t.key.as_ptr() as *const c_char,
            key_len: t.key.len(),
            value: t.value.as_ptr() as *const c_char,
            value_len: t.value.len(),
            language: t.language.as_ptr() as *const c_char,
            language_len: t.language.len(),
            translated_key: t.translated_key.as_ptr() as *const c_char,
            translated_key_len: t.translated_key.len(),
            kind: (t.kind == TextKind::Utf8) as u32,
            compressed: t.compressed as u8,
        };
        ok(unsafe { bk_img_meta_insert_text(h, i, &c) });
    }
    for (i, c) in m.png_chunks.iter().enumerate() {
        let place = [ChunkPlace::BeforePlte, ChunkPlace::BeforeIdat, ChunkPlace::AfterIdat]
            .iter()
            .position(|&p| p == c.place)
            .unwrap() as u32;
        ok(unsafe { bk_img_meta_insert_chunk(h, i, c.name.as_ptr(), place, c.data.as_ptr(), c.data.len()) });
    }
    for (i, sg) in m.jpeg_segments.iter().enumerate() {
        ok(unsafe { bk_img_meta_insert_segment(h, i, sg.marker, sg.data.as_ptr(), sg.data.len()) });
    }
    h
}

fn grab(mut f: impl FnMut(*mut u8, usize, *mut usize) -> i32) -> Vec<u8> {
    let mut n = 0;
    ok(f(null_mut(), 0, &mut n));
    let mut buf = vec![0u8; n];
    ok(f(buf.as_mut_ptr(), n, &mut n));
    buf
}

/// The metadata a handle holds, read back through C (the fields this file's tests set, and every entry).
fn rust_meta(h: *const BkImgMeta) -> ImageMeta {
    let mut m = ImageMeta::default();
    let mut f = BkImgMetaFields::default();
    ok(unsafe { bk_img_meta_fields(h, &mut f) });
    m.orientation = imaging::Orientation::from_exif(f.orientation as u16).unwrap();
    m.gamma = (f.has_gamma == 1).then_some(f.gamma);
    m.density = (f.has_density == 1).then(|| imaging::Density {
        x: f.density_x,
        y: f.density_y,
        unit: [imaging::DensityUnit::Unknown, imaging::DensityUnit::Meter, imaging::DensityUnit::Inch]
            [f.density_unit as usize],
    });
    let (mut nl, mut dl) = (0, 0);
    if unsafe { bk_img_meta_icc(h, null_mut(), 0, &mut nl, null_mut(), 0, &mut dl) } == 1 {
        let (mut n, mut d) = (vec![0u8; nl], vec![0u8; dl]);
        unsafe { bk_img_meta_icc(h, n.as_mut_ptr(), nl, &mut nl, d.as_mut_ptr(), dl, &mut dl) };
        m.icc = Some(imaging::IccProfile { name: String::from_utf8(n).unwrap(), data: d });
    }
    let mut el = 0;
    if unsafe { bk_img_meta_exif(h, null_mut(), 0, &mut el) } == 1 {
        let mut d = vec![0u8; el];
        unsafe { bk_img_meta_exif(h, d.as_mut_ptr(), el, &mut el) };
        m.exif = Some(d);
    }
    let mut n = 0;
    ok(unsafe { bk_img_meta_text_count(h, &mut n) });
    for i in 0..n {
        let part = |p| String::from_utf8(grab(|b, c, l| unsafe { bk_img_meta_text(h, i, p, b, c, l) })).unwrap();
        let (mut kind, mut comp) = (0, 0);
        ok(unsafe { bk_img_meta_text_info(h, i, &mut kind, &mut comp) });
        m.text.push(TextEntry {
            key: part(BK_IMG_TEXT_KEY),
            value: part(BK_IMG_TEXT_VALUE),
            language: part(BK_IMG_TEXT_LANGUAGE),
            translated_key: part(BK_IMG_TEXT_TRANSLATED_KEY),
            kind: [TextKind::Latin1, TextKind::Utf8][kind as usize],
            compressed: comp == 1,
        });
    }
    ok(unsafe { bk_img_meta_chunk_count(h, &mut n) });
    for i in 0..n {
        let (mut name, mut place) = ([0u8; 4], 0);
        let data = grab(|b, c, l| unsafe { bk_img_meta_chunk(h, i, name.as_mut_ptr(), &mut place, b, c, l) });
        let place = [ChunkPlace::BeforePlte, ChunkPlace::BeforeIdat, ChunkPlace::AfterIdat][place as usize];
        m.png_chunks.push(RawChunk { name, data, place });
    }
    ok(unsafe { bk_img_meta_segment_count(h, &mut n) });
    for i in 0..n {
        let mut marker = 0;
        let data = grab(|b, c, l| unsafe { bk_img_meta_segment(h, i, &mut marker, b, c, l) });
        m.jpeg_segments.push(RawSegment { marker, data });
    }
    m
}

fn picture(w: u32, h: u32, k: u32) -> Raster {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&[
                (x * 9 + k * 40) as u8,
                (y * 13 + k) as u8,
                (k * 70) as u8,
                if (x + y + k).is_multiple_of(7) { 0 } else { 255 },
            ]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &v).unwrap()
}

/// Animations the tests use: frames with every disposal and blending, a cropped one, a still image, a background.
fn animations() -> Vec<AnimatedRaster> {
    let mut a = AnimatedRaster::new(24, 18);
    a.plays = 3;
    a.background = Some([10, 20, 30, 255]);
    a.frames.push(AnimFrame::new(picture(24, 18, 0), Delay::from_ms(100)));
    a.frames.push(AnimFrame {
        x: 4,
        y: 3,
        dispose: Dispose::Background,
        blend: Blend::Over,
        ..AnimFrame::new(picture(10, 9, 1), Delay::from_ms(40))
    });
    a.frames.push(AnimFrame {
        x: 9,
        y: 5,
        dispose: Dispose::Previous,
        blend: Blend::Over,
        ..AnimFrame::new(picture(12, 11, 2), Delay { num: 7, den: 0 })
    });
    a.frames.push(AnimFrame { x: 1, y: 1, ..AnimFrame::new(picture(5, 5, 3), Delay::from_centis(3)) });
    let mut b =
        AnimatedRaster::from_canvases((0..4).map(|k| (picture(16, 12, k / 2), Delay::from_ms(50 + k * 10))), true)
            .unwrap();
    b.plays = 0;
    b.meta.text.push(TextEntry::new("Comment", "made in a test"));
    let mut c = a.clone();
    c.still = Some(picture(24, 18, 5));
    c.plays = 1;
    vec![a, b, c]
}

const ANIM_ENCODE: &[&str] = &[
    r#"{"gif": {}}"#,
    r#"{"gif": {"interlace": true}}"#,
    r#"{"png": {}}"#,
    r#"{"png": {"frame_layout": "as_given", "compression": "fast"}}"#,
    r#"{"png": {"default_image": "first_frame"}}"#,
    r#"{"webp": {}}"#,
    r#"{"webp": {"frame_layout": "as_given", "effort": 1}}"#,
    r#"{"webp": {"lossy": {"quality": 70}}}"#,
    r#"{"tiff": {}}"#,
    r#""qoi""#,
];

fn encode_anim_c(h: *const BkImgAnim, text: &str) -> Result<Vec<u8>, i32> {
    let (p, n) = s(text);
    let (mut d, mut len) = (null_mut(), 0usize);
    let code = unsafe { bk_img_encode_animated(h, p, n, null(), &mut d, &mut len) };
    if code != BK_OK {
        return Err(code);
    }
    let v = unsafe { std::slice::from_raw_parts(d, len) }.to_vec();
    unsafe { bk_buffer_free(d, len) };
    Ok(v)
}

#[test]
fn animations_round_trip_through_c_and_encode_as_in_rust() {
    let _g = serial();
    let before = (bk_img_anim_live_handles(), bk_img_raster_live_handles(), bk_img_meta_live_handles());
    let mut files = Vec::new();
    for a in animations() {
        let h = c_anim(&a);
        let back = rust_anim(h);
        assert_eq!(back.frames, a.frames);
        assert_eq!((back.width, back.height, back.plays, back.background), (a.width, a.height, a.plays, a.background));
        assert_eq!((back.still.as_ref(), &back.meta.text), (a.still.as_ref(), &a.meta.text));
        let mut cl = null_mut();
        ok(unsafe { bk_img_anim_clone(h, &mut cl) });
        assert_eq!(unsafe { bk_img_anim_equal(h, cl) }, 1);
        ok(unsafe { bk_img_anim_remove_frame(cl, 0) });
        assert_eq!(unsafe { bk_img_anim_equal(h, cl) }, 0);
        ok(unsafe { bk_img_anim_validate(h) });
        for text in ANIM_ENCODE {
            let rust = imaging::encode_animated(&a, &EncodeOptions::from_text(text).unwrap());
            let c = encode_anim_c(h, text);
            match (rust, c) {
                (Ok(x), Ok(y)) => {
                    assert!(x == y, "{text}: different bytes");
                    files.push(x);
                }
                (Err(e), Err(_)) => assert_eq!(message(), e.to_string(), "{text}"),
                (x, y) => panic!("{text}: Rust {:?}, C {:?}", x.map(|b| b.len()), y.map(|b| b.len())),
            }
        }
        for x in [h, cl] {
            ok(unsafe { bk_img_anim_free(x) });
        }
    }
    // decoding the files through C as in Rust
    for f in &files {
        for text in ["", r#"{"limits": {"max_frames": 2}}"#, r#"{"keep_metadata": false}"#] {
            let o = if text.is_empty() { OpenOptions::default() } else { OpenOptions::from_text(text).unwrap() };
            let rust = imaging::decode_animated(f, &o);
            let (p, n) = s(text);
            let mut out = BkImgDecodedAnim { anim: null_mut(), format: 0 };
            let code = unsafe { bk_img_decode_animated(f.as_ptr(), f.len(), p, n, null(), &mut out) };
            match rust {
                Ok(d) => {
                    ok(code);
                    let a = rust_anim(out.anim);
                    assert_eq!(a.frames, d.animation.frames, "{text}");
                    assert_eq!(
                        (a.plays, a.background, &a.still),
                        (d.animation.plays, d.animation.background, &d.animation.still)
                    );
                    assert_eq!(a.meta.text, d.animation.meta.text);
                    assert_eq!(bk_img_warning_count(), d.warnings.len());
                    let want = Format::all().iter().position(|&g| g == d.format).unwrap() as u32 + 1;
                    assert_eq!(out.format, want);
                    ok(unsafe { bk_img_anim_free(out.anim) });
                }
                Err(e) => {
                    assert!(code < 0);
                    assert_eq!(message(), e.to_string());
                }
            }
        }
    }
    assert_eq!((bk_img_anim_live_handles(), bk_img_raster_live_handles(), bk_img_meta_live_handles()), before);
}

use brightkiln::imaging::Format;

#[test]
fn canvases_and_compose_match_rust() {
    let _g = serial();
    for a in animations() {
        let h = c_anim(&a);
        for text in [
            "",
            r#"{"format": {"mode": "rgba", "depth": "u16"}}"#,
            r#"{"background": "file_colour"}"#,
            r#"{"over": "libwebp"}"#,
            r#"{"over": "libwebp", "background": "file_colour"}"#,
        ] {
            let o = if text.is_empty() { ComposeOptions::default() } else { ComposeOptions::from_text(text).unwrap() };
            let want: Vec<Raster> = a.canvases(&o).unwrap().map(|c| c.unwrap()).collect();
            let (p, n) = s(text);
            let mut count = 0;
            let mut hs = vec![null_mut(); want.len()];
            ok(unsafe { bk_img_anim_canvases(h, p, n, null(), hs.as_mut_ptr(), hs.len(), &mut count) });
            assert_eq!(count, want.len());
            let got: Vec<Raster> = hs.into_iter().map(take_raster).collect();
            assert_eq!(got, want, "{text}");
            let last = want.len() - 1;
            let mut r = null_mut();
            ok(unsafe { bk_img_anim_compose(h, last, p, n, null(), &mut r) });
            assert_eq!(take_raster(r), want[last]);
            ok(unsafe { bk_img_anim_compose(h, 0, p, n, null(), &mut r) });
            assert_eq!(take_raster(r), a.compose_frame(0, &o).unwrap());
        }
        // too little room, no frame, bad options, cancelled
        let n = a.frames.len();
        let mut hs = vec![null_mut(); n];
        let mut count = 0;
        assert_eq!(
            unsafe { bk_img_anim_canvases(h, null(), 0, null(), hs.as_mut_ptr(), n - 1, &mut count) },
            BK_ERR_INVALID
        );
        assert_eq!(count, n);
        assert!(hs.iter().all(|p| p.is_null()));
        let mut r = null_mut();
        assert_eq!(unsafe { bk_img_anim_compose(h, n, null(), 0, null(), &mut r) }, BK_ERR_INVALID);
        let (p, l) = s(r#"{"format": {"mode": "rgb", "depth": "u8"}}"#);
        assert_eq!(unsafe { bk_img_anim_compose(h, 0, p, l, null(), &mut r) }, BK_ERR_INVALID);
        assert_eq!(
            message(),
            a.compose_frame(0, &ComposeOptions::from_text(r#"{"format": {"mode": "rgb", "depth": "u8"}}"#).unwrap())
                .unwrap_err()
                .to_string()
        );
        let (p, l) = s(r#"{"over": "fast"}"#);
        assert_eq!(unsafe { bk_img_anim_compose(h, 0, p, l, null(), &mut r) }, BK_ERR_INVALID);
        let (mut kind, mut has, mut off) = (0, 0u8, 0u64);
        unsafe { bk_img_error(&mut kind, &mut has, &mut off) };
        assert_eq!(kind, BK_IMG_E_TEXT);
        let mut ctl = null_mut();
        ok(unsafe { bk_img_control_new(&mut ctl) });
        ok(unsafe { bk_img_control_cancel(ctl) });
        assert_eq!(
            unsafe { bk_img_anim_canvases(h, null(), 0, ctl, hs.as_mut_ptr(), n, &mut count) },
            BK_ERR_CANCELLED
        );
        ok(unsafe { bk_img_control_free(ctl) });
        ok(unsafe { bk_img_anim_free(h) });
    }
}

#[test]
fn from_canvases_and_still_images_match_rust() {
    let _g = serial();
    let pics: Vec<Raster> = (0..5).map(|k| picture(20, 14, k / 2)).collect();
    let delays: Vec<Delay> = (0..5).map(|k| Delay::from_ms(30 + k * 5)).collect();
    let hs: Vec<*mut BkImgRaster> = pics.iter().map(c_raster).collect();
    let cs: Vec<*const BkImgRaster> = hs.iter().map(|&h| h as *const BkImgRaster).collect();
    let ds: Vec<BkImgFrame> =
        delays.iter().map(|d| BkImgFrame { delay_num: d.num, delay_den: d.den, ..BkImgFrame::default() }).collect();
    for crop in [0u8, 1] {
        let want = AnimatedRaster::from_canvases(pics.iter().cloned().zip(delays.iter().copied()), crop == 1).unwrap();
        let mut a = null_mut();
        ok(unsafe { bk_img_anim_from_canvases(cs.as_ptr(), ds.as_ptr(), cs.len(), crop, &mut a) });
        assert_eq!(rust_anim(a), want);
        ok(unsafe { bk_img_anim_free(a) });
    }
    let mut a = null_mut();
    assert_eq!(unsafe { bk_img_anim_from_canvases(cs.as_ptr(), ds.as_ptr(), 0, 0, &mut a) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_anim_from_canvases(cs.as_ptr(), ds.as_ptr(), 2, 2, &mut a) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_anim_from_canvases(null(), ds.as_ptr(), 2, 0, &mut a) }, BK_ERR_NULL);
    let odd = c_raster(&picture(3, 3, 0));
    let mixed = [cs[0], odd as *const BkImgRaster];
    assert_eq!(unsafe { bk_img_anim_from_canvases(mixed.as_ptr(), ds.as_ptr(), 2, 0, &mut a) }, BK_ERR_INVALID);
    // one still raster with its metadata
    let m = ImageMeta { gamma: Some(45455), ..ImageMeta::default() };
    let cm = c_meta(&m);
    ok(unsafe { bk_img_anim_from_raster(hs[0], cm, &mut a) });
    let want = AnimatedRaster::still_image(pics[0].clone(), m);
    let got = rust_anim(a);
    assert_eq!((got.frames, got.plays, got.meta.gamma), (want.frames, want.plays, want.meta.gamma));
    ok(unsafe { bk_img_anim_free(a) });
    ok(unsafe { bk_img_meta_free(cm) });
    for h in hs.into_iter().chain([odd]) {
        ok(unsafe { bk_img_raster_free(h) });
    }
}

#[test]
fn frames_are_checked() {
    let _g = serial();
    let mut a = null_mut();
    ok(unsafe { bk_img_anim_new(8, 8, &mut a) });
    assert_eq!(unsafe { bk_img_anim_validate(a) }, BK_ERR_INVALID);
    assert!(message().contains("no frames"));
    let r = c_raster(&picture(4, 4, 0));
    let f = BkImgFrame { x: 6, ..BkImgFrame::default() };
    ok(unsafe { bk_img_anim_insert_frame(a, 0, &f, r) });
    assert_eq!(unsafe { bk_img_anim_validate(a) }, BK_ERR_INVALID);
    assert_eq!(message(), "frame 0 does not fit on the 8 x 8 canvas");
    assert_eq!(encode_anim_c(a, r#"{"gif": {}}"#), Err(BK_ERR_INVALID));
    let good = BkImgFrame { x: 1, y: 2, delay_num: 1, delay_den: 10, dispose: 2, blend: 1 };
    ok(unsafe { bk_img_anim_set_frame(a, 0, &good, null()) });
    ok(unsafe { bk_img_anim_validate(a) });
    let mut got = BkImgFrame::default();
    ok(unsafe { bk_img_anim_frame(a, 0, &mut got, null_mut()) });
    assert_eq!(got, good);
    for bad in [BkImgFrame { dispose: 3, ..good }, BkImgFrame { blend: 2, ..good }] {
        assert_eq!(unsafe { bk_img_anim_set_frame(a, 0, &bad, null()) }, BK_ERR_INVALID);
        assert_eq!(unsafe { bk_img_anim_insert_frame(a, 1, &bad, r) }, BK_ERR_INVALID);
    }
    ok(unsafe { bk_img_anim_frame(a, 0, &mut got, null_mut()) });
    assert_eq!(got, good);
    assert_eq!(unsafe { bk_img_anim_frame(a, 1, &mut got, null_mut()) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_anim_insert_frame(a, 2, &good, r) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_anim_remove_frame(a, 1) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_anim_insert_frame(a, 1, null(), r) }, BK_ERR_NULL);
    let info = BkImgAnimInfo { width: 8, height: 8, has_background: 2, ..BkImgAnimInfo::default() };
    assert_eq!(unsafe { bk_img_anim_set_info(a, &info) }, BK_ERR_INVALID);
    let mut st = null_mut();
    assert_eq!(unsafe { bk_img_anim_still(a, &mut st) }, 0);
    assert!(st.is_null());
    ok(unsafe { bk_img_anim_set_still(a, r) });
    assert_eq!(unsafe { bk_img_anim_still(a, &mut st) }, 1);
    ok(unsafe { bk_img_raster_free(st) });
    ok(unsafe { bk_img_anim_set_still(a, null()) });
    assert_eq!(unsafe { bk_img_anim_still(a, &mut st) }, 0);
    ok(unsafe { bk_img_anim_free(a) });
    assert_eq!(unsafe { bk_img_anim_info(a, &mut BkImgAnimInfo::default()) }, BK_ERR_HANDLE);
    assert_eq!(unsafe { bk_img_anim_info(r as *const BkImgAnim, &mut BkImgAnimInfo::default()) }, BK_ERR_HANDLE);
    ok(unsafe { bk_img_anim_free(null_mut()) });
    ok(unsafe { bk_img_raster_free(r) });
}

#[test]
fn files_and_controls() {
    let _g = serial();
    let dir = std::env::temp_dir().join(format!("bk_ffi_imaging_anim_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = animations().remove(0);
    let h = c_anim(&a);
    let mut ctl = null_mut();
    ok(unsafe { bk_img_control_new(&mut ctl) });
    ok(unsafe { bk_img_control_set_threads(ctl, 1) });
    for (name, text) in [("a.gif", ""), ("b.png", ""), ("c.webp", r#"{"webp": {"lossy": {}}}"#)] {
        let path = dir.join(name);
        let (pp, pl) = s(path.to_str().unwrap());
        let (op, ol) = s(text);
        ok(unsafe { bk_img_save_animated(pp, pl, h, op, ol, ctl) });
        let opts = if text.is_empty() {
            EncodeOptions::for_path(&path).unwrap()
        } else {
            EncodeOptions::from_text(text).unwrap()
        };
        assert!(std::fs::read(&path).unwrap() == imaging::encode_animated(&a, &opts).unwrap(), "{name}");
        let mut out = BkImgDecodedAnim { anim: null_mut(), format: 0 };
        ok(unsafe { bk_img_open_animated(pp, pl, null(), 0, ctl, &mut out) });
        assert_eq!(
            rust_anim(out.anim).frames,
            imaging::open_animated(&path, &OpenOptions::default()).unwrap().animation.frames
        );
        ok(unsafe { bk_img_anim_free(out.anim) });
    }
    ok(unsafe { bk_img_control_cancel(ctl) });
    let (op, ol) = s(r#"{"gif": {}}"#);
    let (mut d, mut len) = (null_mut(), 0);
    assert_eq!(unsafe { bk_img_encode_animated(h, op, ol, ctl, &mut d, &mut len) }, BK_ERR_CANCELLED);
    let missing = dir.join("none.gif");
    let (pp, pl) = s(missing.to_str().unwrap());
    let mut out = BkImgDecodedAnim { anim: null_mut(), format: 0 };
    assert_eq!(unsafe { bk_img_open_animated(pp, pl, null(), 0, null(), &mut out) }, BK_ERR_IO);
    assert_eq!(unsafe { bk_img_encode_animated(h, null(), 0, null(), &mut d, &mut len) }, BK_ERR_INVALID);
    ok(unsafe { bk_img_control_free(ctl) });
    ok(unsafe { bk_img_anim_free(h) });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tiff_pages_match_rust() {
    let _g = serial();
    let pics = [picture(9, 7, 0), picture(5, 4, 1), picture(12, 3, 2)];
    let g = pics[1].convert(PixelFormat::GREY16, &Default::default()).unwrap();
    let metas = [ImageMeta::default(), ImageMeta { gamma: Some(100000), ..ImageMeta::default() }, ImageMeta::default()];
    let rs: Vec<*mut BkImgRaster> = [&pics[0], &g, &pics[2]].iter().map(|r| c_raster(r)).collect();
    let ms: Vec<*mut BkImgMeta> = metas.iter().map(c_meta).collect();
    let pages: Vec<BkImgPage> = rs
        .iter()
        .zip(&ms)
        .enumerate()
        .map(|(i, (&r, &m))| BkImgPage { raster: r, meta: if i == 2 { null() } else { m } })
        .collect();
    for text in
        ["", r#"{"tiff": {"compression": "lzw"}}"#, r#"{"tiff": {"compression": "deflate", "big_endian": true}}"#]
    {
        let opts = match EncodeOptions::from_text(if text.is_empty() { r#"{"tiff": {}}"# } else { text }).unwrap() {
            EncodeOptions::Tiff(o) => o,
            _ => unreachable!(),
        };
        let want =
            tiff::encode_pages(&[(&pics[0], &metas[0]), (&g, &metas[1]), (&pics[2], &ImageMeta::default())], &opts)
                .unwrap();
        let (p, n) = s(text);
        let (mut d, mut len) = (null_mut(), 0usize);
        ok(unsafe { bk_img_tiff_encode_pages(pages.as_ptr(), pages.len(), p, n, null(), &mut d, &mut len) });
        let got = unsafe { std::slice::from_raw_parts(d, len) }.to_vec();
        unsafe { bk_buffer_free(d, len) };
        assert!(got == want, "{text}");
        let info = tiff::pages(&got).unwrap();
        let mut count = 0;
        ok(unsafe { bk_img_tiff_pages(got.as_ptr(), got.len(), null_mut(), 0, &mut count) });
        assert_eq!(count, 3);
        let mut cs = vec![BkImgTiffPage::default(); 2];
        ok(unsafe { bk_img_tiff_pages(got.as_ptr(), got.len(), cs.as_mut_ptr(), 2, &mut count) });
        for (c, r) in cs.iter().zip(&info) {
            assert_eq!(
                (c.width, c.height, c.bits_per_sample, c.samples_per_pixel),
                (r.width, r.height, r.bits_per_sample, r.samples_per_pixel)
            );
            assert_eq!(
                (c.compression, c.photometric, c.ifd_offset),
                (r.compression.code(), r.photometric.code(), r.ifd_offset)
            );
            assert_eq!((c.has_page_number == 1).then_some((c.page_number, c.page_count)), r.page_number);
        }
        // each page decodes through the open options' "page"
        for (i, want) in [&pics[0], &g, &pics[2]].iter().enumerate() {
            let t = format!(r#"{{"page": {i}}}"#);
            let (p, n) = s(&t);
            let mut out = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
            ok(unsafe { bk_img_decode(got.as_ptr(), got.len(), p, n, null(), &mut out) });
            assert_eq!(&take_raster(out.raster), *want);
            ok(unsafe { bk_img_meta_free(out.meta) });
        }
    }
    let (p, n) = s(r#"{"png": {}}"#);
    let (mut d, mut len) = (null_mut(), 0usize);
    assert_eq!(unsafe { bk_img_tiff_encode_pages(pages.as_ptr(), 3, p, n, null(), &mut d, &mut len) }, BK_ERR_INVALID);
    assert_eq!(message(), "pages are written as TIFF, not PNG");
    assert_eq!(unsafe { bk_img_tiff_encode_pages(null(), 3, null(), 0, null(), &mut d, &mut len) }, BK_ERR_NULL);
    let junk = b"II*\0junk";
    let mut count = 0;
    assert_eq!(unsafe { bk_img_tiff_pages(junk.as_ptr(), junk.len(), null_mut(), 0, &mut count) }, BK_ERR_DECODE);
    for r in rs {
        ok(unsafe { bk_img_raster_free(r) });
    }
    for m in ms {
        ok(unsafe { bk_img_meta_free(m) });
    }
}

#[test]
fn metadata_entries_reach_files_as_in_rust() {
    let _g = serial();
    let mut m = ImageMeta::default();
    m.text.push(TextEntry::new("Title", "A test"));
    m.text.push(TextEntry { compressed: true, ..TextEntry::new("Description", "long words ".repeat(20).as_str()) });
    m.text.push(TextEntry {
        language: "fr".into(),
        translated_key: "Auteur".into(),
        kind: TextKind::Utf8,
        ..TextEntry::new("Author", "Élodie")
    });
    m.png_chunks.push(RawChunk { name: *b"teSt", data: vec![1, 2, 3], place: ChunkPlace::BeforeIdat });
    m.png_chunks.push(RawChunk { name: *b"laTe", data: vec![], place: ChunkPlace::AfterIdat });
    m.jpeg_segments.push(RawSegment { marker: 0xE5, data: b"app five".to_vec() });
    let h = c_meta(&m);
    let back = rust_meta(h);
    assert_eq!((&back.text, &back.png_chunks, &back.jpeg_segments), (&m.text, &m.png_chunks, &m.jpeg_segments));
    let r = picture(11, 7, 0);
    let cr = c_raster(&r);
    for text in [r#"{"png": {}}"#, r#"{"jpeg": {}}"#, r#"{"webp": {}}"#, r#"{"tiff": {}}"#] {
        let want = imaging::encode(&r, &m, &EncodeOptions::from_text(text).unwrap()).unwrap();
        let (p, n) = s(text);
        let (mut d, mut len) = (null_mut(), 0usize);
        ok(unsafe { bk_img_encode(cr, h, p, n, null(), &mut d, &mut len) });
        let got = unsafe { std::slice::from_raw_parts(d, len) }.to_vec();
        unsafe { bk_buffer_free(d, len) };
        assert!(got == want, "{text}");
        // and read back as Rust reads them
        let mut out = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
        ok(unsafe { bk_img_decode(got.as_ptr(), got.len(), null(), 0, null(), &mut out) });
        let rm = imaging::decode(&got, &OpenOptions::default()).unwrap().meta;
        let cm = rust_meta(out.meta);
        assert_eq!(
            (&cm.text, &cm.png_chunks, &cm.jpeg_segments),
            (&rm.text, &rm.png_chunks, &rm.jpeg_segments),
            "{text}"
        );
        ok(unsafe { bk_img_raster_free(out.raster) });
        ok(unsafe { bk_img_meta_free(out.meta) });
    }
    // finding, removing, and the checks
    let (kp, kl) = s("Author");
    let mut at = 9;
    assert_eq!(unsafe { bk_img_meta_find_text(h, kp, kl, &mut at) }, 1);
    assert_eq!(at, 2);
    let (kp, kl) = s("Nobody");
    assert_eq!(unsafe { bk_img_meta_find_text(h, kp, kl, &mut at) }, 0);
    ok(unsafe { bk_img_meta_remove_text(h, 0) });
    ok(unsafe { bk_img_meta_remove_chunk(h, 1) });
    ok(unsafe { bk_img_meta_remove_segment(h, 0) });
    let back = rust_meta(h);
    assert_eq!((back.text.len(), back.png_chunks.len(), back.jpeg_segments.len()), (2, 1, 0));
    let empty = BkImgText {
        key: null(),
        key_len: 0,
        value: null(),
        value_len: 0,
        language: null(),
        language_len: 0,
        translated_key: null(),
        translated_key_len: 0,
        kind: 0,
        compressed: 0,
    };
    assert_eq!(unsafe { bk_img_meta_insert_text(h, 0, &empty) }, BK_ERR_INVALID);
    let (k, kl) = s("Key");
    for bad in
        [BkImgText { key: k, key_len: kl, kind: 2, ..empty }, BkImgText { key: k, key_len: kl, compressed: 2, ..empty }]
    {
        assert_eq!(unsafe { bk_img_meta_insert_text(h, 0, &bad) }, BK_ERR_INVALID);
    }
    assert_eq!(unsafe { bk_img_meta_insert_text(h, 9, &BkImgText { key: k, key_len: kl, ..empty }) }, BK_ERR_INVALID);
    let bad_utf8 = [0xffu8];
    let t = BkImgText { key: k, key_len: kl, value: bad_utf8.as_ptr() as *const c_char, value_len: 1, ..empty };
    assert_eq!(unsafe { bk_img_meta_insert_text(h, 0, &t) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_meta_insert_chunk(h, 0, b"te5t".as_ptr(), 0, null(), 0) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_meta_insert_chunk(h, 0, b"teSt".as_ptr(), 3, null(), 0) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_meta_insert_chunk(h, 0, null(), 0, null(), 0) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_meta_insert_segment(h, 0, 0xDB, null(), 0) }, BK_ERR_INVALID);
    let big = vec![0u8; 65534];
    assert_eq!(unsafe { bk_img_meta_insert_segment(h, 0, 0xE1, big.as_ptr(), big.len()) }, BK_ERR_INVALID);
    let mut buf = [0u8; 4];
    let mut n = 0;
    assert_eq!(unsafe { bk_img_meta_text(h, 0, 4, buf.as_mut_ptr(), 4, &mut n) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_meta_text(h, 5, 0, buf.as_mut_ptr(), 4, &mut n) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_meta_chunk(h, 5, null_mut(), null_mut(), null_mut(), 0, null_mut()) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_img_meta_segment(h, 0, null_mut(), null_mut(), 0, null_mut()) }, BK_ERR_INVALID);
    ok(unsafe { bk_img_meta_free(h) });
    ok(unsafe { bk_img_raster_free(cr) });
}

#[test]
fn compose_option_text() {
    let _g = serial();
    let t = r#"{ "over": "libwebp", "background": "transparent" }"#;
    let (p, n) = s(t);
    let mut len = 0;
    ok(unsafe { bk_img_options_normalize(BK_IMG_OPTIONS_COMPOSE, p, n, null_mut(), 0, &mut len) });
    let mut buf = vec![0u8; len];
    ok(unsafe { bk_img_options_normalize(BK_IMG_OPTIONS_COMPOSE, p, n, buf.as_mut_ptr(), len, &mut len) });
    assert_eq!(String::from_utf8(buf).unwrap(), r#"{"over": "libwebp"}"#);
    ok(unsafe { bk_img_options_default(BK_IMG_OPTIONS_COMPOSE, 0, null_mut(), 0, &mut len) });
    assert_eq!(len, 2);
    let (p, n) = s(r#"{"format": {"mode": "indexed", "depth": "u16"}}"#);
    assert_eq!(
        unsafe { bk_img_options_normalize(BK_IMG_OPTIONS_COMPOSE, p, n, null_mut(), 0, &mut len) },
        BK_ERR_INVALID
    );
}

/// The animation `tests/c/imaging_smoke.c` builds: a 6 x 4 red canvas, then a 2 x 2 blue frame at (2, 1).
fn smoke_animation() -> AnimatedRaster {
    let mut red = Raster::new(6, 4, PixelFormat::RGBA8).unwrap();
    red.fill([1.0, 0.0, 0.0, 1.0]);
    let mut blue = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
    blue.fill([0.0, 0.0, 1.0, 1.0]);
    let mut a = AnimatedRaster::new(6, 4);
    a.frames.push(AnimFrame::new(red, Delay { num: 1, den: 10 }));
    a.frames.push(AnimFrame {
        x: 2,
        y: 1,
        dispose: Dispose::Background,
        ..AnimFrame::new(blue, Delay { num: 1, den: 10 })
    });
    a
}

/// The FNV-1a values `tests/c/imaging_smoke.c` checks for its animation.
#[test]
fn the_c_smoke_test_values() {
    let fnv = |b: &[u8]| b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3));
    let a = smoke_animation();
    for (text, want) in [(r#"{"gif": {}}"#, SMOKE_GIF), (r#"{"png": {}}"#, SMOKE_APNG)] {
        let b = imaging::encode_animated(&a, &EncodeOptions::from_text(text).unwrap()).unwrap();
        assert_eq!(fnv(&b), want, "{text}: {:016x}", fnv(&b));
    }
}

const SMOKE_GIF: u64 = 0x3704_839e_312d_54eb;
const SMOKE_APNG: u64 = 0x2777_cfb4_7eca_f3b1;

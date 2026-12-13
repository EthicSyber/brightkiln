//! Imaging operations on two images and those giving data out, through C against Rust (5c2): blending and
//! compositing (masks from a sources handle), histograms, auto levels and auto contrast settings (step text that
//! `bk_img_apply` turns into the same result), edges with their direction, and palettes for one or several rasters;
//! option text errors with their place, cancelling, hostile arguments and no handle left behind.

use brightkiln::imaging::adjust::{self, AdjustOptions, AutoLevels, HistogramOptions};
use brightkiln::imaging::batch::{LoadOptions, Pipeline, Sources, Step};
use brightkiln::imaging::composite::{self, BlendMode, Composite, Mask, MaskChannel, PorterDuff};
use brightkiln::imaging::filter::{self, EdgeDetect, EdgeOperator, Light};
use brightkiln::imaging::{self, AnimFrame, AnimatedRaster, Delay, Depth, Mode, PixelFormat, QuantizeOptions, Raster};
use brightkiln::*;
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

fn photo2(w: u32, h: u32) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    for y in 0..h {
        for x in 0..w {
            r.set_pixel(x, y, [(y % 7) as f32 / 6.0, 0.5, (x % 5) as f32 / 4.0, ((x + 2 * y) % 9) as f32 / 8.0]);
        }
    }
    r
}

fn grey(w: u32, h: u32) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::GREY8).unwrap();
    for y in 0..h {
        for x in 0..w {
            r.set_pixel(x, y, [((x * 3 + y) % 11) as f32 / 10.0; 4]);
        }
    }
    r
}

fn free_r(h: *mut BkImgRaster) {
    ok(unsafe { bk_img_raster_free(h) });
}

fn live() -> (usize, usize, usize) {
    (bk_img_raster_live_handles(), bk_img_histogram_live_handles(), bk_img_sources_live_handles())
}

#[test]
fn blending_matches_rust() {
    let _g = serial();
    let l0 = live();
    let modes = [
        ("normal", BlendMode::Normal),
        ("multiply", BlendMode::Multiply),
        ("screen", BlendMode::Screen),
        ("overlay", BlendMode::Overlay),
        ("color_dodge", BlendMode::ColorDodge),
        ("soft_light", BlendMode::SoftLight),
        ("difference", BlendMode::Difference),
        ("hue", BlendMode::Hue),
        ("luminosity", BlendMode::Luminosity),
    ];
    let pairs = [(photo(23, 17), photo2(23, 17)), (grey16(19, 13), grey(19, 13)), (indexed(16, 9), photo2(16, 9))];
    for (dr, sr) in &pairs {
        let (cd, cs) = (c_raster(dr), c_raster(sr));
        for (name, mode) in modes {
            for light in [None, Some(("linear", Light::Linear))] {
                let text = match light {
                    None => format!(r#"{{"mode": "{name}"}}"#),
                    Some((l, _)) => format!(r#"{{"mode": "{name}", "light": "{l}"}}"#),
                };
                let base = AdjustOptions { light: light.map_or(Light::Auto, |l| l.1), ..AdjustOptions::default() };
                let want = composite::blend(dr, sr, mode, &base);
                let (p, n) = s(&text);
                let mut out = null_mut();
                let code = unsafe { bk_img_blend(cd, cs, p, n, null(), &mut out) };
                match want {
                    Ok(w) => {
                        assert_eq!(code, BK_OK, "{text}: {}", message());
                        assert_eq!(rust_raster(out), w, "{text}");
                        free_r(out);
                    }
                    Err(e) => assert_eq!(message(), e.to_string(), "{text}"),
                }
            }
        }
        free_r(cd);
        free_r(cs);
    }
    // empty text: normal; sizes differ: the Rust error
    let (a, b) = (c_raster(&photo(5, 4)), c_raster(&photo(4, 5)));
    let mut out = null_mut();
    assert_eq!(unsafe { bk_img_blend(a, b, null(), 0, null(), &mut out) }, BK_ERR_INVALID);
    assert_eq!(message(), "blend needs two images of the same size");
    ok(unsafe { bk_img_blend(a, a, null(), 0, null(), &mut out) });
    assert_eq!(
        rust_raster(out),
        composite::blend(&photo(5, 4), &photo(5, 4), BlendMode::Normal, &Default::default()).unwrap()
    );
    free_r(out);
    let (p, n) = s(r#"{"mode": "dodge"}"#);
    assert_eq!(unsafe { bk_img_blend(a, a, p, n, null(), &mut out) }, BK_ERR_INVALID);
    assert_eq!(error_kind(), BK_IMG_E_TEXT);
    assert!(message().contains("unknown blend mode \"dodge\""), "{}", message());
    for h in [a, b] {
        free_r(h);
    }
    assert_eq!(live(), l0);
}

#[test]
fn compositing_matches_rust() {
    let _g = serial();
    let l0 = live();
    let (dst, src, m) = (photo(23, 17), photo2(9, 7), grey(9, 7));
    let (cd, cs, cm) = (c_raster(&dst), c_raster(&src), c_raster(&m));
    let mut srcs = null_mut();
    ok(unsafe { bk_img_sources_new(&mut srcs) });
    let (mn, ml) = s("m");
    ok(unsafe { bk_img_sources_add_image(srcs, mn, ml, cm) });
    let mask = |channel, offset| Some(Mask { offset, channel, ..Mask::new(m.clone()) });
    let cases: Vec<(&str, Composite)> = vec![
        ("{}", Composite::default()),
        (r#"{"x": 3, "y": -2}"#, Composite { x: 3, y: -2, ..Default::default() }),
        (r#"{"x": 20, "y": 15, "op": "xor"}"#, Composite { x: 20, y: 15, op: PorterDuff::Xor, ..Default::default() }),
        (
            r#"{"op": "atop", "blend": "multiply", "opacity": 0.5}"#,
            Composite { op: PorterDuff::Atop, blend: BlendMode::Multiply, opacity: 0.5, ..Default::default() },
        ),
        (
            r#"{"x": 4, "mask": {"image": "m"}}"#,
            Composite { x: 4, mask: mask(MaskChannel::Auto, None), ..Default::default() },
        ),
        (
            r#"{"mask": {"image": "m", "offset": [-1, 2], "channel": "luma"}, "luma_weights": [0.3, 0.6, 0.1]}"#,
            Composite {
                mask: mask(MaskChannel::Luma, Some((-1, 2))),
                luma_weights: [0.3, 0.6, 0.1],
                ..Default::default()
            },
        ),
        (
            r#"{"blend": "hue", "light": "linear", "dither": {"ordered": {"size": 4}}}"#,
            Composite {
                blend: BlendMode::Hue,
                base: AdjustOptions {
                    light: Light::Linear,
                    dither: imaging::Dither::Ordered { size: 4, amount: None },
                    ..Default::default()
                },
                ..Default::default()
            },
        ),
    ];
    for (text, c) in &cases {
        let want = composite::composite(&dst, &src, c).unwrap();
        let (p, n) = s(text);
        let mut out = null_mut();
        ok(unsafe { bk_img_composite(cd, cs, p, n, srcs, null(), &mut out) });
        assert_eq!(rust_raster(out), want, "{text}");
        free_r(out);
    }
    // the mask's name must be in the sources
    let (p, n) = s(r#"{"mask": {"image": "nope"}}"#);
    let mut out = null_mut();
    assert_eq!(unsafe { bk_img_composite(cd, cs, p, n, srcs, null(), &mut out) }, BK_ERR_INVALID);
    assert_eq!(error_kind(), BK_IMG_E_TEXT);
    assert!(message().contains("no picture or data named \"nope\""), "{}", message());
    let (p, n) = s(r#"{"opacity": 2}"#);
    assert_eq!(unsafe { bk_img_composite(cd, cs, p, n, null(), null(), &mut out) }, BK_ERR_INVALID);
    assert!(message().contains("opacity is a number in 0..=1"), "{}", message());
    assert!(out.is_null());
    ok(unsafe { bk_img_sources_free(srcs) });
    for h in [cd, cs, cm] {
        free_r(h);
    }
    assert_eq!(live(), l0);
}

fn c_hist(r: *const BkImgRaster, text: &str, control: *const BkControl) -> Result<*mut BkImgHistogram, i32> {
    let (p, n) = s(text);
    let mut h = null_mut();
    let code = unsafe { bk_img_histogram(r, p, n, control, &mut h) };
    if code == BK_OK {
        Ok(h)
    } else {
        Err(code)
    }
}

fn hist_bins(h: *const BkImgHistogram, ch: u32) -> Vec<u64> {
    let mut n = 0;
    ok(unsafe { bk_img_histogram_bins(h, ch, null_mut(), 0, &mut n) });
    let mut v = vec![0u64; n];
    ok(unsafe { bk_img_histogram_bins(h, ch, v.as_mut_ptr(), n, &mut n) });
    v
}

#[test]
fn histograms_match_rust() {
    let _g = serial();
    let l0 = live();
    let mut f = photo(23, 17).convert(PixelFormat::RGBA_F32, &Default::default()).unwrap();
    f.set_pixel(0, 0, [-0.5, 1.5, f32::NAN, 1.0]);
    let cases: Vec<(Raster, &str, HistogramOptions)> = vec![
        (photo(23, 17), "{}", HistogramOptions::default()),
        (
            photo(23, 17),
            r#"{"luma": true, "skip_transparent": true}"#,
            HistogramOptions { luma: true, skip_transparent: true, ..Default::default() },
        ),
        (grey16(19, 13), r#"{"luma": true}"#, HistogramOptions { luma: true, ..Default::default() }),
        (indexed(16, 9), "{}", HistogramOptions::default()),
        (
            f.clone(),
            r#"{"bins": 10, "range": [0.25, 0.75]}"#,
            HistogramOptions { bins: 10, range: [0.25, 0.75], ..Default::default() },
        ),
        (f, r#"{"bins": 1}"#, HistogramOptions { bins: 1, ..Default::default() }),
    ];
    for (r, text, o) in &cases {
        let want = adjust::histogram(r, o).unwrap();
        let cr = c_raster(r);
        let h = c_hist(cr, text, null()).unwrap_or_else(|_| panic!("{text}: {}", message()));
        let mut info = BkImgHistogramInfo::default();
        ok(unsafe { bk_img_histogram_info(h, &mut info) });
        let depth = [Depth::U8, Depth::U16, Depth::F32][info.depth as usize];
        assert_eq!(
            (depth, info.range, info.pixels, info.channels as usize),
            (want.depth, want.range, want.pixels, want.channels.len()),
            "{text}"
        );
        assert_eq!(info.has_luma == 1, want.luma.is_some());
        for (i, c) in want.channels.iter().enumerate() {
            assert_eq!(hist_bins(h, i as u32), c.bins, "{text} channel {i}");
            let mut cc = BkImgChannelCounts::default();
            ok(unsafe { bk_img_histogram_channel(h, i as u32, &mut cc) });
            assert_eq!((cc.below, cc.above, cc.nan, cc.total), (c.below, c.above, c.nan, c.total()));
        }
        if let Some(l) = &want.luma {
            assert_eq!(hist_bins(h, BK_IMG_HIST_LUMA), l.bins);
        } else {
            let mut n = 0;
            assert_eq!(unsafe { bk_img_histogram_bins(h, BK_IMG_HIST_LUMA, null_mut(), 0, &mut n) }, BK_ERR_INVALID);
        }
        let mut n = 0;
        assert_eq!(unsafe { bk_img_histogram_bins(h, info.channels, null_mut(), 0, &mut n) }, BK_ERR_INVALID);
        // a short buffer: the count, and only cap bins written
        let mut two = [7u64; 2];
        ok(unsafe { bk_img_histogram_bins(h, 0, two.as_mut_ptr(), 1, &mut n) });
        assert_eq!((n, two[0], two[1]), (want.channels[0].bins.len(), want.channels[0].bins[0], 7));
        ok(unsafe { bk_img_histogram_free(h) });
        free_r(cr);
    }
    let cr = c_raster(&photo(5, 5));
    for (bad, msg) in [
        (r#"{"bins": 0}"#, "1..=16777216 bins"),
        (r#"{"range": [1, 1]}"#, "1..=16777216 bins"),
        (r#"{"luma": 1}"#, "true or false"),
        (r#"{"threads": 2}"#, "unknown key \"threads\""),
    ] {
        assert_eq!(c_hist(cr, bad, null()), Err(BK_ERR_INVALID));
        assert_eq!(error_kind(), BK_IMG_E_TEXT);
        assert!(message().contains(msg), "{bad}: {}", message());
    }
    let mut c = null_mut();
    ok(unsafe { bk_control_new(&mut c) });
    ok(unsafe { bk_control_cancel(c) });
    assert_eq!(c_hist(cr, "{}", c), Err(BK_ERR_CANCELLED));
    ok(unsafe { bk_control_free(c) });
    let mut info = BkImgHistogramInfo::default();
    assert_eq!(unsafe { bk_img_histogram_info(DEAD_HANDLE as *const BkImgHistogram, &mut info) }, BK_ERR_HANDLE);
    ok(unsafe { bk_img_histogram_free(null_mut()) });
    free_r(cr);
    assert_eq!(live(), l0);
}

fn take_text(d: *mut u8, n: usize) -> String {
    let t = String::from_utf8(unsafe { std::slice::from_raw_parts(d, n) }.to_vec()).unwrap();
    unsafe { bk_buffer_free(d, n) };
    t
}

#[test]
fn auto_settings_are_levels_steps() {
    let _g = serial();
    let l0 = (live(), bk_img_meta_live_handles());
    for r in [
        photo(23, 17),
        grey16(19, 13),
        indexed(16, 9),
        photo(9, 6).convert(PixelFormat::RGBA_F32, &Default::default()).unwrap(),
    ] {
        let cr = c_raster(&r);
        for (text, o) in [
            ("{}", AutoLevels::default()),
            (
                r#"{"clip": 0.05, "light": "linear"}"#,
                AutoLevels { clip: 0.05, base: AdjustOptions { light: Light::Linear, ..Default::default() } },
            ),
        ] {
            for joint in [false, true] {
                let (p, n) = s(text);
                let (mut d, mut len) = (null_mut(), 0usize);
                let f = if joint { bk_img_auto_contrast_settings } else { bk_img_auto_levels_settings };
                ok(unsafe { f(cr, p, n, null(), &mut d, &mut len) });
                let t = take_text(d, len);
                let want =
                    if joint { adjust::auto_contrast_settings(&r, &o) } else { adjust::auto_levels_settings(&r, &o) }
                        .unwrap();
                let st = Step::from_text(&t, &LoadOptions::default(), &mut Sources::default()).unwrap();
                assert_eq!(st, Step::Levels(want), "{t}");
                // applied: the auto step's result
                let (sp, sn) = s(&t);
                let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
                ok(unsafe { bk_img_apply(cr, null(), sp, sn, null(), null(), &mut out) });
                let auto = if joint { adjust::auto_contrast(&r, &o) } else { adjust::auto_levels(&r, &o) }.unwrap();
                assert_eq!(rust_raster(out.raster), auto, "{t}");
                free_r(out.raster);
                ok(unsafe { bk_img_meta_free(out.meta) });
            }
        }
        free_r(cr);
    }
    let cr = c_raster(&photo(4, 4));
    let (p, n) = s(r#"{"clip": 0.5}"#);
    let (mut d, mut len) = (null_mut(), 0usize);
    assert_eq!(unsafe { bk_img_auto_levels_settings(cr, p, n, null(), &mut d, &mut len) }, BK_ERR_INVALID);
    assert!(message().contains("the clip share is 0..0.5"));
    assert_eq!(unsafe { bk_img_auto_levels_settings(cr, null(), 0, null(), null_mut(), &mut len) }, BK_ERR_NULL);
    free_r(cr);
    assert_eq!((live(), bk_img_meta_live_handles()), l0);
}

#[test]
fn edges_match_rust() {
    let _g = serial();
    let l0 = live();
    for r in [photo(23, 17), grey16(19, 13), indexed(16, 9)] {
        let cr = c_raster(&r);
        for (text, o) in [
            ("{}", EdgeDetect::default()),
            (
                r#"{"operator": "scharr", "direction": true, "scale": 2}"#,
                EdgeDetect { operator: EdgeOperator::Scharr, direction: true, scale: 2.0, ..Default::default() },
            ),
            (
                r#"{"operator": "laplacian", "edge": "mirror"}"#,
                EdgeDetect {
                    operator: EdgeOperator::Laplacian,
                    base: filter::FilterOptions { edge: imaging::Edge::Mirror, ..Default::default() },
                    ..Default::default()
                },
            ),
        ] {
            let want = filter::detect_edges(&r, &o).unwrap();
            let (p, n) = s(text);
            let (mut m, mut d) = (null_mut(), DEAD_HANDLE as *mut BkImgRaster);
            ok(unsafe { bk_img_edges(cr, p, n, null(), &mut m, &mut d) });
            assert_eq!(rust_raster(m), want.magnitude, "{text}");
            free_r(m);
            match want.direction {
                Some(w) => {
                    assert_eq!(rust_raster(d), w, "{text}");
                    free_r(d);
                }
                None => assert!(d.is_null()),
            }
            // the direction not wanted: dropped
            ok(unsafe { bk_img_edges(cr, p, n, null(), &mut m, null_mut()) });
            free_r(m);
        }
        free_r(cr);
    }
    let cr = c_raster(&photo(4, 4));
    let (p, n) = s(r#"{"operator": "laplacian", "direction": true}"#);
    let mut m = null_mut();
    assert_eq!(unsafe { bk_img_edges(cr, p, n, null(), &mut m, null_mut()) }, BK_ERR_INVALID);
    assert!(message().contains("the Laplacian has no direction"));
    free_r(cr);
    assert_eq!(live(), l0);
}

fn c_quantize(rs: &[*mut BkImgRaster], text: &str) -> Result<Vec<[u8; 4]>, i32> {
    let ptrs: Vec<*const BkImgRaster> = rs.iter().map(|&h| h as *const BkImgRaster).collect();
    let (p, n) = s(text);
    let mut buf = [0u8; 1024];
    let mut count = 0usize;
    let code = unsafe { bk_img_quantize(ptrs.as_ptr(), ptrs.len(), p, n, null(), buf.as_mut_ptr(), &mut count) };
    if code != BK_OK {
        return Err(code);
    }
    Ok(buf[..count * 4].as_chunks::<4>().0.to_vec())
}

#[test]
fn palettes_match_rust() {
    let _g = serial();
    let l0 = live();
    let frames =
        [photo(23, 17), photo2(23, 17), photo(23, 17).convert(PixelFormat::GREY16, &Default::default()).unwrap()];
    let hs: Vec<*mut BkImgRaster> = frames.iter().map(c_raster).collect();
    let opts = [
        ("{}", QuantizeOptions::default()),
        (r#"{"colors": 16, "refine": 0}"#, QuantizeOptions { colors: 16, refine: 0, ..Default::default() }),
        (
            r#"{"colors": 5, "reserve": [[0, 0, 0, 0], [255, 255, 255, 255]]}"#,
            QuantizeOptions { colors: 5, reserve: vec![[0; 4], [255; 4]], ..Default::default() },
        ),
    ];
    for (text, q) in &opts {
        // one raster: imaging::quantize
        for (f, &h) in frames.iter().zip(&hs) {
            assert_eq!(c_quantize(&[h], text).unwrap(), imaging::quantize(f, q).unwrap(), "{text}");
        }
        // several: the palette the quantize step gives an animation's frames
        let mut anim = AnimatedRaster::new(23, 17);
        for f in &frames[..2] {
            anim.frames.push(AnimFrame::new(f.clone(), Delay::from_ms(10)));
        }
        let st =
            Step::from_text(&format!(r#"{{"quantize": {text}}}"#), &LoadOptions::default(), &mut Sources::default())
                .unwrap();
        let out = Pipeline::new().then(st).apply_animated(&anim, &Default::default()).unwrap();
        let want = out.frames[0].raster.palette().to_vec();
        assert_eq!(c_quantize(&hs[..2], text).unwrap(), want, "{text}");
    }
    assert_eq!(c_quantize(&[], r#"{"reserve": [[1, 2, 3, 4]]}"#).unwrap(), vec![[1, 2, 3, 4]]);
    assert_eq!(c_quantize(&hs[..1], r#"{"colors": 0}"#), Err(BK_ERR_INVALID));
    assert_eq!(error_kind(), BK_IMG_E_TEXT);
    let mut buf = [0u8; 1024];
    let mut count = 0;
    assert_eq!(unsafe { bk_img_quantize(null(), 2, null(), 0, null(), buf.as_mut_ptr(), &mut count) }, BK_ERR_NULL);
    let dead = [DEAD_HANDLE as *const BkImgRaster];
    assert_eq!(
        unsafe { bk_img_quantize(dead.as_ptr(), 1, null(), 0, null(), buf.as_mut_ptr(), &mut count) },
        BK_ERR_HANDLE
    );
    assert_eq!(unsafe { bk_img_quantize(dead.as_ptr(), 0, null(), 0, null(), null_mut(), &mut count) }, BK_ERR_NULL);
    // fixed palettes
    for (r, g, b) in [(6u8, 6u8, 6u8), (2, 1, 1), (1, 1, 1)] {
        ok(unsafe { bk_img_uniform_palette(r, g, b, buf.as_mut_ptr(), &mut count) });
        assert_eq!(buf[..count * 4].as_chunks::<4>().0.to_vec(), imaging::uniform_palette(r, g, b).unwrap());
    }
    assert_eq!(unsafe { bk_img_uniform_palette(8, 8, 8, buf.as_mut_ptr(), &mut count) }, BK_ERR_INVALID);
    assert_eq!(message(), imaging::uniform_palette(8, 8, 8).unwrap_err().to_string());
    for n in [1u32, 2, 16, 256] {
        ok(unsafe { bk_img_grey_palette(n, buf.as_mut_ptr(), &mut count) });
        assert_eq!(buf[..count * 4].as_chunks::<4>().0.to_vec(), imaging::grey_palette(n as u16).unwrap());
    }
    for n in [0u32, 257, 70000] {
        assert_eq!(unsafe { bk_img_grey_palette(n, buf.as_mut_ptr(), &mut count) }, BK_ERR_INVALID, "{n}");
        assert_eq!(message(), "a grey palette has 1 to 256 entries");
    }
    for h in hs {
        free_r(h);
    }
    assert_eq!(live(), l0);
}

#[test]
fn every_option_kind_has_defaults_and_a_normal_form() {
    let _g = serial();
    for (kind, text, norm) in [
        (BK_IMG_OPTIONS_BLEND, r#"{"mode": "normal", "light": "auto"}"#, "{}"),
        (BK_IMG_OPTIONS_COMPOSITE, r#"{"op": "xor", "x": 0}"#, r#"{"op": "xor"}"#),
        (BK_IMG_OPTIONS_HISTOGRAM, r#"{"bins": 4096, "luma": true}"#, r#"{"luma": true}"#),
        (BK_IMG_OPTIONS_EDGES, r#"{"scale": 1, "operator": "scharr"}"#, r#"{"operator": "scharr"}"#),
        (BK_IMG_OPTIONS_AUTO_LEVELS, r#"{"clip": 0.02}"#, r#"{"clip": 0.02}"#),
        (BK_IMG_OPTIONS_QUANTIZE, r#"{"colors": 256, "refine": 1}"#, r#"{"refine": 1}"#),
    ] {
        let d = grab(|b, c, l| unsafe { bk_img_options_default(kind, 0, b, c, l) });
        assert_eq!(d, "{}", "{kind}");
        let (p, n) = s(text);
        let got = grab(|b, c, l| unsafe { bk_img_options_normalize(kind, p, n, b, c, l) });
        assert_eq!(got, norm, "{kind}");
    }
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3))
}

/// The values `tests/c/imaging_ops_smoke.c` checks for its 37 x 23 picture and 4 x 4 red logo: the FNV-1a of the
/// bytes of the picture blended with itself (multiply), the logo composited at (3, 2) with `atop`, the Sobel edge
/// magnitude, and the 8-colour palette; and its red channel's count of code 0.
const SMOKE_DATA: [u64; 5] =
    [0x7bfd_a962_1f22_69cc, 0x3b97_ec40_58c1_1d58, 0x5e14_4d09_2ab5_ca4e, 0x3133_3734_9abf_332d, 4];

#[test]
fn the_c_smoke_test_values() {
    let _g = serial();
    let img = photo(37, 23);
    let mut logo = Raster::new(4, 4, PixelFormat::RGBA8).unwrap();
    logo.fill([1.0, 0.0, 0.0, 1.0]);
    let got = [
        fnv(&composite::blend(&img, &img, BlendMode::Multiply, &Default::default()).unwrap().to_bytes()),
        fnv(&composite::composite(&img, &logo, &Composite { x: 3, y: 2, op: PorterDuff::Atop, ..Default::default() })
            .unwrap()
            .to_bytes()),
        fnv(&filter::detect_edges(&img, &EdgeDetect::default()).unwrap().magnitude.to_bytes()),
        fnv(imaging::quantize(&img, &QuantizeOptions { colors: 8, ..Default::default() }).unwrap().as_flattened()),
        adjust::histogram(&img, &HistogramOptions::default()).unwrap().channels[0].bins[0],
    ];
    assert_eq!(got, SMOKE_DATA, "{got:016x?}");
}

//! Colour management through C against Rust (0.34): `bk_img_profile_*` profiles (read, built in, built from
//! primaries and every kind of curve, described, from metadata, headers of kinds not applied), `bk_img_transform_*`
//! on rasters and packed pixels against `Transform`, a document's working profile, assign, convert and linear light
//! (history steps, undo), a view's display profile and display colour, a picker's display map; hostile values and
//! handles fail cleanly.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::color::{Curve, Primaries, Profile, ProfileInfo, Transform};
use brightkiln::imaging::doc::{Document, History, View};
use brightkiln::imaging::{Depth, ImageMeta, Mode, PixelFormat, Raster, Runner};
use brightkiln::*;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::bk_surface_new;

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

/// A failure whose message holds `what`.
fn fails(code: i32, what: &str) {
    assert!(code < 0, "expected a failure ({what}), got {code}");
    let m = message();
    assert!(m.contains(what), "{m:?} does not say {what:?}");
}

unsafe fn icc_of(p: *const BkImgProfile) -> Vec<u8> {
    let mut n = 0;
    ok(bk_img_profile_icc(p, null_mut(), 0, &mut n));
    let mut b = vec![0u8; n];
    ok(bk_img_profile_icc(p, b.as_mut_ptr(), n, &mut n));
    b
}

unsafe fn rust_of(p: *const BkImgProfile) -> Profile {
    Profile::parse(&icc_of(p)).unwrap()
}

unsafe fn parse(b: &[u8]) -> *mut BkImgProfile {
    let mut p = null_mut();
    ok(bk_img_profile_parse(b.as_ptr(), b.len(), &mut p));
    p
}

unsafe fn builtin(n: &str) -> *mut BkImgProfile {
    let mut p = null_mut();
    ok(bk_img_profile_builtin(n.as_ptr() as *const _, n.len(), &mut p));
    p
}

fn fmt(mode: u32, depth: u32) -> BkImgPixelFormat {
    BkImgPixelFormat { mode, depth, space: BK_IMG_SPACE_SRGB }
}

unsafe fn c_raster(r: &Raster) -> *mut BkImgRaster {
    let f = r.format();
    let mode = match f.mode {
        Mode::Grey => BK_IMG_MODE_GREY,
        Mode::GreyAlpha => BK_IMG_MODE_GREY_ALPHA,
        Mode::Rgb => BK_IMG_MODE_RGB,
        _ => BK_IMG_MODE_RGBA,
    };
    let depth = if f.depth == Depth::U16 { BK_IMG_DEPTH_U16 } else { BK_IMG_DEPTH_U8 };
    let b = r.to_bytes();
    let mut o = null_mut();
    let stride = r.width() as usize * f.bytes_per_pixel();
    ok(bk_img_raster_from_bytes(r.width(), r.height(), &fmt(mode, depth), b.as_ptr(), b.len(), stride, &mut o));
    o
}

unsafe fn bytes_of(r: *mut BkImgRaster, f: PixelFormat) -> Vec<u8> {
    let (mut w, mut h) = (0, 0);
    let mut cf = std::mem::zeroed::<BkImgPixelFormat>();
    ok(bk_img_raster_info(r, &mut w, &mut h, &mut cf));
    let stride = w as usize * f.bytes_per_pixel();
    let mut buf = vec![0u8; stride * h as usize];
    ok(bk_img_raster_read(r, null(), &cf, buf.as_mut_ptr(), buf.len(), stride));
    ok(bk_img_raster_free(r));
    buf
}

unsafe fn c_doc(d: &Document) -> *mut BkImgDoc {
    let f = d.to_bkimage(&Default::default()).unwrap();
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    ok(bk_img_doc_load(f.as_ptr(), f.len(), null(), 0, null(), &mut l));
    l.doc
}

unsafe fn flat_of(d: *const BkImgDoc, f: PixelFormat) -> Vec<u8> {
    let mut r = null_mut();
    ok(bk_img_doc_flatten(d, null(), &mut r));
    bytes_of(r, f)
}

fn curve(kind: u32, para: u32, params: [f64; 7], samples: &[u16]) -> BkImgCurve {
    BkImgCurve {
        kind,
        para,
        params,
        samples: if samples.is_empty() { null() } else { samples.as_ptr() },
        count: samples.len(),
    }
}

#[test]
fn profiles_are_read_built_and_described_as_rust_does() {
    unsafe {
        for (n, want) in
            [("srgb", Profile::srgb()), ("linear_srgb", Profile::linear_srgb()), ("display_p3", Profile::display_p3())]
        {
            let p = builtin(n);
            assert_eq!(icc_of(p), want.icc(), "{n}");
            let mut buf = [0u8; 64];
            let mut len = 0;
            ok(bk_img_profile_name(p, buf.as_mut_ptr(), buf.len(), &mut len));
            assert_eq!(&buf[..len], want.name().as_bytes());
            let mut i = std::mem::zeroed::<BkImgProfileInfo>();
            ok(bk_img_profile_info(p, &mut i));
            assert_eq!((i.major, i.minor, i.grey, i.curves), (4, 4, 0, 3));
            assert_eq!(i.fingerprint, want.fingerprint());
            let m = want.matrix().unwrap();
            assert_eq!(i.matrix, [m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1], m[2][2]]);
            // read back from its bytes: equal
            let q = parse(&icc_of(p));
            assert_eq!(bk_img_profile_equal(p, q), 1);
            ok(bk_img_profile_free(q));
            ok(bk_img_profile_free(p));
        }
        let (a, b) = (builtin("srgb"), builtin("display_p3"));
        assert_eq!(bk_img_profile_equal(a, b), 0);
        // every kind of curve, built from C as Rust builds it, and read back
        let samples: Vec<u16> = (0..33).map(|i| ((i as f64 / 32.0).powf(2.1) * 65535.0) as u16).collect();
        let curves = [
            (curve(BK_IMG_CURVE_IDENTITY, 0, [0.0; 7], &[]), Curve::Identity),
            (curve(BK_IMG_CURVE_GAMMA, 0, [1.8, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], &[]), Curve::Gamma(1.8)),
            (curve(BK_IMG_CURVE_SAMPLED, 0, [0.0; 7], &samples), Curve::Sampled(samples.clone().into())),
            (
                curve(BK_IMG_CURVE_PARAMETRIC, 4, [2.6, 0.9, 0.1, 0.07, 0.05, 0.002, 0.003], &[]),
                Curve::Parametric { kind: 4, params: [2.6, 0.9, 0.1, 0.07, 0.05, 0.002, 0.003] },
            ),
        ];
        let pr = BkImgPrimaries { white: [0.3127, 0.329], red: [0.64, 0.33], green: [0.3, 0.6], blue: [0.15, 0.06] };
        for (c, rc) in &curves {
            let mut p = null_mut();
            ok(bk_img_profile_rgb(&pr, c, "mine".as_ptr() as *const _, 4, &mut p));
            let want = Profile::rgb(&Primaries::SRGB, rc.clone(), "mine").unwrap();
            assert_eq!(icc_of(p), want.icc());
            // its curves as C reads them
            let read = want.curves();
            for (k, rcv) in read.iter().enumerate() {
                let mut out = std::mem::zeroed::<BkImgCurve>();
                let mut buf = vec![0u16; 100];
                ok(bk_img_profile_curve(p, k, &mut out, buf.as_mut_ptr(), buf.len()));
                assert!(out.samples.is_null());
                match rcv {
                    Curve::Sampled(s) => {
                        assert_eq!((out.kind, out.count), (BK_IMG_CURVE_SAMPLED, s.len()));
                        assert_eq!(&buf[..s.len()], &s[..]);
                    }
                    Curve::Gamma(g) => assert_eq!((out.kind, out.params[0]), (BK_IMG_CURVE_GAMMA, *g)),
                    Curve::Parametric { kind, params } => {
                        assert_eq!((out.kind, out.para, out.params), (BK_IMG_CURVE_PARAMETRIC, *kind as u32, *params))
                    }
                    _ => assert_eq!(out.kind, BK_IMG_CURVE_IDENTITY),
                }
            }
            fails(bk_img_profile_curve(p, 3, &mut std::mem::zeroed(), null_mut(), 0), "3 curves");
            let mut g = null_mut();
            ok(bk_img_profile_grey(c, null(), 0, &mut g));
            assert_eq!(icc_of(g), Profile::grey(rc.clone(), "").unwrap().icc());
            let mut i = std::mem::zeroed::<BkImgProfileInfo>();
            ok(bk_img_profile_info(g, &mut i));
            assert_eq!((i.grey, i.curves, i.matrix), (1, 1, [0.0; 9]));
            ok(bk_img_profile_free(g));
            ok(bk_img_profile_free(p));
        }
        ok(bk_img_profile_free(a));
        ok(bk_img_profile_free(b));
    }
}

#[test]
fn profiles_come_from_metadata() {
    unsafe {
        let mut m = null_mut();
        ok(bk_img_meta_new(&mut m));
        let mut p: *mut BkImgProfile = std::ptr::dangling_mut();
        assert_eq!(bk_img_profile_from_meta(m, &mut p), 0);
        assert!(p.is_null());
        let mut f = std::mem::zeroed::<BkImgMetaFields>();
        ok(bk_img_meta_fields(m, &mut f));
        f.has_gamma = 1;
        f.gamma = 100_000;
        ok(bk_img_meta_set_fields(m, &f));
        assert_eq!(bk_img_profile_from_meta(m, &mut p), 1);
        assert!(rust_of(p) == Profile::linear_srgb());
        ok(bk_img_profile_free(p));
        let p3 = Profile::display_p3();
        ok(bk_img_meta_set_icc(m, "P3".as_ptr() as *const _, 2, p3.icc().as_ptr(), p3.icc().len()));
        assert_eq!(bk_img_profile_from_meta(m, &mut p), 1);
        assert!(rust_of(p) == p3);
        ok(bk_img_profile_free(p));
        // a broken one fails; null metadata is empty metadata
        ok(bk_img_meta_set_icc(m, null(), 0, [1u8, 2, 3].as_ptr(), 3));
        assert!(bk_img_profile_from_meta(m, &mut p) < 0);
        assert_eq!(bk_img_profile_from_meta(null(), &mut p), 0);
        ok(bk_img_meta_free(m));
    }
}

#[test]
fn headers_describe_kinds_not_applied() {
    unsafe {
        let mut b = Profile::srgb().icc().to_vec();
        b[12..16].copy_from_slice(b"prtr");
        b[16..20].copy_from_slice(b"CMYK");
        let want = ProfileInfo::read(&b).unwrap();
        let mut h = std::mem::zeroed::<BkImgIccHeader>();
        let mut name = [0u8; 64];
        let mut n = 0;
        ok(bk_img_icc_header(b.as_ptr(), b.len(), &mut h, name.as_mut_ptr(), name.len(), &mut n));
        assert_eq!((h.major, h.minor, h.supported), (want.version.0, want.version.1, 0));
        assert_eq!((&h.device_class, &h.space, &h.pcs), (b"prtr", b"CMYK", b"XYZ "));
        assert_eq!(&name[..n], want.name.as_bytes());
        // without a name buffer
        ok(bk_img_icc_header(b.as_ptr(), b.len(), &mut h, null_mut(), 0, null_mut()));
        let mut p = null_mut();
        let e = bk_img_profile_parse(b.as_ptr(), b.len(), &mut p);
        assert_eq!(e, BK_ERR_DECODE, "{}", message());
        fails(bk_img_icc_header([0u8; 8].as_ptr(), 8, &mut h, null_mut(), 0, null_mut()), "ICC");
    }
}

#[test]
fn transforms_give_rusts_bytes() {
    unsafe {
        let mut rng = doc_fix::Lcg(4);
        let pairs = [("srgb", "display_p3"), ("display_p3", "linear_srgb"), ("srgb", "srgb")];
        for (s, d) in pairs {
            let (ps, pd) = (builtin(s), builtin(d));
            let mut t = null_mut();
            ok(bk_img_transform_new(ps, pd, &mut t));
            let rt = Transform::new(&rust_of(ps), &rust_of(pd)).unwrap();
            assert_eq!(bk_img_transform_is_identity(t), rt.is_identity() as i32);
            for depth in [Depth::U8, Depth::U16] {
                for mode in [Mode::Rgba, Mode::Rgb, Mode::Grey] {
                    let img = doc_fix::picture(&mut rng, 37, 21, depth, false);
                    let img = img.convert(PixelFormat::new(mode, depth), &Default::default()).unwrap();
                    let want = rt.apply(&img, &Runner::new(1)).unwrap();
                    let mut o = null_mut();
                    ok(bk_img_transform_apply(t, c_raster(&img), null(), &mut o));
                    assert_eq!(bytes_of(o, want.format()), want.to_bytes(), "{s} to {d} {mode:?} {depth:?}");
                    if mode != Mode::Grey {
                        // packed pixels in place
                        let mut px = img.to_bytes();
                        let cd = if depth == Depth::U16 { BK_IMG_DEPTH_U16 } else { BK_IMG_DEPTH_U8 };
                        let cm = if mode == Mode::Rgb { BK_IMG_MODE_RGB } else { BK_IMG_MODE_RGBA };
                        ok(bk_img_transform_apply_pixels(t, &fmt(cm, cd), px.as_mut_ptr(), px.len()));
                        assert_eq!(px, want.to_bytes());
                        fails(bk_img_transform_apply_pixels(t, &fmt(cm, cd), px.as_mut_ptr(), px.len() - 1), "pixels");
                    }
                }
            }
            ok(bk_img_transform_free(t));
            ok(bk_img_profile_free(ps));
            ok(bk_img_profile_free(pd));
        }
    }
}

#[test]
fn documents_assign_convert_and_draw_in_linear_light() {
    unsafe {
        let mut d0 = doc_fix::random_doc(12, 90, 70, Depth::U8, 4);
        if d0.profile().is_err() {
            // a profile brightkiln cannot apply: refused, nothing changes
            let d = c_doc(&d0);
            let mut p = null_mut();
            assert!(bk_img_doc_profile(d, &mut p) < 0);
            ok(bk_img_doc_free(d));
            d0.set_meta(ImageMeta::default());
        }
        let d = c_doc(&d0);
        ok(bk_img_doc_history_on(d, null()));
        let mut p = null_mut();
        ok(bk_img_doc_profile(d, &mut p));
        assert!(rust_of(p) == Profile::srgb());
        ok(bk_img_profile_free(p));
        // assign, convert and linear light against a Rust history
        let mut h = History::new(d0.clone(), Default::default());
        let p3 = builtin("display_p3");
        ok(bk_img_doc_assign_profile(d, p3));
        h.assign_profile(Some(&Profile::display_p3())).unwrap();
        let lin = builtin("linear_srgb");
        ok(bk_img_doc_convert_profile(d, lin));
        h.convert_profile(&Profile::linear_srgb()).unwrap();
        assert_eq!(bk_img_doc_linear_light(d), 0);
        ok(bk_img_doc_set_linear_light(d, 1));
        h.set_linear_light(true).unwrap();
        assert_eq!(bk_img_doc_linear_light(d), 1);
        let f = d0.format();
        let want = h.document().flatten(&Default::default()).unwrap().to_bytes();
        assert_eq!(flat_of(d, f), want);
        let mut info = std::mem::zeroed::<BkImgHistoryInfo>();
        ok(bk_img_doc_history_info(d, &mut info));
        assert_eq!(info.undo_steps, 3);
        // undo the three steps: the first document's pixels again
        for _ in 0..3 {
            assert_eq!(bk_img_doc_undo(d), 1);
        }
        assert_eq!(bk_img_doc_linear_light(d), 0);
        assert_eq!(flat_of(d, f), d0.flatten(&Default::default()).unwrap().to_bytes());
        // null assigns none; a null profile to convert to, or a bad flag, fails
        ok(bk_img_doc_assign_profile(d, null()));
        fails(bk_img_doc_convert_profile(d, null()), "null");
        fails(bk_img_doc_set_linear_light(d, 2), "0 or 1");
        fails(bk_img_doc_assign_profile(d, DEAD_HANDLE as *const BkImgProfile), "profile handle");
        ok(bk_img_profile_free(p3));
        ok(bk_img_profile_free(lin));
        ok(bk_img_doc_free(d));
    }
}

#[test]
fn views_draw_through_a_display_profile() {
    unsafe {
        let d0 = doc_fix::random_doc(3, 120, 80, Depth::U16, 3);
        let d = c_doc(&d0);
        let mut v = null_mut();
        ok(bk_img_view_new(100, 70, 1.0, &mut v));
        let mut p: *mut BkImgProfile = std::ptr::dangling_mut();
        assert_eq!(bk_img_view_display_profile(v, &mut p), 0);
        assert!(p.is_null());
        let p3 = builtin("display_p3");
        ok(bk_img_view_set_display_profile(v, p3));
        assert_eq!(bk_img_view_display_profile(v, &mut p), 1);
        assert_eq!(bk_img_profile_equal(p, p3), 1);
        ok(bk_img_profile_free(p));
        let mut rv = View::new(100, 70, 1.0).unwrap();
        rv.set_display_profile(Some(Profile::display_p3()));
        let mut r = null_mut();
        ok(bk_img_view_render(v, d, &mut r));
        let want = rv.render(&d0).unwrap();
        assert_eq!(bytes_of(r, want.format()), want.to_bytes());
        let codes = [65535u16, 0, 0, 65535];
        let mut c = [0u8; 4];
        ok(bk_img_view_display_color(v, d, codes.as_ptr(), c.as_mut_ptr()));
        assert_eq!(c, rv.display_color(&d0, codes));
        ok(bk_img_view_set_display_profile(v, null()));
        ok(bk_img_view_display_color(v, d, codes.as_ptr(), c.as_mut_ptr()));
        assert_eq!(c, [255, 0, 0, 255]);
        ok(bk_img_profile_free(p3));
        ok(bk_img_view_free(v));
        ok(bk_img_doc_free(d));
    }
}

#[test]
fn a_picker_draws_through_a_transform() {
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(300, 300, &mut ui));
        let c = [255u16, 0, 0, 255];
        let mut id = 0;
        ok(bk_ui_add_color_picker(ui, BK_UI_ROOT, c.as_ptr(), 8, &mut id));
        let draw = |ui: *mut BkUi| -> Vec<u8> {
            let s = bk_surface_new(300, 300);
            ok(bk_ui_draw(ui, s));
            let px = std::slice::from_raw_parts(bk_surface_pixels(s), 300 * 300 * 4).to_vec();
            bk_surface_free(s);
            px
        };
        let plain = draw(ui);
        let (a, b) = (builtin("srgb"), builtin("display_p3"));
        let mut t = null_mut();
        ok(bk_img_transform_new(a, b, &mut t));
        ok(bk_ui_set_color_picker_display(ui, id, t));
        assert!(draw(ui) != plain, "the display map changes what shows");
        let mut v = [0u16; 4];
        let mut depth = 0;
        ok(bk_ui_color_picker_value(ui, id, v.as_mut_ptr(), &mut depth));
        assert_eq!(v, c, "the colour stays the stored codes");
        ok(bk_ui_set_color_picker_display(ui, id, null()));
        assert!(draw(ui) == plain);
        assert!(bk_ui_set_color_picker_display(ui, 999, t) < 0);
        assert!(bk_ui_set_color_picker_display(ui, id, DEAD_HANDLE as *const BkImgTransform) < 0);
        ok(bk_img_transform_free(t));
        ok(bk_img_profile_free(a));
        ok(bk_img_profile_free(b));
        bk_ui_free(ui);
    }
}

#[test]
fn hostile_values_fail_cleanly() {
    unsafe {
        let mut p = null_mut();
        for n in [0usize, 1, 127, 128, 200] {
            let b = vec![0xffu8; n];
            assert!(bk_img_profile_parse(b.as_ptr(), b.len(), &mut p) < 0);
        }
        fails(bk_img_profile_parse(null(), 4, &mut p), "null");
        fails(bk_img_profile_builtin("adobe".as_ptr() as *const _, 5, &mut p), "no built-in profile");
        fails(bk_img_profile_builtin(null(), 0, &mut p), "name");
        let pr = BkImgPrimaries::default();
        let g = curve(BK_IMG_CURVE_GAMMA, 0, [2.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], &[]);
        fails(bk_img_profile_rgb(&pr, &g, null(), 0, &mut p), "chromaticity");
        fails(bk_img_profile_rgb(null(), &g, null(), 0, &mut p), "primaries");
        for (c, what) in [
            (curve(BK_IMG_CURVE_GAMMA, 0, [f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], &[]), "finite"),
            (curve(BK_IMG_CURVE_GAMMA, 0, [-1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], &[]), "above 0"),
            (curve(BK_IMG_CURVE_SAMPLED, 0, [0.0; 7], &[5]), "2 samples"),
            (curve(BK_IMG_CURVE_PARAMETRIC, 9, [1.0; 7], &[]), "1 to 4"),
            (curve(7, 0, [0.0; 7], &[]), "BK_IMG_CURVE_"),
        ] {
            fails(bk_img_profile_grey(&c, null(), 0, &mut p), what);
        }
        let s = curve(BK_IMG_CURVE_SAMPLED, 0, [0.0; 7], &[]);
        let s = BkImgCurve { count: 4, ..s };
        fails(bk_img_profile_grey(&s, null(), 0, &mut p), "null");
        fails(bk_img_profile_grey(null(), null(), 0, &mut p), "null");
        // handles: freed twice, never made
        let q = builtin("srgb");
        ok(bk_img_profile_free(q));
        assert!(bk_img_profile_free(q) < 0);
        let mut i = std::mem::zeroed::<BkImgProfileInfo>();
        fails(bk_img_profile_info(q, &mut i), "profile handle");
        let mut t = null_mut();
        fails(bk_img_transform_new(q, q, &mut t), "profile handle");
        fails(bk_img_transform_is_identity(null()), "null");
        // an RGB raster through a grey profile's transform is refused
        let mut gp = null_mut();
        ok(bk_img_profile_grey(&g, null(), 0, &mut gp));
        let sr = builtin("srgb");
        ok(bk_img_transform_new(gp, sr, &mut t));
        let img = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
        let mut o = null_mut();
        fails(bk_img_transform_apply(t, c_raster(&img), null(), &mut o), "grey source");
        ok(bk_img_transform_free(t));
        ok(bk_img_profile_free(gp));
        ok(bk_img_profile_free(sr));
    }
}

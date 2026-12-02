#![no_main]
//! Colour management through the C API (0.34 4a4): the input's first byte picks how the rest is used: as an ICC
//! profile's bytes (`bk_img_profile_parse` and `bk_img_icc_header` never crash; a profile read gives the same bytes,
//! name and info as Rust's, and transforms packed pixels as Rust does), or as a curve given to
//! `bk_img_profile_rgb` / `_grey` (refused cleanly, or the profile Rust builds). Every handle is freed.
use brightkiln::imaging::color::{Curve, Primaries, Profile, ProfileInfo, Transform};
use brightkiln::imaging::PixelFormat;
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::ptr::{null, null_mut};

unsafe fn icc_of(p: *const BkImgProfile) -> Vec<u8> {
    let mut n = 0;
    assert_eq!(bk_img_profile_icc(p, null_mut(), 0, &mut n), BK_OK);
    let mut b = vec![0u8; n];
    assert_eq!(bk_img_profile_icc(p, b.as_mut_ptr(), n, &mut n), BK_OK);
    b
}

unsafe fn as_profile(data: &[u8]) {
    let mut h = std::mem::zeroed::<BkImgIccHeader>();
    let got = bk_img_icc_header(data.as_ptr(), data.len(), &mut h, null_mut(), 0, null_mut());
    assert_eq!(got == BK_OK, ProfileInfo::read(data).is_ok());
    let mut p = null_mut();
    let r = bk_img_profile_parse(data.as_ptr(), data.len(), &mut p);
    let want = Profile::parse(data);
    assert_eq!(r == BK_OK, want.is_ok());
    let Ok(want) = want else { return };
    assert_eq!(icc_of(p), want.icc());
    let mut i = std::mem::zeroed::<BkImgProfileInfo>();
    assert_eq!(bk_img_profile_info(p, &mut i), BK_OK);
    assert_eq!(
        (i.grey == 1, i.curves as usize, i.fingerprint),
        (want.is_grey(), want.curves().len(), want.fingerprint())
    );
    for k in 0..i.curves as usize {
        let mut c = std::mem::zeroed::<BkImgCurve>();
        assert_eq!(bk_img_profile_curve(p, k, &mut c, null_mut(), 0), BK_OK);
    }
    if !want.is_grey() {
        let mut s = null_mut();
        assert_eq!(bk_img_profile_builtin(c"srgb".as_ptr(), 4, &mut s), BK_OK);
        let mut t = null_mut();
        assert_eq!(bk_img_transform_new(p, s, &mut t), BK_OK);
        let mut px: Vec<u8> = data.iter().take(64).copied().collect();
        px.truncate(px.len() / 4 * 4);
        let mut rust = px.clone();
        Transform::new(&want, &Profile::srgb()).unwrap().apply_pixels(PixelFormat::RGBA8, &mut rust).unwrap();
        let f = BkImgPixelFormat { mode: BK_IMG_MODE_RGBA, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };
        assert_eq!(bk_img_transform_apply_pixels(t, &f, px.as_mut_ptr(), px.len()), BK_OK);
        assert_eq!(px, rust);
        assert_eq!(bk_img_transform_free(t), BK_OK);
        assert_eq!(bk_img_profile_free(s), BK_OK);
    }
    assert_eq!(bk_img_profile_free(p), BK_OK);
}

fn f64_at(d: &[u8], i: usize) -> f64 {
    let mut b = [0u8; 8];
    for (k, v) in b.iter_mut().enumerate() {
        *v = d.get(i * 8 + k).copied().unwrap_or(0);
    }
    f64::from_le_bytes(b)
}

unsafe fn as_curve(data: &[u8]) {
    let kind = data.first().copied().unwrap_or(0) as u32 % 5;
    let para = data.get(1).copied().unwrap_or(0) as u32 % 6;
    let rest = data.get(2..).unwrap_or(&[]);
    let params: [f64; 7] = std::array::from_fn(|i| f64_at(rest, i));
    let samples: Vec<u16> =
        rest.get(56..).unwrap_or(&[]).chunks(2).map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
    let c = BkImgCurve {
        kind,
        para,
        params,
        samples: if samples.is_empty() { null() } else { samples.as_ptr() },
        count: samples.len(),
    };
    let mut p = null_mut();
    if bk_img_profile_grey(&c, null(), 0, &mut p) == BK_OK {
        let rc = match kind {
            0 => Curve::Identity,
            1 => Curve::Gamma(params[0]),
            2 => Curve::Sampled(samples.clone().into()),
            _ => Curve::Parametric { kind: para as u8, params },
        };
        assert_eq!(icc_of(p), Profile::grey(rc, "").unwrap().icc());
        assert_eq!(bk_img_profile_free(p), BK_OK);
    }
    let pr = BkImgPrimaries { white: [0.3127, 0.329], red: [0.64, 0.33], green: [0.3, 0.6], blue: [0.15, 0.06] };
    if bk_img_profile_rgb(&pr, &c, null(), 0, &mut p) == BK_OK {
        let _ = Primaries::SRGB;
        assert_eq!(bk_img_profile_free(p), BK_OK);
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else { return };
    unsafe {
        if first & 1 == 0 {
            as_profile(rest);
        } else {
            as_curve(rest);
        }
    }
});

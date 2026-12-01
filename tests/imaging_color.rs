//! Colour management (0.34 4a1): profiles read, refused and built; transforms against the independent reference in
//! `support/icc_ref.rs`, code for code; the profile step of pipelines.

#[path = "support/icc_ref.rs"]
mod icc_ref;

use brightkiln::imaging::color::{Curve, Primaries, Profile, ProfileInfo, Transform};
use brightkiln::imaging::{
    Chromaticities, ColorSpace, Depth, ErrorKind, IccProfile, ImageMeta, Mode, PixelFormat, Raster, RenderingIntent,
    Runner,
};
use icc_ref::{curv, para, IccFix, RTransform, Rng};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// The profiles the transforms are checked with: built in, built, and written by hand in versions 2 and 4 with
/// every kind of curve (sampled ones falling somewhere among them).
fn profiles() -> Vec<(String, Vec<u8>)> {
    let p3 = Profile::display_p3().matrix().unwrap();
    let srgb = Profile::srgb().matrix().unwrap();
    let samples: Vec<u16> = (0..1024).map(|i| ((i as f64 / 1023.0).powf(1.8) * 65535.0).round() as u16).collect();
    let v2 = IccFix::rgb(
        2,
        p3,
        [curv(&samples), curv(&[563]), para(4, &[2.4, 0.947867, 0.052133, 0.077399, 0.04045, 0.01, 0.0])],
        "hand v2",
    );
    let v4 = IccFix::rgb(
        4,
        srgb,
        [para(1, &[2.0, 1.2, -0.1]), para(2, &[1.5, 1.0, 0.0, 0.05]), curv(&[0, 40000, 30000, 50000, 65535])],
        "falling curves",
    );
    let grey_fix = IccFix::grey(2, curv(&[0, 9000, 30000, 65535]));
    vec![
        ("srgb".into(), Profile::srgb().icc().to_vec()),
        ("linear".into(), Profile::linear_srgb().icc().to_vec()),
        ("p3".into(), Profile::display_p3().icc().to_vec()),
        ("v2".into(), v2.bytes()),
        ("v4".into(), v4.bytes()),
        ("grey22".into(), Profile::grey(Curve::Gamma(2.2), "grey 2.2").unwrap().icc().to_vec()),
        ("greyfix".into(), grey_fix.bytes()),
    ]
}

fn rd(bytes: &[u8], depth: Depth, i: usize) -> u32 {
    match depth {
        Depth::U8 => bytes[i] as u32,
        _ => u16::from_ne_bytes([bytes[2 * i], bytes[2 * i + 1]]) as u32,
    }
}

/// A raster of `n` pixels in `fmt`: every code of each channel (8 bits) and seeded random codes.
fn raster(fmt: PixelFormat, n: usize, seed: u64) -> Raster {
    let ch = fmt.mode.channels();
    let mut rng = Rng(seed);
    let max = if fmt.depth == Depth::U8 { 256 } else { 65536 };
    let mut bytes = Vec::new();
    for p in 0..n {
        for c in 0..ch {
            // The first 256 pixels hold every 8-bit code in each channel (times 257 at 16 bits).
            let v =
                if p < 256 { ((p * (2 * c + 1) + 37 * c) % 256) as u32 * ((max - 1) / 255) } else { rng.below(max) };
            match fmt.depth {
                Depth::U8 => bytes.push(v as u8),
                _ => bytes.extend_from_slice(&(v as u16).to_ne_bytes()),
            }
        }
    }
    Raster::from_bytes(n as u32, 1, fmt, &bytes).unwrap()
}

/// Applies `src -> dst` to `img` and compares every sample with the reference.
fn check(src: &[u8], dst: &[u8], img: &Raster, what: &str) {
    let (ps, pd) = (Profile::parse(src).unwrap(), Profile::parse(dst).unwrap());
    let t = Transform::new(&ps, &pd).unwrap();
    let out = t.apply(img, &Runner::new(2)).unwrap();
    let fmt = img.format();
    assert_eq!(out.format().depth, fmt.depth);
    assert_eq!(out.format().space, fmt.space);
    if t.is_identity() {
        assert_eq!(out.to_bytes(), img.to_bytes(), "{what}");
        return;
    }
    let max = if fmt.depth == Depth::U8 { 255 } else { 65535 };
    let r = RTransform::new(icc_ref::read(src), icc_ref::read(dst), max);
    let (a, b) = (img.to_bytes(), out.to_bytes());
    let (si, di) = (fmt.mode.channels(), out.format().mode.channels());
    let (sc, dc) = (si - fmt.mode.has_alpha() as usize, di - out.format().mode.has_alpha() as usize);
    let lin = fmt.space == ColorSpace::Linear;
    for p in 0..img.width() as usize {
        let px: Vec<u32> = (0..sc).map(|c| rd(&a, fmt.depth, p * si + c)).collect();
        let want = r.codes(&px, lin);
        for (c, &w) in want.iter().enumerate().take(dc) {
            let got = rd(&b, fmt.depth, p * di + c);
            assert_eq!(got, w, "{what}: pixel {p} {px:?} channel {c}");
        }
        if dc < di {
            assert_eq!(rd(&b, fmt.depth, p * di + dc), rd(&a, fmt.depth, p * si + sc), "{what}: alpha");
        }
    }
}

#[test]
fn transforms_match_the_reference() {
    let ps = profiles();
    for (sn, s) in &ps {
        let grey_src = Profile::parse(s).unwrap().is_grey();
        for (dn, d) in &ps {
            let modes: &[Mode] = if grey_src {
                &[Mode::Grey, Mode::GreyAlpha]
            } else {
                &[Mode::Rgb, Mode::Rgba, Mode::Grey, Mode::GreyAlpha]
            };
            for (k, &mode) in modes.iter().enumerate() {
                for depth in [Depth::U8, Depth::U16] {
                    let fmt = PixelFormat::new(mode, depth);
                    let img = raster(fmt, 700, 1 + k as u64 * 7 + depth as u64);
                    check(s, d, &img, &format!("{sn} -> {dn}, {mode:?} {depth:?}"));
                }
            }
            let lin = PixelFormat::new(if grey_src { Mode::Grey } else { Mode::Rgb }, Depth::U16)
                .with_space(ColorSpace::Linear);
            check(s, d, &raster(lin, 500, 99), &format!("{sn} -> {dn}, linear-tagged"));
        }
    }
}

#[test]
fn every_8bit_code_srgb_to_p3_and_back() {
    let codes: Vec<u8> = (0..=255u8).flat_map(|v| [v, v, v, v, 0, 255 - v, 0, v, 255]).collect();
    let img = Raster::from_bytes(256 * 3, 1, PixelFormat::RGB8, &codes).unwrap();
    let (s, p) = (Profile::srgb(), Profile::display_p3());
    check(s.icc(), p.icc(), &img, "srgb -> p3");
    check(p.icc(), s.icc(), &img, "p3 -> srgb");
    // Through linear sRGB at 16 bits and back, every 8-bit sRGB code comes back exactly.
    let img16 = img.convert(PixelFormat::new(Mode::Rgb, Depth::U16), &Default::default()).unwrap();
    let lin = Transform::new(&s, &Profile::linear_srgb()).unwrap().apply(&img16, &Runner::default()).unwrap();
    let back = Transform::new(&Profile::linear_srgb(), &s).unwrap().apply(&lin, &Runner::default()).unwrap();
    let back8 = back.convert(PixelFormat::RGB8, &Default::default()).unwrap();
    assert_eq!(back8.to_bytes(), codes);
}

#[test]
fn tiles_threads_and_cancel() {
    let img = raster(PixelFormat::RGBA16, 300 * 300, 5);
    let bytes = img.to_bytes();
    let big = Raster::from_bytes(300, 300, PixelFormat::RGBA16, &bytes).unwrap();
    let t = Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap();
    let one = t.apply(&big, &Runner::new(1)).unwrap();
    let three = t.apply(&big, &Runner::new(3)).unwrap();
    assert_eq!(one.to_bytes(), three.to_bytes());
    let flat = t.apply(&img, &Runner::new(1)).unwrap();
    assert_eq!(flat.to_bytes(), one.to_bytes(), "tiles change nothing");
    let stop = Arc::new(AtomicBool::new(true));
    let e = t.apply(&big, &Runner::new(2).with_cancel(stop)).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
}

#[test]
fn modes_floats_and_palettes() {
    let (s, p) = (Profile::srgb(), Profile::display_p3());
    let g = Profile::grey(Curve::srgb(), "grey").unwrap();
    // Grey pixels with an RGB destination become RGB; RGB with a grey one grey.
    let grey = Raster::from_bytes(2, 1, PixelFormat::new(Mode::GreyAlpha, Depth::U8), &[10, 20, 200, 255]).unwrap();
    assert_eq!(Transform::new(&g, &p).unwrap().apply(&grey, &Runner::default()).unwrap().format().mode, Mode::Rgba);
    let rgb = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[200, 100, 50]).unwrap();
    let to_grey = Transform::new(&s, &g).unwrap().apply(&rgb, &Runner::default()).unwrap();
    assert_eq!(to_grey.format().mode, Mode::Grey);
    // sRGB's grey curve and sRGB: the luminance, encoded the same way.
    let y = 0.2225 * Curve::srgb().eval(200.0 / 255.0)
        + 0.7169 * Curve::srgb().eval(100.0 / 255.0)
        + 0.0606 * Curve::srgb().eval(50.0 / 255.0);
    let want = (0..=255).find(|&k| Curve::srgb().eval((k as f64 + 0.5) / 255.0) > y).unwrap();
    assert!((to_grey.to_bytes()[0] as i32 - want).abs() <= 1);
    // Colour pixels with a grey source are refused, CMYK always.
    let e = Transform::new(&g, &s).unwrap().apply(&rgb, &Runner::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    let cmyk = Raster::new(1, 1, PixelFormat::new(Mode::Cmyk, Depth::U8)).unwrap();
    assert_eq!(Transform::new(&s, &p).unwrap().apply(&cmyk, &Runner::default()).unwrap_err().kind, ErrorKind::Format);
    // Palettes are transformed (alpha kept), the indices left alone.
    let mut idx = Raster::from_bytes(2, 1, PixelFormat::new(Mode::Indexed, Depth::U8), &[1, 0]).unwrap();
    idx.set_palette(vec![[255, 0, 0, 255], [0, 0, 255, 77]]).unwrap();
    let out = Transform::new(&s, &p).unwrap().apply(&idx, &Runner::default()).unwrap();
    assert_eq!(out.to_bytes(), vec![1, 0]);
    let mut px = [255u8, 0, 0, 255, 0, 0, 255, 77];
    Transform::new(&s, &p).unwrap().apply_pixels(PixelFormat::RGBA8, &mut px).unwrap();
    assert_eq!(out.palette(), &[[px[0], px[1], px[2], 255], [px[4], px[5], px[6], 77]]);
    let gi = Transform::new(&s, &g).unwrap().apply(&idx, &Runner::default()).unwrap();
    assert!(gi.palette().iter().all(|c| c[0] == c[1] && c[1] == c[2]));
    // Linear floats are mapped by the matrices alone, unclamped; encoded floats at 16-bit precision.
    let f = Raster::from_bytes(1, 1, PixelFormat::RGBA_F32, &[1.5f32, 0.25, -0.5, 0.5].map(f32::to_ne_bytes).concat())
        .unwrap();
    let lin_s = Profile::linear_srgb();
    let out = Transform::new(&lin_s, &lin_s).unwrap().apply(&f, &Runner::default()).unwrap();
    assert_eq!(out.to_bytes(), f.to_bytes());
    let lp3 = Profile::rgb(&Primaries::DISPLAY_P3, Curve::Identity, "linear p3").unwrap();
    let out = Transform::new(&lin_s, &lp3).unwrap().apply(&f, &Runner::default()).unwrap();
    let v = out.get_pixel(0, 0).unwrap();
    assert!(v[0] > 1.0 && v[2] < 0.0 && v[3] == 0.5, "{v:?}");
    let fs = Raster::from_bytes(
        1,
        1,
        PixelFormat::RGBA_F32.with_space(ColorSpace::Srgb),
        &[0.5f32, 0.25, 1.0, 1.0].map(f32::to_ne_bytes).concat(),
    )
    .unwrap();
    let a = Transform::new(&s, &p).unwrap().apply(&fs, &Runner::default()).unwrap().get_pixel(0, 0).unwrap();
    let w =
        Raster::from_bytes(1, 1, PixelFormat::RGBA16, &[32768u16, 16384, 65535, 65535].map(u16::to_ne_bytes).concat())
            .unwrap();
    let b = Transform::new(&s, &p).unwrap().apply(&w, &Runner::default()).unwrap().get_pixel(0, 0).unwrap();
    for (x, y) in a.iter().zip(&b).take(3) {
        assert!((x - y).abs() < 1e-4, "{a:?} {b:?}");
    }
}

#[test]
fn from_meta_follows_png_order() {
    let none = ImageMeta::default();
    assert_eq!(Profile::from_meta(&none).unwrap(), None);
    let icc = ImageMeta {
        icc: Some(Profile::display_p3().to_meta()),
        srgb_intent: Some(RenderingIntent::Perceptual),
        ..ImageMeta::default()
    };
    assert_eq!(Profile::from_meta(&icc).unwrap(), Some(Profile::display_p3()));
    let srgb = ImageMeta { srgb_intent: Some(RenderingIntent::Perceptual), gamma: Some(45455), ..ImageMeta::default() };
    assert_eq!(Profile::from_meta(&srgb).unwrap(), Some(Profile::srgb()));
    let chrm =
        Chromaticities { white: [31270, 32900], red: [64000, 33000], green: [30000, 60000], blue: [15000, 6000] };
    let both = ImageMeta { gamma: Some(45455), chromaticities: Some(chrm), ..ImageMeta::default() };
    let p = Profile::from_meta(&both).unwrap().unwrap();
    assert_eq!(p.matrix(), Profile::srgb().matrix());
    assert_eq!(
        p.curves()[0],
        Profile::rgb(&Primaries::SRGB, Curve::Gamma(100_000.0 / 45455.0), "x").unwrap().curves()[0]
    );
    let only_chrm = ImageMeta { chromaticities: Some(chrm), ..ImageMeta::default() };
    assert_eq!(Profile::from_meta(&only_chrm).unwrap(), Some(Profile::srgb()));
    assert_eq!(
        Profile::from_meta(&ImageMeta { gamma: Some(0), ..ImageMeta::default() }).unwrap_err().kind,
        ErrorKind::Invalid
    );
    let bad = ImageMeta { icc: Some(IccProfile { name: "x".into(), data: vec![1, 2, 3] }), ..ImageMeta::default() };
    assert_eq!(Profile::from_meta(&bad).unwrap_err().kind, ErrorKind::Format);
}

fn refused(bytes: &[u8], why: &str) {
    let e = Profile::parse(bytes).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Format);
    assert!(e.message.contains(why), "{} (wanted {why})", e.message);
    if let Ok(i) = ProfileInfo::read(bytes) {
        assert!(!i.supported);
        assert!(!i.reason.is_empty());
    }
}

#[test]
fn other_kinds_are_recognised_and_refused() {
    let s = Profile::srgb().icc().to_vec();
    let with = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut b = s.clone();
        f(&mut b);
        b
    };
    refused(&with(&|b| b[12..16].copy_from_slice(b"link")), "device link");
    refused(&with(&|b| b[12..16].copy_from_slice(b"abst")), "abstract");
    refused(&with(&|b| b[12..16].copy_from_slice(b"nmcl")), "named colour");
    refused(&with(&|b| b[16..20].copy_from_slice(b"CMYK")), "'CMYK' profiles");
    refused(&with(&|b| b[16..20].copy_from_slice(b"Lab ")), "'Lab' profiles");
    refused(&with(&|b| b[20..24].copy_from_slice(b"Lab ")), "Lab connection space");
    refused(&with(&|b| b[8] = 5), "ICC version 5");
    // A LUT-based profile: no matrix tags, an A2B0.
    let mut lut = IccFix::new(4);
    lut.tags.push((*b"A2B0", b"mAB \0\0\0\0".to_vec()));
    refused(&lut.bytes(), "lookup tables");
    let i = ProfileInfo::read(&lut.bytes()).unwrap();
    assert_eq!((i.class.as_str(), i.space.as_str(), i.version), ("mntr", "RGB ", (4, 1)));
    // Not ICC at all: errors from the info too.
    assert!(ProfileInfo::read(&[0; 40]).is_err());
    assert!(ProfileInfo::read(&with(&|b| b[36] = b'x')).is_err());
}

#[test]
fn damaged_profiles_never_panic() {
    let s = Profile::srgb().icc().to_vec();
    for n in 0..s.len() {
        let _ = Profile::parse(&s[..n]);
        let _ = ProfileInfo::read(&s[..n]);
    }
    let set = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_be_bytes());
    let mut rng = Rng(77);
    for round in 0..4000 {
        let mut b = s.clone();
        match round % 5 {
            0 => set(&mut b, 128, rng.next_u32()),
            1 => set(&mut b, 132 + 12 * rng.below(9) as usize + 4, rng.next_u32()),
            2 => set(&mut b, 132 + 12 * rng.below(9) as usize + 8, rng.next_u32()),
            3 => set(&mut b, 0, rng.next_u32()),
            _ => {
                for _ in 0..8 {
                    let at = rng.below(b.len() as u32) as usize;
                    b[at] = rng.next_u32() as u8;
                }
            }
        }
        if let Ok(p) = Profile::parse(&b) {
            let img = raster(PixelFormat::RGBA8, 300, round);
            if let Ok(t) = Transform::new(&p, &Profile::srgb()) {
                let _ = t.apply(&img, &Runner::new(1));
            }
            if let Ok(t) = Transform::new(&Profile::srgb(), &p) {
                let _ = t.apply(&img, &Runner::new(1));
            }
        }
    }
    // Curves too long for their tag, undefined functions, singular matrices.
    let mut long = IccFix::grey(4, curv(&[0, 65535]));
    long.tags[0].1[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    refused(&long.bytes(), "do not fit");
    refused(&IccFix::grey(4, para(5, &[1.0])).bytes(), "function 5");
    refused(&IccFix::grey(4, para(4, &[1.0, 2.0])).bytes(), "do not fit");
    let flat =
        IccFix::rgb(2, [[1.0, 1.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 1.0]], [curv(&[]), curv(&[]), curv(&[])], "flat");
    refused(&flat.bytes(), "cannot be inverted");
    let mut miss = IccFix::rgb(2, Profile::srgb().matrix().unwrap(), [curv(&[]), curv(&[]), curv(&[])], "no blue");
    miss.tags.retain(|t| &t.0 != b"bTRC");
    refused(&miss.bytes(), "no 'bTRC' tag");
    // Wild parameters evaluate inside 0..=1.
    let wild = Curve::Parametric { kind: 4, params: [-3.0, -2.0, 0.5, 1e9, 0.3, -7.0, f64::NAN] };
    for k in 0..=100 {
        let y = wild.eval(k as f64 / 100.0);
        assert!((0.0..=1.0).contains(&y));
    }
    assert_eq!(Curve::Gamma(f64::NAN).eval(0.5), 0.0);
}

#[test]
fn version_2_names_and_v4_names() {
    let v2 = IccFix::rgb(2, Profile::srgb().matrix().unwrap(), [curv(&[]), curv(&[]), curv(&[])], "Old Name");
    let p = Profile::parse(&v2.bytes()).unwrap();
    assert_eq!((p.name(), p.version()), ("Old Name", (2, 1)));
    assert_eq!(Profile::display_p3().name(), "Display P3");
    // Built profiles' bytes embed and read back equal; to_meta carries the name.
    let m = Profile::display_p3().to_meta();
    assert_eq!(m.name, "Display P3");
    assert_eq!(Profile::parse(&m.data).unwrap(), Profile::display_p3());
}

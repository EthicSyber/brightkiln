//! Lib tests of the colour module (the integration tests compare transforms with an independent reference).

use super::xform::COPIED;
use super::*;
use crate::imaging::{PixelFormat, Raster, Runner};
use std::sync::atomic::Ordering;

#[test]
fn equal_profiles_copy() {
    let img = Raster::from_bytes(3, 1, PixelFormat::RGB8, &[1, 2, 3, 40, 50, 60, 200, 100, 0]).unwrap();
    // Built again from its bytes: another Arc, equal colours.
    let again = Profile::parse(Profile::srgb().icc()).unwrap();
    let t = Transform::new(&Profile::srgb(), &again).unwrap();
    assert!(t.is_identity());
    let before = COPIED.load(Ordering::Relaxed);
    let out = t.apply(&img, &Runner::new(2)).unwrap();
    assert!(COPIED.load(Ordering::Relaxed) > before, "the copy path was taken");
    assert!(out.same_storage(&img));
    // In 16 bits sRGB to Display P3 and back lands within a code or 2e-5 in linear light of where it started (the
    // intermediate codes' rounding, carried back through the matrices).
    let codes: Vec<u16> =
        (0..4096u32).flat_map(|v| [(v * 16) as u16, (65535 - v * 16) as u16, (v * 5) as u16]).collect();
    let bytes: Vec<u8> = codes.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let all =
        Raster::from_bytes(4096, 1, PixelFormat::new(crate::imaging::Mode::Rgb, crate::imaging::Depth::U16), &bytes)
            .unwrap();
    let there = Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap().apply(&all, &Runner::new(2)).unwrap();
    let back =
        Transform::new(&Profile::display_p3(), &Profile::srgb()).unwrap().apply(&there, &Runner::new(2)).unwrap();
    let b = back.to_bytes();
    for (i, (x, y)) in bytes.as_chunks::<2>().0.iter().zip(b.as_chunks::<2>().0).enumerate() {
        let (x, y) = (u16::from_ne_bytes(*x) as f64 / 65535.0, u16::from_ne_bytes(*y) as f64 / 65535.0);
        let c = Curve::srgb();
        let near = (x - y).abs() <= 1.5 / 65535.0 || (c.eval(x) - c.eval(y)).abs() < 2e-5;
        assert!(near, "sample {i}: {x} came back {y}");
    }
}

#[test]
fn built_profiles_read_back() {
    for p in [Profile::srgb(), Profile::linear_srgb(), Profile::display_p3()] {
        let q = Profile::parse(p.icc()).unwrap();
        assert_eq!(q, p);
        assert_eq!(q.name(), p.name());
        assert_eq!(q.fingerprint(), p.fingerprint());
        let i = ProfileInfo::read(p.icc()).unwrap();
        assert!(i.supported, "{}", i.reason);
        assert_eq!(i.version, (4, 4));
        // The profile ID is the MD5 of the profile with the ID zeroed.
        let mut b = p.icc().to_vec();
        let id: [u8; 16] = b[84..100].try_into().unwrap();
        b[84..100].fill(0);
        assert_eq!(crate::imaging::md5::digest(&b), id);
    }
    // Equal curves are written once and shared by the three tags.
    let s = Profile::srgb();
    let off = |n: &[u8]| {
        let b = s.icc();
        let count = u32::from_be_bytes(b[128..132].try_into().unwrap()) as usize;
        (0..count)
            .find(|i| &b[132 + 12 * i..136 + 12 * i] == n)
            .map(|i| &b[136 + 12 * i..140 + 12 * i])
            .unwrap()
            .to_vec()
    };
    assert_eq!(off(b"rTRC"), off(b"bTRC"));
    let g = Profile::grey(Curve::Gamma(2.2), "g").unwrap();
    assert!(g.is_grey());
    assert_eq!(g.curves(), vec![Curve::Gamma(fixed_g(2.2))]);
}

fn fixed_g(g: f64) -> f64 {
    super::icc::fixed(g)
}

#[test]
fn srgb_matrix_is_the_usual_one() {
    // The D50-adapted sRGB colorants every colour-managed system uses (to the fixed point's precision).
    let m = Profile::srgb().matrix().unwrap();
    let want = [[0.4360, 0.3851, 0.1431], [0.2225, 0.7169, 0.0606], [0.0139, 0.0971, 0.7141]];
    for (r, w) in m.iter().zip(want) {
        for (a, b) in r.iter().zip(w) {
            assert!((a - b).abs() < 2e-4, "{m:?}");
        }
    }
}

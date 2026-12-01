#![no_main]
//! Any bytes as an ICC profile: reading never panics, and a profile read transforms as the independent reference
//! in tests/support/icc_ref.rs says, both ways against sRGB, at 8 and 16 bits.
use brightkiln::imaging::color::{Profile, ProfileInfo, Transform};
use brightkiln::imaging::{ColorSpace, Depth, Mode, PixelFormat, Raster, Runner};
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/icc_ref.rs"]
mod icc_ref;

fn check(src: &Profile, dst: &Profile, depth: Depth, seed: &[u8]) {
    let mode = if src.is_grey() { Mode::GreyAlpha } else { Mode::Rgba };
    let fmt = PixelFormat::new(mode, depth);
    let n = 64usize;
    let ch = mode.channels();
    let mut px = Vec::new();
    for i in 0..n * ch {
        let v = seed.get(i % seed.len().max(1)).copied().unwrap_or(0) as u32 * 257 + i as u32 * 911;
        match depth {
            Depth::U8 => px.push(v as u8),
            _ => px.extend_from_slice(&(v as u16).to_ne_bytes()),
        }
    }
    let img = Raster::from_bytes(n as u32, 1, fmt, &px).unwrap();
    let t = Transform::new(src, dst).unwrap();
    let out = t.apply(&img, &Runner::new(1)).unwrap();
    if t.is_identity() {
        assert_eq!(out, img);
        return;
    }
    let max = if depth == Depth::U8 { 255 } else { 65535 };
    let r = icc_ref::RTransform::new(icc_ref::read(src.icc()), icc_ref::read(dst.icc()), max);
    let (a, b) = (img.to_bytes(), out.to_bytes());
    let di = out.format().mode.channels();
    let rd = |bytes: &[u8], i: usize| match depth {
        Depth::U8 => bytes[i] as u32,
        _ => u16::from_ne_bytes([bytes[2 * i], bytes[2 * i + 1]]) as u32,
    };
    for p in 0..n {
        let colour: Vec<u32> = (0..ch - 1).map(|c| rd(&a, p * ch + c)).collect();
        let want = r.codes(&colour, out.format().space == ColorSpace::Linear);
        for (c, w) in want.iter().enumerate() {
            assert_eq!(rd(&b, p * di + c), *w);
        }
        assert_eq!(rd(&b, p * di + di - 1), rd(&a, p * ch + ch - 1));
    }
}

fuzz_target!(|data: &[u8]| {
    let _ = ProfileInfo::read(data);
    if let Ok(p) = Profile::parse(data) {
        assert!(ProfileInfo::read(data).unwrap().supported);
        let s = Profile::srgb();
        let seed = &data[data.len().saturating_sub(64)..];
        for depth in [Depth::U8, Depth::U16] {
            check(&p, &s, depth, seed);
            check(&s, &p, depth, seed);
        }
        assert_eq!(Profile::parse(p.icc()).unwrap(), p);
    }
});

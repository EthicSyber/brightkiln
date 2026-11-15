//! Unit tests that look at which pixels took the exact paths.

use super::blend::Px;
use super::*;
use crate::imaging::filter::Light;
use crate::imaging::ColorSpace;

fn classes() -> [u64; 3] {
    CLASSES.with(|c| c.replace([0; 3]))
}

fn noise(w: u32, h: u32, fmt: PixelFormat, seed: u64, alpha: impl Fn(u64) -> f32) -> Raster {
    let mut img = Raster::new(w, h, fmt).unwrap();
    let mut s = seed;
    let mut rnd = || {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        s >> 33
    };
    for y in 0..h {
        for x in 0..w {
            let c = [rnd() as f32 / (1u64 << 31) as f32, rnd() as f32 / (1u64 << 31) as f32, (x % 7) as f32 / 6.0];
            let a = alpha(rnd());
            img.set_pixel(x, y, [c[0], c[1], c[2], a]);
        }
    }
    img
}

fn one_thread() -> AdjustOptions {
    AdjustOptions { threads: 1, ..Default::default() }
}

#[test]
fn opaque_normal_over_copies_the_source() {
    let dst = noise(300, 270, PixelFormat::RGBA8, 1, |r| (r % 256) as f32 / 255.0);
    let src = noise(280, 260, PixelFormat::RGBA8, 2, |_| 1.0);
    for light in [Light::Auto, Light::Linear] {
        for op in [PorterDuff::Over, PorterDuff::Source] {
            classes();
            let o = Composite { x: 10, y: 5, op, base: AdjustOptions { light, ..one_thread() }, ..Default::default() };
            let out = composite(&dst, &src, &o).unwrap();
            assert_eq!(classes(), [0, 0, 280 * 260]);
            let mut a = vec![0u8; 280 * 260 * 4];
            out.read_rect(Rect { x: 10, y: 5, w: 280, h: 260 }, PixelFormat::RGBA8, &mut a, 280 * 4).unwrap();
            assert_eq!(a, src.to_bytes());
        }
    }
    // other formats: the source's converted codes
    let g = noise(40, 30, PixelFormat::new(Mode::Rgb, Depth::U16), 3, |_| 1.0);
    let d8 = noise(40, 30, PixelFormat::GREY8, 4, |_| 1.0);
    classes();
    let out = composite(&d8, &g, &Composite { base: one_thread(), ..Default::default() }).unwrap();
    assert_eq!(classes(), [0, 0, 1200]);
    assert_eq!(out.to_bytes(), g.convert(PixelFormat::GREY8, &ConvertOptions::default()).unwrap().to_bytes());
}

#[test]
fn transparent_source_and_zero_mask_keep_the_destination() {
    for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA16, PixelFormat::RGBA_F32, PixelFormat::RGB8] {
        let dst = noise(70, 60, fmt, 5, |r| (r % 256) as f32 / 255.0);
        let src = noise(50, 40, PixelFormat::RGBA8, 6, |_| 0.0);
        for op in
            [PorterDuff::Over, PorterDuff::Atop, PorterDuff::DestinationOver, PorterDuff::Xor, PorterDuff::Lighter]
        {
            for mode in [BlendMode::Multiply, BlendMode::Hue] {
                classes();
                let base = AdjustOptions {
                    light: Light::Linear,
                    dither: Dither::Ordered { size: 4, amount: None },
                    threads: 1,
                    ..Default::default()
                };
                let o = Composite { x: 3, y: 4, op, blend: mode, base, ..Default::default() };
                let out = composite(&dst, &src, &o).unwrap();
                assert_eq!(classes(), [0, 2000, 0], "{fmt:?} {op:?}");
                assert_eq!(out.to_bytes(), dst.to_bytes());
            }
        }
        // a zero mask under any operator
        let opaque = noise(50, 40, PixelFormat::RGBA8, 7, |_| 1.0);
        let mask = Raster::new(50, 40, PixelFormat::GREY8).unwrap();
        for op in PorterDuff::ALL {
            classes();
            let o = Composite { op, mask: Some(Mask::new(mask.clone())), base: one_thread(), ..Default::default() };
            let out = composite(&dst, &opaque, &o).unwrap();
            if op != PorterDuff::Destination {
                assert_eq!(classes(), [0, 2000, 0]);
            }
            assert_eq!(out.to_bytes(), dst.to_bytes());
        }
    }
}

#[test]
fn mixed_images_take_every_path() {
    let dst = noise(64, 64, PixelFormat::RGBA8, 8, |r| (r % 3) as f32 / 2.0);
    let src = noise(64, 64, PixelFormat::RGBA8, 9, |r| (r % 3) as f32 / 2.0);
    classes();
    composite(&dst, &src, &Composite { base: one_thread(), ..Default::default() }).unwrap();
    let c = classes();
    assert!(c.iter().all(|&k| k > 500), "{c:?}");
}

#[test]
fn edge_cases_of_the_separable_modes() {
    use BlendMode::*;
    assert_eq!(ColorDodge.separable(0.0, 1.0), 0.0);
    assert_eq!(ColorDodge.separable(0.3, 1.0), 1.0);
    assert_eq!(ColorDodge.separable(0.3, 0.5), 0.6);
    assert_eq!(ColorDodge.separable(0.8, 0.5), 1.0);
    assert_eq!(ColorBurn.separable(1.0, 0.0), 1.0);
    assert_eq!(ColorBurn.separable(0.5, 0.0), 0.0);
    assert_eq!(ColorBurn.separable(0.2, 0.5), 0.0);
    assert!((ColorBurn.separable(0.75, 0.5) - 0.5).abs() < 1e-7);
    assert_eq!(Divide.separable(0.0, 0.0), 0.0);
    assert_eq!(Divide.separable(0.1, 0.0), 1.0);
    assert_eq!(Divide.separable(0.2, 0.4), 0.5);
    assert_eq!(Divide.separable(0.8, 0.4), 1.0);
    assert_eq!(SoftLight.separable(0.25, 0.75), 0.25 + 0.5 * (((16.0 * 0.25 - 12.0) * 0.25 + 4.0) * 0.25 - 0.25));
    assert_eq!(SoftLight.separable(0.64, 1.0), 0.8);
    assert_eq!(Overlay.separable(0.25, 0.8), 0.4);
    assert_eq!(HardLight.separable(0.8, 0.25), 0.4);
    // unclamped modes on floats
    assert_eq!(Add.separable(0.7, 0.6), 1.3);
    assert_eq!(Subtract.separable(0.2, 0.6), 0.2 - 0.6);
}

#[test]
fn modes_clamp_and_grey_non_separable() {
    // a clamping mode on out-of-range floats sees 0..1 inputs
    let p = Px {
        op: PorterDuff::Over,
        mode: BlendMode::Divide,
        opacity: 1.0,
        weights: LUMA_709,
        colour: 1,
        dst_alpha: true,
    };
    let mut b = [2.0, 1.0];
    p.run(&mut b, &[-1.0, 1.0], 1.0);
    assert_eq!(b, [1.0, 1.0]);
    for (mode, want) in
        [(BlendMode::Hue, 0.3), (BlendMode::Saturation, 0.3), (BlendMode::Color, 0.3), (BlendMode::Luminosity, 0.6)]
    {
        let p = Px { mode, ..p };
        let mut b = [0.3, 1.0];
        p.run(&mut b, &[0.6, 1.0], 1.0);
        assert_eq!(b, [want, 1.0], "{mode:?}");
    }
}

#[test]
fn linear_mask_is_not_decoded() {
    // an sRGB 8-bit mask code 128 is coverage 128/255 in either light
    let dst = Raster::from_bytes(1, 1, PixelFormat::GREY8.with_space(ColorSpace::Linear), &[0]).unwrap();
    let src = Raster::from_bytes(1, 1, PixelFormat::GREY8.with_space(ColorSpace::Linear), &[255]).unwrap();
    let mask = Raster::from_bytes(1, 1, PixelFormat::GREY8, &[128]).unwrap();
    let o = Composite { mask: Some(Mask::new(mask)), ..Default::default() };
    assert_eq!(composite(&dst, &src, &o).unwrap().to_bytes(), [128]);
}

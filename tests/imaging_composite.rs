//! Blend modes and compositing (`imaging::composite`): determinism, bounds, tile sharing, formats and errors.

use brightkiln::imaging::adjust::AdjustOptions;
use brightkiln::imaging::composite::*;
use brightkiln::imaging::filter::Light;
use brightkiln::imaging::{
    ColorSpace, ConvertOptions, Depth, DiffusionKernel, Dither, ErrorKind, Mode, PixelFormat, Raster,
};
use brightkiln::Rect;

fn noise(w: u32, h: u32, fmt: PixelFormat, seed: u64) -> Raster {
    let mut img = Raster::new(w, h, fmt).unwrap();
    let mut s = seed;
    let mut rnd = || {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (s >> 40) as f32 / (1u64 << 24) as f32
    };
    for y in 0..h {
        for x in 0..w {
            let k = rnd();
            let a = if k < 0.2 {
                0.0
            } else if k < 0.5 {
                1.0
            } else {
                rnd()
            };
            img.set_pixel(x, y, [rnd(), rnd(), rnd() * 1.2 - 0.1, a]);
        }
    }
    img
}

fn opts(threads: usize, light: Light) -> AdjustOptions {
    AdjustOptions { threads, light, ..Default::default() }
}

#[test]
fn every_mode_and_operator_is_thread_independent() {
    let dst = noise(300, 40, PixelFormat::RGBA8, 1);
    let src = noise(90, 30, PixelFormat::RGBA8, 2);
    let mask = noise(90, 30, PixelFormat::GREY8, 3);
    for mode in BlendMode::ALL {
        for op in PorterDuff::ALL {
            let mut o = Composite { x: 220, y: 5, op, blend: mode, opacity: 0.8, ..Default::default() };
            o.mask = Some(Mask { offset: Some((215, 3)), ..Mask::new(mask.clone()) });
            let one = composite(&dst, &src, &Composite { base: opts(1, Light::Auto), ..o.clone() }).unwrap();
            let many = composite(&dst, &src, &Composite { base: opts(3, Light::Auto), ..o.clone() }).unwrap();
            assert_eq!(one.to_bytes(), many.to_bytes(), "{mode:?} {op:?}");
        }
    }
    // other formats and linear light, a few combinations
    for (fd, fs) in [
        (PixelFormat::RGBA_F32, PixelFormat::RGBA16),
        (PixelFormat::new(Mode::GreyAlpha, Depth::U16), PixelFormat::RGB8),
        (PixelFormat::RGB8, PixelFormat::new(Mode::GreyAlpha, Depth::F32)),
    ] {
        let dst = noise(300, 30, fd, 4);
        let src = noise(80, 20, fs, 5);
        for mode in [BlendMode::SoftLight, BlendMode::Hue, BlendMode::Divide] {
            for op in [PorterDuff::Over, PorterDuff::Xor, PorterDuff::Lighter] {
                let o = Composite { x: 210, y: 3, op, blend: mode, ..Default::default() };
                let one = composite(&dst, &src, &Composite { base: opts(1, Light::Linear), ..o.clone() }).unwrap();
                let many = composite(&dst, &src, &Composite { base: opts(4, Light::Linear), ..o.clone() }).unwrap();
                assert_eq!(one.to_bytes(), many.to_bytes(), "{fd:?} {fs:?} {mode:?} {op:?}");
            }
        }
    }
}

#[test]
fn dithers_are_thread_independent() {
    let dst = noise(300, 60, PixelFormat::RGBA8, 6);
    let src = noise(200, 50, PixelFormat::RGBA_F32, 7);
    for dither in [
        Dither::Ordered { size: 8, amount: None },
        Dither::Diffusion { kernel: DiffusionKernel::FloydSteinberg, serpentine: true },
    ] {
        let run = |t| {
            let base = AdjustOptions { threads: t, dither, ..Default::default() };
            composite(&dst, &src, &Composite { x: 150, y: 5, blend: BlendMode::Screen, base, ..Default::default() })
                .unwrap()
        };
        let one = run(1);
        assert_eq!(one.to_bytes(), run(3).to_bytes(), "{dither:?}");
        // pixels left of the source are the destination's
        let mut a = vec![0u8; 150 * 60 * 4];
        let mut b = a.clone();
        let r = Rect { x: 0, y: 0, w: 150, h: 60 };
        one.read_rect(r, PixelFormat::RGBA8, &mut a, 600).unwrap();
        dst.read_rect(r, PixelFormat::RGBA8, &mut b, 600).unwrap();
        assert_eq!(a, b);
    }
}

#[test]
fn untouched_tiles_are_shared_and_operators_are_bounded() {
    let dst = noise(600, 600, PixelFormat::RGBA8, 8);
    let src = noise(10, 10, PixelFormat::RGBA8, 9);
    let o = Composite { x: 300, y: 300, op: PorterDuff::Clear, ..Default::default() };
    let out = composite(&dst, &src, &o).unwrap();
    assert_eq!(out.tile_count(), 9);
    assert_eq!(out.shared_tiles(&dst), 8);
    let (a, b) = (out.to_bytes(), dst.to_bytes());
    for y in 0..600 {
        for x in 0..600 {
            let i = (y * 600 + x) * 4;
            if (300..310).contains(&x) && (300..310).contains(&y) {
                assert_eq!(&a[i..i + 4], [0, 0, 0, 0]);
            } else {
                assert_eq!(a[i..i + 4], b[i..i + 4], "{x} {y}");
            }
        }
    }
    // a source over a tile corner touches four tiles
    let out = composite(&dst, &src, &Composite { x: 250, y: 250, ..Default::default() }).unwrap();
    assert_eq!(out.shared_tiles(&dst), 5);
}

#[test]
fn offsets_clip_and_may_be_negative() {
    let dst = noise(40, 30, PixelFormat::RGBA8, 10);
    let src = noise(20, 20, PixelFormat::RGBA8, 11);
    for (x, y) in [(-20, 0), (40, 0), (0, 30), (i32::MIN, i32::MAX), (i32::MAX, 5)] {
        let out = composite(&dst, &src, &Composite { x, y, op: PorterDuff::Clear, ..Default::default() }).unwrap();
        assert_eq!(out.shared_tiles(&dst), 1);
        assert_eq!(out.to_bytes(), dst.to_bytes());
    }
    // an opaque source under source copies its pixels
    let src = src.convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap();
    let out =
        composite(&dst, &src, &Composite { x: -15, y: -12, op: PorterDuff::Source, ..Default::default() }).unwrap();
    let mut a = vec![0u8; 5 * 8 * 4];
    out.read_rect(Rect { x: 0, y: 0, w: 5, h: 8 }, PixelFormat::RGBA8, &mut a, 20).unwrap();
    let mut b = a.clone();
    src.read_rect(Rect { x: 15, y: 12, w: 5, h: 8 }, PixelFormat::RGBA8, &mut b, 20).unwrap();
    assert_eq!(a, b);
    assert_eq!(out.get_pixel(5, 8), dst.get_pixel(5, 8));
}

#[test]
fn destination_without_alpha_stores_premultiplied() {
    let dst = Raster::from_bytes(2, 1, PixelFormat::RGB8, &[200, 200, 200, 200, 200, 200]).unwrap();
    let src = Raster::from_bytes(2, 1, PixelFormat::RGBA8, &[255, 0, 0, 255, 255, 0, 0, 51]).unwrap();
    let c = composite(&dst, &src, &Composite { op: PorterDuff::Clear, ..Default::default() }).unwrap();
    assert_eq!(c.to_bytes(), [0; 6]);
    // source: the colour times its alpha (over black)
    let s = composite(&dst, &src, &Composite { op: PorterDuff::Source, ..Default::default() }).unwrap();
    assert_eq!(s.to_bytes(), [255, 0, 0, 51, 0, 0]);
    // over: alpha 0.2 of red over grey 200
    let o = composite(&dst, &src, &Composite::default()).unwrap();
    assert_eq!(&o.to_bytes()[3..], [211, 160, 160]);
}

#[test]
fn grey_colour_indexed_and_cmyk() {
    // a colour source into grey takes the converter's luma; grey into colour is broadcast
    let grey = noise(30, 20, PixelFormat::GREY8, 12);
    let rgb = noise(30, 20, PixelFormat::RGB8, 13);
    let g = composite(&grey, &rgb, &Composite::default()).unwrap();
    assert_eq!(g.to_bytes(), rgb.convert(PixelFormat::GREY8, &ConvertOptions::default()).unwrap().to_bytes());
    let c = composite(&rgb, &grey, &Composite::default()).unwrap();
    assert_eq!(c.to_bytes(), grey.convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap().to_bytes());
    // indexed destinations come back as 8-bit RGB(A), CMYK as RGB
    let mut ind = Raster::new(4, 1, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    ind.set_palette(vec![[10, 20, 30, 255], [40, 50, 60, 128]]).unwrap();
    ind.write_rect(Rect { x: 0, y: 0, w: 4, h: 1 }, PixelFormat::new(Mode::Indexed, Depth::U8), &[0, 1, 0, 1], 4)
        .unwrap();
    let one = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 0, 0]).unwrap();
    let r = composite(&ind, &one, &Composite::default()).unwrap();
    assert_eq!(r.format(), PixelFormat::RGBA8);
    assert_eq!(r.to_bytes(), [10, 20, 30, 255, 40, 50, 60, 128, 10, 20, 30, 255, 40, 50, 60, 128]);
    let cmyk = noise(5, 5, PixelFormat::new(Mode::Cmyk, Depth::U16), 14);
    let r = composite(&cmyk, &one, &Composite::default()).unwrap();
    assert_eq!(r.format(), PixelFormat::new(Mode::Rgb, Depth::U16));
    assert_eq!(r.to_bytes(), cmyk.convert(r.format(), &ConvertOptions::default()).unwrap().to_bytes());
    // an indexed source is decoded
    let r = composite(&rgb, &ind, &Composite::default()).unwrap();
    assert_eq!(&r.to_bytes()[..3], [10, 20, 30]);
}

#[test]
fn masks() {
    let dst = Raster::from_bytes(4, 1, PixelFormat::GREY8, &[0, 0, 0, 0]).unwrap();
    let src = Raster::from_bytes(4, 1, PixelFormat::GREY8, &[255; 4]).unwrap();
    // a mask smaller than the source covers only itself; offset relative to the destination
    let m = Raster::from_bytes(2, 1, PixelFormat::GREY8, &[255, 51]).unwrap();
    let o = Composite { mask: Some(Mask { offset: Some((1, 0)), ..Mask::new(m.clone()) }), ..Default::default() };
    assert_eq!(composite(&dst, &src, &o).unwrap().to_bytes(), [0, 255, 51, 0]);
    // alpha, luma and grey channels
    let ma = Raster::from_bytes(1, 1, PixelFormat::new(Mode::GreyAlpha, Depth::U8), &[255, 102]).unwrap();
    let one =
        |m: Mask| composite(&dst, &src, &Composite { mask: Some(m), ..Default::default() }).unwrap().to_bytes()[0];
    assert_eq!(one(Mask::new(ma.clone())), 102);
    assert_eq!(one(Mask { channel: MaskChannel::Grey, ..Mask::new(ma.clone()) }), 255);
    let red = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[255, 0, 0]).unwrap();
    assert_eq!(one(Mask { channel: MaskChannel::Luma, ..Mask::new(red.clone()) }), 54); // 0.2126
    let w3c = Composite {
        mask: Some(Mask { channel: MaskChannel::Luma, ..Mask::new(red.clone()) }),
        luma_weights: LUMA_W3C,
        ..Default::default()
    };
    assert_eq!(composite(&dst, &src, &w3c).unwrap().to_bytes()[0], 77); // 0.3
    let e = composite(
        &dst,
        &src,
        &Composite { mask: Some(Mask { channel: MaskChannel::Alpha, ..Mask::new(red) }), ..Default::default() },
    );
    assert_eq!(e.unwrap_err().kind, ErrorKind::Invalid);
    // float mask values are clamped, NaN is 0
    let mf = Raster::from_bytes(
        3,
        1,
        PixelFormat::new(Mode::Grey, Depth::F32).with_space(ColorSpace::Linear),
        &[2.0f32, -1.0, f32::NAN].iter().flat_map(|v| v.to_ne_bytes()).collect::<Vec<u8>>(),
    )
    .unwrap();
    let o = Composite { mask: Some(Mask::new(mf)), ..Default::default() };
    assert_eq!(composite(&dst, &src, &o).unwrap().to_bytes(), [255, 0, 0, 0]);
}

#[test]
fn opacity_and_errors() {
    let dst = Raster::from_bytes(1, 1, PixelFormat::GREY8, &[0]).unwrap();
    let src = Raster::from_bytes(1, 1, PixelFormat::GREY8, &[255]).unwrap();
    let o = Composite { opacity: 0.4, ..Default::default() };
    assert_eq!(composite(&dst, &src, &o).unwrap().to_bytes(), [102]);
    for bad in [-0.1, 1.5, f32::NAN] {
        assert!(composite(&dst, &src, &Composite { opacity: bad, ..Default::default() }).is_err());
    }
    for w in [[0.2, -0.1, 0.9], [f32::INFINITY, 0.0, 0.0]] {
        assert!(composite(&dst, &src, &Composite { luma_weights: w, ..Default::default() }).is_err());
    }
    let big = Raster::new(2, 1, PixelFormat::GREY8).unwrap();
    assert!(blend(&dst, &big, BlendMode::Multiply, &AdjustOptions::default()).is_err());
    // the destination operator returns the destination
    let d = composite(&dst, &src, &Composite { op: PorterDuff::Destination, ..Default::default() }).unwrap();
    assert_eq!(d.shared_tiles(&dst), 1);
    // empty images
    let empty = Raster::new(0, 3, PixelFormat::RGBA8).unwrap();
    assert_eq!(composite(&empty, &src, &Composite::default()).unwrap().width(), 0);
    assert_eq!(composite(&dst, &empty, &Composite::default()).unwrap().to_bytes(), [0]);
}

#[test]
fn porter_duff_alphas() {
    // source alpha 0.6 red, destination alpha 0.5 blue (8-bit): check αo of each operator
    let dst = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 255, 128]).unwrap();
    let src = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[255, 0, 0, 153]).unwrap();
    let (a_s, a_b) = (153.0 / 255.0, 128.0 / 255.0);
    for (op, want) in [
        (PorterDuff::Clear, 0.0),
        (PorterDuff::Source, a_s),
        (PorterDuff::Over, a_s + a_b * (1.0 - a_s)),
        (PorterDuff::DestinationOver, a_s * (1.0 - a_b) + a_b),
        (PorterDuff::In, a_s * a_b),
        (PorterDuff::DestinationIn, a_b * a_s),
        (PorterDuff::Out, a_s * (1.0 - a_b)),
        (PorterDuff::DestinationOut, a_b * (1.0 - a_s)),
        (PorterDuff::Atop, a_b),
        (PorterDuff::DestinationAtop, a_s),
        (PorterDuff::Xor, a_s * (1.0 - a_b) + a_b * (1.0 - a_s)),
        (PorterDuff::Lighter, 1.0f64),
    ] {
        let r = composite(&dst, &src, &Composite { op, ..Default::default() }).unwrap().to_bytes();
        assert_eq!(r[3], (want * 255.0).round() as u8, "{op:?}");
    }
}

#[test]
fn blend_matches_composite() {
    let a = noise(50, 40, PixelFormat::RGBA16, 15);
    let b = noise(50, 40, PixelFormat::RGBA8, 16);
    for mode in BlendMode::ALL {
        let x = blend(&a, &b, mode, &AdjustOptions::default()).unwrap();
        let y = composite(&a, &b, &Composite { blend: mode, ..Default::default() }).unwrap();
        assert_eq!(x.to_bytes(), y.to_bytes());
    }
}

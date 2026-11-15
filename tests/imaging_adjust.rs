//! Colour adjustments, histograms and automatic tools: exact identities, determinism over threads, formats, alpha,
//! edge cases and the definitions on a few hand-worked values.

use brightkiln::imaging::adjust::*;
use brightkiln::imaging::filter::Light;
use brightkiln::imaging::{ColorSpace, ConvertOptions, Depth, Dither, ErrorKind, Mode, PixelFormat, Raster};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }
}

/// Gradients plus noise over several tiles, with transparent, opaque and partly transparent pixels.
fn image(w: u32, h: u32, fmt: PixelFormat, seed: u64) -> Raster {
    let mut g = Lcg(seed);
    let mut img = Raster::new(w, h, fmt).unwrap();
    if fmt.mode == Mode::Indexed {
        let pal: Vec<[u8; 4]> = (0..37u32)
            .map(|i| [(i * 7) as u8, (i * 31 % 256) as u8, (255 - i * 5) as u8, (i * 40 % 256) as u8])
            .collect();
        let rgba = image(w, h, PixelFormat::RGBA8, seed);
        let _ = rgba;
        img.set_palette(pal).unwrap();
        let mut px = Vec::new();
        for _ in 0..w * h {
            px.push((g.next() * 37.0) as u8 % 37);
        }
        let mut out = Raster::from_bytes(w, h, fmt, &px).unwrap();
        out.set_palette(img.palette().to_vec()).unwrap();
        return out;
    }
    for y in 0..h {
        for x in 0..w {
            let c = [
                (0.6 * x as f32 / w as f32 + 0.4 * g.next()).clamp(0.0, 1.0),
                (0.6 * y as f32 / h as f32 + 0.4 * g.next()).clamp(0.0, 1.0),
                ((x + y) % 17) as f32 / 16.0,
            ];
            let r = g.next();
            let a = if r < 0.2 {
                0.0
            } else if r < 0.6 {
                1.0
            } else {
                g.next()
            };
            img.set_pixel(x, y, [c[0], c[1], c[2], a]);
        }
    }
    img
}

fn formats() -> Vec<PixelFormat> {
    let f = |mode, depth, space| PixelFormat { mode, depth, space };
    vec![
        PixelFormat::RGBA8,
        PixelFormat::RGB8,
        PixelFormat::GREY8,
        f(Mode::GreyAlpha, Depth::U16, ColorSpace::Srgb),
        PixelFormat::RGBA16,
        f(Mode::Rgb, Depth::U16, ColorSpace::Linear),
        PixelFormat::RGBA_F32,
        f(Mode::Rgb, Depth::F32, ColorSpace::Srgb),
        f(Mode::Indexed, Depth::U8, ColorSpace::Srgb),
        f(Mode::Cmyk, Depth::U8, ColorSpace::Srgb),
    ]
}

type Op = Box<dyn Fn(&Raster, AdjustOptions) -> Raster>;

/// Every adjustment with non-neutral settings.
fn ops() -> Vec<(&'static str, Op)> {
    vec![
        (
            "brightness_contrast",
            Box::new(|i, b| {
                brightness_contrast(i, &BrightnessContrast { brightness: 0.05, contrast: 1.3, pivot: 0.5, base: b })
                    .unwrap()
            }),
        ),
        ("exposure", Box::new(|i, b| exposure(i, &Exposure { stops: 0.7, offset: 0.01, base: b }).unwrap())),
        ("gamma", Box::new(|i, b| gamma(i, &Gamma { gamma: 1.8, base: b }).unwrap())),
        (
            "levels",
            Box::new(|i, b| {
                let l = Level { in_black: 0.1, in_white: 0.9, gamma: 1.2, out_black: 0.05, out_white: 0.95 };
                levels(
                    i,
                    &Levels {
                        master: l,
                        red: Level { gamma: 0.8, ..Default::default() },
                        base: b,
                        ..Default::default()
                    },
                )
                .unwrap()
            }),
        ),
        (
            "curves",
            Box::new(|i, b| {
                let c = Curve::new(vec![[0.0, 0.05], [0.3, 0.2], [0.7, 0.85], [1.0, 1.0]]);
                curves(
                    i,
                    &Curves {
                        master: c,
                        green: Curve::new(vec![[0.0, 0.0], [0.5, 0.6], [1.0, 1.0]]),
                        base: b,
                        ..Default::default()
                    },
                )
                .unwrap()
            }),
        ),
        ("hsl", Box::new(|i, b| hsl(i, &Hsl { hue: 40.0, saturation: 1.4, lightness: -0.1, base: b }).unwrap())),
        ("vibrance", Box::new(|i, b| vibrance(i, &Vibrance { amount: 0.6, base: b }).unwrap())),
        (
            "color_balance",
            Box::new(|i, b| {
                color_balance(
                    i,
                    &ColorBalance {
                        shadows: [0.1, 0.0, -0.1],
                        midtones: [0.0, 0.05, 0.0],
                        highlights: [-0.05, 0.0, 0.1],
                        preserve_luminosity: true,
                        base: b,
                    },
                )
                .unwrap()
            }),
        ),
        (
            "white_balance",
            Box::new(|i, b| {
                white_balance(i, &WhiteBalance { temperature: 4200.0, tint: 0.1, base: b, ..Default::default() })
                    .unwrap()
            }),
        ),
        ("invert", Box::new(|i, b| invert(i, &b).unwrap())),
        ("threshold", Box::new(|i, b| threshold(i, &Threshold { level: 0.45, per_channel: false, base: b }).unwrap())),
        ("posterize", Box::new(|i, b| posterize(i, &Posterize { levels: 5, base: b }).unwrap())),
        ("greyscale", Box::new(|i, b| greyscale(i, &Greyscale { weights: [0.3, 0.6, 0.1], base: b }).unwrap())),
        (
            "channel_mixer",
            Box::new(|i, b| {
                let m = [
                    [0.8, 0.2, 0.0, 0.0, 0.0],
                    [0.1, 0.9, 0.0, 0.0, 0.02],
                    [0.0, 0.3, 0.7, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 0.9, 0.0],
                ];
                channel_mixer(i, &ChannelMixer { matrix: m, base: b }).unwrap()
            }),
        ),
        ("set_alpha", Box::new(|i, b| set_alpha(i, 0.4, &b).unwrap())),
        ("multiply_alpha", Box::new(|i, b| multiply_alpha(i, 0.6, &b).unwrap())),
        ("auto_levels", Box::new(|i, b| auto_levels(i, &AutoLevels { clip: 0.01, base: b }).unwrap())),
        ("auto_contrast", Box::new(|i, b| auto_contrast(i, &AutoLevels { clip: 0.01, base: b }).unwrap())),
        ("equalize", Box::new(|i, b| equalize(i, &Equalize { by: EqualizeBy::PerChannel, base: b }).unwrap())),
        ("equalize_luma", Box::new(|i, b| equalize(i, &Equalize { by: EqualizeBy::Luma, base: b }).unwrap())),
    ]
}

fn opts(threads: usize, light: Light) -> AdjustOptions {
    AdjustOptions { threads, light, ..Default::default() }
}

#[test]
fn threads_do_not_change_results() {
    for fmt in formats() {
        let img = image(300, 270, fmt, 3);
        for (name, op) in ops() {
            for light in [Light::Auto, Light::Linear, Light::Stored] {
                let a = op(&img, opts(1, light));
                let b = op(&img, opts(4, light));
                assert_eq!(a.format(), b.format());
                assert_eq!(a.palette(), b.palette());
                assert!(a.to_bytes() == b.to_bytes(), "{name} {fmt:?} {light:?}");
            }
        }
    }
}

#[test]
fn results_keep_the_format_or_follow_the_rules() {
    for fmt in formats() {
        let img = image(40, 30, fmt, 5);
        for (name, op) in ops() {
            let out = op(&img, AdjustOptions::default());
            let adds_alpha = matches!(name, "set_alpha" | "multiply_alpha");
            let want = match fmt.mode {
                Mode::Cmyk if adds_alpha => PixelFormat { mode: Mode::Rgba, ..fmt },
                Mode::Cmyk => PixelFormat { mode: Mode::Rgb, ..fmt },
                Mode::Grey if adds_alpha => PixelFormat { mode: Mode::GreyAlpha, ..fmt },
                Mode::Rgb if adds_alpha => PixelFormat { mode: Mode::Rgba, ..fmt },
                _ => fmt,
            };
            assert_eq!(out.format(), want, "{name} {fmt:?}");
            if fmt.mode == Mode::Indexed {
                // the pixels are untouched: only the palette changed
                assert_eq!(out.shared_tiles(&img), img.tile_count(), "{name}");
            }
        }
    }
}

#[test]
fn indexed_results_equal_adjusting_the_converted_image() {
    let fmt = PixelFormat { mode: Mode::Indexed, depth: Depth::U8, space: ColorSpace::Srgb };
    let img = image(50, 40, fmt, 9);
    let rgba = img.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap();
    for (name, op) in ops() {
        if name.starts_with("auto") || name.starts_with("equalize") {
            continue; // these measure the image, and a palette counts its entries the same
        }
        let a = op(&img, AdjustOptions::default()).convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap();
        let b = op(&rgba, AdjustOptions::default());
        assert!(a.to_bytes() == b.to_bytes(), "{name}");
    }
    // with a dither the image comes back as RGBA
    let d = AdjustOptions { dither: Dither::Ordered { size: 4, amount: None }, ..Default::default() };
    let out = gamma(&img, &Gamma { gamma: 1.5, base: d }).unwrap();
    assert_eq!(out.format(), PixelFormat::RGBA8);
}

#[test]
fn neutral_settings_are_exact_copies() {
    for fmt in formats() {
        let img = image(300, 260, fmt, 11);
        let b = AdjustOptions::default;
        let outs = [
            brightness_contrast(&img, &BrightnessContrast::default()).unwrap(),
            exposure(&img, &Exposure::default()).unwrap(),
            gamma(&img, &Gamma::default()).unwrap(),
            levels(&img, &Levels::default()).unwrap(),
            curves(&img, &Curves::default()).unwrap(),
            curves(
                &img,
                &Curves { master: Curve::new(vec![[0.0, 0.0], [0.3, 0.3], [1.0, 1.0]]), ..Default::default() },
            )
            .unwrap(),
            hsl(&img, &Hsl::default()).unwrap(),
            hsl(&img, &Hsl { hue: 720.0, ..Default::default() }).unwrap(),
            vibrance(&img, &Vibrance::default()).unwrap(),
            color_balance(&img, &ColorBalance::default()).unwrap(),
            white_balance(&img, &WhiteBalance::default()).unwrap(),
            white_balance(&img, &WhiteBalance { temperature: 3000.0, target: 3000.0, ..Default::default() }).unwrap(),
            channel_mixer(&img, &ChannelMixer::default()).unwrap(),
        ];
        for (i, out) in outs.iter().enumerate() {
            assert_eq!(out.format(), img.format(), "{i} {fmt:?}");
            assert_eq!(out.to_bytes(), img.to_bytes(), "{i} {fmt:?}");
            assert_eq!(out.shared_tiles(&img), img.tile_count(), "{i} {fmt:?}");
        }
        if fmt.mode.has_alpha() {
            assert_eq!(multiply_alpha(&img, 1.0, &b()).unwrap().to_bytes(), img.to_bytes());
        }
        if !fmt.mode.has_color() {
            assert_eq!(greyscale(&img, &Greyscale::default()).unwrap().to_bytes(), img.to_bytes());
        }
    }
}

#[test]
fn invert_twice_is_exact_on_stored_values() {
    for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA16, PixelFormat::GREY8] {
        let img = image(100, 80, fmt, 2);
        let b = AdjustOptions::default();
        let once = invert(&img, &b).unwrap();
        assert_ne!(once.to_bytes(), img.to_bytes());
        assert_eq!(invert(&once, &b).unwrap().to_bytes(), img.to_bytes());
    }
}

#[test]
fn colour_adjustments_keep_alpha_and_transparent_colour() {
    let img = image(120, 90, PixelFormat::RGBA8, 4);
    let src = img.to_bytes();
    let transparent = src.as_chunks::<4>().0.iter().filter(|p| p[3] == 0 && p[..3] != [0, 0, 0]).count();
    assert!(transparent > 0, "the image has transparent pixels holding colour");
    for (name, op) in ops() {
        if matches!(name, "set_alpha" | "multiply_alpha" | "channel_mixer") {
            continue; // these change alpha on purpose (the test's mix has an alpha row)
        }
        let out = op(&img, AdjustOptions::default()).to_bytes();
        for (a, b) in src.as_chunks::<4>().0.iter().zip(out.as_chunks::<4>().0.iter()) {
            assert_eq!(a[3], b[3], "{name}");
        }
        if name == "invert" {
            // transparent pixels kept (and inverted) their colour
            for (a, b) in src.as_chunks::<4>().0.iter().zip(out.as_chunks::<4>().0.iter()) {
                assert_eq!(b[0], 255 - a[0]);
            }
        }
    }
}

#[test]
fn hand_worked_values() {
    let px = |img: &Raster| img.to_bytes();
    let g = |v: &[u8]| Raster::from_bytes(v.len() as u32, 1, PixelFormat::GREY8, v).unwrap();
    // posterize to 3 levels: 0, 0.5, 1
    let p = posterize(&g(&[0, 60, 64, 128, 191, 192, 255]), &Posterize { levels: 3, ..Default::default() }).unwrap();
    assert_eq!(px(&p), vec![0, 0, 128, 128, 128, 255, 255]);
    // threshold at 0.5: 127/255 is below, 128/255 at or above
    let t = threshold(&g(&[127, 128]), &Threshold::default()).unwrap();
    assert_eq!(px(&t), vec![0, 255]);
    // levels: input 51..204 stretched to the full range
    let l = Levels { master: Level { in_black: 0.2, in_white: 0.8, ..Default::default() }, ..Default::default() };
    assert_eq!(px(&levels(&g(&[0, 51, 204, 255]), &l).unwrap()), vec![0, 0, 255, 255]);
    // without clipping the line extends (float image)
    let f = Raster::from_bytes(
        1,
        1,
        PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear },
        &1.1f32.to_ne_bytes(),
    )
    .unwrap();
    let l2 = Levels { master: Level { in_white: 0.5, ..Default::default() }, clip: false, ..Default::default() };
    assert!((levels(&f, &l2).unwrap().get_pixel(0, 0).unwrap()[0] - 2.2).abs() < 1e-6);
    let l3 = Levels { clip: true, ..l2 };
    assert_eq!(levels(&f, &l3).unwrap().get_pixel(0, 0).unwrap()[0], 1.0);
    // exposure +1 stop in linear light on 8-bit sRGB: linear values double
    let e = exposure(&g(&[100]), &Exposure { stops: 1.0, ..Default::default() }).unwrap();
    let lin = |c: u8| brightkiln::imaging::srgb_to_linear(c as f32 / 255.0);
    let got = lin(px(&e)[0]);
    assert!((got - 2.0 * lin(100)).abs() < 0.006, "{got}");
    // the same in stored light doubles the stored value
    let e = exposure(&g(&[100]), &Exposure { stops: 1.0, base: opts(0, Light::Stored), ..Default::default() }).unwrap();
    assert_eq!(px(&e), vec![200]);
    // gamma 2 on stored values: sqrt
    assert_eq!(px(&gamma(&g(&[64]), &Gamma { gamma: 2.0, ..Default::default() }).unwrap()), vec![128]);
    // hsl: pure red to green and blue; saturation 0 gives grey at the HSL lightness
    let red = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[255, 0, 0]).unwrap();
    assert_eq!(px(&hsl(&red, &Hsl { hue: 240.0, ..Default::default() }).unwrap()), vec![0, 0, 255]);
    assert_eq!(px(&hsl(&red, &Hsl { saturation: 0.0, ..Default::default() }).unwrap()), vec![128, 128, 128]);
    // greyscale with Rec. 709 weights
    let c = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[255, 0, 0]).unwrap();
    assert_eq!(px(&greyscale(&c, &Greyscale::default()).unwrap()), vec![54, 54, 54]);
    // channel mixer swapping red and blue
    let m =
        [[0.0, 0.0, 1.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0, 0.0]];
    let s = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[10, 20, 30]).unwrap();
    assert_eq!(px(&channel_mixer(&s, &ChannelMixer { matrix: m, ..Default::default() }).unwrap()), vec![30, 20, 10]);
    // white balance: a scene lit at 3200 K corrected to 6504 K loses red and gains blue, keeping a grey's luma
    let wb = WhiteBalance { temperature: 3200.0, ..Default::default() };
    let k = wb.effective_gains().unwrap();
    assert!(k[0] < 1.0 && k[2] > 1.0);
    assert!((0.2126 * k[0] + 0.7152 * k[1] + 0.0722 * k[2] - 1.0).abs() < 1e-6);
    // the Planckian fit near D65
    let [x, y] = planckian_xy(6504.0);
    assert!((x - 0.3135).abs() < 0.002 && (y - 0.3237).abs() < 0.002, "{x} {y}");
}

#[test]
fn curves_are_monotone_and_pass_their_points() {
    let c = Curve::new(vec![[0.0, 0.0], [0.2, 0.5], [0.4, 0.52], [0.6, 0.9], [1.0, 1.0]]);
    for p in &c.points {
        assert!((c.eval(p[0]).unwrap() - p[1]).abs() < 1e-6);
    }
    let mut prev = f32::NEG_INFINITY;
    for i in 0..=1000 {
        let v = c.eval(i as f32 / 1000.0).unwrap();
        assert!(v >= prev);
        prev = v;
    }
    // a flat stretch stays flat, and the curve continues straight beyond its ends
    let flat = Curve::new(vec![[0.0, 0.2], [0.5, 0.2], [1.0, 1.0]]);
    assert_eq!(flat.eval(0.25).unwrap(), 0.2);
    assert_eq!(flat.eval(-1.0).unwrap(), 0.2);
    assert!((Curve::default().eval(1.5).unwrap() - 1.5).abs() < 1e-7);
    assert!(Curve::new(vec![[0.0, 0.0]]).eval(0.5).is_err());
    assert!(Curve::new(vec![[0.5, 0.0], [0.5, 1.0]]).eval(0.5).is_err());
}

#[test]
fn alpha_operations() {
    let rgb = image(30, 20, PixelFormat::RGB8, 7);
    let b = AdjustOptions::default();
    let a = set_alpha(&rgb, 0.25, &b).unwrap();
    assert_eq!(a.format(), PixelFormat::RGBA8);
    let ab = a.to_bytes();
    for (p, q) in rgb.to_bytes().as_chunks::<3>().0.iter().zip(ab.as_chunks::<4>().0.iter()) {
        assert_eq!(p, &q[..3]);
        assert_eq!(q[3], 64);
    }
    let m = multiply_alpha(&a, 0.5, &b).unwrap();
    assert!(m.to_bytes().as_chunks::<4>().0.iter().all(|p| p[3] == 32));
    // extract and put back: codes round-trip exactly
    let img = image(300, 270, PixelFormat::RGBA16, 8);
    let grey = alpha_to_grey(&img).unwrap();
    assert_eq!(grey.format(), PixelFormat::GREY16);
    let opaque = set_alpha(&img, 1.0, &b).unwrap();
    let back = alpha_from_grey(&opaque, &grey, &b).unwrap();
    assert_eq!(back.to_bytes(), img.to_bytes());
    // an image without alpha extracts as white
    assert!(alpha_to_grey(&rgb).unwrap().to_bytes().iter().all(|&v| v == 255));
    // indexed: palette alpha
    let fmt = PixelFormat { mode: Mode::Indexed, depth: Depth::U8, space: ColorSpace::Srgb };
    let ix = image(20, 10, fmt, 1);
    let ga = alpha_to_grey(&ix).unwrap().to_bytes();
    let conv = ix.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap().to_bytes();
    assert!(ga.iter().zip(conv.as_chunks::<4>().0.iter()).all(|(g, p)| *g == p[3]));
    assert_eq!(alpha_from_grey(&ix, &alpha_to_grey(&ix).unwrap(), &b).unwrap().to_bytes(), conv);
    assert!(alpha_from_grey(&rgb, &grey, &b).is_err());
}

#[test]
fn histogram_counts() {
    let img = image(300, 270, PixelFormat::RGBA8, 12);
    let h = histogram(&img, &HistogramOptions { luma: true, ..Default::default() }).unwrap();
    assert_eq!(h.pixels, 300 * 270);
    assert_eq!(h.channels.len(), 4);
    for c in h.channels.iter().chain(h.luma.as_ref()) {
        assert_eq!(c.bins.len(), 256);
        assert_eq!(c.total(), 300 * 270);
    }
    let bytes = img.to_bytes();
    let red0 = bytes.as_chunks::<4>().0.iter().filter(|p| p[0] == 0).count() as u64;
    assert_eq!(h.channels[0].bins[0], red0);
    let skip = histogram(&img, &HistogramOptions { skip_transparent: true, ..Default::default() }).unwrap();
    let transparent = bytes.as_chunks::<4>().0.iter().filter(|p| p[3] == 0).count() as u64;
    assert!(transparent > 0);
    assert_eq!(skip.pixels, 300 * 270 - transparent);
    assert_eq!(skip.channels[3].bins[0], 0);
    // 16 bits: one bin per code
    let h16 = histogram(&image(40, 30, PixelFormat::RGBA16, 1), &HistogramOptions::default()).unwrap();
    assert_eq!(h16.channels[0].bins.len(), 65536);
    // float: binned, with values below, above and NaN counted apart
    let ff = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
    let vals = [-0.5f32, 0.0, 0.25, 0.999, 1.0, 1.5, f32::NAN];
    let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let f = Raster::from_bytes(vals.len() as u32, 1, ff, &bytes).unwrap();
    let hf = histogram(&f, &HistogramOptions { bins: 4, ..Default::default() }).unwrap();
    let c = &hf.channels[0];
    assert_eq!((c.below, c.above, c.nan), (1, 1, 1));
    assert_eq!(c.bins, vec![1, 1, 0, 2]);
    // threads never change counts
    let a = histogram(&img, &HistogramOptions { threads: 1, luma: true, ..Default::default() }).unwrap();
    let b = histogram(&img, &HistogramOptions { threads: 5, luma: true, ..Default::default() }).unwrap();
    assert_eq!(a, b);
    // indexed counts palette colours, CMYK its own channels
    let ix = image(20, 10, PixelFormat { mode: Mode::Indexed, depth: Depth::U8, space: ColorSpace::Srgb }, 3);
    assert_eq!(histogram(&ix, &HistogramOptions::default()).unwrap().channels.len(), 4);
    assert!(histogram(&img, &HistogramOptions { bins: 0, ..Default::default() }).is_err());
}

#[test]
fn auto_levels_clip_the_asked_share() {
    // values 50..=200 plus 1% outliers at 0 and 255
    let mut v: Vec<u8> = (0..10_000u32).map(|i| (50 + i % 151) as u8).collect();
    for i in 0..100 {
        v[i * 97] = 0;
        v[i * 97 + 1] = 255;
    }
    let img = Raster::from_bytes(100, 100, PixelFormat::GREY8, &v).unwrap();
    let h = histogram(&img, &HistogramOptions::default()).unwrap();
    assert_eq!((h.channels[0].bins[0], h.channels[0].bins[255]), (100, 100), "the outliers are there");
    // a clip below the outliers' share keeps them as the ends: nothing changes
    let keep = auto_levels_settings(&img, &AutoLevels { clip: 0.005, ..Default::default() }).unwrap();
    assert!(keep.master.is_identity());
    // a clip just above it finds 50 and 200
    let l = auto_levels_settings(&img, &AutoLevels { clip: 0.012, ..Default::default() }).unwrap();
    assert_eq!((l.master.in_black, l.master.in_white), (50.0 / 255.0, 200.0 / 255.0));
    let out = auto_levels(&img, &AutoLevels { clip: 0.012, ..Default::default() }).unwrap().to_bytes();
    assert_eq!(out.iter().filter(|&&b| b == 0).count(), v.iter().filter(|&&b| b <= 50).count());
    assert_eq!(out.iter().filter(|&&b| b == 255).count(), v.iter().filter(|&&b| b >= 200).count());
    // per channel: a colour cast is removed; auto contrast keeps it
    let mut c = Vec::new();
    for i in 0..1000u32 {
        c.extend_from_slice(&[(100 + i % 101) as u8, (i % 256) as u8, (i % 256) as u8]);
    }
    let rgb = Raster::from_bytes(1000, 1, PixelFormat::RGB8, &c).unwrap();
    let a = auto_levels_settings(&rgb, &AutoLevels { clip: 0.0, ..Default::default() }).unwrap();
    assert_eq!((a.red.in_black, a.red.in_white), (100.0 / 255.0, 200.0 / 255.0));
    assert!(a.green.is_identity() && a.master.is_identity());
    let j = auto_contrast_settings(&rgb, &AutoLevels { clip: 0.0, ..Default::default() }).unwrap();
    assert!(j.master.is_identity() && j.red.is_identity());
    // in linear light the points are the same values decoded
    let lin = auto_levels_settings(&img, &AutoLevels { clip: 0.012, base: opts(0, Light::Linear) }).unwrap();
    assert_eq!(lin.master.in_black, brightkiln::imaging::srgb_to_linear(50.0 / 255.0));
    assert!(auto_levels(&img, &AutoLevels { clip: 0.6, ..Default::default() }).is_err());
}

#[test]
fn equalize_spreads_values() {
    // 8-bit values crowded into 100..=131, evenly
    let v: Vec<u8> = (0..32 * 64u32).map(|i| (100 + i % 32) as u8).collect();
    let img = Raster::from_bytes(64, 32, PixelFormat::GREY8, &v).unwrap();
    let out = equalize(&img, &Equalize::default()).unwrap().to_bytes();
    let (lo, hi) = (out.iter().min().copied().unwrap(), out.iter().max().copied().unwrap());
    assert_eq!((lo, hi), (0, 255));
    // one value only: left as it is
    let flat = Raster::from_bytes(4, 4, PixelFormat::GREY8, &[77; 16]).unwrap();
    assert_eq!(equalize(&flat, &Equalize::default()).unwrap().to_bytes(), vec![77; 16]);
    let rgb = image(64, 48, PixelFormat::RGB8, 2);
    let l = equalize(&rgb, &Equalize { by: EqualizeBy::Luma, ..Default::default() }).unwrap();
    assert_ne!(l.to_bytes(), rgb.to_bytes());
}

#[test]
fn cancel_and_invalid_settings() {
    let img = image(600, 300, PixelFormat::RGBA8, 1);
    let flag = Arc::new(AtomicBool::new(true));
    let b = AdjustOptions { cancel: Some(flag), ..Default::default() };
    for r in [
        hsl(&img, &Hsl { hue: 10.0, base: b.clone(), ..Default::default() }),
        gamma(&img, &Gamma { gamma: 2.0, base: b.clone() }),
        histogram(&img, &HistogramOptions { cancel: b.cancel.clone(), ..Default::default() }).map(|_| img.clone()),
    ] {
        assert_eq!(r.unwrap_err().kind, ErrorKind::Cancelled);
    }
    let bad = [
        gamma(&img, &Gamma { gamma: 0.0, ..Default::default() }).is_err(),
        exposure(&img, &Exposure { stops: f32::NAN, ..Default::default() }).is_err(),
        levels(
            &img,
            &Levels { red: Level { in_black: 0.5, in_white: 0.5, ..Default::default() }, ..Default::default() },
        )
        .is_err(),
        hsl(&img, &Hsl { lightness: 2.0, ..Default::default() }).is_err(),
        vibrance(&img, &Vibrance { amount: 1.5, ..Default::default() }).is_err(),
        posterize(&img, &Posterize { levels: 1, ..Default::default() }).is_err(),
        white_balance(&img, &WhiteBalance { temperature: 1000.0, ..Default::default() }).is_err(),
        color_balance(&img, &ColorBalance { shadows: [2.0, 0.0, 0.0], ..Default::default() }).is_err(),
        set_alpha(&img, f32::INFINITY, &AdjustOptions::default()).is_err(),
    ];
    assert!(bad.iter().all(|&b| b));
}

#[test]
fn empty_images() {
    for fmt in formats() {
        let img = Raster::new(0, 5, fmt).unwrap();
        for (name, op) in ops() {
            assert_eq!(op(&img, AdjustOptions::default()).width(), 0, "{name}");
        }
    }
}

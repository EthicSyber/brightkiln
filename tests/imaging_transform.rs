//! Affine transforms: the exact identities (identity copies, nearest picks, lossless quarter turns and mirrors,
//! axis-aligned scales equal to resize), the integer box mean, determinism across thread counts, edges, alpha,
//! anti-aliasing when shrinking, large reads split into blocks, rotate() and errors. The 2D sampler itself is
//! checked against numpy and scipy in python/tests/test_resample_reference.py.

use brightkiln::imaging::filter::Light;
use brightkiln::imaging::resample::{resize, rotate, transform, Affine, Frame, Resize, Sampler, Transform};
use brightkiln::imaging::{
    ColorSpace, Depth, Dither, Edge, ErrorKind, ImagingError, Mode, Orientation, PixelFormat, Raster,
};
use brightkiln::Rect;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const SAMPLERS: [Sampler; 6] =
    [Sampler::Nearest, Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box];

const TURNS: [Orientation; 8] = [
    Orientation::Normal,
    Orientation::MirrorHorizontal,
    Orientation::Rotate180,
    Orientation::MirrorVertical,
    Orientation::Transpose,
    Orientation::Rotate90,
    Orientation::Transverse,
    Orientation::Rotate270,
];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }
}

/// Gradients plus noise, with transparent, opaque and partly transparent pixels.
fn image(w: u32, h: u32, fmt: PixelFormat, seed: u64) -> Raster {
    let mut g = Lcg(seed);
    let mut px = Vec::with_capacity((w * h * 16) as usize);
    for y in 0..h {
        for x in 0..w {
            let base = [x as f32 / w as f32, y as f32 / h as f32, ((x + y) % 17) as f32 / 16.0];
            let mut c = [0.0f32; 4];
            for i in 0..3 {
                c[i] = (0.6 * base[i] + 0.4 * g.next()).clamp(0.0, 1.0);
            }
            let r = g.next();
            c[3] = if r < 0.2 {
                0.0
            } else if r < 0.5 {
                1.0
            } else {
                g.next()
            };
            for v in c {
                px.extend_from_slice(&v.to_ne_bytes());
            }
        }
    }
    let mut img = Raster::new(w, h, fmt).unwrap();
    let src = PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: fmt.space };
    img.write_rect(Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, src, &px, w as usize * 16).unwrap();
    img
}

fn indexed(w: u32, h: u32, alpha: bool) -> Raster {
    let mut img = Raster::new(w, h, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    let a = if alpha { 0 } else { 255 };
    img.set_palette(vec![[255, 0, 0, 255], [0, 0, 255, a], [10, 200, 30, 255], [90, 90, 90, 255]]).unwrap();
    let ids: Vec<u8> = (0..w * h).map(|i| ((i * 7 + i / w) % 4) as u8).collect();
    img.write_rect(Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, img.format(), &ids, w as usize).unwrap();
    img
}

/// Every format: grey to RGBA at every depth and space, indexed with and without transparency, and CMYK.
fn all_images(w: u32, h: u32) -> Vec<Raster> {
    let mut v = Vec::new();
    for mode in [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba] {
        for depth in [Depth::U8, Depth::U16, Depth::F32] {
            for space in [ColorSpace::Srgb, ColorSpace::Linear] {
                v.push(image(w, h, PixelFormat { mode, depth, space }, 5));
            }
        }
    }
    v.push(indexed(w, h, true));
    v.push(indexed(w, h, false));
    v.push(image(w, h, PixelFormat::new(Mode::Cmyk, Depth::U8), 6));
    v
}

fn opts(s: Sampler) -> Transform {
    Transform { sampler: s, ..Default::default() }
}

fn e(r: Result<Raster, ImagingError>) -> ErrorKind {
    r.unwrap_err().kind
}

/// The map orient() makes for orientation `o` of a `w` x `h` image, with its top left at the origin.
fn turn(o: Orientation, w: f64, h: f64) -> Affine {
    let (a, b, d, ee) = match o {
        Orientation::Normal => (1.0, 0.0, 0.0, 1.0),
        Orientation::MirrorHorizontal => (-1.0, 0.0, 0.0, 1.0),
        Orientation::Rotate180 => (-1.0, 0.0, 0.0, -1.0),
        Orientation::MirrorVertical => (1.0, 0.0, 0.0, -1.0),
        Orientation::Transpose => (0.0, 1.0, 1.0, 0.0),
        Orientation::Rotate90 => (0.0, -1.0, 1.0, 0.0),
        Orientation::Transverse => (0.0, -1.0, -1.0, 0.0),
        Orientation::Rotate270 => (0.0, 1.0, -1.0, 0.0),
    };
    let m = Affine { a, b, c: 0.0, d, e: ee, f: 0.0 };
    let r = m.bounds(w as u32, h as u32).unwrap();
    m.then(&Affine::translate(-r.x as f64, -r.y as f64))
}

#[test]
fn the_identity_is_an_exact_copy_with_every_kernel_and_format() {
    let ordered = Dither::Ordered { size: 4, amount: None };
    for img in all_images(37, 23) {
        for s in SAMPLERS {
            let mut t = opts(s);
            t.base.dither = ordered; // a resampled result would be dithered: the copy is not
            let r = transform(&img, &Affine::IDENTITY, &t).unwrap();
            assert_eq!(r.format(), img.format(), "{s:?}");
            assert_eq!(r.palette(), img.palette());
            assert!(r.to_bytes() == img.to_bytes(), "{s:?} {:?}", img.format());
            // a whole-pixel move with a frame inside the image is a crop
            let t2 = Transform { frame: Frame::Rect(Rect { x: 0, y: 0, w: 20, h: 9 }), ..t.clone() };
            let r = transform(&img, &Affine::translate(-3.0, -5.0), &t2).unwrap();
            let want = img.crop(Rect { x: 3, y: 5, w: 20, h: 9 }).unwrap();
            assert!(r.to_bytes() == want.to_bytes() && r.format() == img.format(), "{s:?}");
        }
    }
}

#[test]
fn quarter_turns_mirrors_and_transposes_are_byte_moves() {
    let ordered = Dither::Ordered { size: 4, amount: None };
    for img in all_images(13, 8) {
        let (w, h) = (img.width() as f64, img.height() as f64);
        for o in TURNS {
            let want = img.orient(o).unwrap();
            // Mitchell would soften and the ordered dither would mark a resampled result, and indexed images keep
            // their palette only on the lossless path: equal bytes show the path was taken
            for s in [Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box, Sampler::Nearest] {
                let mut t = opts(s);
                t.base.dither = ordered;
                let m = turn(o, w, h);
                let r = transform(&img, &m, &t).unwrap();
                assert_eq!(r.format(), img.format(), "{o:?} {s:?}");
                assert_eq!(r.palette(), img.palette());
                assert!(r.to_bytes() == want.to_bytes(), "{o:?} {s:?} {:?}", img.format());
                // the same turn moved by whole pixels, fitted, gives the same bytes too
                let moved = m.then(&Affine::translate(-7.0, 12.0));
                assert!(transform(&img, &moved, &t).unwrap().to_bytes() == want.to_bytes());
            }
        }
        // a frame reaching past the turned image is padded through the edge (a colour converts an indexed image)
        let t = Transform {
            frame: Frame::Rect(Rect { x: -2, y: -1, w: 12, h: 17 }),
            base: brightkiln::imaging::filter::FilterOptions { edge: Edge::Reflect, ..Default::default() },
            ..opts(Sampler::Lanczos3)
        };
        let turned = img.orient(Orientation::Rotate90).unwrap();
        let want = turned.pad(2, 1, 12 - 2 - turned.width(), 17 - 1 - turned.height(), Edge::Reflect).unwrap();
        let r = transform(&img, &turn(Orientation::Rotate90, w, h), &t).unwrap();
        assert!(r.to_bytes() == want.to_bytes() && r.format() == img.format());
        let t = Transform {
            base: brightkiln::imaging::filter::FilterOptions { edge: Edge::Transparent, ..Default::default() },
            ..t
        };
        let r = transform(&img, &turn(Orientation::Rotate90, w, h), &t).unwrap();
        let want = turned.pad(2, 1, 12 - 2 - turned.width(), 17 - 1 - turned.height(), Edge::Transparent).unwrap();
        assert!(r.to_bytes() == want.to_bytes() && r.format() == want.format());
    }
    // rotate() at quarter turns is lossless for odd and even sides alike (the centre goes to the centre)
    for (w, h) in [(5, 4), (6, 4), (7, 3)] {
        let img = image(w, h, PixelFormat::RGBA8, 3);
        for (deg, o) in
            [(90.0, Orientation::Rotate90), (-90.0, Orientation::Rotate270), (180.0, Orientation::Rotate180)]
        {
            let r = rotate(&img, deg, &opts(Sampler::Mitchell)).unwrap();
            assert!(r.to_bytes() == img.orient(o).unwrap().to_bytes(), "{w}x{h} {deg}");
        }
        assert!(rotate(&img, 720.0, &opts(Sampler::Mitchell)).unwrap().to_bytes() == img.to_bytes());
    }
    // the Raster wrappers
    let img = indexed(5, 3, true);
    assert!(img.rotate90().unwrap().to_bytes() == img.orient(Orientation::Rotate90).unwrap().to_bytes());
    assert!(img.rotate180().unwrap().to_bytes() == img.orient(Orientation::Rotate180).unwrap().to_bytes());
    assert!(img.rotate270().unwrap().to_bytes() == img.orient(Orientation::Rotate270).unwrap().to_bytes());
    assert!(img.flip_horizontal().unwrap().to_bytes() == img.orient(Orientation::MirrorHorizontal).unwrap().to_bytes());
    assert!(img.flip_vertical().unwrap().to_bytes() == img.orient(Orientation::MirrorVertical).unwrap().to_bytes());
    assert_eq!(img.rotate90().unwrap().palette(), img.palette());
}

/// The pick nearest's rule gives for output pixel (`x`, `y`) of `frame`: the source pixel under the mapped centre,
/// or `None` outside.
fn pick(m: &Affine, frame: Rect, x: u32, y: u32, (w, h): (u32, u32)) -> Option<(u32, u32)> {
    let (sx, sy) = m.inverse().unwrap().apply(frame.x as f64 + x as f64 + 0.5, frame.y as f64 + y as f64 + 0.5);
    let (kx, ky) = (sx.floor(), sy.floor());
    (kx >= 0.0 && ky >= 0.0 && kx < w as f64 && ky < h as f64).then_some((kx as u32, ky as u32))
}

#[test]
fn nearest_is_an_exact_pick_in_every_format() {
    let maps = [
        Affine::rotate_about(17.0, 10.0, 6.0),
        Affine::shear(0.35, -0.2).then(&Affine::scale(1.7, 0.6)),
        Affine::translate(0.5, -0.25),
    ];
    for img in all_images(21, 13) {
        let bpp = img.format().bytes_per_pixel();
        let src = img.to_bytes();
        for m in &maps {
            // clamped: every format kept, palette included
            let t = Transform {
                frame: Frame::Same,
                base: brightkiln::imaging::filter::FilterOptions { edge: Edge::Clamp, ..Default::default() },
                ..opts(Sampler::Nearest)
            };
            let r = transform(&img, m, &t).unwrap();
            assert_eq!(r.format(), img.format());
            assert_eq!(r.palette(), img.palette());
            let got = r.to_bytes();
            let frame = Rect { x: 0, y: 0, w: 21, h: 13 };
            let mut outside = 0;
            for y in 0..13u32 {
                for x in 0..21u32 {
                    let (sx, sy) = pick(m, frame, x, y, (21, 13)).unwrap_or_else(|| {
                        outside += 1;
                        let (sx, sy) = m.inverse().unwrap().apply(x as f64 + 0.5, y as f64 + 0.5);
                        (sx.floor().clamp(0.0, 20.0) as u32, sy.floor().clamp(0.0, 12.0) as u32)
                    });
                    let i = (y * 21 + x) as usize * bpp;
                    let j = (sy * 21 + sx) as usize * bpp;
                    assert_eq!(got[i..i + bpp], src[j..j + bpp], "{m:?} ({x}, {y})");
                }
            }
            assert!(outside > 0 || m.b == 0.0, "the clamped edge should have been read");
        }
        // a transparent edge: picks outside are zero bytes, and an indexed image is converted only then
        let m = &maps[0];
        let r = transform(&img, m, &opts(Sampler::Nearest)).unwrap();
        if img.format().mode == Mode::Indexed {
            assert_ne!(r.format().mode, Mode::Indexed);
            continue;
        }
        let frame = m.bounds(21, 13).unwrap();
        let got = r.to_bytes();
        let mut zeros = 0;
        for y in 0..frame.h as u32 {
            for x in 0..frame.w as u32 {
                let i = (y * frame.w as u32 + x) as usize * bpp;
                match pick(m, frame, x, y, (21, 13)) {
                    Some((sx, sy)) => {
                        let j = (sy * 21 + sx) as usize * bpp;
                        assert_eq!(got[i..i + bpp], src[j..j + bpp]);
                    }
                    None => {
                        zeros += 1;
                        assert!(got[i..i + bpp].iter().all(|&b| b == 0));
                    }
                }
            }
        }
        assert!(zeros > 10);
    }
    // inside the image an indexed nearest pick stays indexed even with a transparent edge
    let idx = indexed(30, 20, true);
    let t = Transform { frame: Frame::Rect(Rect { x: 8, y: 6, w: 10, h: 6 }), ..opts(Sampler::Nearest) };
    let r = transform(&idx, &Affine::rotate_about(10.0, 15.0, 10.0), &t).unwrap();
    assert_eq!(r.format(), idx.format());
}

#[test]
fn axis_aligned_scales_equal_resize() {
    let img = image(40, 30, PixelFormat::RGBA8, 8);
    for s in SAMPLERS.into_iter().filter(|&s| s != Sampler::Nearest) {
        let t = opts(s);
        let r = Resize { sampler: s, base: t.base.clone(), ..Default::default() };
        let got = transform(&img, &Affine::scale(0.5, 0.5), &t).unwrap();
        assert!(got.to_bytes() == resize(&img, 20, 15, &r).unwrap().to_bytes(), "{s:?}");
        // a scale and a sub-pixel move into a frame: resize with the matching source window
        let m = Affine::scale(1.75, 0.4).then(&Affine::translate(3.25, -1.5));
        let frame = Rect { x: 2, y: -3, w: 61, h: 17 };
        let got = transform(&img, &m, &Transform { frame: Frame::Rect(frame), ..t.clone() }).unwrap();
        let win = [(2.0 - 3.25) / 1.75, (-3.0 + 1.5) / 0.4, 61.0 / 1.75, 17.0 / 0.4];
        let want = resize(&img, 61, 17, &Resize { src: Some(win), ..r.clone() }).unwrap();
        assert!(got.to_bytes() == want.to_bytes(), "{s:?}");
        // a mirror, then a scale: resize of the mirrored image
        let m = Affine::flip_h(40.0).then(&Affine::scale(0.25, 1.0));
        let got = transform(&img, &m, &t).unwrap();
        let want = resize(&img.flip_horizontal().unwrap(), 10, 30, &r).unwrap();
        assert!(got.to_bytes() == want.to_bytes(), "{s:?}");
        // a quarter turn with a scale
        let m = Affine::rotate(90.0).then(&Affine::scale(0.5, 2.0));
        let got = transform(&img, &m, &t).unwrap();
        let want = resize(&img.rotate90().unwrap(), 15, 80, &r).unwrap();
        assert!(got.to_bytes() == want.to_bytes(), "{s:?}");
    }
}

#[test]
fn box_by_whole_factors_on_stored_values_is_the_exact_rounded_mean() {
    let mut o = Resize { sampler: Sampler::Box, ..Default::default() };
    o.base.light = Light::Stored;
    for (fmt, (fx, fy)) in [
        (PixelFormat::GREY8, (2, 2)),
        (PixelFormat::RGBA8, (2, 2)),
        (PixelFormat::new(Mode::Rgba, Depth::U16), (3, 2)),
        (PixelFormat::new(Mode::GreyAlpha, Depth::U8), (1, 4)),
    ] {
        let (w, h) = (120u32, 96u32);
        let img = image(w, h, fmt, 9);
        let got = resize(&img, w / fx, h / fy, &o).unwrap();
        assert_eq!(got.format(), fmt);
        let nc = fmt.mode.channels();
        let wide = fmt.depth == Depth::U16;
        let code = |b: &[u8], i: usize| -> u64 {
            if wide {
                u16::from_ne_bytes([b[2 * i], b[2 * i + 1]]) as u64
            } else {
                b[i] as u64
            }
        };
        let (src, out) = (img.to_bytes(), got.to_bytes());
        let n = (fx * fy) as u64;
        let mut ties = 0;
        for y in 0..h / fy {
            for x in 0..w / fx {
                let mut s = vec![0u64; nc];
                for j in 0..fy {
                    for i in 0..fx {
                        let p = ((y * fy + j) * w + x * fx + i) as usize * nc;
                        let a = if fmt.mode.has_alpha() { code(&src, p + nc - 1) } else { 1 };
                        for (c, v) in s.iter_mut().enumerate() {
                            *v += if fmt.mode.has_alpha() && c < nc - 1 {
                                code(&src, p + c) * a
                            } else {
                                code(&src, p + c)
                            };
                        }
                    }
                }
                let p = (y * (w / fx) + x) as usize * nc;
                for c in 0..nc {
                    let den = if fmt.mode.has_alpha() && c < nc - 1 { s[nc - 1] } else { n };
                    let want = if den == 0 { 0 } else { (2 * s[c] + den) / (2 * den) };
                    if den > 0 && (2 * s[c]) % (2 * den) == den {
                        ties += 1;
                    }
                    assert_eq!(code(&out, p + c), want, "{fmt:?} ({x}, {y}) {c}");
                }
            }
        }
        assert!(ties > 20, "{fmt:?}: the case should hold ties ({ties})");
    }
}

fn same_for_all_threads(name: &str, f: impl Fn(usize) -> Raster) {
    let one = f(1).to_bytes();
    for t in [2, 3, 5] {
        assert!(f(t).to_bytes() == one, "{name}: {t} threads differ from 1");
    }
}

#[test]
fn results_do_not_depend_on_the_thread_count() {
    let img = image(300, 215, PixelFormat::RGBA8, 1);
    let grey16 = image(270, 290, PixelFormat::new(Mode::GreyAlpha, Depth::U16), 2);
    let maps = [
        ("rotate 17", Affine::rotate_about(17.0, 150.0, 107.0)),
        ("shrink and turn", Affine::rotate(33.0).then(&Affine::scale(0.3, 0.3))),
        ("turn and squash", Affine::rotate(21.0).then(&Affine::scale(0.2, 1.3))),
        ("shear", Affine::shear(0.6, 0.1)),
    ];
    for s in SAMPLERS {
        for (name, m) in &maps {
            for src in [&img, &grey16] {
                same_for_all_threads(&format!("{name} {s:?}"), |t| {
                    let mut o = opts(s);
                    o.base.threads = t;
                    transform(src, m, &o).unwrap()
                });
            }
        }
    }
}

#[test]
fn flat_images_stay_flat_and_corners_are_the_edge_colour_exactly() {
    let mut img = Raster::new(90, 70, PixelFormat::RGBA8).unwrap();
    img.fill([0.8, 0.3, 0.1, 1.0]);
    let colour = img.get_pixel(0, 0).unwrap();
    for s in SAMPLERS {
        let r = rotate(&img, 17.0, &opts(s)).unwrap();
        let (w, h) = (r.width(), r.height());
        // the window of a pixel at least 3 pixels inside the turned image lies wholly inside the source
        let m = Affine::rotate(17.0);
        let inv = Affine {
            c: w as f64 / 2.0 - (m.a * 45.0 + m.b * 35.0),
            f: h as f64 / 2.0 - (m.d * 45.0 + m.e * 35.0),
            ..m
        }
        .inverse()
        .unwrap();
        let (mut inside, mut corners) = (0, 0);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = inv.apply(x as f64 + 0.5, y as f64 + 0.5);
                let p = r.get_pixel(x, y).unwrap();
                if sx > 4.0 && sy > 4.0 && sx < 86.0 && sy < 66.0 {
                    inside += 1;
                    for (v, want) in p.iter().zip(&colour) {
                        assert!((v - want).abs() <= 1.0 / 255.0 + 1e-6, "{s:?} ({x}, {y}) {p:?}");
                    }
                } else if sx < -4.0 || sy < -4.0 || sx > 94.0 || sy > 74.0 {
                    corners += 1;
                    assert_eq!(p, [0.0; 4], "{s:?} ({x}, {y})");
                }
            }
        }
        assert!(inside > 4000 && corners > 200, "{inside} {corners}");
        // a constant edge: the corners are that colour, exactly as a pad would write it
        let c = [0.2, 0.8, 0.4, 0.6]; // codes 51, 204, 102, 153: exact through linear light
        let mut t = opts(s);
        t.base.edge = Edge::Constant(c);
        let r = rotate(&img, 17.0, &t).unwrap();
        let want = Raster::new(1, 1, PixelFormat::RGBA8).unwrap().pad(1, 0, 0, 0, Edge::Constant(c)).unwrap();
        assert_eq!(r.get_pixel(0, 0), want.get_pixel(0, 0));
        assert_eq!(r.get_pixel(w - 1, h - 1), want.get_pixel(0, 0));
    }
    // RGB has no alpha: transparent corners are black
    let rgb = image(30, 20, PixelFormat::RGB8, 4);
    let r = rotate(&rgb, 30.0, &opts(Sampler::Lanczos3)).unwrap();
    assert_eq!(r.format(), PixelFormat::RGB8);
    assert_eq!(r.get_pixel(0, 0), Some([0.0, 0.0, 0.0, 1.0]));
}

#[test]
fn shrinking_turns_do_not_alias() {
    // a one-pixel checkerboard turned and shrunk by 4: a weighed kernel averages it to mid grey, as the
    // stretched window covers several pixels; a nearest pick keeps only black and white
    let (w, h) = (256u32, 256u32);
    let px: Vec<u8> = (0..w * h).map(|i| if (i % w + i / w).is_multiple_of(2) { 0 } else { 255 }).collect();
    let mut img = Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap();
    img = img
        .convert(PixelFormat::new(Mode::Grey, Depth::F32).with_space(ColorSpace::Linear), &Default::default())
        .unwrap();
    let m = Affine::rotate_about(25.0, 128.0, 128.0).then(&Affine::scale(0.25, 0.25));
    for (s, tol) in
        [(Sampler::Bilinear, 0.02), (Sampler::Lanczos3, 0.02), (Sampler::Mitchell, 0.02), (Sampler::Box, 0.08)]
    {
        let mut t = opts(s);
        t.base.edge = Edge::Wrap;
        let r = transform(&img, &m, &t).unwrap();
        for (x, y) in [(20, 20), (30, 40), (45, 35)] {
            let v = r.get_pixel(x, y).unwrap()[0];
            assert!((v - 0.5).abs() < tol, "{s:?} ({x}, {y}): {v}");
        }
    }
    // vertical stripes through a shear that shrinks only along the diagonal (1, 1) by 10 (a general footprint,
    // not along the axes): the window stretched along that diagonal averages the stripes
    let px: Vec<u8> = (0..w * h).map(|i| if i.is_multiple_of(2) { 0 } else { 255 }).collect();
    let img = Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap();
    let img = img
        .convert(PixelFormat::new(Mode::Grey, Depth::F32).with_space(ColorSpace::Linear), &Default::default())
        .unwrap();
    let m = Affine::shear(-0.9, -0.9);
    let mut t = opts(Sampler::Lanczos3);
    t.base.edge = Edge::Wrap;
    t.frame = Frame::Rect(Rect { x: 0, y: 0, w: 120, h: 120 });
    let r = transform(&img, &m, &t).unwrap();
    for (x, y) in [(60, 60), (80, 90)] {
        let v = r.get_pixel(x, y).unwrap()[0];
        assert!((v - 0.5).abs() < 0.05, "({x}, {y}): {v}");
    }
    let r = transform(&img, &m, &Transform { sampler: Sampler::Nearest, ..t }).unwrap();
    assert!([(60, 60), (80, 90)].iter().all(|&(x, y)| matches!(r.get_pixel(x, y).unwrap()[0], 0.0 | 1.0)));
}

#[test]
fn alpha_is_premultiplied_so_transparent_colour_does_not_bleed() {
    // left half transparent red, right half opaque blue: a weighed result never shows red
    let (w, h) = (20u32, 10u32);
    let mut img = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    for y in 0..h {
        for x in 0..w {
            img.set_pixel(x, y, if x < 10 { [1.0, 0.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0, 1.0] });
        }
    }
    for s in [Sampler::Bilinear, Sampler::Lanczos3, Sampler::Box] {
        let r = rotate(&img, 11.0, &opts(s)).unwrap();
        let mut partly = 0;
        for y in 0..r.height() {
            for x in 0..r.width() {
                let p = r.get_pixel(x, y).unwrap();
                assert!(p[0] < 0.01 || p[3] == 0.0, "{s:?} ({x}, {y}) {p:?}");
                if p[3] > 0.05 && p[3] < 0.95 {
                    partly += 1;
                }
            }
        }
        // box at scale 1 is a pick between pixels: hard edges
        assert!(partly > 5 || s == Sampler::Box, "{s:?}");
    }
}

#[test]
fn large_reads_split_into_blocks() {
    // shrinking by 40 with a turn: the one output tile reads about 2000 x 2000 source pixels, more than one block
    // of 2^20 floats, so it is split; the result still matches the mean of a flat region
    let (w, h) = (2000u32, 2000u32);
    assert!((w as usize * h as usize) > 1 << 20, "the case should exceed one block");
    let mut img = Raster::new(w, h, PixelFormat::new(Mode::Grey, Depth::F32).with_space(ColorSpace::Linear)).unwrap();
    img.fill([0.25, 0.25, 0.25, 1.0]);
    let m = Affine::rotate_about(30.0, 1000.0, 1000.0).then(&Affine::scale(0.025, 0.025));
    let mut t = opts(Sampler::Bilinear);
    t.base.edge = Edge::Clamp;
    let r = transform(&img, &m, &t).unwrap();
    assert!(r.width() > 60 && r.width() < 75, "{}", r.width());
    let v = r.get_pixel(r.width() / 2, r.height() / 2).unwrap()[0];
    assert!((v - 0.25).abs() < 1e-5, "{v}");
    same_for_all_threads("blocks", |n| {
        let mut t = t.clone();
        t.base.threads = n;
        transform(&img, &m, &t).unwrap()
    });
}

#[test]
fn rotate_sizes_frames_errors_and_cancel() {
    let img = image(40, 30, PixelFormat::RGBA8, 1);
    let r = rotate(&img, 30.0, &Transform::default()).unwrap();
    assert_eq!((r.width(), r.height()), (50, 46));
    let r = rotate(&img, 30.0, &Transform { frame: Frame::Same, ..Default::default() }).unwrap();
    assert_eq!((r.width(), r.height()), (40, 30));
    let f = Rect { x: 5, y: 5, w: 10, h: 10 };
    let part = rotate(&img, 30.0, &Transform { frame: Frame::Rect(f), ..Default::default() }).unwrap();
    let whole = rotate(&img, 30.0, &Transform::default()).unwrap();
    assert!(part.to_bytes() == whole.crop(f).unwrap().to_bytes());
    // a frame in pieces equals the frame whole (tiles and blocks do not change results)
    let m = Affine::rotate(17.0).then(&Affine::shear(0.2, 0.0));
    let b = m.bounds(40, 30).unwrap();
    let whole = transform(&img, &m, &Transform::default()).unwrap();
    let left = Rect { w: 20, ..b };
    let part = transform(&img, &m, &Transform { frame: Frame::Rect(left), ..Default::default() }).unwrap();
    assert!(part.to_bytes() == whole.crop(Rect { x: 0, y: 0, w: 20, h: b.h }).unwrap().to_bytes());
    // indexed and CMYK come back as RGB(A) from the weighing kernels
    assert_eq!(rotate(&indexed(20, 10, true), 10.0, &Transform::default()).unwrap().format(), PixelFormat::RGBA8);
    let cmyk = image(20, 10, PixelFormat::new(Mode::Cmyk, Depth::U8), 2);
    assert_eq!(rotate(&cmyk, 10.0, &Transform::default()).unwrap().format(), PixelFormat::RGB8);
    // errors
    let t = Transform::default();
    assert_eq!(e(transform(&img, &Affine::scale(0.0, 1.0), &t)), ErrorKind::Invalid);
    assert_eq!(e(transform(&img, &Affine::translate(f64::NAN, 0.0), &t)), ErrorKind::Invalid);
    assert_eq!(e(rotate(&img, f64::INFINITY, &t)), ErrorKind::Invalid);
    let neg = Transform { frame: Frame::Rect(Rect { x: 0, y: 0, w: -1, h: 4 }), ..Default::default() };
    assert_eq!(e(transform(&img, &Affine::rotate(5.0), &neg)), ErrorKind::Invalid);
    let tiny = Affine::rotate(5.0).then(&Affine::scale(1e-4, 1e-4));
    assert_eq!(e(transform(&img, &tiny, &t)), ErrorKind::Limit);
    assert_eq!(e(transform(&img, &Affine::scale(1e12, 1.0), &t)), ErrorKind::Limit);
    // empty images
    let empty = Raster::new(0, 4, PixelFormat::RGBA8).unwrap();
    let f = Transform { frame: Frame::Rect(Rect { x: 0, y: 0, w: 3, h: 2 }), ..Default::default() };
    assert_eq!(transform(&empty, &Affine::rotate(5.0), &f).unwrap().to_bytes(), vec![0; 24]);
    let mut clamp = f.clone();
    clamp.base.edge = Edge::Clamp;
    assert_eq!(e(transform(&empty, &Affine::rotate(5.0), &clamp)), ErrorKind::Invalid);
    let r = rotate(&empty, 30.0, &t).unwrap(); // the fitted size of a 0 x 4 image turned by 30°: 2 x 4
    assert_eq!((r.width(), r.height()), (2, 4));
    assert!(r.to_bytes().iter().all(|&b| b == 0));
    // cancel
    let flag = Arc::new(AtomicBool::new(true));
    for s in [Sampler::Nearest, Sampler::Lanczos3] {
        let mut o = opts(s);
        o.base.cancel = Some(flag.clone());
        assert_eq!(e(rotate(&img, 17.0, &o)), ErrorKind::Cancelled);
    }
}

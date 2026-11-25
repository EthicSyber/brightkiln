//! Resizing: the exact identities (scale 1, nearest, box by 2), determinism across thread counts, edges, alpha,
//! formats, large reads split into blocks, crops and padding. The kernels themselves are checked against numpy and
//! scipy in python/tests/test_resample_reference.py.

use brightkiln::imaging::filter::Light;
use brightkiln::imaging::resample::{crop_subpixel, resize, resize_by, Resize, Sampler};
use brightkiln::imaging::{
    ColorSpace, ConvertOptions, Depth, DiffusionKernel, Dither, Edge, ErrorKind, Mode, PixelFormat, Raster,
};
use brightkiln::Rect;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const SAMPLERS: [Sampler; 6] =
    [Sampler::Nearest, Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box];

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

fn formats() -> Vec<PixelFormat> {
    let mut v = Vec::new();
    for mode in [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba] {
        for depth in [Depth::U8, Depth::U16, Depth::F32] {
            for space in [ColorSpace::Srgb, ColorSpace::Linear] {
                v.push(PixelFormat { mode, depth, space });
            }
        }
    }
    v
}

fn opts(s: Sampler) -> Resize {
    Resize { sampler: s, ..Default::default() }
}

fn result_format(img: &Raster) -> PixelFormat {
    let f = img.format();
    match f.mode {
        Mode::Indexed => {
            let m = if img.palette().iter().any(|c| c[3] != 255) { Mode::Rgba } else { Mode::Rgb };
            PixelFormat { mode: m, depth: Depth::U8, space: f.space }
        }
        Mode::Cmyk => PixelFormat { mode: Mode::Rgb, ..f },
        _ => f,
    }
}

#[test]
fn scale_one_is_an_exact_copy_with_every_kernel_and_format() {
    let mut imgs: Vec<Raster> = formats().into_iter().map(|f| image(37, 23, f, 5)).collect();
    imgs.push(indexed(37, 23, false));
    imgs.push(indexed(37, 23, true));
    imgs.push(image(37, 23, PixelFormat::new(Mode::Cmyk, Depth::U8), 3));
    for img in &imgs {
        for s in SAMPLERS {
            let got = resize(img, 37, 23, &opts(s)).unwrap();
            let want = if s == Sampler::Nearest {
                img.clone()
            } else {
                img.convert(result_format(img), &ConvertOptions::default()).unwrap()
            };
            assert_eq!(got.format(), want.format(), "{s:?} {:?}", img.format());
            assert_eq!(got.to_bytes(), want.to_bytes(), "{s:?} {:?}", img.format());
            assert_eq!(got.palette(), want.palette());
            // a whole-pixel window is an exact crop, also reaching outside the image
            let part = crop_subpixel(img, 3.0, -2.0, 20, 9, &opts(s)).unwrap();
            let src = if s == Sampler::Nearest { img.clone() } else { want.clone() };
            let mut exp = vec![0u8; 20 * 9 * src.format().bytes_per_pixel()];
            let r = Rect { x: 3, y: -2, w: 20, h: 9 };
            src.read_region(r, Edge::Clamp, src.format(), &mut exp, 20 * src.format().bytes_per_pixel()).unwrap();
            assert_eq!(part.to_bytes(), exp, "{s:?} {:?}", img.format());
        }
    }
    // the copy is a real exception: Mitchell at a sub-pixel offset, or one axis resized, does change the image
    let img = image(37, 23, PixelFormat::RGBA_F32, 5);
    let m = crop_subpixel(&img, 0.5, 0.0, 30, 20, &opts(Sampler::Mitchell)).unwrap();
    assert_ne!(m.to_bytes(), img.crop(Rect { x: 0, y: 0, w: 30, h: 20 }).unwrap().to_bytes());
    let mut o = opts(Sampler::Mitchell);
    o.src = Some([0.0, 0.0, 37.0, 23.0]);
    assert_ne!(resize(&img, 37, 22, &o).unwrap().to_bytes()[..37 * 16], img.to_bytes()[..37 * 16]);
}

#[test]
fn nearest_picks_the_pixel_under_each_centre_in_every_format() {
    let mut imgs: Vec<Raster> = formats().into_iter().map(|f| image(29, 17, f, 9)).collect();
    imgs.push(indexed(29, 17, true));
    imgs.push(image(29, 17, PixelFormat::new(Mode::Cmyk, Depth::U16), 2));
    for img in &imgs {
        for (ow, oh, src) in [(73, 40, None), (8, 5, None), (31, 19, Some([-6.25, -3.5, 40.0, 25.0]))] {
            for edge in [Edge::Clamp, Edge::Wrap, Edge::Mirror, Edge::Reflect] {
                let mut o = opts(Sampler::Nearest);
                o.src = src;
                o.base.edge = edge;
                let got = resize(img, ow, oh, &o).unwrap();
                assert_eq!(got.format(), img.format());
                assert_eq!(got.palette(), img.palette());
                let [x0, y0, sw, sh] = src.unwrap_or([0.0, 0.0, 29.0, 17.0]);
                let bpp = img.format().bytes_per_pixel();
                let out = got.to_bytes();
                let mut outside = 0;
                for j in 0..oh as usize {
                    let ky = (y0 + (j as f64 + 0.5) * sh / oh as f64).floor() as i64;
                    for i in 0..ow as usize {
                        let kx = (x0 + (i as f64 + 0.5) * sw / ow as f64).floor() as i64;
                        outside += (!(0..29).contains(&kx) || !(0..17).contains(&ky)) as usize;
                        let mut px = vec![0u8; bpp];
                        img.read_region(
                            Rect { x: kx as i32, y: ky as i32, w: 1, h: 1 },
                            edge,
                            img.format(),
                            &mut px,
                            bpp,
                        )
                        .unwrap();
                        let d = (j * ow as usize + i) * bpp;
                        assert_eq!(&out[d..d + bpp], &px[..], "{:?} {edge:?} ({i}, {j})", img.format());
                    }
                }
                if src.is_some() {
                    assert!(outside > 0, "the window reaches past the edges");
                }
            }
        }
    }
    // indexed with an edge colour: converted first, as there is no index for the colour
    let img = indexed(10, 6, false);
    let mut o = opts(Sampler::Nearest);
    o.base.edge = Edge::Constant([1.0, 1.0, 0.0, 1.0]);
    o.src = Some([-3.0, 0.0, 16.0, 6.0]);
    let got = resize(&img, 16, 6, &o).unwrap();
    assert_eq!(got.format(), PixelFormat::RGB8);
    assert_eq!(got.get_pixel(0, 0), Some([1.0, 1.0, 0.0, 1.0]));
}

#[test]
fn box_by_two_is_the_exact_average() {
    // floats whose sums are exact: the result is exactly the mean of each 2 x 2 block
    let (w, h) = (300, 270);
    let mut g = Lcg(11);
    let vals: Vec<f32> = (0..w * h * 4).map(|_| (g.next() * 256.0).floor() / 256.0).collect();
    let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let img = Raster::from_bytes(w, h, PixelFormat::RGBA_F32, &bytes).unwrap();
    let mut o = opts(Sampler::Box);
    // opaque images through the default light; colour is premultiplied, so use alpha 1 here
    let opaque: Vec<u8> = vals
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 1.0])
        .flat_map(|v: f32| v.to_ne_bytes())
        .collect();
    let img1 = Raster::from_bytes(w, h, PixelFormat::RGBA_F32, &opaque).unwrap();
    for (img, light) in [(&img1, Light::Auto), (&img, Light::Stored)] {
        o.base.light = light;
        let got = resize(img, w / 2, h / 2, &o).unwrap();
        let src = img.to_bytes();
        let px = |x: u32, y: u32, c: usize| {
            let i = ((y * w + x) as usize * 4 + c) * 4;
            f32::from_ne_bytes(src[i..i + 4].try_into().unwrap()) as f64
        };
        for y in 0..h / 2 {
            for x in 0..w / 2 {
                let q = [(2 * x, 2 * y), (2 * x + 1, 2 * y), (2 * x, 2 * y + 1), (2 * x + 1, 2 * y + 1)];
                let a: f64 = q.iter().map(|&(x, y)| px(x, y, 3)).sum::<f64>() / 4.0;
                let p = got.get_pixel(x, y).unwrap();
                assert_eq!(p[3] as f64, a);
                for (c, &pc) in p.iter().enumerate().take(3) {
                    let pm: f64 = q.iter().map(|&(x, y)| px(x, y, c) * px(x, y, 3)).sum::<f64>() / 4.0;
                    if a > 0.0 {
                        assert!((pc as f64 * a - pm).abs() <= 1e-7, "({x}, {y}) {c}");
                    }
                    if light == Light::Auto {
                        assert_eq!(pc as f64, pm, "({x}, {y}) {c}");
                    }
                }
            }
        }
    }
    // 8 bits on stored values: the rounded mean of the codes; a tie (a mean ending in .5) may go either way, as
    // the codes are held as floats
    let img = image(300, 270, PixelFormat::GREY8, 3);
    o.base.light = Light::Stored;
    let got = resize(&img, 150, 135, &o).unwrap().to_bytes();
    let b = img.to_bytes();
    let (mut ties, mut exact) = (0, 0);
    for y in 0..135 {
        for x in 0..150 {
            let s: u32 =
                [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(i, j)| b[(2 * y + j) * 300 + 2 * x + i] as u32).sum();
            let g = got[y * 150 + x] as u32;
            if s % 4 == 2 {
                ties += 1;
                assert!(g == s / 4 || g == s / 4 + 1);
            } else {
                exact += 1;
                assert_eq!(g, (s + 2) / 4, "({x}, {y})");
            }
        }
    }
    assert!(ties > 1000 && exact > 1000);
}

fn same_for_all_threads(name: &str, f: impl Fn(usize) -> Raster) {
    let one = f(1).to_bytes();
    for t in [2, 3, 5] {
        assert!(f(t).to_bytes() == one, "{name}: {t} threads differ from 1");
    }
}

#[test]
fn results_do_not_depend_on_the_thread_count() {
    let img = image(600, 530, PixelFormat::RGBA8, 1);
    let grey16 = image(600, 530, PixelFormat::new(Mode::GreyAlpha, Depth::U16), 2);
    for s in SAMPLERS {
        for (ow, oh) in [(161, 143), (1001, 300), (600, 1100)] {
            let at = |t: usize| {
                let mut o = opts(s);
                o.base.threads = t;
                o.src = Some([3.5, -2.25, 590.0, 531.0]);
                resize(&img, ow, oh, &o).unwrap()
            };
            same_for_all_threads(&format!("{s:?} {ow}x{oh}"), at);
        }
        same_for_all_threads(&format!("{s:?} grey16"), |t| {
            let mut o = opts(s);
            o.base.threads = t;
            o.base.dither = Dither::Ordered { size: 8, amount: None };
            resize(&grey16, 257, 700, &o).unwrap()
        });
    }
    same_for_all_threads("diffusion", |t| {
        let mut o = opts(Sampler::Lanczos3);
        o.base.threads = t;
        o.base.dither = Dither::Diffusion { kernel: DiffusionKernel::FloydSteinberg, serpentine: true };
        resize(&img, 300, 290, &o).unwrap()
    });
}

#[test]
fn flat_images_stay_flat_and_alpha_does_not_bleed() {
    for s in SAMPLERS {
        for fmt in [PixelFormat::RGBA8, PixelFormat::RGB8, PixelFormat::GREY16] {
            let mut img = Raster::new(50, 40, fmt).unwrap();
            img.fill([0.3, 0.6, 0.1, 1.0]);
            for (w, h) in [(13, 11), (170, 90)] {
                let r = resize(&img, w, h, &opts(s)).unwrap();
                assert!((0..w).all(|x| r.get_pixel(x, h / 2) == img.get_pixel(0, 0)), "{s:?} {fmt:?}");
            }
        }
    }
    // transparent red beside opaque green: no red comes through, as colour is weighted by alpha
    let mut img = Raster::new(40, 10, PixelFormat::RGBA8).unwrap();
    for y in 0..10 {
        for x in 0..40 {
            img.set_pixel(x, y, if x % 2 == 0 { [1.0, 0.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0, 1.0] });
        }
    }
    for s in [Sampler::Bilinear, Sampler::Box, Sampler::Lanczos3] {
        let r = resize(&img, 13, 4, &opts(s)).unwrap();
        for x in 0..13 {
            let p = r.get_pixel(x, 2).unwrap();
            assert_eq!(p[0], 0.0, "{s:?}");
            assert!(p[3] > 0.3 && p[3] < 0.7);
        }
    }
}

#[test]
fn linear_light_keeps_brightness_and_stored_light_is_asked_for() {
    // a black and white checkerboard averaged: linear light gives sRGB 188 (half the light), stored values 128
    let mut img = Raster::new(64, 64, PixelFormat::GREY8).unwrap();
    for y in 0..64 {
        for x in 0..64 {
            let v = ((x + y) % 2) as f32;
            img.set_pixel(x, y, [v, v, v, 1.0]);
        }
    }
    let mut o = opts(Sampler::Box);
    assert_eq!(resize(&img, 8, 8, &o).unwrap().to_bytes()[27], 188);
    o.base.light = Light::Stored;
    assert_eq!(resize(&img, 8, 8, &o).unwrap().to_bytes()[27], 128);
    o.base.light = Light::Linear;
    assert_eq!(resize(&img, 8, 8, &o).unwrap().to_bytes()[27], 188);
}

#[test]
fn edges_are_read_where_the_kernel_reaches_past_the_image() {
    let mut img = Raster::new(20, 20, PixelFormat::RGBA8).unwrap();
    img.fill([0.2, 0.4, 0.6, 1.0]);
    let win = Some([-5.0, 0.25, 30.0, 19.5]);
    // a constant edge: the columns left of the image are the colour
    let mut o = opts(Sampler::Lanczos3);
    o.src = win;
    o.base.edge = Edge::Constant([1.0, 0.0, 0.0, 1.0]);
    let r = resize(&img, 45, 20, &o).unwrap();
    assert_eq!(r.get_pixel(0, 10), Some([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(r.get_pixel(22, 10), img.get_pixel(0, 0));
    // transparent: alpha falls off across the border, colour stays the image's
    o.base.edge = Edge::Transparent;
    let r = resize(&img, 45, 20, &o).unwrap();
    assert_eq!(r.get_pixel(0, 10).unwrap()[3], 0.0);
    let border: Vec<f32> = (0..12).map(|x| r.get_pixel(x, 10).unwrap()[3]).collect();
    assert!(border.iter().any(|&a| a > 0.05 && a < 0.95), "{border:?}");
    // clamp: a flat image stays flat however far the window reaches
    o.base.edge = Edge::Clamp;
    let r = resize(&img, 45, 20, &o).unwrap();
    assert!((0..45).all(|x| r.get_pixel(x, 3) == img.get_pixel(0, 0)));
}

#[test]
fn large_reads_split_into_blocks_and_match_the_mean() {
    // tall: one output row reads 40000 rows of 64 columns (more than one block of 2^20 floats), so the vertical
    // pass reads it in column strips; wide: the horizontal pass reads in strips of rows
    for (w, h, ow, oh) in [(64u32, 40000u32, 64u32, 1u32), (20000, 300, 1, 300)] {
        let first_axis_reads = if oh == 1 { h as usize * w as usize } else { w as usize * 256 };
        assert!(first_axis_reads > 1 << 20, "the case should exceed one block");
        let img = image(w, h, PixelFormat::new(Mode::Grey, Depth::F32).with_space(ColorSpace::Linear), 4);
        let mut o = opts(Sampler::Box);
        o.base.light = Light::Stored;
        let r = resize(&img, ow, oh, &o).unwrap();
        let b = img.to_bytes();
        let v = |x: u32, y: u32| f32::from_ne_bytes(b[((y * w + x) * 4) as usize..][..4].try_into().unwrap()) as f64;
        for (x, y) in [(0, 0), (ow - 1, oh - 1), (ow / 2, oh / 2)] {
            let (fx, fy) = (w / ow, h / oh);
            let mut s = 0.0;
            for j in y * fy..(y + 1) * fy {
                for i in x * fx..(x + 1) * fx {
                    s += v(i, j);
                }
            }
            let mean = s / (fx * fy) as f64;
            let got = r.get_pixel(x, y).unwrap()[0] as f64;
            assert!((got - mean).abs() < 1e-4, "{w}x{h} ({x}, {y}): {got} vs {mean}");
        }
        same_for_all_threads("blocks", |t| {
            let mut o = o.clone();
            o.base.threads = t;
            resize(&img, ow, oh, &o).unwrap()
        });
    }
}

#[test]
fn sizes_errors_and_cancel() {
    let img = image(30, 20, PixelFormat::RGBA8, 1);
    let r = resize_by(&img, 0.5, 3.7, &Resize::default()).unwrap();
    assert_eq!((r.width(), r.height()), (15, 74));
    let r = resize_by(&img, 0.001, 1.0, &Resize::default()).unwrap();
    assert_eq!(r.width(), 1);
    assert_eq!(resize(&img, 0, 5, &Resize::default()).unwrap().height(), 5);
    let e = |r: Result<Raster, brightkiln::imaging::ImagingError>| r.unwrap_err().kind;
    assert_eq!(e(resize_by(&img, 0.0, 1.0, &Resize::default())), ErrorKind::Invalid);
    assert_eq!(e(resize_by(&img, f64::NAN, 1.0, &Resize::default())), ErrorKind::Invalid);
    let bad = |src| Resize { src: Some(src), ..Default::default() };
    assert_eq!(e(resize(&img, 5, 5, &bad([0.0, 0.0, 0.0, 4.0]))), ErrorKind::Invalid);
    assert_eq!(e(resize(&img, 5, 5, &bad([f64::INFINITY, 0.0, 4.0, 4.0]))), ErrorKind::Invalid);
    assert_eq!(e(resize(&img, 5, 5, &bad([1e12, 0.0, 4.0, 4.0]))), ErrorKind::Invalid);
    let empty = Raster::new(0, 4, PixelFormat::RGBA8).unwrap();
    assert_eq!(e(resize(&empty, 5, 5, &Resize::default())), ErrorKind::Invalid);
    assert_eq!(resize(&empty, 0, 0, &Resize::default()).unwrap().width(), 0);
    // indexed images come back as RGB or RGBA from the weighing kernels
    let idx = indexed(30, 20, true);
    assert_eq!(resize(&idx, 10, 10, &Resize::default()).unwrap().format(), PixelFormat::RGBA8);
    assert_eq!(resize(&indexed(30, 20, false), 10, 10, &Resize::default()).unwrap().format(), PixelFormat::RGB8);
    // cancel
    let flag = Arc::new(AtomicBool::new(true));
    for s in [Sampler::Nearest, Sampler::Lanczos3] {
        let mut o = opts(s);
        o.base.cancel = Some(flag.clone());
        assert_eq!(e(resize(&img, 50, 50, &o)), ErrorKind::Cancelled);
    }
}

#[test]
fn crop_and_pad() {
    let img = image(300, 280, PixelFormat::RGBA16, 8);
    let c = img.crop(Rect { x: 250, y: 3, w: 50, h: 270 }).unwrap();
    for (x, y) in [(0, 0), (49, 269), (6, 253)] {
        assert_eq!(c.get_pixel(x, y), img.get_pixel(250 + x, 3 + y));
    }
    assert_eq!(img.crop(Rect { x: 251, y: 0, w: 50, h: 1 }).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(img.crop(Rect { x: 0, y: 0, w: 0, h: 0 }).unwrap().width(), 0);
    let p = img.pad(3, 0, 1, 2, Edge::Wrap).unwrap();
    assert_eq!((p.width(), p.height()), (304, 282));
    assert_eq!(p.get_pixel(0, 0), img.get_pixel(297, 0));
    assert_eq!(p.get_pixel(303, 281), img.get_pixel(0, 1));
    let p = img.pad(1, 1, 0, 0, Edge::Transparent).unwrap();
    assert_eq!(p.get_pixel(0, 5), Some([0.0; 4]));
    // indexed keeps its palette with a repeating edge and becomes RGB(A) with a colour edge
    let idx = indexed(10, 4, false);
    let p = idx.pad(2, 2, 2, 2, Edge::Clamp).unwrap();
    assert_eq!((p.format(), p.palette()), (idx.format(), idx.palette()));
    let p = idx.pad(2, 2, 2, 2, Edge::Constant([0.0, 0.0, 0.0, 1.0])).unwrap();
    assert_eq!(p.format(), PixelFormat::RGB8);
    let empty = Raster::new(0, 0, PixelFormat::RGBA8).unwrap();
    assert_eq!(empty.pad(1, 1, 1, 1, Edge::Clamp).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(empty.pad(1, 1, 1, 1, Edge::Transparent).unwrap().get_pixel(1, 1), Some([0.0; 4]));
}

/// A large upscale of a tiny image (the options_text fuzz target's 5 x 3 picture by 205 vertically): an output
/// row's source rows can start before those of the row before it (the kernel's window clamped at the edges), which
/// the vertical pass took for the start of its block and indexed past (a panic, found in 5c2). Now it runs, and an
/// image of one colour stays that colour.
#[test]
fn large_upscales_of_tiny_images_do_not_panic() {
    let mut img = Raster::new(5, 3, PixelFormat::RGBA8).unwrap();
    img.fill([0.25, 0.5, 0.75, 0.5]);
    let mut spot = img.clone();
    spot.set_pixel(1, 1, [1.0, 0.0, 0.0, 1.0]);
    for (sx, sy) in [(0.3, 205.0), (205.0, 0.3), (1.0, 600.0), (0.5, 97.5)] {
        for sampler in [Sampler::Lanczos3, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Bilinear, Sampler::Box] {
            let o = Resize { sampler, ..Default::default() };
            resize_by(&spot, sx, sy, &o).unwrap();
            let flat = resize_by(&img, sx, sy, &o).unwrap();
            let want = flat.get_pixel(0, 0).unwrap();
            for y in 0..flat.height() {
                for x in 0..flat.width() {
                    assert_eq!(flat.get_pixel(x, y).unwrap(), want, "{sx} x {sy} {sampler:?} at {x}, {y}");
                }
            }
            assert_eq!(want, img.get_pixel(0, 0).unwrap());
        }
    }
}

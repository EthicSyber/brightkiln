//! Filters (convolution, blurs, sharpening) against a naive f64 reference, plus determinism, edges, alpha and
//! conversion checks.

mod imaging_filter_ref;

use brightkiln::imaging::filter::{
    box_blur, convolve, gaussian_blur, sharpen, unsharp_mask, BlurMethod, BoxBlur, Convolve, FilterOptions,
    GaussianBlur, Kernel, Light, Sharpen, UnsharpMask, GAUSSIAN_EXACT_MAX_SIGMA,
};
use brightkiln::imaging::{
    ColorSpace, ConvertOptions, Depth, DiffusionKernel, Dither, Edge, ErrorKind, Mode, PixelFormat, Raster,
};
use brightkiln::Rect;
use imaging_filter_ref::{boxes, code, gauss, load, luma, max_err, Img, Ref};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// A small deterministic generator.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }
}

/// A test image: smooth gradients plus noise, with fully transparent pixels (holding junk colour), opaque ones
/// and partly transparent ones.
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

fn formats() -> Vec<PixelFormat> {
    let mut v = Vec::new();
    for depth in [Depth::U8, Depth::U16, Depth::F32] {
        for mode in [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba] {
            v.push(PixelFormat::new(mode, depth).with_space(ColorSpace::Srgb));
        }
    }
    v
}

fn check(name: &str, img: &Img, got: &Raster, want: &[[f64; 4]], codes: f64) {
    let e = max_err(img, got, want);
    let tol = codes * code(img);
    assert!(e <= tol, "{name} {:?}: error {e} > {tol}", img.out);
}

fn smooth_ref(img: &Img, r: Ref, row: &[f64], ax: usize, col: &[f64], ay: usize) -> Vec<[f64; 4]> {
    let mut v = img.sep(r, row, ax, col, ay);
    img.finish_smooth(&mut v);
    img.back(r, &mut v);
    v
}

const W: u32 = 300;
const H: u32 = 270;

#[test]
fn gaussian_exact_matches_reference() {
    for fmt in formats() {
        let raster = image(W, H, fmt, 1);
        let img = load(&raster);
        let mut o = GaussianBlur::new(1.3);
        o.sigma_y = 0.8;
        let got = gaussian_blur(&raster, &o).unwrap();
        let (kx, rx) = gauss(1.3);
        let (ky, ry) = gauss(0.8);
        let want = smooth_ref(&img, Ref { edge: Edge::Clamp, linear: true }, &kx, rx, &ky, ry);
        check("gaussian", &img, &got, &want, 1.0);
    }
}

#[test]
fn gaussian_boxes_match_reference() {
    for fmt in formats() {
        let raster = image(W, H, fmt, 2);
        let img = load(&raster);
        let o = GaussianBlur { sigma_x: 2.5, sigma_y: 1.7, method: BlurMethod::Boxes, ..Default::default() };
        let got = gaussian_blur(&raster, &o).unwrap();
        let (kx, rx) = boxes(2.5f64.powi(2) / 3.0, 3);
        let (ky, ry) = boxes(1.7f64.powi(2) / 3.0, 3);
        let want = smooth_ref(&img, Ref { edge: Edge::Clamp, linear: true }, &kx, rx, &ky, ry);
        check("boxes", &img, &got, &want, 1.0);
    }
}

#[test]
fn box_cascade_is_close_to_a_gaussian_and_used_above_threshold() {
    let raster = image(160, 120, PixelFormat::RGBA_F32, 3);
    let img = load(&raster);
    let s = 12.0f32;
    assert!(s > GAUSSIAN_EXACT_MAX_SIGMA);
    let auto = gaussian_blur(&raster, &GaussianBlur::new(s)).unwrap();
    let cascade = gaussian_blur(&raster, &GaussianBlur { method: BlurMethod::Boxes, ..GaussianBlur::new(s) }).unwrap();
    assert_eq!(auto.to_bytes(), cascade.to_bytes(), "auto uses the cascade above the threshold");
    let r = Ref { edge: Edge::Clamp, linear: true };
    let (k, rk) = boxes((s as f64).powi(2) / 3.0, 3);
    check("cascade", &img, &auto, &smooth_ref(&img, r, &k, rk, &k, rk), 20.0);
    let (g, rg) = gauss(s as f64);
    let e = max_err(&img, &auto, &smooth_ref(&img, r, &g, rg, &g, rg));
    assert!(e < 0.01, "cascade vs true Gaussian: {e}");
    let exact = gaussian_blur(&raster, &GaussianBlur { method: BlurMethod::Exact, ..GaussianBlur::new(s) }).unwrap();
    check("exact large", &img, &exact, &smooth_ref(&img, r, &g, rg, &g, rg), 20.0);
    // just below the threshold the exact kernel is used
    let below = GaussianBlur::new(GAUSSIAN_EXACT_MAX_SIGMA);
    let exact8 = GaussianBlur { method: BlurMethod::Exact, ..below.clone() };
    assert_eq!(gaussian_blur(&raster, &below).unwrap().to_bytes(), gaussian_blur(&raster, &exact8).unwrap().to_bytes());
}

#[test]
fn box_blur_matches_reference() {
    for fmt in formats() {
        let raster = image(W, H, fmt, 4);
        let img = load(&raster);
        let got = box_blur(&raster, &BoxBlur { radius_x: 3, radius_y: 1, ..Default::default() }).unwrap();
        let (kx, ky) = (vec![1.0 / 7.0; 7], vec![1.0 / 3.0; 3]);
        let want = smooth_ref(&img, Ref { edge: Edge::Clamp, linear: true }, &kx, 3, &ky, 1);
        check("box", &img, &got, &want, 1.0);
    }
}

fn kernel_ref(img: &Img, r: Ref, k: &Kernel, bias: f64) -> Vec<[f64; 4]> {
    let w: Vec<f64> = k.weights().iter().map(|&v| v as f64).collect();
    let (ax, ay) = k.anchor();
    let mut v = img.conv2d(r, k.width() as usize, k.height() as usize, ax as usize, ay as usize, &w);
    if k.is_smoothing() {
        img.finish_smooth(&mut v);
    } else {
        img.finish_keep(r, &mut v, k.sum());
    }
    if bias != 0.0 {
        for p in v.iter_mut() {
            if !img.has_alpha() || p[3] > 0.0 {
                for c in p.iter_mut().take(3) {
                    *c += bias;
                }
            }
        }
    }
    img.back(r, &mut v);
    v
}

#[test]
fn convolve_matches_reference() {
    let emboss = Kernel::new(3, 3, vec![-2.0, -1.0, 0.0, -1.0, 1.0, 1.0, 0.0, 1.0, 2.0]).unwrap();
    let edges = Kernel::new(3, 2, vec![-1.0, 0.0, 1.0, -2.0, 0.0, 2.0]).unwrap().with_anchor(0, 1).unwrap();
    let soft = Kernel::new(4, 3, (1..=12).map(|v| v as f32).collect()).unwrap().normalized().unwrap();
    let sep = Kernel::separable(vec![1.0, 3.0, 3.0, 1.0], vec![2.0, -1.0, 0.5]).unwrap();
    for fmt in formats() {
        let raster = image(W, H, fmt, 5);
        let img = load(&raster);
        for (name, k, bias) in
            [("emboss", &emboss, 0.5), ("edges", &edges, 0.25), ("soft", &soft, 0.0), ("sep", &sep, 0.0)]
        {
            let got = convolve(&raster, &Convolve { kernel: k.clone(), bias, ..Default::default() }).unwrap();
            let r = Ref { edge: Edge::Clamp, linear: k.is_smoothing() };
            // unbounded kernels amplify the f32 rounding of their inputs
            let codes = if k.is_smoothing() { 1.0 } else { 2.0 };
            check(name, &img, &got, &kernel_ref(&img, r, k, bias as f64), codes);
        }
    }
}

#[test]
fn sharpen_matches_reference() {
    for fmt in formats() {
        let raster = image(W, H, fmt, 6);
        let img = load(&raster);
        let got = sharpen(&raster, &Sharpen { amount: 0.7, ..Default::default() }).unwrap();
        let a = 0.7f32;
        let k = Kernel::new(3, 3, vec![0.0, -a, 0.0, -a, 1.0 + 4.0 * a, -a, 0.0, -a, 0.0]).unwrap();
        check("sharpen", &img, &got, &kernel_ref(&img, Ref { edge: Edge::Clamp, linear: true }, &k, 0.0), 2.0);
    }
}

fn unsharp_ref(img: &Img, r: Ref, amount: f64, sigma: f64, th: f64) -> Vec<[f64; 4]> {
    let (g, rg) = gauss(sigma);
    let blur = img.sep(r, &g, rg, &g, rg);
    let colour = img.out.mode.has_color();
    let mut out = vec![[0.0; 4]; img.w * img.h];
    for (i, (o, b)) in out.iter_mut().zip(&blur).enumerate() {
        let c0 = img.at(r, (i % img.w) as i64, (i / img.w) as i64);
        let a = if img.has_alpha() { c0[3] } else { 1.0 };
        if a <= 0.0 {
            continue;
        }
        let rest = if img.has_alpha() { 1.0 - b[3] } else { 0.0 };
        let mut bl = [0.0; 4];
        for c in 0..3 {
            bl[c] = b[c] + c0[c] * rest;
        }
        let apply = th <= 0.0 || (luma(&c0, colour) - luma(&bl, colour)).abs() > th;
        for c in 0..3 {
            o[c] = if apply { c0[c] + amount * (c0[c] - bl[c]) } else { c0[c] };
        }
        o[3] = a;
    }
    img.back(r, &mut out);
    out
}

#[test]
fn unsharp_matches_reference() {
    for fmt in formats() {
        let raster = image(W, H, fmt, 7);
        let img = load(&raster);
        for th in [0.0, 0.02] {
            let o = UnsharpMask { amount: 1.5, sigma: 1.2, threshold: th, ..Default::default() };
            let got = unsharp_mask(&raster, &o).unwrap();
            let want = unsharp_ref(&img, Ref { edge: Edge::Clamp, linear: true }, 1.5, 1.2, th as f64);
            // pixels right at the threshold may go either way
            let e = max_err(&img, &got, &want);
            if th == 0.0 {
                assert!(e <= 3.0 * code(&img), "unsharp {fmt:?}: {e}");
            } else {
                let mut agree = 0usize;
                let g = imaging_filter_ref::rgba(&got);
                for (p, q) in g.iter().zip(&want) {
                    let c = if img.out.mode.has_color() { 1 } else { 0 };
                    let w = if fmt.depth == Depth::F32 { q[c] } else { q[c].clamp(0.0, 1.0) };
                    if (p[c] - w).abs() / w.abs().max(1.0) * q[3].max(if img.has_alpha() { 0.0 } else { 1.0 })
                        <= 3.0 * code(&img)
                    {
                        agree += 1;
                    }
                }
                assert!(agree as f64 >= 0.999 * g.len() as f64, "unsharp threshold {fmt:?}: {agree}/{}", g.len());
            }
        }
    }
}

#[test]
fn every_edge_mode_matches_reference() {
    let edges =
        [Edge::Clamp, Edge::Wrap, Edge::Mirror, Edge::Reflect, Edge::Transparent, Edge::Constant([0.9, 0.2, 0.4, 0.6])];
    for fmt in
        [PixelFormat::RGBA8, PixelFormat::RGB8, PixelFormat::GREY16, PixelFormat::new(Mode::GreyAlpha, Depth::F32)]
    {
        let raster = image(37, 29, fmt, 8);
        let img = load(&raster);
        for edge in edges {
            for method in [BlurMethod::Exact, BlurMethod::Boxes] {
                let mut o = GaussianBlur { method, ..GaussianBlur::new(2.2) };
                o.base.edge = edge;
                let got = gaussian_blur(&raster, &o).unwrap();
                let (k, rk) = if method == BlurMethod::Exact { gauss(2.2) } else { boxes(2.2f64.powi(2) / 3.0, 3) };
                let want = smooth_ref(&img, Ref { edge, linear: true }, &k, rk, &k, rk);
                check(&format!("{edge:?} {method:?}"), &img, &got, &want, 1.0);
            }
            let k = Kernel::new(3, 3, vec![-1.0, -1.0, -1.0, -1.0, 9.0, -1.0, -1.0, -1.0, -1.0]).unwrap();
            let mut o = Convolve { kernel: k.clone(), ..Default::default() };
            o.base.edge = edge;
            let got = convolve(&raster, &o).unwrap();
            check(&format!("{edge:?} 2d"), &img, &got, &kernel_ref(&img, Ref { edge, linear: false }, &k, 0.0), 2.0);
        }
    }
}

#[test]
fn edges_reaching_far_beyond_a_small_image() {
    let raster = image(5, 4, PixelFormat::RGBA16, 9);
    let img = load(&raster);
    for edge in [Edge::Wrap, Edge::Mirror, Edge::Reflect, Edge::Clamp] {
        let mut o = GaussianBlur::new(3.0);
        o.base.edge = edge;
        let got = gaussian_blur(&raster, &o).unwrap();
        let (k, rk) = gauss(3.0);
        check("far", &img, &got, &smooth_ref(&img, Ref { edge, linear: true }, &k, rk, &k, rk), 1.0);
    }
}

fn same_for_all_threads(name: &str, f: impl Fn(usize) -> Raster) {
    let one = f(1).to_bytes();
    for t in [2, 3, 4, 7, 0] {
        assert!(f(t).to_bytes() == one, "{name}: {t} threads differ from 1");
    }
}

#[test]
fn bit_identical_for_every_thread_count() {
    for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA16, PixelFormat::RGBA_F32] {
        let raster = image(600, 520, fmt, 10);
        let base = |t: usize| FilterOptions { threads: t, ..Default::default() };
        same_for_all_threads("gaussian", |t| {
            gaussian_blur(&raster, &GaussianBlur { base: base(t), ..GaussianBlur::new(2.0) }).unwrap()
        });
        same_for_all_threads("boxes", |t| {
            gaussian_blur(&raster, &GaussianBlur { base: base(t), ..GaussianBlur::new(20.0) }).unwrap()
        });
        same_for_all_threads("unsharp", |t| {
            unsharp_mask(&raster, &UnsharpMask { base: base(t), ..Default::default() }).unwrap()
        });
        let k = Kernel::new(3, 3, vec![1.0, 2.0, 1.0, 0.0, 0.0, 0.0, -1.0, -2.0, -1.0]).unwrap();
        same_for_all_threads("convolve", |t| {
            convolve(&raster, &Convolve { kernel: k.clone(), bias: 0.5, base: base(t) }).unwrap()
        });
    }
    let raster = image(600, 520, PixelFormat::RGB8, 11);
    for dither in [
        Dither::Ordered { size: 8, amount: None },
        Dither::Diffusion { kernel: DiffusionKernel::FloydSteinberg, serpentine: true },
    ] {
        same_for_all_threads("dither", |t| {
            let base = FilterOptions { threads: t, dither, ..Default::default() };
            box_blur(&raster, &BoxBlur { radius_x: 2, radius_y: 2, base }).unwrap()
        });
    }
}

#[test]
fn dithered_results_round_back_differently_but_close() {
    let raster = image(200, 150, PixelFormat::RGB8, 12);
    let plain = gaussian_blur(&raster, &GaussianBlur::new(1.5)).unwrap();
    for dither in [
        Dither::Ordered { size: 4, amount: None },
        Dither::Diffusion { kernel: DiffusionKernel::Sierra, serpentine: false },
    ] {
        let mut o = GaussianBlur::new(1.5);
        o.base.dither = dither;
        let d = gaussian_blur(&raster, &o).unwrap();
        let (a, b) = (plain.to_bytes(), d.to_bytes());
        assert_ne!(a, b, "{dither:?} changed nothing");
        assert!(a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 2), "{dither:?} strays too far");
    }
}

#[test]
fn transparent_junk_never_bleeds() {
    // left half opaque red; right half fully transparent with junk green
    let (w, h) = (64u32, 40u32);
    let mut px = Vec::new();
    for _y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&if x < w / 2 { [255, 0, 0, 255] } else { [0, 255, 0, 0] });
        }
    }
    let img = Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap();
    let k = Kernel::new(3, 3, vec![0.0, -1.0, 0.0, -1.0, 5.0, -1.0, 0.0, -1.0, 0.0]).unwrap();
    let outs = [
        gaussian_blur(&img, &GaussianBlur::new(3.0)).unwrap(),
        gaussian_blur(&img, &GaussianBlur::new(15.0)).unwrap(),
        box_blur(&img, &BoxBlur { radius_x: 4, radius_y: 4, ..Default::default() }).unwrap(),
        sharpen(&img, &Sharpen::default()).unwrap(),
        unsharp_mask(&img, &UnsharpMask { amount: 2.0, sigma: 3.0, ..Default::default() }).unwrap(),
        convolve(&img, &Convolve { kernel: k, ..Default::default() }).unwrap(),
    ];
    for (i, out) in outs.iter().enumerate() {
        let b = out.to_bytes();
        let mut partly = 0;
        for p in b.as_chunks::<4>().0 {
            assert_eq!(p[1], 0, "filter {i}: green bled in");
            if p[3] > 0 {
                assert_eq!(p[0], 255, "filter {i}: red stays red where visible");
                partly += (p[3] < 255) as u32;
            }
        }
        if i < 3 {
            assert!(partly > 0, "filter {i}: the edge was blurred (the case happened)");
        }
    }
    // F32 junk that is not even a number
    let mut f = Raster::new(16, 8, PixelFormat::RGBA_F32).unwrap();
    f.fill([0.3, 0.6, 0.9, 1.0]);
    for y in 0..8 {
        f.set_pixel(8, y, [f32::NAN, f32::INFINITY, -1e30, 0.0]);
    }
    for out in [
        gaussian_blur(&f, &GaussianBlur::new(2.0)).unwrap(),
        gaussian_blur(&f, &GaussianBlur::new(10.0)).unwrap(),
        sharpen(&f, &Sharpen::default()).unwrap(),
    ] {
        let v = imaging_filter_ref::rgba(&out);
        assert!(v.iter().flatten().all(|x| x.is_finite()), "junk under alpha 0 stays out");
    }
}

#[test]
fn linear_light_differs_from_stored_where_expected() {
    // a fine black and white checkerboard blurs to mid grey: about 188 in linear light, 128 on stored values
    let (w, h) = (32u32, 32u32);
    let px: Vec<u8> = (0..w * h).map(|i| if (i % w + i / w) % 2 == 0 { 255 } else { 0 }).collect();
    let img = Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap();
    let mut o = GaussianBlur::new(3.0);
    let lin = gaussian_blur(&img, &o).unwrap().to_bytes();
    o.base.light = Light::Stored;
    let stored = gaussian_blur(&img, &o).unwrap().to_bytes();
    o.base.light = Light::Linear;
    assert_eq!(gaussian_blur(&img, &o).unwrap().to_bytes(), lin, "Auto is linear for blurs");
    let mid = (16 * w + 16) as usize;
    assert!((186..=190).contains(&lin[mid]), "linear {}", lin[mid]);
    assert!((126..=130).contains(&stored[mid]), "stored {}", stored[mid]);
    // a linear image is filtered as it is either way
    let l = img.convert(PixelFormat::GREY8.with_space(ColorSpace::Linear), &ConvertOptions::default()).unwrap();
    let a = gaussian_blur(&l, &GaussianBlur::new(3.0)).unwrap();
    let mut s = GaussianBlur::new(3.0);
    s.base.light = Light::Stored;
    assert_eq!(a.to_bytes(), gaussian_blur(&l, &s).unwrap().to_bytes());
    // Light::Auto for a non-smoothing kernel means stored values
    let ramp: Vec<u8> = (0..w * h).map(|i| (40 + (i % w) * 3 + (i / w) % 5 * 7) as u8).collect();
    let img = Raster::from_bytes(w, h, PixelFormat::GREY8, &ramp).unwrap();
    let k = Kernel::new(3, 1, vec![-0.5, 2.0, -0.5]).unwrap();
    let auto = convolve(&img, &Convolve { kernel: k.clone(), ..Default::default() }).unwrap();
    let mut st = Convolve { kernel: k.clone(), ..Default::default() };
    st.base.light = Light::Stored;
    assert_eq!(auto.to_bytes(), convolve(&img, &st).unwrap().to_bytes());
    st.base.light = Light::Linear;
    assert_ne!(auto.to_bytes(), convolve(&img, &st).unwrap().to_bytes());
}

#[test]
fn indexed_and_cmyk_come_back_as_rgb() {
    let mut idx = Raster::new(40, 30, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    idx.set_palette(vec![[255, 0, 0, 255], [0, 0, 255, 255], [10, 200, 30, 255]]).unwrap();
    let ids: Vec<u8> = (0..40 * 30).map(|i| (i % 7 % 3) as u8).collect();
    idx.write_rect(Rect { x: 0, y: 0, w: 40, h: 30 }, PixelFormat::new(Mode::Indexed, Depth::U8), &ids, 40).unwrap();
    let o = GaussianBlur::new(1.5);
    let out = gaussian_blur(&idx, &o).unwrap();
    assert_eq!(out.format(), PixelFormat::RGB8, "opaque palette gives RGB");
    let rgb = idx.convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap();
    assert_eq!(out.to_bytes(), gaussian_blur(&rgb, &o).unwrap().to_bytes());
    idx.set_palette(vec![[255, 0, 0, 255], [0, 0, 255, 0], [10, 200, 30, 128]]).unwrap();
    let out = gaussian_blur(&idx, &o).unwrap();
    assert_eq!(out.format(), PixelFormat::RGBA8, "a palette with transparency gives RGBA");
    let rgba = idx.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap();
    assert_eq!(out.to_bytes(), gaussian_blur(&rgba, &o).unwrap().to_bytes());

    for depth in [Depth::U8, Depth::U16] {
        let cmyk = image(30, 20, PixelFormat::new(Mode::Cmyk, depth), 13);
        let want = PixelFormat::new(Mode::Rgb, depth);
        assert_eq!(sharpen(&cmyk, &Sharpen::default()).unwrap().format(), want);
        let out = gaussian_blur(&cmyk, &o).unwrap();
        assert_eq!(out.format(), want);
        let rgb = cmyk.convert(want, &ConvertOptions::default()).unwrap();
        let direct = gaussian_blur(&rgb, &o).unwrap();
        // the CMYK path converts from ink exactly (no rounding to RGB first): at most a code apart
        let (a, b) = (out.to_bytes(), direct.to_bytes());
        let step = depth.bytes();
        let diff = a.chunks(step).zip(b.chunks(step)).map(|(x, y)| {
            let v = |c: &[u8]| if step == 1 { c[0] as i64 } else { u16::from_ne_bytes([c[0], c[1]]) as i64 };
            (v(x) - v(y)).abs()
        });
        assert!(diff.max().unwrap() <= 1);
    }
}

#[test]
fn cancellation_stops_a_filter() {
    let raster = image(600, 600, PixelFormat::RGBA8, 14);
    let stop = Arc::new(AtomicBool::new(true));
    let mut o = GaussianBlur::new(2.0);
    o.base.cancel = Some(stop.clone());
    assert_eq!(gaussian_blur(&raster, &o).unwrap_err().kind, ErrorKind::Cancelled);
    let mut c = Convolve::default();
    c.base.cancel = Some(stop.clone());
    c.base.threads = 3;
    assert_eq!(convolve(&raster, &c).unwrap_err().kind, ErrorKind::Cancelled);
    stop.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(gaussian_blur(&raster, &o).is_ok());
}

#[test]
fn bad_settings_are_refused() {
    let img = image(10, 10, PixelFormat::RGB8, 15);
    assert!(Kernel::new(0, 3, vec![]).is_err());
    assert!(Kernel::new(2, 2, vec![1.0; 3]).is_err());
    assert!(Kernel::new(1, 1, vec![f32::NAN]).is_err());
    assert!(Kernel::new(3, 3, vec![1.0; 9]).unwrap().with_anchor(3, 0).is_err());
    assert!(Kernel::new(2, 1, vec![1.0, -1.0]).unwrap().normalized().is_err());
    for s in [-1.0, f32::NAN, f32::INFINITY, 1e9] {
        assert_eq!(gaussian_blur(&img, &GaussianBlur::new(s)).unwrap_err().kind, ErrorKind::Invalid, "{s}");
    }
    assert!(box_blur(&img, &BoxBlur { radius_x: 1 << 20, ..Default::default() }).is_err());
    assert!(sharpen(&img, &Sharpen { amount: f32::NAN, ..Default::default() }).is_err());
    assert!(unsharp_mask(&img, &UnsharpMask { threshold: f32::NAN, ..Default::default() }).is_err());
    let mut o = GaussianBlur::new(1.0);
    o.base.dither = Dither::Ordered { size: 3, amount: None };
    assert!(gaussian_blur(&img, &o).is_err());
}

#[test]
fn empty_and_identity() {
    let empty = Raster::new(0, 7, PixelFormat::RGBA8).unwrap();
    let out = gaussian_blur(&empty, &GaussianBlur::new(2.0)).unwrap();
    assert_eq!((out.width(), out.height(), out.format()), (0, 7, PixelFormat::RGBA8));
    assert_eq!(unsharp_mask(&empty, &UnsharpMask::default()).unwrap().height(), 7);
    for fmt in [PixelFormat::RGBA8, PixelFormat::GREY16, PixelFormat::RGB8] {
        let img = image(50, 40, fmt, 16);
        // round trips through linear floats are exact
        let id = gaussian_blur(&img, &GaussianBlur::new(0.0)).unwrap();
        let conv = convolve(&img, &Convolve::default()).unwrap();
        let mut want = img.to_bytes();
        if fmt.mode.has_alpha() {
            // fully transparent pixels come back with colour 0
            for p in want.chunks_exact_mut(fmt.bytes_per_pixel()) {
                let n = p.len();
                if p[n - fmt.depth.bytes()..].iter().all(|&b| b == 0) {
                    p.iter_mut().for_each(|b| *b = 0);
                }
            }
        }
        assert_eq!(id.to_bytes(), want, "{fmt:?}");
        assert_eq!(conv.to_bytes(), want, "{fmt:?}");
    }
}

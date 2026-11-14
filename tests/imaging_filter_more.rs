//! Edge detection, noise, the median and morphology against naive references, plus determinism and edge cases.

mod imaging_filter_ref;

use brightkiln::imaging::filter::{
    add_noise, detect_edges, median, morphology, AddNoise, Channels, EdgeDetect, EdgeOperator, FilterOptions, Median,
    MorphOp, Morphology, NoiseKind, Shape, MEDIAN_MAX_RADIUS, MEDIAN_MAX_RADIUS_F32,
};
use brightkiln::imaging::{ColorSpace, Depth, Edge, ErrorKind, Mode, PixelFormat, Raster};
use brightkiln::Rect;
use imaging_filter_ref::{load, max_err, rgba, Img, Ref};
use std::cmp::Ordering;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }
}

fn image(w: u32, h: u32, fmt: PixelFormat, seed: u64) -> Raster {
    let mut g = Lcg(seed);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let base = [x as f32 / w as f32, y as f32 / h as f32, ((x * 3 + y) % 11) as f32 / 10.0];
            let mut c = [0.0f32; 4];
            for i in 0..3 {
                c[i] = (0.5 * base[i] + 0.5 * g.next()).clamp(0.0, 1.0);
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
            v.push(PixelFormat::new(mode, depth));
        }
    }
    v
}

/// The reference component (of r, g, b, a) behind each output channel.
fn comps(img: &Img) -> Vec<usize> {
    match img.out.mode {
        Mode::Grey => vec![0],
        Mode::GreyAlpha => vec![0, 3],
        Mode::Rgb => vec![0, 1, 2],
        _ => vec![0, 1, 2, 3],
    }
}

fn cells(shape: &Shape, r: i64) -> Vec<(i64, i64)> {
    match shape {
        Shape::Square => (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y))).collect(),
        Shape::Disk => {
            (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y))).filter(|(x, y)| x * x + y * y <= r * (r + 1)).collect()
        }
        Shape::Custom { width, height, cells } => {
            let (w, h) = (*width as i64, *height as i64);
            let (ax, ay) = ((w - 1) / 2, (h - 1) / 2);
            (0..h)
                .flat_map(|j| (0..w).map(move |i| (i, j)))
                .filter(|&(i, j)| cells[(j * w + i) as usize])
                .map(|(i, j)| (i - ax, j - ay))
                .collect()
        }
    }
}

/// Neighbourhood statistic per channel: `pick` chooses from the eligible values (colour: visible cells only).
fn rank_ref(
    img: &Img,
    edge: Edge,
    shape: &Shape,
    r: i64,
    chans: &dyn Fn(usize) -> bool,
    pick: &dyn Fn(&mut [f64]) -> f64,
) -> Img {
    let rf = Ref { edge, linear: false };
    let cs = cells(shape, r);
    let mut out = Vec::with_capacity(img.px.len());
    for y in 0..img.h as i64 {
        for x in 0..img.w as i64 {
            let own = img.at(rf, x, y);
            let mut p = own;
            for (i, &c) in comps(img).iter().enumerate() {
                if !chans(i) {
                    continue;
                }
                let colour = img.has_alpha() && c < 3;
                let mut vals: Vec<f64> = cs
                    .iter()
                    .map(|&(dx, dy)| img.at(rf, x + dx, y + dy))
                    .filter(|q| !colour || q[3] > 0.0)
                    .map(|q| q[c])
                    .collect();
                let v = if vals.is_empty() { own[c] } else { pick(&mut vals) };
                p[c] = v;
                if (img.out.mode == Mode::Grey || img.out.mode == Mode::GreyAlpha) && c == 0 {
                    p[1] = v;
                    p[2] = v;
                }
            }
            out.push(p);
        }
    }
    Img { w: img.w, h: img.h, px: out, out: img.out }
}

fn lower_median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[(v.len() - 1) / 2]
}

fn best(dilate: bool) -> impl Fn(&mut [f64]) -> f64 {
    move |v: &mut [f64]| {
        v.iter()
            .copied()
            .fold(None, |acc: Option<f64>, x| match acc {
                None => Some(x),
                Some(a) => Some(if (x.total_cmp(&a) == Ordering::Greater) == dilate && x != a { x } else { a }),
            })
            .unwrap()
    }
}

fn shapes() -> Vec<(Shape, u32)> {
    vec![
        (Shape::Square, 2),
        (Shape::Disk, 3),
        (
            Shape::Custom {
                width: 4,
                height: 3,
                cells: vec![true, false, true, true, false, true, true, false, true, true, false, false],
            },
            0,
        ),
    ]
}

#[test]
fn median_matches_reference() {
    for fmt in formats() {
        let raster = image(270, 260, fmt, 1);
        let img = load(&raster);
        for (shape, r) in shapes() {
            let got = median(&raster, &Median { radius: r, shape: shape.clone(), ..Default::default() }).unwrap();
            let want = rank_ref(&img, Edge::Clamp, &shape, r as i64, &|_| true, &lower_median);
            assert_eq!(max_err(&img, &got, &want.px), 0.0, "median {fmt:?} {shape:?}");
        }
    }
}

#[test]
fn morphology_matches_reference() {
    for fmt in formats() {
        let raster = image(270, 260, fmt, 2);
        let img = load(&raster);
        for (shape, r) in shapes() {
            for op in [MorphOp::Dilate, MorphOp::Erode, MorphOp::Open, MorphOp::Close] {
                let o = Morphology { op, radius: r, shape: shape.clone(), ..Default::default() };
                let got = morphology(&raster, &o).unwrap();
                let all = |_| true;
                let want = match op {
                    MorphOp::Dilate => rank_ref(&img, Edge::Clamp, &shape, r as i64, &all, &best(true)),
                    MorphOp::Erode => rank_ref(&img, Edge::Clamp, &shape, r as i64, &all, &best(false)),
                    MorphOp::Open | MorphOp::Close => {
                        let d = op == MorphOp::Close;
                        let mid = rank_ref(&img, Edge::Clamp, &shape, r as i64, &all, &best(d));
                        rank_ref(&mid, Edge::Clamp, &shape, r as i64, &all, &best(!d))
                    }
                };
                assert_eq!(max_err(&img, &got, &want.px), 0.0, "morphology {op:?} {fmt:?} {shape:?}");
            }
        }
    }
}

#[test]
fn morphology_on_chosen_channels() {
    for fmt in [PixelFormat::RGBA8, PixelFormat::new(Mode::GreyAlpha, Depth::U16), PixelFormat::RGB8] {
        let raster = image(90, 70, fmt, 3);
        let img = load(&raster);
        let nc = fmt.mode.channels();
        for ch in [Channels::Colour, Channels::Alpha, Channels::Mask(0b10)] {
            let sel = |i: usize| match ch {
                Channels::Colour => !(fmt.mode.has_alpha() && i == nc - 1),
                Channels::Alpha => fmt.mode.has_alpha() && i == nc - 1,
                Channels::Mask(m) => m >> i & 1 == 1,
                Channels::All => true,
            };
            let got =
                morphology(&raster, &Morphology { op: MorphOp::Erode, radius: 2, channels: ch, ..Default::default() })
                    .unwrap();
            let want = rank_ref(&img, Edge::Clamp, &Shape::Square, 2, &sel, &best(false));
            assert_eq!(max_err(&img, &got, &want.px), 0.0, "{ch:?} {fmt:?}");
        }
    }
}

#[test]
fn median_and_morphology_every_edge_mode() {
    let edges =
        [Edge::Clamp, Edge::Wrap, Edge::Mirror, Edge::Reflect, Edge::Transparent, Edge::Constant([0.9, 0.2, 0.4, 0.6])];
    for fmt in [PixelFormat::RGBA8, PixelFormat::GREY16, PixelFormat::new(Mode::Rgb, Depth::F32)] {
        let raster = image(23, 17, fmt, 4);
        let img = load(&raster);
        for edge in edges {
            let base = FilterOptions { edge, ..Default::default() };
            let got = median(&raster, &Median { radius: 3, shape: Shape::Disk, base: base.clone() }).unwrap();
            // a constant edge colour is not an input value, so it is rounded on the way out
            let tol = if matches!(edge, Edge::Constant(_)) { 0.5 * imaging_filter_ref::code(&img) + 1e-7 } else { 0.0 };
            let want = rank_ref(&img, edge, &Shape::Disk, 3, &|_| true, &lower_median);
            assert!(max_err(&img, &got, &want.px) <= tol, "median {edge:?} {fmt:?}");
            let got = morphology(&raster, &Morphology { radius: 4, base, ..Default::default() }).unwrap();
            let want = rank_ref(&img, edge, &Shape::Square, 4, &|_| true, &best(true));
            assert!(max_err(&img, &got, &want.px) <= tol, "dilate {edge:?} {fmt:?}");
        }
    }
}

#[test]
fn median_and_morphology_on_known_patterns() {
    // salt and pepper on flat grey is cleaned up completely by a 3 x 3 median
    let (w, h) = (40u32, 30u32);
    let mut px = vec![120u8; (w * h) as usize];
    for i in (7..px.len()).step_by(13) {
        px[i] = if i % 2 == 0 { 255 } else { 0 };
    }
    let img = Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap();
    assert!(median(&img, &Median::default()).unwrap().to_bytes().iter().all(|&v| v == 120));
    // a 3-pixel bar survives opening with radius 1, a 1-pixel line does not
    let mut px = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 10..13 {
            px[(y * w + x) as usize] = 200;
        }
        px[(y * w + 30) as usize] = 200;
    }
    let img = Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap();
    let opened = morphology(&img, &Morphology { op: MorphOp::Open, ..Default::default() }).unwrap().to_bytes();
    for y in 0..h as usize {
        assert_eq!(&opened[y * 40 + 9..y * 40 + 14], &[0, 200, 200, 200, 0]);
        assert_eq!(opened[y * 40 + 30], 0);
    }
    // closing fills a one-pixel hole
    let mut px = vec![200u8; (w * h) as usize];
    px[(15 * w + 20) as usize] = 0;
    let img = Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap();
    let closed =
        morphology(&img, &Morphology { op: MorphOp::Close, shape: Shape::Disk, ..Default::default() }).unwrap();
    assert!(closed.to_bytes().iter().all(|&v| v == 200));
    // a large square dilation of one dot makes the square
    let mut px = vec![0u8; 100 * 100];
    px[50 * 100 + 50] = 9;
    let img = Raster::from_bytes(100, 100, PixelFormat::GREY8, &px).unwrap();
    let d = morphology(&img, &Morphology { radius: 20, ..Default::default() }).unwrap().to_bytes();
    for y in 0..100 {
        for x in 0..100 {
            let inside = (30..=70).contains(&x) && (30..=70).contains(&y);
            assert_eq!(d[y * 100 + x] == 9, inside, "({x}, {y})");
        }
    }
}

#[test]
fn transparent_junk_never_counts() {
    // opaque dark grey with a transparent column holding bright junk
    let (w, h) = (20u32, 10u32);
    let mut px = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            px.extend_from_slice(&if x == 10 { [250, 250, 250, 0] } else { [40, 40, 40, 255] });
        }
    }
    let img = Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap();
    for out in [
        median(&img, &Median { radius: 2, ..Default::default() }).unwrap(),
        morphology(&img, &Morphology { radius: 2, ..Default::default() }).unwrap(),
        morphology(&img, &Morphology { op: MorphOp::Close, radius: 2, ..Default::default() }).unwrap(),
    ] {
        for p in out.to_bytes().as_chunks::<4>().0 {
            assert!(p[0] == 40 || (p[3] == 0 && p[0] == 250), "{p:?}");
        }
    }
    // with no visible neighbour at all, a pixel keeps its colour
    let lone = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[1, 2, 3, 0]).unwrap();
    assert_eq!(median(&lone, &Median::default()).unwrap().to_bytes(), vec![1, 2, 3, 0]);
    assert_eq!(morphology(&lone, &Morphology::default()).unwrap().to_bytes(), vec![1, 2, 3, 0]);
}

fn edge_ref(img: &Img, op: EdgeOperator, lin: bool) -> (Vec<f64>, Vec<f64>) {
    let r = Ref { edge: Edge::Clamp, linear: lin };
    let colour = img.out.mode.has_color();
    let l = |x: i64, y: i64| {
        let p = img.pm(r, x, y);
        imaging_filter_ref::luma(&p, colour)
    };
    let (side, mid, norm) = match op {
        EdgeOperator::Sobel => (1.0, 2.0, 4.0),
        EdgeOperator::Scharr => (3.0, 10.0, 16.0),
        EdgeOperator::Laplacian => (0.0, 0.0, 1.0),
    };
    let (mut m, mut d) = (Vec::new(), Vec::new());
    for y in 0..img.h as i64 {
        for x in 0..img.w as i64 {
            if op == EdgeOperator::Laplacian {
                m.push((l(x, y - 1) + l(x - 1, y) + l(x + 1, y) + l(x, y + 1) - 4.0 * l(x, y)).abs());
                d.push(0.0);
                continue;
            }
            let gx = side * (l(x + 1, y - 1) - l(x - 1, y - 1))
                + mid * (l(x + 1, y) - l(x - 1, y))
                + side * (l(x + 1, y + 1) - l(x - 1, y + 1));
            let gy = side * (l(x - 1, y + 1) - l(x - 1, y - 1))
                + mid * (l(x, y + 1) - l(x, y - 1))
                + side * (l(x + 1, y + 1) - l(x + 1, y - 1));
            m.push((gx * gx + gy * gy).sqrt() / norm);
            d.push(gy.atan2(gx));
        }
    }
    (m, d)
}

#[test]
fn edges_match_reference() {
    for fmt in formats() {
        let raster = image(270, 260, fmt, 5);
        let img = load(&raster);
        for op in [EdgeOperator::Sobel, EdgeOperator::Scharr, EdgeOperator::Laplacian] {
            let direction = op != EdgeOperator::Laplacian;
            let e = detect_edges(&raster, &EdgeDetect { operator: op, direction, ..Default::default() }).unwrap();
            assert_eq!(e.magnitude.format(), PixelFormat { mode: Mode::Grey, ..img.out });
            let (m, d) = edge_ref(&img, op, false);
            let got = rgba(&e.magnitude);
            let tol = match fmt.depth {
                Depth::U8 => 0.51 / 255.0 + 1e-6,
                Depth::U16 => 0.51 / 65535.0 + 1e-6,
                Depth::F32 => 1e-5,
            };
            for (g, w) in got.iter().zip(&m) {
                let w = if fmt.depth == Depth::F32 { *w } else { w.clamp(0.0, 1.0) };
                assert!((g[0] - w).abs() <= tol * w.abs().max(1.0), "{op:?} {fmt:?}: {} vs {w}", g[0]);
            }
            if let Some(dir) = e.direction {
                assert_eq!(
                    dir.format(),
                    PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear }
                );
                let gd = rgba(&dir);
                let mut checked = 0;
                for ((g, w), mag) in gd.iter().zip(&d).zip(&m) {
                    if *mag > 1e-3 {
                        let diff = (g[0] - w).abs();
                        let diff = diff.min((diff - 2.0 * std::f64::consts::PI).abs());
                        assert!(diff < 1e-4, "{op:?} {fmt:?} direction {} vs {w}", g[0]);
                        checked += 1;
                    }
                }
                assert!(checked > 1000);
            }
        }
    }
    // linear light on request
    let raster = image(60, 50, PixelFormat::RGB8, 6);
    let img = load(&raster);
    let mut o = EdgeDetect::default();
    o.base.light = brightkiln::imaging::filter::Light::Linear;
    let e = detect_edges(&raster, &o).unwrap();
    let (m, _) = edge_ref(&img, EdgeOperator::Sobel, true);
    for (g, w) in rgba(&e.magnitude).iter().zip(&m) {
        assert!((g[0] - w.clamp(0.0, 1.0)).abs() <= 0.51 / 255.0 + 1e-6);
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
        let raster = image(600, 520, fmt, 7);
        let base = |t: usize| FilterOptions { threads: t, ..Default::default() };
        same_for_all_threads("median", |t| {
            median(&raster, &Median { radius: 2, base: base(t), ..Default::default() }).unwrap()
        });
        same_for_all_threads("close", |t| {
            morphology(
                &raster,
                &Morphology { op: MorphOp::Close, radius: 3, shape: Shape::Disk, base: base(t), ..Default::default() },
            )
            .unwrap()
        });
        same_for_all_threads("edges", |t| {
            let e =
                detect_edges(&raster, &EdgeDetect { direction: true, base: base(t), ..Default::default() }).unwrap();
            e.direction.unwrap()
        });
        same_for_all_threads("noise", |t| {
            add_noise(&raster, &AddNoise { seed: 9, base: base(t), ..Default::default() }).unwrap()
        });
    }
}

#[test]
fn noise_is_seeded_and_has_the_right_statistics() {
    let mut flat = Raster::new(256, 256, PixelFormat::new(Mode::Grey, Depth::F32)).unwrap();
    flat.fill([0.5, 0.5, 0.5, 1.0]);
    let stats = |r: &Raster| {
        let v: Vec<f64> = rgba(r).iter().map(|p| p[0]).collect();
        let n = v.len() as f64;
        let mean = v.iter().sum::<f64>() / n;
        let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
        (mean, sd, v)
    };
    let g = add_noise(&flat, &AddNoise { kind: NoiseKind::Gaussian { sigma: 0.1 }, seed: 1, ..Default::default() })
        .unwrap();
    let (mean, sd, v) = stats(&g);
    assert!((mean - 0.5).abs() < 0.002 && (sd - 0.1).abs() < 0.002, "{mean} {sd}");
    let tails = v.iter().filter(|x| (*x - 0.5).abs() > 0.2).count() as f64 / v.len() as f64;
    assert!((tails - 0.0455).abs() < 0.004, "two-sigma tails {tails}");
    let u = add_noise(&flat, &AddNoise { kind: NoiseKind::Uniform { amount: 0.2 }, seed: 1, ..Default::default() })
        .unwrap();
    let (mean, sd, v) = stats(&u);
    assert!((mean - 0.5).abs() < 0.002 && (sd - 0.2 / 3f64.sqrt()).abs() < 0.002, "{mean} {sd}");
    assert!(v.iter().all(|x| (0.3..0.7).contains(x)));
    let s =
        add_noise(&flat, &AddNoise { kind: NoiseKind::SaltAndPepper { density: 0.1 }, seed: 1, ..Default::default() })
            .unwrap();
    let (_, _, v) = stats(&s);
    let (salt, pepper) =
        (v.iter().filter(|x| **x == 1.0).count() as f64, v.iter().filter(|x| **x == 0.0).count() as f64);
    let n = v.len() as f64;
    assert!((salt / n - 0.05).abs() < 0.003 && (pepper / n - 0.05).abs() < 0.003, "{salt} {pepper}");
    assert_eq!(salt + pepper + v.iter().filter(|x| **x == 0.5).count() as f64, n);
    // other seeds give other noise
    let g2 = add_noise(&flat, &AddNoise { kind: NoiseKind::Gaussian { sigma: 0.1 }, seed: 2, ..Default::default() })
        .unwrap();
    assert_ne!(g.to_bytes(), g2.to_bytes());
}

#[test]
fn noise_golden_values() {
    // The generator is documented as stable across versions: these values must never change.
    let mut img = Raster::new(4, 2, PixelFormat::RGB8).unwrap();
    img.fill([0.5, 0.25, 0.75, 1.0]);
    let g = add_noise(&img, &AddNoise { kind: NoiseKind::Gaussian { sigma: 0.1 }, seed: 42, ..Default::default() })
        .unwrap();
    let u = add_noise(
        &img,
        &AddNoise { kind: NoiseKind::Uniform { amount: 0.1 }, seed: 42, monochrome: true, ..Default::default() },
    )
    .unwrap();
    assert_eq!(g.to_bytes(), GOLDEN_GAUSSIAN.to_vec());
    assert_eq!(u.to_bytes(), GOLDEN_UNIFORM.to_vec());
}

const GOLDEN_GAUSSIAN: [u8; 24] =
    [109, 44, 223, 91, 67, 220, 146, 80, 229, 116, 48, 207, 129, 84, 188, 137, 109, 234, 123, 53, 173, 124, 74, 149];
const GOLDEN_UNIFORM: [u8; 24] =
    [124, 60, 187, 136, 72, 199, 116, 52, 179, 133, 69, 196, 113, 49, 176, 117, 53, 180, 138, 74, 201, 104, 40, 167];

#[test]
fn noise_options() {
    let mut img = image(40, 30, PixelFormat::RGBA_F32, 8);
    img.set_pixel(0, 0, [0.3, 0.3, 0.3, 0.0]);
    let base = rgba(&img);
    let mono = add_noise(&img, &AddNoise { seed: 3, monochrome: true, ..Default::default() }).unwrap();
    for (p, q) in rgba(&mono).iter().zip(&base) {
        if q[3] == 0.0 {
            assert_eq!(p, q, "transparent pixels are left alone");
            continue;
        }
        assert_eq!(p[3], q[3], "alpha is left alone by default");
        let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        assert!((d[0] - d[1]).abs() < 1e-6 && (d[0] - d[2]).abs() < 1e-6, "monochrome: the same noise on each channel");
    }
    let with_alpha = add_noise(&img, &AddNoise { seed: 3, alpha: true, ..Default::default() }).unwrap();
    assert!(rgba(&with_alpha).iter().zip(&base).any(|(p, q)| q[3] > 0.0 && p[3] != q[3]));
    // integer results clamp; indexed comes back as RGB
    let mut idx = Raster::new(8, 8, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    idx.set_palette(vec![[255, 255, 255, 255]]).unwrap();
    let n = add_noise(&idx, &AddNoise { seed: 1, ..Default::default() }).unwrap();
    assert_eq!(n.format(), PixelFormat::RGB8);
    assert!(n.to_bytes().contains(&255));
}

#[test]
fn cancellation_and_bad_settings() {
    let raster = image(300, 300, PixelFormat::RGBA16, 9);
    let stop = Arc::new(AtomicBool::new(true));
    let base = FilterOptions { cancel: Some(stop), ..Default::default() };
    let kind = |r: Result<Raster, brightkiln::imaging::ImagingError>| r.unwrap_err().kind;
    assert_eq!(kind(median(&raster, &Median { base: base.clone(), ..Default::default() })), ErrorKind::Cancelled);
    assert_eq!(
        kind(morphology(&raster, &Morphology { op: MorphOp::Open, base: base.clone(), ..Default::default() })),
        ErrorKind::Cancelled
    );
    assert_eq!(kind(add_noise(&raster, &AddNoise { base: base.clone(), ..Default::default() })), ErrorKind::Cancelled);
    assert_eq!(
        detect_edges(&raster, &EdgeDetect { base, ..Default::default() }).unwrap_err().kind,
        ErrorKind::Cancelled
    );

    let f = image(10, 10, PixelFormat::RGBA_F32, 10);
    assert!(median(&raster, &Median { radius: MEDIAN_MAX_RADIUS + 1, ..Default::default() }).is_err());
    assert!(median(&f, &Median { radius: MEDIAN_MAX_RADIUS_F32 + 1, ..Default::default() }).is_err());
    assert!(median(&f, &Median { radius: MEDIAN_MAX_RADIUS_F32, ..Default::default() }).is_ok());
    let bad = Shape::Custom { width: 2, height: 2, cells: vec![true; 3] };
    assert!(morphology(&f, &Morphology { shape: bad, ..Default::default() }).is_err());
    let empty = Shape::Custom { width: 2, height: 1, cells: vec![false; 2] };
    assert!(median(&f, &Median { shape: empty, ..Default::default() }).is_err());
    assert!(detect_edges(&f, &EdgeDetect { operator: EdgeOperator::Laplacian, direction: true, ..Default::default() })
        .is_err());
    assert!(add_noise(&f, &AddNoise { kind: NoiseKind::SaltAndPepper { density: 1.5 }, ..Default::default() }).is_err());
    assert!(add_noise(&f, &AddNoise { kind: NoiseKind::Gaussian { sigma: f32::NAN }, ..Default::default() }).is_err());
    // empty images
    let e = Raster::new(0, 3, PixelFormat::RGBA8).unwrap();
    assert_eq!(median(&e, &Median::default()).unwrap().height(), 3);
    assert_eq!(morphology(&e, &Morphology { op: MorphOp::Close, ..Default::default() }).unwrap().height(), 3);
    assert_eq!(detect_edges(&e, &EdgeDetect { direction: true, ..Default::default() }).unwrap().magnitude.height(), 3);
}

#[test]
fn float_nan_orders_last() {
    let mut f = Raster::new(3, 1, PixelFormat::new(Mode::Grey, Depth::F32)).unwrap();
    f.set_pixel(0, 0, [0.2; 4]);
    f.set_pixel(1, 0, [f32::NAN; 4]);
    f.set_pixel(2, 0, [0.7; 4]);
    let d = rgba(&morphology(&f, &Morphology::default()).unwrap());
    assert!(d.iter().all(|p| p[0].is_nan()), "NaN is the largest");
    let v = rgba(&f);
    let e = rgba(&morphology(&f, &Morphology { op: MorphOp::Erode, ..Default::default() }).unwrap());
    assert_eq!([e[0][0], e[1][0], e[2][0]], [v[0][0], v[0][0], v[2][0]]);
    let m = rgba(&median(&f, &Median::default()).unwrap());
    assert_eq!(m[1][0], v[2][0], "median of 0.2, 0.7, NaN");
}

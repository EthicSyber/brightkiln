//! Imaging piece 1b: the thread runner, region reads with edges, Surface conversion, dithering and the quantizer.

use brightkiln::imaging::{
    grey_palette, grow, quantize, uniform_palette, ConvertOptions, Depth, DiffusionKernel, Dither, Edge, ErrorKind,
    Mode, PixelFormat, QuantizeOptions, Raster, Runner, TILE,
};
use brightkiln::{Rect, Surface};
use proptest::prelude::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 24) as u8
        })
        .collect()
}

fn image(w: u32, h: u32, fmt: PixelFormat, seed: u64) -> Raster {
    Raster::from_bytes(w, h, fmt, &noise(w as usize * h as usize * fmt.bytes_per_pixel(), seed)).unwrap()
}

/// An RGBA8 image drawn from a few colours (some translucent, one fully transparent with junk colour).
fn few_colours(w: u32, h: u32, k: usize, seed: u64) -> Raster {
    let pal: Vec<[u8; 4]> = noise(k * 4, seed ^ 7)
        .chunks(4)
        .enumerate()
        .map(|(i, c)| match i % 4 {
            0 => [c[0], c[1], c[2], 0],
            1 => [c[0], c[1], c[2], c[3].max(1)],
            _ => [c[0], c[1], c[2], 255],
        })
        .collect();
    let pick = noise(w as usize * h as usize, seed);
    let px: Vec<u8> = pick.iter().flat_map(|&p| pal[p as usize % k]).collect();
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

// ---- runner ----

fn check_runner_threads(w: u32, h: u32, seed: u64) {
    let fill = |threads| {
        Runner::new(threads)
            .map_tiles(w, h, PixelFormat::RGBA8, |r, px| {
                let n = noise(px.len(), seed ^ ((r.x as u64) << 20) ^ r.y as u64);
                px.copy_from_slice(&n);
                Ok(())
            })
            .unwrap()
    };
    let one = fill(1);
    for t in [2, 3, 7, 0] {
        assert_eq!(fill(t), one, "threads {t}");
    }
    let bands = Runner::new(3).bands(h, 37, |y0, rows| Ok(y0 + rows)).unwrap();
    assert_eq!(bands.len(), h.div_ceil(37) as usize);
    assert_eq!(bands.last().copied(), if h == 0 { None } else { Some(h) });
}

#[test]
fn runner_reports_the_first_failing_item() {
    for t in [1, 2, 4, 8] {
        let e = Runner::new(t)
            .bands(1000, 10, |y0, _| {
                if y0 >= 300 && y0 % 20 == 0 {
                    Err(brightkiln::imaging::ImagingError::new(ErrorKind::Invalid, format!("band {y0}")))
                } else {
                    Ok(y0)
                }
            })
            .unwrap_err();
        assert_eq!(e.message, "band 300", "threads {t}");
    }
    let stop = Arc::new(AtomicBool::new(true));
    let e = Runner::new(3).with_cancel(stop).map_tiles(600, 600, PixelFormat::GREY8, |_, _| Ok(())).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    let img = Runner::new(4).map_tiles(0, 5, PixelFormat::GREY8, |_, _| Ok(())).unwrap();
    assert_eq!((img.width(), img.height(), img.tile_count()), (0, 5, 0));
}

// ---- edges ----

fn reference_coord(edge: Edge, v: i64, n: i64) -> Option<i64> {
    let mut v = v;
    match edge {
        Edge::Clamp => Some(v.max(0).min(n - 1)),
        Edge::Wrap => Some(((v % n) + n) % n),
        Edge::Mirror => {
            if n == 1 {
                return Some(0);
            }
            v = v.rem_euclid(2 * (n - 1) * 1000);
            while v < 0 || v >= n {
                v = if v < 0 { -v } else { 2 * (n - 1) - v };
            }
            Some(v)
        }
        Edge::Reflect => {
            while v < 0 || v >= n {
                v = if v < 0 { -1 - v } else { 2 * n - 1 - v };
            }
            Some(v)
        }
        Edge::Transparent | Edge::Constant(_) => (v >= 0 && v < n).then_some(v),
    }
}

fn check_edges(w: u32, h: u32, r: Rect, seed: u64) {
    let img = image(w, h, PixelFormat::RGBA8, seed);
    let src = img.to_bytes();
    let edges =
        [Edge::Clamp, Edge::Wrap, Edge::Mirror, Edge::Reflect, Edge::Transparent, Edge::Constant([0.2, 0.4, 0.6, 0.8])];
    for edge in edges {
        let stride = r.w as usize * 4 + 3;
        let mut out = vec![0u8; stride * r.h as usize];
        img.read_region(r, edge, PixelFormat::RGBA8, &mut out, stride).unwrap();
        for j in 0..r.h as i64 {
            for i in 0..r.w as i64 {
                let o = j as usize * stride + i as usize * 4;
                let got = &out[o..o + 4];
                let sx = reference_coord(edge, r.x as i64 + i, w as i64);
                let sy = reference_coord(edge, r.y as i64 + j, h as i64);
                let want: [u8; 4] = match (sx, sy, edge) {
                    (Some(x), Some(y), _) => {
                        let s = (y as usize * w as usize + x as usize) * 4;
                        [src[s], src[s + 1], src[s + 2], src[s + 3]]
                    }
                    (_, _, Edge::Constant(_)) => [51, 102, 153, 204],
                    _ => [0; 4],
                };
                assert_eq!(got, want, "{edge:?} at {i},{j}");
            }
        }
    }
}

#[test]
fn edge_cases_of_region_reads() {
    let img = Raster::from_bytes(4, 1, PixelFormat::GREY8, &[10, 20, 30, 40]).unwrap();
    let mut out = [0u8; 8];
    let r = rect(-2, 0, 8, 1);
    let read = |e: Edge, out: &mut [u8; 8]| img.read_region(r, e, PixelFormat::GREY8, out, 8).map(|_| *out);
    assert_eq!(read(Edge::Clamp, &mut out).unwrap(), [10, 10, 10, 20, 30, 40, 40, 40]);
    assert_eq!(read(Edge::Wrap, &mut out).unwrap(), [30, 40, 10, 20, 30, 40, 10, 20]);
    assert_eq!(read(Edge::Mirror, &mut out).unwrap(), [30, 20, 10, 20, 30, 40, 30, 20]);
    assert_eq!(read(Edge::Reflect, &mut out).unwrap(), [20, 10, 10, 20, 30, 40, 40, 30]);
    assert_eq!(read(Edge::Transparent, &mut out).unwrap(), [0, 0, 10, 20, 30, 40, 0, 0]);
    // wholly outside, far away
    let mut far = [0u8; 3];
    img.read_region(rect(1_000_001, -999_999, 3, 1), Edge::Wrap, PixelFormat::GREY8, &mut far, 3).unwrap();
    assert_eq!(far, [20, 30, 40]);
    // an empty image has nothing to repeat, but an edge colour still works
    let empty = Raster::new(0, 0, PixelFormat::GREY8).unwrap();
    let e = empty.read_region(rect(0, 0, 2, 1), Edge::Clamp, PixelFormat::GREY8, &mut out, 8).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    empty.read_region(rect(0, 0, 2, 1), Edge::Constant([1.0; 4]), PixelFormat::GREY8, &mut out, 8).unwrap();
    assert_eq!(out[..2], [255, 255]);
    // indices take no edge colour; diffusion needs an inside region
    let mut ix = Raster::new(2, 2, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    ix.set_palette(vec![[1, 2, 3, 255]]).unwrap();
    let idx = PixelFormat::new(Mode::Indexed, Depth::U8);
    assert!(ix.read_region(rect(-1, 0, 2, 1), Edge::Transparent, idx, &mut out, 8).is_err());
    ix.read_region(rect(-1, 0, 2, 1), Edge::Clamp, idx, &mut out, 8).unwrap();
    let o = ConvertOptions {
        dither: Dither::Diffusion { kernel: DiffusionKernel::FloydSteinberg, serpentine: false },
        ..ConvertOptions::default()
    };
    let g16 = Raster::new(4, 1, PixelFormat::GREY16).unwrap();
    assert!(g16.read_region_with(r, Edge::Clamp, PixelFormat::GREY8, &mut out, 8, &o).is_err());
    g16.read_region_with(rect(0, 0, 4, 1), Edge::Clamp, PixelFormat::GREY8, &mut out, 8, &o).unwrap();
    assert!(img.read_region(rect(0, 0, -1, 1), Edge::Clamp, PixelFormat::GREY8, &mut out, 8).is_err());
    assert_eq!(grow(rect(5, 5, 2, 2), 3), rect(2, 2, 8, 8));
    assert_eq!(grow(rect(i32::MIN, 0, i32::MAX, 1), u32::MAX), rect(i32::MIN, -i32::MAX, i32::MAX, i32::MAX));
}

// ---- surfaces ----

fn check_surface_roundtrip(w: u32, h: u32, seed: u64) {
    let s = Surface::from_rgba(w, h, noise(w as usize * h as usize * 4, seed)).unwrap();
    let r = Raster::from_surface(&s).unwrap();
    assert_eq!(r.format(), PixelFormat::RGBA8);
    assert_eq!(r.to_surface(&ConvertOptions::default()).unwrap().as_bytes(), s.as_bytes());
    // a 16-bit linear raster comes back to the same sRGB codes
    let lin =
        r.convert(PixelFormat::RGBA16.with_space(brightkiln::imaging::ColorSpace::Linear), &ConvertOptions::default());
    assert_eq!(lin.unwrap().to_surface(&ConvertOptions::default()).unwrap().as_bytes(), s.as_bytes());
}

// ---- dithering ----

fn ordered(size: u32) -> ConvertOptions {
    ConvertOptions { dither: Dither::Ordered { size, amount: None }, ..ConvertOptions::default() }
}

fn diffusion(kernel: DiffusionKernel, serpentine: bool) -> ConvertOptions {
    ConvertOptions { dither: Dither::Diffusion { kernel, serpentine }, ..ConvertOptions::default() }
}

fn check_dither_threads(w: u32, h: u32, seed: u64) {
    let img = image(w, h, PixelFormat::RGBA16, seed);
    let pal = uniform_palette(4, 4, 4).unwrap();
    for base in [ordered(8), diffusion(DiffusionKernel::Sierra, true)] {
        for target in [PixelFormat::RGBA8, PixelFormat::new(Mode::Indexed, Depth::U8)] {
            let o = |t| ConvertOptions { threads: t, palette: Some(pal.clone()), ..base.clone() };
            let one = img.convert(target, &o(1)).unwrap();
            for t in [2, 3, 7] {
                assert_eq!(img.convert(target, &o(t)).unwrap(), one);
            }
        }
    }
    // ordered dithering is placed by image coordinates: a rectangle read matches the same part of a whole convert
    let whole = img.convert(PixelFormat::RGBA8, &ordered(16)).unwrap();
    let (rw, rh) = (w.min(5), h.min(3));
    let r = rect((w - rw) as i32, (h - rh) as i32, rw as i32, rh as i32);
    let (mut a, mut b) = (vec![0u8; (rw * rh * 4) as usize], vec![0u8; (rw * rh * 4) as usize]);
    img.read_rect_with(r, PixelFormat::RGBA8, &mut a, rw as usize * 4, &ordered(16)).unwrap();
    whole.read_rect(r, PixelFormat::RGBA8, &mut b, rw as usize * 4).unwrap();
    assert_eq!(a, b);
}

/// Floyd-Steinberg from 16-bit to 8-bit grey, written out plainly.
fn reference_fs(src: &[u16], w: usize) -> Vec<u8> {
    let h = src.len() / w;
    let mut err = vec![0.0f32; (w + 4) * (h + 2)];
    let mut out = vec![0u8; w * h];
    let at = |x: usize, y: usize| y * (w + 4) + x + 2;
    for y in 0..h {
        for x in 0..w {
            let v = (src[y * w + x] as f32 / 65535.0 + err[at(x, y)]).clamp(0.0, 1.0);
            let q = (v * 255.0).round();
            out[y * w + x] = q as u8;
            let e = v - q / 255.0;
            err[at(x + 1, y)] += e * (7.0 / 16.0);
            err[at(x, y + 1) - 1] += e * (3.0 / 16.0);
            err[at(x, y + 1)] += e * (5.0 / 16.0);
            err[at(x + 1, y + 1)] += e * (1.0 / 16.0);
        }
    }
    out
}

fn check_diffusion_reference(w: u32, h: u32, seed: u64) {
    let img = image(w, h, PixelFormat::GREY16, seed);
    let raw: Vec<u16> = img.to_bytes().chunks(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).collect();
    let want = reference_fs(&raw, w as usize);
    let o = diffusion(DiffusionKernel::FloydSteinberg, false);
    assert_eq!(img.convert(PixelFormat::GREY8, &o).unwrap().to_bytes(), want);
    let mut out = vec![0u8; (w * h) as usize];
    img.read_rect_with(img.bounds(), PixelFormat::GREY8, &mut out, w as usize, &o).unwrap();
    assert_eq!(out, want);
    let mut back = Raster::new(w, h, PixelFormat::GREY8).unwrap();
    back.write_rect_with(back.bounds(), PixelFormat::GREY16, &img.to_bytes(), w as usize * 2, &o).unwrap();
    assert_eq!(back.to_bytes(), want);
}

#[test]
fn dithering_keeps_averages_and_alpha() {
    let kernels = [
        DiffusionKernel::FloydSteinberg,
        DiffusionKernel::JarvisJudiceNinke,
        DiffusionKernel::Stucki,
        DiffusionKernel::Burkes,
        DiffusionKernel::Sierra,
        DiffusionKernel::SierraLite,
    ];
    for level in [0.1f32, 0.37, 0.5, 0.8123] {
        let v = level / 255.0 + 100.0 / 255.0;
        let mut img = Raster::new(64, 64, PixelFormat::RGBA16).unwrap();
        img.fill([v, v, v, 1.0]);
        let mut opts: Vec<ConvertOptions> = vec![ordered(8), ordered(16)];
        opts.extend(kernels.iter().flat_map(|&k| [diffusion(k, false), diffusion(k, true)]));
        for o in opts {
            let px = img.convert(PixelFormat::RGBA8, &o).unwrap().to_bytes();
            let mean = px.chunks(4).map(|p| p[0] as f64).sum::<f64>() / 4096.0;
            assert!((mean - v as f64 * 255.0).abs() < 0.02, "{o:?}: {mean} vs {}", v * 255.0);
            assert!(px.chunks(4).all(|p| p[3] == 255), "opaque stays opaque: {o:?}");
        }
    }
    // no dithering when precision does not shrink
    let img = image(20, 20, PixelFormat::RGBA8, 3);
    for o in [ordered(4), diffusion(DiffusionKernel::Atkinson, true)] {
        assert_eq!(
            img.convert(PixelFormat::RGBA16, &o).unwrap(),
            img.convert(PixelFormat::RGBA16, &ConvertOptions::default()).unwrap()
        );
    }
    let bad = ConvertOptions { dither: Dither::Ordered { size: 3, amount: None }, ..ConvertOptions::default() };
    assert!(image(2, 2, PixelFormat::RGBA16, 1).convert(PixelFormat::RGBA8, &bad).is_err());
    let bad =
        ConvertOptions { dither: Dither::Ordered { size: 4, amount: Some(f32::NAN) }, ..ConvertOptions::default() };
    assert!(image(2, 2, PixelFormat::RGBA16, 1).convert(PixelFormat::RGBA8, &bad).is_err());
    // two-colour palette: a 25% grey gets about a quarter white pixels with ordered dithering at amount 1
    let mut grey = Raster::new(32, 32, PixelFormat::RGB8).unwrap();
    grey.fill([0.25, 0.25, 0.25, 1.0]);
    let o = ConvertOptions {
        palette: Some(grey_palette(2).unwrap()),
        dither: Dither::Ordered { size: 4, amount: Some(1.0) },
        ..ConvertOptions::default()
    };
    let ix = grey.convert(PixelFormat::new(Mode::Indexed, Depth::U8), &o).unwrap().to_bytes();
    let white = ix.iter().filter(|&&i| i == 1).count();
    assert!((240..=272).contains(&white), "{white}");
}

// ---- palettes ----

#[test]
fn nearest_palette_mapping_uses_premultiplied_alpha() {
    let pal = vec![[255, 0, 0, 255], [0, 0, 0, 0], [255, 0, 0, 128]];
    let px = [255, 0, 0, 0, 255, 0, 0, 255, 250, 10, 0, 120, 0, 255, 0, 2];
    let img = Raster::from_bytes(4, 1, PixelFormat::RGBA8, &px).unwrap();
    let o = ConvertOptions { palette: Some(pal), ..ConvertOptions::default() };
    let ix = img.convert(PixelFormat::new(Mode::Indexed, Depth::U8), &o).unwrap();
    assert_eq!(ix.to_bytes(), vec![1, 0, 2, 1]);
}

fn check_exact_palette(w: u32, h: u32, k: usize, seed: u64) {
    let img = few_colours(w, h, k, seed);
    let opts = QuantizeOptions { colors: 255, ..QuantizeOptions::default() };
    let pal = quantize(&img, &opts).unwrap();
    // every colour kept; transparent pixels share [0, 0, 0, 0], first
    let px = img.to_bytes();
    let norm = |c: &[u8]| if c[3] == 0 { [0; 4] } else { [c[0], c[1], c[2], c[3]] };
    let mut firsts: Vec<[u8; 4]> = Vec::new();
    for c in px.chunks(4) {
        if !firsts.contains(&norm(c)) {
            firsts.push(norm(c));
        }
    }
    let mut want: Vec<[u8; 4]> = firsts.iter().copied().filter(|c| *c == [0; 4]).collect();
    want.extend(firsts.iter().filter(|c| c[3] > 0 && c[3] < 255));
    want.extend(firsts.iter().filter(|c| c[3] == 255));
    assert_eq!(pal, want);
    let ix = img.to_indexed(&opts).unwrap();
    assert_eq!(ix.palette(), &pal[..]);
    let back = ix.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap().to_bytes();
    let normed: Vec<u8> = px.chunks(4).flat_map(norm).collect();
    assert_eq!(back, normed);
    // adding rows of colours already present keeps every index
    let mut more = px.clone();
    more.extend_from_slice(&px[..(w as usize * 4)]);
    let bigger = Raster::from_bytes(w, h + 1, PixelFormat::RGBA8, &more).unwrap();
    assert_eq!(quantize(&bigger, &opts).unwrap(), pal);
}

fn check_quantized_palette(w: u32, h: u32, colors: u16, seed: u64) {
    let img = image(w, h, PixelFormat::RGBA8, seed);
    let reserve = vec![[1, 2, 3, 255], [9, 9, 9, 9]];
    let opts = |t| QuantizeOptions { colors, reserve: reserve.clone(), threads: t, ..QuantizeOptions::default() };
    let pal = quantize(&img, &opts(1)).unwrap();
    assert!(pal.len() <= colors as usize && pal.len() >= 2);
    assert_eq!(pal[..2], reserve[..]);
    for t in [2, 5] {
        assert_eq!(quantize(&img, &opts(t)).unwrap(), pal);
    }
    let rest = &pal[2..];
    for (i, c) in rest.iter().enumerate() {
        assert!(!rest[..i].contains(c) && !reserve.contains(c), "duplicate entry {c:?}");
    }
    let first_opaque = rest.iter().position(|c| c[3] == 255).unwrap_or(rest.len());
    assert!(rest[first_opaque..].iter().all(|c| c[3] == 255), "non-opaque entries come first: {rest:?}");
    let clear = rest.iter().filter(|c| c[3] == 0).count();
    assert!(clear <= 1 && (clear == 0 || rest[0] == [0; 4]));
    let ix = img.to_indexed(&opts(3)).unwrap();
    assert!(ix.to_bytes().iter().all(|&i| (i as usize) < pal.len()));
}

#[test]
fn quantizer_options_and_fixed_palettes() {
    let img = image(30, 30, PixelFormat::RGB8, 5);
    for colors in [0, 257] {
        let o = QuantizeOptions { colors, ..QuantizeOptions::default() };
        assert!(quantize(&img, &o).is_err());
    }
    let o = QuantizeOptions { colors: 1, reserve: vec![[0; 4], [1; 4]], ..QuantizeOptions::default() };
    assert!(quantize(&img, &o).is_err());
    let o = QuantizeOptions { colors: 1, ..QuantizeOptions::default() };
    assert_eq!(quantize(&img, &o).unwrap().len(), 1);
    // refinement never makes the result worse than the median cut alone on this image
    let err = |refine| {
        let o = QuantizeOptions { colors: 16, refine, ..QuantizeOptions::default() };
        let back = img.to_indexed(&o).unwrap().convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap();
        img.to_bytes().iter().zip(back.to_bytes()).map(|(&a, b)| (a as i64 - b as i64).pow(2)).sum::<i64>()
    };
    assert!(err(3) <= err(0));
    // 16-bit and float images are read at 8 bits
    let deep = image(40, 40, PixelFormat::RGBA16, 9);
    assert!(quantize(&deep, &QuantizeOptions::default()).unwrap().len() <= 256);
    assert_eq!(uniform_palette(2, 1, 3).unwrap()[..3], [[0, 0, 0, 255], [0, 0, 128, 255], [0, 0, 255, 255]]);
    assert!(uniform_palette(0, 1, 1).is_err());
    assert_eq!(grey_palette(1).unwrap(), vec![[0, 0, 0, 255]]);
    assert_eq!(grey_palette(256).unwrap()[200], [200, 200, 200, 255]);
    assert!(grey_palette(0).is_err() && grey_palette(257).is_err());
    // many colours go through the merged path
    let big = image(300, 300, PixelFormat::RGB8, 11);
    let pal = quantize(&big, &QuantizeOptions::default()).unwrap();
    assert_eq!(pal.len(), 256);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn runner_results_ignore_thread_count(w in 0u32..700, h in 0u32..600, seed in any::<u64>()) {
        check_runner_threads(w, h, seed);
    }

    #[test]
    fn region_reads_match_a_reference(
        w in 1u32..9, h in 1u32..7, x in -40i32..40, y in -30i32..30, rw in 0i32..30, rh in 0i32..12, seed in any::<u64>()
    ) {
        check_edges(w, h, rect(x, y, rw, rh), seed);
    }

    #[test]
    fn surfaces_round_trip(w in 0u32..300, h in 0u32..5, seed in any::<u64>()) {
        check_surface_roundtrip(w, h, seed);
    }

    #[test]
    fn dithering_ignores_thread_count(w in 1u32..(TILE + 40), h in 1u32..40, seed in any::<u64>()) {
        check_dither_threads(w, h, seed);
    }

    #[test]
    fn diffusion_matches_a_reference(w in 1u32..300, h in 1u32..20, seed in any::<u64>()) {
        check_diffusion_reference(w, h, seed);
    }

    #[test]
    fn exact_palettes_keep_every_colour(w in 1u32..60, h in 1u32..40, k in 1usize..60, seed in any::<u64>()) {
        check_exact_palette(w, h, k, seed);
    }

    #[test]
    fn quantized_palettes_follow_the_rules(w in 20u32..80, h in 10u32..60, colors in 3u16..64, seed in any::<u64>()) {
        check_quantized_palette(w, h, colors, seed);
    }
}

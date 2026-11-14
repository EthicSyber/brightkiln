//! A rough timing of piece 3a's filters on a 6 MP RGBA8 photo-like image, the median radius 1 also at 16 bits and as
//! floats (run with `cargo test --release --test imaging_filter_bench -- --ignored --nocapture`).

use brightkiln::imaging::filter::{
    gaussian_blur, median, morphology, unsharp_mask, BlurMethod, FilterOptions, GaussianBlur, Median, Morphology,
    UnsharpMask, GAUSSIAN_EXACT_MAX_SIGMA,
};
use brightkiln::imaging::{ConvertOptions, Depth, PixelFormat, Raster};
use std::time::Instant;

fn photo(w: u32, h: u32) -> Raster {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let n = (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 28;
            px.extend_from_slice(&[(x / 12) as u8, (y / 8) as u8, ((x + y) / 24) as u8 ^ n as u8, 255]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

#[test]
#[ignore]
fn bench_imaging_filter() {
    let img = photo(3000, 2000);
    let deeper =
        |d: Depth| img.convert(PixelFormat { depth: d, ..PixelFormat::RGBA8 }, &ConvertOptions::default()).unwrap();
    let depths = [(8, img.clone()), (16, deeper(Depth::U16)), (32, deeper(Depth::F32))];
    let time = |name: &str, f: &dyn Fn()| {
        let t = Instant::now();
        f();
        println!("{name:<48} {:>8.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    };
    let below = GAUSSIAN_EXACT_MAX_SIGMA;
    for threads in [1, 0] {
        let base = FilterOptions { threads, ..Default::default() };
        let bare = GaussianBlur { base: base.clone(), ..GaussianBlur::new(0.0) };
        time(&format!("gaussian sigma 0 (read + write only), threads {threads}"), &|| {
            gaussian_blur(&img, &bare).unwrap();
        });
        for (sigma, method) in [
            (1.0, BlurMethod::Auto),
            (4.0, BlurMethod::Auto),
            (below, BlurMethod::Auto),
            (below, BlurMethod::Boxes),
            (below * 1.25, BlurMethod::Auto),
            (below * 1.25, BlurMethod::Exact),
            (30.0, BlurMethod::Auto),
        ] {
            let o = GaussianBlur { method, base: base.clone(), ..GaussianBlur::new(sigma) };
            time(&format!("gaussian sigma {sigma} {method:?}, threads {threads}"), &|| {
                gaussian_blur(&img, &o).unwrap();
            });
        }
        let u = UnsharpMask { amount: 1.0, sigma: 2.0, threshold: 0.01, base: base.clone() };
        time(&format!("unsharp sigma 2, threads {threads}"), &|| {
            unsharp_mask(&img, &u).unwrap();
        });
        for (bits, src) in &depths {
            let m = Median { radius: 1, base: base.clone(), ..Default::default() };
            time(&format!("median radius 1, {bits}-bit, threads {threads}"), &|| {
                median(src, &m).unwrap();
            });
        }
        let m = Median { radius: 3, base: base.clone(), ..Default::default() };
        time(&format!("median radius 3, threads {threads}"), &|| {
            median(&img, &m).unwrap();
        });
        let d = Morphology { radius: 5, base: base.clone(), ..Default::default() };
        time(&format!("dilate square radius 5, threads {threads}"), &|| {
            morphology(&img, &d).unwrap();
        });
    }
}

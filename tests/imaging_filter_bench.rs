//! A rough timing of piece 3a's filters on a 6 MP RGBA8 photo-like image (run with
//! `cargo test --release --test imaging_filter_bench -- --ignored --nocapture`).

use brightkiln::imaging::filter::{
    gaussian_blur, median, morphology, unsharp_mask, BlurMethod, FilterOptions, GaussianBlur, Median, Morphology,
    UnsharpMask, GAUSSIAN_EXACT_MAX_SIGMA,
};
use brightkiln::imaging::{PixelFormat, Raster};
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
    let time = |name: &str, f: &dyn Fn()| {
        let t = Instant::now();
        f();
        println!("{name:<48} {:>8.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    };
    let below = GAUSSIAN_EXACT_MAX_SIGMA;
    for threads in [1, 0] {
        let base = FilterOptions { threads, ..Default::default() };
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
        for radius in [1, 3] {
            let m = Median { radius, base: base.clone(), ..Default::default() };
            time(&format!("median radius {radius}, threads {threads}"), &|| {
                median(&img, &m).unwrap();
            });
        }
        let d = Morphology { radius: 5, base: base.clone(), ..Default::default() };
        time(&format!("dilate square radius 5, threads {threads}"), &|| {
            morphology(&img, &d).unwrap();
        });
    }
}

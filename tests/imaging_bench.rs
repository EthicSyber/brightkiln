//! A rough timing of piece 1b's operations (run with `cargo test --release --test imaging_bench -- --ignored
//! --nocapture`).

use brightkiln::imaging::{ConvertOptions, DiffusionKernel, Dither, Edge, PixelFormat, QuantizeOptions, Raster};
use brightkiln::Rect;
use std::time::Instant;

fn photo(w: u32, h: u32) -> Raster {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let n = (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 28;
            px.extend_from_slice(&[(x / 16) as u8, (y / 16) as u8, ((x + y) / 32) as u8 ^ n as u8, 255]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

#[test]
#[ignore]
fn bench_imaging_1b() {
    let img = photo(4096, 4096);
    let time = |name: &str, f: &dyn Fn()| {
        let t = Instant::now();
        f();
        println!("{name:<44} {:>8.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    };
    for threads in [1, 0] {
        let o = ConvertOptions { threads, ..ConvertOptions::default() };
        time(&format!("convert RGBA8 -> RGBA_F32, threads {threads}"), &|| {
            img.convert(PixelFormat::RGBA_F32, &o).unwrap();
        });
        let f = img.convert(PixelFormat::RGBA_F32, &o).unwrap();
        let od = ConvertOptions { threads, dither: Dither::Ordered { size: 8, amount: None }, ..o.clone() };
        time(&format!("convert F32 -> RGBA8 ordered, threads {threads}"), &|| {
            f.convert(PixelFormat::RGBA8, &od).unwrap();
        });
        let q = QuantizeOptions { threads, ..QuantizeOptions::default() };
        time(&format!("to_indexed 256, threads {threads}"), &|| {
            img.to_indexed(&q).unwrap();
        });
    }
    let f = img.convert(PixelFormat::RGBA_F32, &ConvertOptions::default()).unwrap();
    let d = ConvertOptions {
        dither: Dither::Diffusion { kernel: DiffusionKernel::FloydSteinberg, serpentine: true },
        ..ConvertOptions::default()
    };
    time("convert F32 -> RGBA8 diffusion", &|| {
        f.convert(PixelFormat::RGBA8, &d).unwrap();
    });
    time("read_region 1100x1100 F32 mirror at a corner", &|| {
        let mut out = vec![0u8; 1100 * 1100 * 16];
        let r = Rect { x: -50, y: -50, w: 1100, h: 1100 };
        img.read_region(r, Edge::Mirror, PixelFormat::RGBA_F32, &mut out, 1100 * 16).unwrap();
    });
}

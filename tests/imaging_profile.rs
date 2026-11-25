//! Workloads for profiling on the Mac (macOS's `sample`), one ignored test each, every one looping for
//! `BK_PROFILE_SECS` seconds (10 by default) after an untimed setup. They use the benches' own pictures (6 MP), so
//! the profiles explain the bench rows. Run one with
//!
//! `cargo test --release --no-default-features --test imaging_profile -- --ignored --exact <name>`
//!
//! (`dev/checks.md` has the `sample` loop).

#[path = "support/webp_fix.rs"]
mod webp_fix;
#[path = "support/webp_vp8_fix.rs"]
mod webp_vp8_fix;

use brightkiln::imaging::{
    gif, png, webp, AnimFrame, AnimatedRaster, ConvertOptions, Delay, ImageMeta, PixelFormat, Raster,
};
use brightkiln::imaging::{quantize, Depth, Mode, QuantizeOptions};
use std::time::Instant;

const W: u32 = 3000;
const H: u32 = 2000;

/// Calls `f` for about `BK_PROFILE_SECS` seconds (10 by default); prints how many calls and the mean time.
fn spin(name: &str, f: impl Fn()) {
    let secs: f64 = std::env::var("BK_PROFILE_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(10.0);
    let t = Instant::now();
    let mut n = 0u32;
    while n == 0 || t.elapsed().as_secs_f64() < secs {
        f();
        n += 1;
    }
    println!("{name}: {n} runs, {:.1} ms each", t.elapsed().as_secs_f64() * 1000.0 / n as f64);
}

/// The lossy bench's photo: gradients, waves, hard edges and noise.
fn lossy_photo() -> Raster {
    let mut seed = 7u64;
    let mut b = Vec::with_capacity((W * H * 3) as usize);
    for y in 0..H {
        for x in 0..W {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let n = ((seed >> 33) % 13) as i32 - 6;
            let edge = if (x / 211 + y / 137).is_multiple_of(4) { 50 } else { 0 };
            let wave = (40.0 * ((x as f32 / 37.0).sin() * (y as f32 / 53.0).cos())) as i32;
            for c in [x * 255 / W, y * 255 / H, (x + y) * 127 / (W + H) + 64] {
                b.push((c as i32 + n + edge + wave).clamp(0, 255) as u8);
            }
        }
    }
    Raster::from_bytes(W, H, PixelFormat::RGB8, &b).unwrap()
}

/// The codec bench's photo: smooth gradients with a little noise.
fn codec_photo() -> Raster {
    let mut s = 7u64;
    let mut b = Vec::with_capacity((W * H * 3) as usize);
    for y in 0..H {
        for x in 0..W {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let n = ((s >> 33) as u32 % 9) as i32 - 4;
            for c in [x * 255 / W, y * 255 / H, (x + y) * 127 / (W + H) + 64] {
                b.push((c as i32 + n).clamp(0, 255) as u8);
            }
        }
    }
    Raster::from_bytes(W, H, PixelFormat::RGB8, &b).unwrap()
}

/// The codec bench's 8-frame animation: the picture, then 7 tiles of 1000 x 1000 cut from it, moving.
fn animation(r: &Raster) -> AnimatedRaster {
    let mut a = AnimatedRaster::new(W, H);
    a.frames.push(AnimFrame::new(r.clone(), Delay::from_ms(100)));
    for k in 0..7u32 {
        let (sx, sy) = (k * 250, (k * 140) % 1000);
        let mut buf = vec![0u8; 1000 * 1000 * 3];
        let rect = brightkiln::Rect { x: sx as i32, y: sy as i32, w: 1000, h: 1000 };
        r.read_rect(rect, r.format(), &mut buf, 3000).unwrap();
        let t = Raster::from_bytes(1000, 1000, r.format(), &buf).unwrap();
        a.frames.push(AnimFrame { x: 2000 - k * 280, y: k * 150, ..AnimFrame::new(t, Delay::from_ms(100)) });
    }
    a
}

fn lossy(quality: f32, effort: u8) -> webp::EncodeOptions {
    webp::EncodeOptions {
        lossy: Some(webp::LossyOptions { quality, effort, ..Default::default() }),
        threads: 1,
        ..Default::default()
    }
}

#[test]
#[ignore]
fn lossy_decode() {
    // the codec bench's lossy row: the VP8 test writer's file (fine quantizers, many tokens)
    let r = codec_photo();
    let b = r.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes();
    let px = b.as_chunks::<4>().0.iter().map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
    let img = webp_fix::Img { w: W, h: H, px };
    let eo = webp_vp8_fix::EncOpts { q: 4, segments: true, ..Default::default() };
    let (payload, _, _) = webp_vp8_fix::write(&webp_vp8_fix::encode(&img, &eo));
    let f = webp_vp8_fix::lossy(&payload);
    spin("lossy decode (test writer)", || {
        webp::decode(&f, &Default::default()).unwrap();
    });
}

#[test]
#[ignore]
fn lossy_decode_ours() {
    // our encoder's file at quality 75, effort 4
    let f = webp::encode(&lossy_photo(), &ImageMeta::default(), &lossy(75.0, 4)).unwrap();
    spin("lossy decode (ours, q75)", || {
        webp::decode(&f, &Default::default()).unwrap();
    });
}

#[test]
#[ignore]
fn lossy_decode_ours_1t() {
    // the same file on one thread (no pipeline: the kernels alone)
    let f = webp::encode(&lossy_photo(), &ImageMeta::default(), &lossy(75.0, 4)).unwrap();
    let o = webp::DecodeOptions { threads: 1, ..Default::default() };
    spin("lossy decode (ours, q75), one thread", || {
        webp::decode(&f, &o).unwrap();
    });
}

#[test]
#[ignore]
fn lossy_decode_alpha() {
    // our encoder's file of the alpha picture (quality 75, effort 4): the ALPH plane decodes beside the frame
    let f = webp::encode(&photo_alpha(&lossy_photo()), &ImageMeta::default(), &lossy(75.0, 4)).unwrap();
    spin("lossy decode with alpha (ours, q75)", || {
        webp::decode(&f, &Default::default()).unwrap();
    });
}

#[test]
#[ignore]
fn gif_quantize() {
    let r = codec_photo();
    let o = QuantizeOptions { threads: 1, ..Default::default() };
    spin("quantize", || {
        quantize(&r, &o).unwrap();
    });
}

#[test]
#[ignore]
fn to_indexed_mapping() {
    // the mapping alone: nearest colour of every pixel, with the palette chosen once
    let r = codec_photo();
    let pal = quantize(&r, &QuantizeOptions::default()).unwrap();
    let co = ConvertOptions { palette: Some(pal), threads: 1, ..Default::default() };
    let fmt = PixelFormat::new(Mode::Indexed, Depth::U8);
    spin("convert to indexed", || {
        r.convert(fmt, &co).unwrap();
    });
}

#[test]
#[ignore]
fn gif_animation() {
    let a = animation(&codec_photo());
    let o = gif::EncodeOptions { quantize: QuantizeOptions { threads: 1, ..Default::default() }, ..Default::default() };
    spin("GIF 8-frame photo animation", || {
        gif::encode_animated(&a, &o).unwrap();
    });
}

#[test]
#[ignore]
fn lossy_encode_q75e4() {
    let r = lossy_photo();
    spin("lossy encode q75 e4", || {
        webp::encode(&r, &ImageMeta::default(), &lossy(75.0, 4)).unwrap();
    });
}

#[test]
#[ignore]
fn lossy_encode_q90e4() {
    let r = lossy_photo();
    spin("lossy encode q90 e4", || {
        webp::encode(&r, &ImageMeta::default(), &lossy(90.0, 4)).unwrap();
    });
}

#[test]
#[ignore]
fn lossy_encode_q75e4_all() {
    let r = lossy_photo();
    let o = webp::EncodeOptions { threads: 0, ..lossy(75.0, 4) };
    spin("lossy encode q75 e4, all threads", || {
        webp::encode(&r, &ImageMeta::default(), &o).unwrap();
    });
}

/// The lossy bench's alpha picture: the photo inside a soft-edged disc, clear outside.
fn photo_alpha(img: &Raster) -> Raster {
    let src = img.to_bytes();
    let mut b = Vec::with_capacity((W * H * 4) as usize);
    let (cx, cy, r) = (W as i64 / 2, H as i64 / 2, H as i64 * 9 / 20);
    for y in 0..H as i64 {
        for x in 0..W as i64 {
            let i = ((y * W as i64 + x) * 3) as usize;
            let d = ((x - cx).pow(2) + (y - cy).pow(2)) as f64;
            let a = ((r as f64 - d.sqrt()) * 4.0).clamp(0.0, 255.0) as u8;
            b.extend_from_slice(&[src[i], src[i + 1], src[i + 2], a]);
        }
    }
    Raster::from_bytes(W, H, PixelFormat::RGBA8, &b).unwrap()
}

#[test]
#[ignore]
fn lossy_encode_alpha_q75e4_all() {
    let r = photo_alpha(&lossy_photo());
    let o = webp::EncodeOptions { threads: 0, ..lossy(75.0, 4) };
    spin("lossy encode with alpha q75 e4, all threads", || {
        webp::encode(&r, &ImageMeta::default(), &o).unwrap();
    });
}

#[test]
#[ignore]
fn lossy_encode_q75e6() {
    let r = lossy_photo();
    spin("lossy encode q75 e6", || {
        webp::encode(&r, &ImageMeta::default(), &lossy(75.0, 6)).unwrap();
    });
}

#[test]
#[ignore]
fn apng_layout_photo() {
    // the codec bench's photo animation written as APNG with the default (optimized) frame layout
    let a = animation(&codec_photo());
    spin("APNG photo animation, optimized", || {
        png::encode_animated(&a, &png::EncodeOptions::default()).unwrap();
    });
}

#[test]
#[ignore]
fn webp_lossy_layout_photo() {
    // the same as lossy WebP (quality 75), optimized
    let a = animation(&codec_photo());
    let o = webp::EncodeOptions { lossy: Some(webp::LossyOptions::default()), ..Default::default() };
    spin("lossy WebP photo animation, optimized", || {
        webp::encode_animated(&a, &o).unwrap();
    });
}

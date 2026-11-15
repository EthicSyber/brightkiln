//! The histogram's direct code counting (8 and 16 bits, indexed) against the earlier float definition: each code
//! turned into a float (`code / max`) and binned at `round(clamp(v) · max)`.

use brightkiln::imaging::adjust::{histogram, HistogramOptions};
use brightkiln::imaging::{Depth, Mode, PixelFormat, Raster};

fn random(w: u32, h: u32, fmt: PixelFormat, seed: u64) -> Raster {
    let mut s = seed;
    let n = w as usize * h as usize * fmt.bytes_per_pixel();
    let mut bytes = Vec::with_capacity(n);
    for i in 0..n {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        // some zero bytes, so that some alphas are 0
        bytes.push(if i.is_multiple_of(5) && (s >> 60) == 0 { 0 } else { (s >> 33) as u8 });
    }
    Raster::from_bytes(w, h, fmt, &bytes).unwrap()
}

/// The float definition of the channel counts and pixel count.
fn by_floats(img: &Raster, skip: bool) -> (Vec<Vec<u64>>, u64) {
    let f = img.format();
    let indexed = f.mode == Mode::Indexed;
    let (nc, max, bpp) = match (indexed, f.depth) {
        (true, _) => (4, 255.0f32, 1),
        (_, Depth::U8) => (f.mode.channels(), 255.0, f.mode.channels()),
        _ => (f.mode.channels(), 65535.0, 2 * f.mode.channels()),
    };
    let alpha_at = if indexed { Some(3) } else { f.mode.has_alpha().then_some(nc - 1) };
    let mut bins = vec![vec![0u64; max as usize + 1]; nc];
    let mut pixels = 0;
    let bytes = img.to_bytes();
    for p in bytes.chunks(bpp) {
        let vals: Vec<f32> = if indexed {
            let c = img.palette().get(p[0] as usize).copied().unwrap_or([0; 4]);
            c.iter().map(|&b| b as f32 / 255.0).collect()
        } else if f.depth == Depth::U8 {
            p.iter().map(|&b| b as f32 / 255.0).collect()
        } else {
            p.chunks(2).map(|b| u16::from_ne_bytes([b[0], b[1]]) as f32 / 65535.0).collect()
        };
        if skip && alpha_at.is_some_and(|a| vals[a] == 0.0) {
            continue;
        }
        pixels += 1;
        for (c, v) in vals.iter().enumerate() {
            bins[c][(v.clamp(0.0, 1.0) * max).round() as usize] += 1;
        }
    }
    (bins, pixels)
}

#[test]
fn code_counts_match_the_float_definition() {
    let mut fmts: Vec<PixelFormat> = Vec::new();
    for mode in [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Cmyk] {
        for depth in [Depth::U8, Depth::U16] {
            fmts.push(PixelFormat::new(mode, depth));
        }
    }
    fmts.push(PixelFormat::new(Mode::Indexed, Depth::U8));
    for (k, fmt) in fmts.into_iter().enumerate() {
        let mut img = random(300, 270, fmt, k as u64 + 1);
        if fmt.mode == Mode::Indexed {
            // fewer entries than indices, one transparent
            let pal: Vec<[u8; 4]> =
                (0..200u32).map(|i| [i as u8, (i * 7) as u8, (i * 13) as u8, (i % 9) as u8 * 31]).collect();
            img.set_palette(pal).unwrap();
        }
        for skip in [false, true] {
            for luma in [false, true] {
                let o = HistogramOptions { skip_transparent: skip, luma, threads: 3, ..Default::default() };
                let h = histogram(&img, &o).unwrap();
                let (bins, pixels) = by_floats(&img, skip);
                assert_eq!(h.pixels, pixels, "{fmt:?} {skip}");
                for (c, b) in h.channels.iter().zip(&bins) {
                    assert_eq!(&c.bins, b, "{fmt:?} {skip}");
                }
                if luma {
                    assert_eq!(h.luma.as_ref().unwrap().total(), pixels);
                }
            }
        }
    }
}

#[test]
fn every_code_survives_the_float_round_trip() {
    for k in 0..=65535u32 {
        assert_eq!((k as f32 / 65535.0 * 65535.0).round() as u32, k);
    }
    for k in 0..=255u32 {
        assert_eq!((k as f32 / 255.0 * 255.0).round() as u32, k);
    }
}

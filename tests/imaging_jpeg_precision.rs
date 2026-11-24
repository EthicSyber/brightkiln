//! JPEG files of more than 8 bits per sample (piece 4k2): 12-bit DCT files (sequential and progressive) read back
//! by our decoder, finer than 8-bit ones at the same quality, the same pixels sequential and progressive, the same
//! bytes for any thread count, 16-bit tables where values pass 255, and the edges of the sample range.

use brightkiln::imaging::jpeg::{self, AlphaFill, EncodeOptions, JpegColor, Process, Restart, Subsampling};
use brightkiln::imaging::{ConvertOptions, Depth, ErrorKind, ImageMeta, Mode, PixelFormat, Raster};

/// A smooth 16-bit picture with fine detail and some noise.
fn photo16(mode: Mode, w: u32, h: u32, seed: u32) -> Raster {
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(7);
    let mut px = Vec::with_capacity((w * h * 8) as usize);
    for y in 0..h {
        for x in 0..w {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let n = (s >> 22) as i32 - 512;
            let r = (x * 65535 / w.max(1)) as i32 + n;
            let g = (y * 65535 / h.max(1)) as i32 - n;
            let b = ((x + y) * 65535 / (w + h).max(1)) as i32 + n / 2;
            let a = if (x / 4 + y / 3).is_multiple_of(5) { 20000 } else { 65535 };
            for v in [r, g, b, a] {
                px.extend_from_slice(&(v.clamp(0, 65535) as u16).to_ne_bytes());
            }
        }
    }
    let rgba = Raster::from_bytes(w, h, PixelFormat::new(Mode::Rgba, Depth::U16), &px).unwrap();
    let f = PixelFormat::new(mode, Depth::U16);
    if f == rgba.format() {
        rgba
    } else {
        rgba.convert(f, &ConvertOptions::default()).unwrap()
    }
}

fn dec(f: &[u8]) -> jpeg::Decoded {
    let o = jpeg::DecodeOptions { strict: true, cmyk: jpeg::CmykOutput::Keep, ..jpeg::DecodeOptions::default() };
    jpeg::decode(f, &o).unwrap()
}

/// PSNR of two rasters in the same 16-bit format, on the 16-bit scale.
fn psnr16(a: &Raster, b: &Raster) -> f64 {
    let (x, y) = (a.to_bytes(), b.to_bytes());
    let mut se = 0f64;
    for (p, q) in x.as_chunks::<2>().0.iter().zip(y.as_chunks::<2>().0) {
        let d = u16::from_ne_bytes(*p) as f64 - u16::from_ne_bytes(*q) as f64;
        se += d * d;
    }
    let mse = se / (x.len() / 2) as f64;
    10.0 * (65535f64 * 65535.0 / mse.max(1e-9)).log10()
}

fn o12(quality: u8) -> EncodeOptions {
    EncodeOptions { precision: 12, quality, ..EncodeOptions::default() }
}

#[test]
fn twelve_bit_files_read_back() {
    let m = ImageMeta::default();
    let r = photo16(Mode::Rgb, 83, 61, 1);
    for sub in [Subsampling::S444, Subsampling::S420, Subsampling::S422, Subsampling::S440, Subsampling::S411] {
        for progressive in [false, true] {
            let o = EncodeOptions { subsampling: sub, progressive, ..o12(85) };
            let f = jpeg::encode(&r, &m, &o).unwrap();
            let d = dec(&f);
            assert!(d.warnings.is_empty(), "{:?}", d.warnings);
            assert_eq!(d.header.precision, 12);
            assert_eq!(d.header.process, if progressive { Process::Progressive } else { Process::Extended });
            assert_eq!(d.raster.format(), PixelFormat::new(Mode::Rgb, Depth::U16));
            let p = psnr16(&r, &d.raster);
            assert!(p > 33.0, "{sub:?} progressive {progressive}: {p:.2} dB");
        }
    }
    // finer than the 8-bit file at the same quality (the same tables on 16 times the range)
    let f8 = jpeg::encode(&r, &m, &EncodeOptions { quality: 85, ..EncodeOptions::default() }).unwrap();
    let back8 = dec(&f8).raster.convert(r.format(), &ConvertOptions::default()).unwrap();
    let back12 = dec(&jpeg::encode(&r, &m, &o12(85)).unwrap()).raster;
    let (p8, p12) = (psnr16(&r, &back8), psnr16(&r, &back12));
    assert!(p12 > p8 + 3.0, "8-bit {p8:.2} dB, 12-bit {p12:.2} dB");
}

#[test]
fn progressive_is_the_sequential_file_and_threads_do_not_matter() {
    let m = ImageMeta::default();
    for (mode, color) in [(Mode::Rgb, None), (Mode::Grey, None), (Mode::Cmyk, None), (Mode::Rgb, Some(JpegColor::Rgb))]
    {
        let r = photo16(mode, 70, 45, 2);
        for restart in [Restart::None, Restart::Mcus(5), Restart::Rows(1)] {
            let o = EncodeOptions { color, restart, threads: 1, ..o12(70) };
            let seq = jpeg::encode(&r, &m, &o).unwrap();
            let prog = jpeg::encode(&r, &m, &EncodeOptions { progressive: true, ..o }).unwrap();
            assert_eq!(dec(&seq).raster, dec(&prog).raster, "{mode:?} {color:?} {restart:?}");
            for threads in [2, 5] {
                assert_eq!(jpeg::encode(&r, &m, &EncodeOptions { threads, ..o }).unwrap(), seq);
            }
        }
    }
}

#[test]
fn tables_over_255_are_sixteen_bit() {
    let m = ImageMeta::default();
    let r = photo16(Mode::Rgb, 40, 40, 3);
    let f = jpeg::encode(&r, &m, &o12(1)).unwrap();
    // DQT segments with Pq = 1 (16-bit values): 2 + 1 + 128 bytes per table
    let at = f.windows(2).position(|w| w == [0xFF, 0xDB]).unwrap();
    assert_eq!(f[at + 4] >> 4, 1);
    let d = dec(&f);
    assert_eq!(d.header.precision, 12);
    // 8-bit files at quality 1 keep 8-bit tables, as before
    let f8 = jpeg::encode(&r, &m, &EncodeOptions { quality: 1, ..EncodeOptions::default() }).unwrap();
    let at = f8.windows(2).position(|w| w == [0xFF, 0xDB]).unwrap();
    assert_eq!(f8[at + 4] >> 4, 0);
    // optimize: false is overruled at 12 bits (the standard's tables cannot code 12-bit values)
    let a = jpeg::encode(&r, &m, &EncodeOptions { optimize: false, ..o12(90) }).unwrap();
    assert_eq!(a, jpeg::encode(&r, &m, &o12(90)).unwrap());
}

#[test]
fn flat_and_extreme_samples() {
    let m = ImageMeta::default();
    let unit = EncodeOptions { tables: Some(jpeg::QuantTables { luma: [1; 64], chroma: [1; 64] }), ..o12(75) };
    // a flat 12-bit value comes back as the decoder widens it (its 16-bit form's top bits)
    for v12 in [0u32, 1, 2, 1000, 2047, 2048, 4094, 4095] {
        let v16 = ((v12 << 4) | (v12 >> 8)) as u16;
        let px: Vec<u8> = (0..16 * 16).flat_map(|_| v16.to_ne_bytes()).collect();
        let r = Raster::from_bytes(16, 16, PixelFormat::new(Mode::Grey, Depth::U16), &px).unwrap();
        let d = dec(&jpeg::encode(&r, &m, &unit).unwrap());
        assert_eq!(d.raster.to_bytes(), px, "{v12}");
    }
    // black and white blocks next to each other at the largest coefficients
    let mut px = Vec::new();
    for y in 0..32u32 {
        for x in 0..32u32 {
            px.extend_from_slice(&(if (x / 8 + y / 8 + x % 2) % 2 == 0 { 0u16 } else { 65535 }).to_ne_bytes());
        }
    }
    let r = Raster::from_bytes(32, 32, PixelFormat::new(Mode::Grey, Depth::U16), &px).unwrap();
    for progressive in [false, true] {
        let d = dec(&jpeg::encode(&r, &m, &EncodeOptions { progressive, ..unit }).unwrap());
        assert!(psnr16(&r, &d.raster) > 60.0);
    }
    // 8-bit rasters are widened first
    let r8 = photo16(Mode::Rgb, 30, 20, 4).convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap();
    let d = dec(&jpeg::encode(&r8, &m, &o12(95)).unwrap());
    assert_eq!(d.raster.format(), PixelFormat::new(Mode::Rgb, Depth::U16));
}

#[test]
fn alpha_at_twelve_bits() {
    let m = ImageMeta::default();
    let r = photo16(Mode::Rgba, 33, 17, 5);
    // flattened in 16 bits: close to the 8-bit flattening
    let a = dec(&jpeg::encode(&r, &m, &o12(95)).unwrap()).raster;
    let b = dec(&jpeg::encode(&r, &m, &EncodeOptions { quality: 95, ..EncodeOptions::default() }).unwrap()).raster;
    let b16 = b.convert(a.format(), &ConvertOptions::default()).unwrap();
    assert!(psnr16(&a, &b16) > 35.0);
    let ga = photo16(Mode::GreyAlpha, 33, 17, 6);
    assert_eq!(dec(&jpeg::encode(&ga, &m, &o12(80)).unwrap()).raster.format().mode, Mode::Grey);
    let e = jpeg::encode(&r, &m, &EncodeOptions { alpha: AlphaFill::Error, ..o12(80) }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    let i = jpeg::encode(&r, &m, &EncodeOptions { alpha: AlphaFill::Ignore, ..o12(80) }).unwrap();
    assert_eq!(dec(&i).raster.format().mode, Mode::Rgb);
    // YCCK at 12 bits
    let cmyk = photo16(Mode::Cmyk, 24, 24, 7);
    let d = dec(&jpeg::encode(&cmyk, &m, &EncodeOptions { color: Some(JpegColor::Ycck), ..o12(95) }).unwrap());
    assert_eq!(d.raster.format().mode, Mode::Cmyk);
    assert!(psnr16(&cmyk, &d.raster) > 30.0);
}

#[test]
fn precision_errors() {
    let m = ImageMeta::default();
    let r = photo16(Mode::Rgb, 8, 8, 8);
    for precision in [1, 7, 9, 11, 13, 16, 255] {
        let e = jpeg::encode(&r, &m, &EncodeOptions { precision, ..EncodeOptions::default() }).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid, "{precision}");
    }
    // 8 is the same as 0
    let a = jpeg::encode(&r, &m, &EncodeOptions { precision: 8, ..EncodeOptions::default() }).unwrap();
    assert_eq!(a, jpeg::encode(&r, &m, &EncodeOptions::default()).unwrap());
}

fn ll(predictor: u8, point_transform: u8) -> EncodeOptions {
    EncodeOptions { lossless: Some(jpeg::Lossless { predictor, point_transform }), ..EncodeOptions::default() }
}

/// A noisy picture with flat areas and sharp edges, in `f` (8 or 16-bit).
fn rough(f: PixelFormat, w: u32, h: u32, seed: u32) -> Raster {
    let mut s = seed.wrapping_mul(747_796_405).wrapping_add(3);
    let ch = f.mode.channels();
    let wide = f.depth == Depth::U16;
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            for c in 0..ch {
                s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let flat = (x / 9 + y / 7 + c as u32).is_multiple_of(3);
                let v = if flat { (x * 31 + c as u32 * 1000) & 0xFFFF } else { s >> 8 };
                if wide {
                    px.extend_from_slice(&(v as u16).to_ne_bytes());
                } else {
                    px.push((v >> 8) as u8);
                }
            }
        }
    }
    Raster::from_bytes(w, h, f, &px).unwrap()
}

#[test]
fn lossless_files_decode_exactly() {
    let m = ImageMeta::default();
    let formats = [
        PixelFormat::GREY8,
        PixelFormat::RGB8,
        PixelFormat::new(Mode::Cmyk, Depth::U8),
        PixelFormat::new(Mode::Grey, Depth::U16),
        PixelFormat::new(Mode::Rgb, Depth::U16),
        PixelFormat::new(Mode::Cmyk, Depth::U16),
    ];
    for (i, f) in formats.into_iter().enumerate() {
        let r = rough(f, 37, 23, i as u32);
        for predictor in 1..=7 {
            for restart in [Restart::None, Restart::Mcus(37), Restart::Mcus(74), Restart::Rows(2)] {
                let o = EncodeOptions { restart, ..ll(predictor, 0) };
                let file = jpeg::encode(&r, &m, &o).unwrap();
                let d = dec(&file);
                assert!(d.warnings.is_empty(), "{:?}", d.warnings);
                assert_eq!(d.header.process, Process::Lossless);
                assert_eq!(d.header.precision, if f.depth == Depth::U8 { 8 } else { 16 });
                assert_eq!(d.raster.format(), f, "{f:?}");
                assert_eq!(d.raster.to_bytes(), r.to_bytes(), "{f:?} predictor {predictor} {restart:?}");
            }
        }
    }
    // a smooth picture is much smaller than its samples; the predictors differ
    let smooth = photo16(Mode::Rgb, 64, 64, 9).convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap();
    let sizes: Vec<usize> = (1..=7).map(|p| jpeg::encode(&smooth, &m, &ll(p, 0)).unwrap().len()).collect();
    assert!(sizes.iter().all(|&n| n < 64 * 64 * 3), "{sizes:?}");
    assert!(sizes.iter().any(|&n| n != sizes[0]), "{sizes:?}");
}

/// The decoder's widening of a `p`-bit sample to `to` bits.
fn widen(v: u32, p: u32, to: u32) -> u32 {
    let (mut o, mut have) = (0u32, 0u32);
    while have < to {
        o = (o << p) | v;
        have += p;
    }
    o >> (have - to)
}

#[test]
fn lossless_precision_and_point_transform() {
    let m = ImageMeta::default();
    for p in 2..=16u32 {
        let (depth, to) = if p <= 8 { (Depth::U8, 8) } else { (Depth::U16, 16) };
        let f = PixelFormat::new(Mode::Rgb, depth);
        let mut s = p * 77;
        let mut vals = Vec::new();
        for _ in 0..(19 * 11 * 3) {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            vals.push((s >> 7) & ((1 << p) - 1));
        }
        for pt in [0, 1, p - 1] {
            let o = EncodeOptions { precision: p as u8, ..ll(1 + (p % 7) as u8, pt as u8) };
            // samples the decoder widens from p bits come back exactly; with a point transform, their top bits
            let px: Vec<u8> = vals
                .iter()
                .flat_map(|&v| {
                    let w = widen(v, p, to);
                    if to == 8 {
                        vec![w as u8]
                    } else {
                        (w as u16).to_ne_bytes().to_vec()
                    }
                })
                .collect();
            let r = Raster::from_bytes(19, 11, f, &px).unwrap();
            let d = dec(&jpeg::encode(&r, &m, &o).unwrap());
            assert_eq!(d.header.precision as u32, p);
            let want: Vec<u8> = vals
                .iter()
                .flat_map(|&v| {
                    let w = widen((v >> pt) << pt, p, to);
                    if to == 8 {
                        vec![w as u8]
                    } else {
                        (w as u16).to_ne_bytes().to_vec()
                    }
                })
                .collect();
            assert_eq!(d.raster.to_bytes(), want, "precision {p}, point transform {pt}");
        }
    }
}

#[test]
fn lossless_colours_and_inputs() {
    let m = ImageMeta::default();
    // an opaque palette: RGB, exactly
    let mut ix = Raster::new(20, 10, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    ix.set_palette(vec![[10, 20, 30, 255], [200, 100, 0, 255]]).unwrap();
    let d = dec(&jpeg::encode(&ix, &m, &ll(1, 0)).unwrap());
    assert_eq!(d.raster, ix.convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap());
    // alpha dropped keeps the colour exactly; flattened over the fill colour by default
    let rgba = rough(PixelFormat::RGBA8, 15, 15, 4);
    let o = EncodeOptions { alpha: AlphaFill::Ignore, ..ll(4, 0) };
    let d = dec(&jpeg::encode(&rgba, &m, &o).unwrap());
    assert_eq!(d.raster, rgba.convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap());
    assert_eq!(dec(&jpeg::encode(&rgba, &m, &ll(4, 0)).unwrap()).raster.format(), PixelFormat::RGB8);
    // grey from a colour raster is its luma
    let rgb = rough(PixelFormat::RGB8, 15, 15, 5);
    let o = EncodeOptions { color: Some(JpegColor::Grey), ..ll(7, 0) };
    let d = dec(&jpeg::encode(&rgb, &m, &o).unwrap());
    let grey = jpeg::encode(&rgb, &m, &EncodeOptions { color: Some(JpegColor::Grey), ..o12(100) }).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::GREY8);
    assert_eq!(dec(&grey).raster.format(), PixelFormat::new(Mode::Grey, Depth::U16));
    // floats: 16 bits
    let fl =
        rough(PixelFormat::RGB8, 9, 9, 6).convert(PixelFormat::new(Mode::Rgb, Depth::F32), &ConvertOptions::default());
    let d = dec(&jpeg::encode(&fl.unwrap(), &m, &ll(1, 0)).unwrap());
    assert_eq!(d.header.precision, 16);
    // the same file for any thread count
    let a = jpeg::encode(&rgb, &m, &EncodeOptions { threads: 1, ..ll(5, 0) }).unwrap();
    assert_eq!(a, jpeg::encode(&rgb, &m, &EncodeOptions { threads: 4, ..ll(5, 0) }).unwrap());
}

#[test]
fn lossless_errors() {
    let m = ImageMeta::default();
    let r = rough(PixelFormat::RGB8, 8, 8, 7);
    let bad = [
        ll(0, 0),
        ll(8, 0),
        EncodeOptions { precision: 1, ..ll(1, 0) },
        EncodeOptions { precision: 17, ..ll(1, 0) },
        EncodeOptions { precision: 4, ..ll(1, 4) },
        ll(1, 8), // the raster's depth is 8
        EncodeOptions { progressive: true, ..ll(1, 0) },
        EncodeOptions { color: Some(JpegColor::YCbCr), ..ll(1, 0) },
        EncodeOptions { color: Some(JpegColor::Ycck), ..ll(1, 0) },
    ];
    for o in bad {
        assert_eq!(jpeg::encode(&r, &m, &o).unwrap_err().kind, ErrorKind::Invalid, "{o:?}");
    }
    // a restart interval of rows that passes 65 535 samples
    let wide = rough(PixelFormat::GREY8, 9000, 2, 8);
    let o = EncodeOptions { restart: Restart::Rows(8), ..ll(1, 0) };
    assert_eq!(jpeg::encode(&wide, &m, &o).unwrap_err().kind, ErrorKind::Invalid);
    // restart intervals of whole rows only
    let o = EncodeOptions { restart: Restart::Mcus(7), ..ll(1, 0) };
    assert_eq!(jpeg::encode(&r, &m, &o).unwrap_err().kind, ErrorKind::Invalid);
    assert!(jpeg::encode(&r, &m, &EncodeOptions { restart: Restart::Mcus(16), ..ll(1, 0) }).is_ok());
    // lossless precisions the DCT files do not take are fine here
    assert!(jpeg::encode(&r, &m, &EncodeOptions { precision: 5, ..ll(1, 0) }).is_ok());
}

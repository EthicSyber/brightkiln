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

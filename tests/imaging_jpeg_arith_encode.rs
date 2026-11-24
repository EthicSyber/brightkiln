//! Arithmetic-coded JPEG files written (piece 4k3a): every process, precision, colour, subsampling and restart
//! setting decodes to exactly the pixels of its Huffman-coded twin (the same coefficients or samples), the files
//! are smaller, the same for any thread count, and edge cases (tiny, flat and extreme pictures) hold.

use brightkiln::imaging::jpeg::{self, Coding, EncodeOptions, JpegColor, Lossless, Process, Restart, Subsampling};
use brightkiln::imaging::{ConvertOptions, Depth, ImageMeta, Mode, PixelFormat, Raster};

fn photo(f: PixelFormat, w: u32, h: u32, seed: u32) -> Raster {
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(5);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let n = (s >> 26) as i32 - 32;
            let edge = if (x / 13 + y / 11).is_multiple_of(3) { 60 } else { 0 };
            for v in [(x * 255 / w.max(1)) as i32 + n + edge, (y * 255 / h.max(1)) as i32 - n, ((x ^ y) & 0xFF) as i32]
            {
                px.push(v.clamp(0, 255) as u8);
            }
        }
    }
    let rgb = Raster::from_bytes(w, h, PixelFormat::RGB8, &px).unwrap();
    if f == PixelFormat::RGB8 {
        rgb
    } else {
        rgb.convert(f, &ConvertOptions::default()).unwrap()
    }
}

fn dec(f: &[u8]) -> jpeg::Decoded {
    let o = jpeg::DecodeOptions { strict: true, cmyk: jpeg::CmykOutput::Keep, ..jpeg::DecodeOptions::default() };
    jpeg::decode(f, &o).unwrap()
}

fn arith(o: &EncodeOptions) -> EncodeOptions {
    EncodeOptions { coding: Coding::Arithmetic, ..o.clone() }
}

/// Encodes with both codings; checks the arithmetic file decodes strictly to the Huffman one's pixels.
fn twins(r: &Raster, o: &EncodeOptions) -> (usize, usize) {
    let m = ImageMeta::default();
    let h = jpeg::encode(r, &m, o).unwrap();
    let a = jpeg::encode(r, &m, &arith(o)).unwrap();
    let (dh, da) = (dec(&h), dec(&a));
    assert!(da.warnings.is_empty(), "{:?} {o:?}", da.warnings);
    assert_eq!(da.header.coding, Coding::Arithmetic);
    // sequential arithmetic files are the extended process (there is no arithmetic baseline)
    let want = if dh.header.process == Process::Baseline { Process::Extended } else { dh.header.process };
    assert_eq!(da.header.process, want);
    assert_eq!(da.raster, dh.raster, "{o:?}");
    (h.len(), a.len())
}

#[test]
fn dct_files_decode_as_their_huffman_twins() {
    let formats = [PixelFormat::RGB8, PixelFormat::GREY8, PixelFormat::new(Mode::Cmyk, Depth::U8)];
    let mut total = (0, 0);
    for (i, f) in formats.into_iter().enumerate() {
        let r = photo(f, 61, 45, i as u32);
        for precision in [0, 12] {
            for progressive in [false, true] {
                for sub in [Subsampling::S444, Subsampling::S420, Subsampling::S411, Subsampling::S440] {
                    for restart in [Restart::None, Restart::Mcus(3), Restart::Rows(1)] {
                        let o = EncodeOptions {
                            precision,
                            progressive,
                            subsampling: sub,
                            restart,
                            quality: 40 + 13 * i as u8,
                            ..EncodeOptions::default()
                        };
                        match jpeg::encode(&r, &ImageMeta::default(), &o) {
                            Ok(_) => {}
                            // progressive one-component scans count restart rows in blocks
                            Err(e) => {
                                assert!(e.message.contains("restart"), "{e}");
                                continue;
                            }
                        }
                        let (h, a) = twins(&r, &o);
                        total = (total.0 + h, total.1 + a);
                    }
                }
            }
        }
        for color in [Some(JpegColor::Rgb), Some(JpegColor::Ycck), Some(JpegColor::Grey)] {
            twins(&r, &EncodeOptions { color, ..EncodeOptions::default() });
        }
    }
    // arithmetic coding is smaller over the lot
    assert!(total.1 < total.0, "{total:?}");
}

#[test]
fn lossless_files_decode_exactly() {
    let mut total = (0, 0);
    for f in [PixelFormat::RGB8, PixelFormat::GREY8, PixelFormat::new(Mode::Rgb, Depth::U16)] {
        let r = photo(PixelFormat::RGB8, 37, 29, 3).convert(f, &ConvertOptions::default()).unwrap();
        for predictor in 1..=7 {
            for (restart, pt) in [(Restart::None, 0), (Restart::Rows(3), 0), (Restart::Mcus(37), 2)] {
                let o = EncodeOptions {
                    lossless: Some(Lossless { predictor, point_transform: pt }),
                    restart,
                    ..EncodeOptions::default()
                };
                let (h, a) = twins(&r, &o);
                if pt == 0 {
                    let d = dec(&jpeg::encode(&r, &ImageMeta::default(), &arith(&o)).unwrap());
                    assert_eq!(d.header.process, Process::Lossless);
                    assert_eq!(d.raster, r, "{f:?} predictor {predictor}");
                }
                total = (total.0 + h, total.1 + a);
            }
        }
    }
    assert!(total.1 < total.0, "{total:?}");
    // differences of every size, -32 768 included: noise at 16 bits
    let mut s = 1u32;
    let px: Vec<u8> = (0..40 * 9)
        .flat_map(|_| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((s >> 15) as u16 ^ if s & 1 == 0 { 0x8000 } else { 0 }).to_ne_bytes()
        })
        .collect();
    let noise = Raster::from_bytes(40, 9, PixelFormat::new(Mode::Grey, Depth::U16), &px).unwrap();
    for predictor in 1..=7 {
        let o =
            arith(&EncodeOptions { lossless: Some(Lossless { predictor, point_transform: 0 }), ..Default::default() });
        assert_eq!(dec(&jpeg::encode(&noise, &ImageMeta::default(), &o).unwrap()).raster, noise);
    }
}

#[test]
fn tiny_flat_and_extreme_pictures() {
    for (w, h) in [(1, 1), (1, 17), (17, 1), (8, 8), (9, 9)] {
        let r = photo(PixelFormat::RGB8, w, h, w * 31 + h);
        twins(&r, &EncodeOptions::default());
        twins(&r, &EncodeOptions { progressive: true, ..EncodeOptions::default() });
        twins(&r, &EncodeOptions { lossless: Some(Lossless::default()), ..EncodeOptions::default() });
    }
    let mut flat = Raster::new(64, 32, PixelFormat::RGB8).unwrap();
    flat.fill([0.3, 0.6, 0.9, 1.0]);
    let (h, a) = twins(&flat, &EncodeOptions::default());
    assert!(a < h, "{a} {h}");
    // black and white blocks at quality 100: the largest coefficients, carries through 0xFF runs
    let px: Vec<u8> = (0..64 * 64).map(|i| if (i % 64 / 8 + i / 512 + i % 2) % 2 == 0 { 0 } else { 255 }).collect();
    let bw = Raster::from_bytes(64, 64, PixelFormat::GREY8, &px).unwrap();
    for precision in [0, 12] {
        for progressive in [false, true] {
            twins(&bw, &EncodeOptions { quality: 100, precision, progressive, ..EncodeOptions::default() });
        }
    }
}

#[test]
fn the_same_file_for_any_thread_count() {
    let r = photo(PixelFormat::RGB8, 200, 150, 9);
    let o = arith(&EncodeOptions { threads: 1, progressive: true, ..EncodeOptions::default() });
    let one = jpeg::encode(&r, &ImageMeta::default(), &o).unwrap();
    for threads in [2, 3, 8] {
        assert_eq!(jpeg::encode(&r, &ImageMeta::default(), &EncodeOptions { threads, ..o.clone() }).unwrap(), one);
    }
    // optimize makes no difference to an arithmetic-coded file
    let n = jpeg::encode(&r, &ImageMeta::default(), &EncodeOptions { optimize: false, ..o.clone() }).unwrap();
    assert_eq!(n, one);
    // no DHT segment
    assert!(!one.windows(2).any(|w| w == [0xFF, 0xC4]));
}

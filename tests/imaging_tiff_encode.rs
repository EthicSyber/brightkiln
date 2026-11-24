//! TIFF writing: every mode, compression, predictor, layout, byte order and BigTIFF, read back with our decoder
//! (and the chunky 8/16-bit files with `image`); bilevel and Group 4; palettes; pages; threads; metadata; errors.

use brightkiln::imaging::tiff::{
    self, BigTiff, Compression, DecodeOptions, EncodeLayout, EncodeOptions, Layout, Photometric, Predictor,
};
use brightkiln::imaging::{
    self, ColorSpace, ConvertOptions, Density, DensityUnit, Depth, ErrorKind, IccProfile, ImageMeta, Mode, OpenOptions,
    Orientation, PixelFormat, Raster, TextEntry, TextKind, Timestamp,
};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

fn fmt(mode: Mode, depth: Depth) -> PixelFormat {
    let space = if depth == Depth::F32 { ColorSpace::Linear } else { ColorSpace::Srgb };
    PixelFormat { mode, depth, space }
}

/// A smooth image with noise (so predictors matter and grey is not reduced), in `f`.
fn image(f: PixelFormat, w: u32, h: u32, seed: u64) -> Raster {
    let mut rng = Rng(seed);
    let nc = f.mode.channels();
    let mut data = Vec::new();
    for y in 0..h {
        for x in 0..w {
            for c in 0..nc {
                let base = ((x * 7 + y * 3 + c as u32 * 50) % 256) as f32 / 255.0;
                let noise = (rng.next() % 7) as f32 / 255.0;
                let v = (base + noise).min(1.0);
                match f.depth {
                    Depth::U8 => data.push((v * 255.0) as u8 ^ (rng.next() % 2) as u8),
                    Depth::U16 => data.extend(((v * 65535.0) as u16 ^ (rng.next() % 4) as u16).to_ne_bytes()),
                    Depth::F32 => {
                        let s = match rng.next() % 50 {
                            0 => f32::NAN,
                            1 => -0.25,
                            2 => 3.5,
                            3 => f32::INFINITY,
                            _ => v,
                        };
                        data.extend(s.to_ne_bytes())
                    }
                }
            }
        }
    }
    Raster::from_bytes(w, h, f, &data).unwrap()
}

fn indexed(w: u32, h: u32, colours: usize, seed: u64) -> Raster {
    let mut rng = Rng(seed);
    let px: Vec<u8> = (0..w * h).map(|_| (rng.next() as usize % colours) as u8).collect();
    let mut r = Raster::from_bytes(w, h, fmt(Mode::Indexed, Depth::U8), &px).unwrap();
    let pal: Vec<[u8; 4]> = (0..colours).map(|i| [i as u8, (i * 7) as u8, 255 - i as u8, 255]).collect();
    r.set_palette(pal).unwrap();
    r
}

fn strict() -> DecodeOptions {
    DecodeOptions { strict: true, ..DecodeOptions::default() }
}

/// Writes and reads back (strictly, with no warnings).
fn round(r: &Raster, o: &EncodeOptions) -> (Vec<u8>, tiff::Decoded) {
    let f = tiff::encode(r, &ImageMeta::default(), o).unwrap();
    let d = tiff::decode(&f, &strict()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!(d.trailing_bytes, 0);
    (f, d)
}

fn u16s_ne(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

/// What `image` reads from a TIFF file, as native-order sample bytes.
fn theirs(f: &[u8]) -> Vec<u8> {
    use image::DynamicImage;
    let i = image::load_from_memory_with_format(f, image::ImageFormat::Tiff).unwrap();
    match &i {
        DynamicImage::ImageLuma16(i) => u16s_ne(i.as_raw()),
        DynamicImage::ImageLumaA16(i) => u16s_ne(i.as_raw()),
        DynamicImage::ImageRgb16(i) => u16s_ne(i.as_raw()),
        DynamicImage::ImageRgba16(i) => u16s_ne(i.as_raw()),
        other => other.as_bytes().to_vec(),
    }
}

const COMPRESSIONS: [Compression; 4] =
    [Compression::None, Compression::PackBits, Compression::Lzw, Compression::Deflate];

#[test]
fn every_mode_compression_layout_and_order() {
    let (w, h) = (37u32, 29u32);
    let mut seed = 1;
    let modes = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Cmyk];
    for mode in modes {
        for depth in [Depth::U8, Depth::U16, Depth::F32] {
            if mode == Mode::Cmyk && depth == Depth::F32 {
                continue;
            }
            seed += 1;
            let r = image(fmt(mode, depth), w, h, seed);
            for compression in COMPRESSIONS {
                for layout in
                    [EncodeLayout::Strips, EncodeLayout::StripRows(3), EncodeLayout::Tiles { width: 16, height: 32 }]
                {
                    for (big_endian, big_tiff) in [
                        (false, BigTiff::Auto),
                        (true, BigTiff::Auto),
                        (false, BigTiff::Always),
                        (true, BigTiff::Always),
                    ] {
                        let o = EncodeOptions { compression, layout, big_endian, big_tiff, ..EncodeOptions::default() };
                        let (f, d) = round(&r, &o);
                        let what =
                            format!("{mode:?} {depth:?} {compression:?} {layout:?} be {big_endian} {big_tiff:?}");
                        assert_eq!(d.raster, r, "{what}");
                        let p = d.header;
                        assert_eq!((p.big_endian, p.big_tiff), (big_endian, big_tiff == BigTiff::Always), "{what}");
                        assert_eq!(p.compression, compression, "{what}");
                        assert!(!p.planar);
                        let want_layout = match layout {
                            EncodeLayout::Strips => Layout::Strips { rows_per_strip: h },
                            EncodeLayout::StripRows(n) => Layout::Strips { rows_per_strip: n },
                            _ => Layout::Tiles { width: 16, height: 32 },
                        };
                        assert_eq!(p.layout, want_layout, "{what}");
                        let want_pred = match (compression, depth) {
                            (Compression::Lzw | Compression::Deflate, Depth::F32) => Predictor::Float,
                            (Compression::Lzw | Compression::Deflate, _) => Predictor::Horizontal,
                            _ => Predictor::None,
                        };
                        assert_eq!(p.predictor, want_pred, "{what}");
                        let ph = match mode {
                            Mode::Grey | Mode::GreyAlpha => Photometric::BlackIsZero,
                            Mode::Cmyk => Photometric::Separated,
                            _ => Photometric::Rgb,
                        };
                        assert_eq!(p.photometric, ph);
                        let alpha = matches!(mode, Mode::GreyAlpha | Mode::Rgba);
                        assert_eq!(p.extra_samples, if alpha { vec![2] } else { vec![] });
                        // `image` reads the chunky 8 and 16-bit files (not floats or grey with alpha; it converts
                        // CMYK)
                        if depth != Depth::F32 && !matches!(mode, Mode::Cmyk | Mode::GreyAlpha) {
                            assert_eq!(theirs(&f), r.to_bytes(), "image disagrees: {what}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn strips_and_tiles_really_split() {
    // the default strips aim for 64 KiB: 300 x 200 RGB8 rows are 900 bytes, so 72 rows each
    let r = image(PixelFormat::RGB8, 300, 200, 5);
    let (_, d) = round(&r, &EncodeOptions::default());
    assert_eq!(d.raster, r);
    assert_eq!(d.header.layout, Layout::Strips { rows_per_strip: 72 });
    // one row per strip
    let (_, d) = round(&r, &EncodeOptions { layout: EncodeLayout::StripRows(1), ..EncodeOptions::default() });
    assert_eq!((d.raster == r, d.header.layout), (true, Layout::Strips { rows_per_strip: 1 }));
    // more rows than the image: one strip
    let (_, d) = round(&r, &EncodeOptions { layout: EncodeLayout::StripRows(5000), ..EncodeOptions::default() });
    assert_eq!(d.header.layout, Layout::Strips { rows_per_strip: 200 });
    // tiles larger than the image are cut to it, rounded up to 16
    let small = image(PixelFormat::RGBA16, 37, 29, 6);
    let o = EncodeOptions { layout: EncodeLayout::Tiles { width: 256, height: 64 }, ..EncodeOptions::default() };
    let (_, d) = round(&small, &o);
    assert_eq!((d.raster == small, d.header.layout), (true, Layout::Tiles { width: 48, height: 32 }));
    // a one-pixel image in tiles and strips
    let one = image(PixelFormat::RGB8, 1, 1, 7);
    for layout in [EncodeLayout::Strips, EncodeLayout::Tiles { width: 16, height: 16 }] {
        for compression in COMPRESSIONS {
            let (_, d) = round(&one, &EncodeOptions { layout, compression, ..EncodeOptions::default() });
            assert_eq!(d.raster, one);
        }
    }
}

#[test]
fn predictors_chosen_and_set() {
    let r = image(PixelFormat::RGB8, 64, 64, 9);
    let lzw = |predictor| EncodeOptions { predictor, ..EncodeOptions::default() };
    let (with, d) = round(&r, &lzw(None));
    assert_eq!(d.header.predictor, Predictor::Horizontal);
    let (without, d) = round(&r, &lzw(Some(Predictor::None)));
    assert_eq!((d.raster == r, d.header.predictor), (true, Predictor::None));
    // the predictor pays on smooth data
    assert!(with.len() < without.len(), "{} vs {}", with.len(), without.len());
    // horizontal on floats, set by hand
    let fl = image(PixelFormat::RGBA_F32, 33, 17, 10);
    for compression in [Compression::Lzw, Compression::Deflate] {
        for big_endian in [false, true] {
            for predictor in [Predictor::Horizontal, Predictor::Float, Predictor::None] {
                let o =
                    EncodeOptions { compression, big_endian, predictor: Some(predictor), ..EncodeOptions::default() };
                let (_, d) = round(&fl, &o);
                assert_eq!((d.raster == fl, d.header.predictor), (true, predictor));
            }
        }
    }
    // the horizontal predictor on a palette, set by hand: 8-bit indices
    let ix = indexed(40, 9, 3, 11);
    let (_, d) = round(&ix, &lzw(Some(Predictor::Horizontal)));
    assert_eq!((d.header.bits_per_sample, d.header.predictor), (8, Predictor::Horizontal));
    assert_eq!(d.raster.to_bytes(), ix.to_bytes());
    // palettes get no predictor by default
    let (_, d) = round(&ix, &lzw(None));
    assert_eq!((d.header.bits_per_sample, d.header.predictor), (2, Predictor::None));
}

#[test]
fn colour_spaces_as_the_decoder_reads_them() {
    let lin8 = image(PixelFormat { space: ColorSpace::Linear, ..PixelFormat::RGB8 }, 20, 10, 12);
    let (_, d) = round(&lin8, &EncodeOptions::default());
    assert_eq!(d.raster, lin8.convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap());
    let lin16 = image(PixelFormat { space: ColorSpace::Linear, ..fmt(Mode::GreyAlpha, Depth::U16) }, 20, 10, 13);
    let (_, d) = round(&lin16, &EncodeOptions::default());
    assert_eq!(d.raster, lin16.convert(fmt(Mode::GreyAlpha, Depth::U16), &ConvertOptions::default()).unwrap());
    // sRGB floats come back linear
    let mut rng = Rng(3);
    let px: Vec<u8> = (0..20 * 10 * 3).flat_map(|_| ((rng.next() % 1000) as f32 / 999.0).to_ne_bytes()).collect();
    let srgb_f =
        Raster::from_bytes(20, 10, PixelFormat { space: ColorSpace::Srgb, ..fmt(Mode::Rgb, Depth::F32) }, &px).unwrap();
    let (_, d) = round(&srgb_f, &EncodeOptions::default());
    assert_eq!(d.raster, srgb_f.convert(fmt(Mode::Rgb, Depth::F32), &ConvertOptions::default()).unwrap());
    assert_eq!(d.raster.format().space, ColorSpace::Linear);
    // float CMYK is written as 16-bit
    let px: Vec<u8> = (0..8 * 4 * 4).flat_map(|i| ((i % 9) as f32 / 8.0).to_ne_bytes()).collect();
    let cmyk_f = Raster::from_bytes(8, 4, fmt(Mode::Cmyk, Depth::F32), &px).unwrap();
    let (_, d) = round(&cmyk_f, &EncodeOptions::default());
    assert_eq!(d.header.bits_per_sample, 16);
    let want =
        cmyk_f.convert(PixelFormat { depth: Depth::U16, ..cmyk_f.format() }, &ConvertOptions::default()).unwrap();
    assert_eq!(d.raster.to_bytes(), want.to_bytes());
}

#[test]
fn palettes_at_the_fewest_bits() {
    for (colours, bits) in [(1usize, 1u16), (2, 1), (3, 2), (4, 2), (5, 4), (16, 4), (17, 8), (200, 8), (256, 8)] {
        let r = indexed(29, 7, colours, colours as u64);
        for compression in COMPRESSIONS {
            for layout in [EncodeLayout::Strips, EncodeLayout::Tiles { width: 16, height: 16 }] {
                for big_endian in [false, true] {
                    let o = EncodeOptions { compression, layout, big_endian, ..EncodeOptions::default() };
                    let (_, d) = round(&r, &o);
                    assert_eq!(d.header.photometric, Photometric::Palette);
                    assert_eq!(d.header.bits_per_sample, bits, "{colours} colours");
                    assert_eq!(d.raster.format().mode, Mode::Indexed);
                    assert_eq!(d.raster.to_bytes(), r.to_bytes());
                    // the colour map holds 1 << bits entries, filled out with opaque black
                    let mut pal = r.palette().to_vec();
                    pal.resize(1 << bits, [0, 0, 0, 255]);
                    assert_eq!(d.raster.palette(), &pal[..]);
                    if colours.is_power_of_two() && colours > 1 {
                        assert_eq!(d.raster, r);
                    }
                }
            }
        }
    }
    // a palette with alpha is written as RGBA
    let mut r = indexed(10, 3, 5, 1);
    let mut pal = r.palette().to_vec();
    pal[2][3] = 100;
    r.set_palette(pal).unwrap();
    let (_, d) = round(&r, &EncodeOptions::default());
    assert_eq!(d.header.photometric, Photometric::Rgb);
    assert_eq!(d.raster, r.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap());
}

/// Grey from `levels` (0 to 255 each).
fn grey_of(w: u32, h: u32, levels: &[u8], seed: u64) -> Raster {
    let mut rng = Rng(seed);
    let px: Vec<u8> = (0..w * h).map(|_| levels[rng.next() as usize % levels.len()]).collect();
    Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap()
}

#[test]
fn grey_reduced_to_fewer_bits() {
    for (levels, bits) in [
        (vec![0u8, 255], 1u16),
        (vec![0, 85, 170, 255], 2),
        (vec![0, 85], 2),
        (vec![0, 17, 34, 119, 255], 4),
        (vec![0, 1, 255], 8),
    ] {
        let r = grey_of(45, 11, &levels, bits as u64);
        for compression in COMPRESSIONS {
            for layout in [EncodeLayout::StripRows(4), EncodeLayout::Tiles { width: 32, height: 16 }] {
                for big_endian in [false, true] {
                    let o = EncodeOptions { compression, layout, big_endian, ..EncodeOptions::default() };
                    let (_, d) = round(&r, &o);
                    assert_eq!(d.raster, r);
                    assert_eq!(d.header.bits_per_sample, bits, "{levels:?}");
                    assert_eq!(d.header.photometric, Photometric::BlackIsZero);
                    // no predictor below 8 bits
                    if bits < 8 {
                        assert_eq!(d.header.predictor, Predictor::None);
                    }
                }
            }
        }
        // reduce off: 8 bits
        let (_, d) = round(&r, &EncodeOptions { reduce: false, ..EncodeOptions::default() });
        assert_eq!((d.raster == r, d.header.bits_per_sample), (true, 8));
        // the horizontal predictor asked for: 8 bits
        let o = EncodeOptions { predictor: Some(Predictor::Horizontal), ..EncodeOptions::default() };
        let (_, d) = round(&r, &o);
        assert_eq!((d.raster == r, d.header.bits_per_sample), (true, 8));
    }
}

/// Text-like bilevel content (0 ink, 255 paper).
fn text_page(w: u32, h: u32, seed: u64) -> Raster {
    let mut rng = Rng(seed);
    let mut px = vec![255u8; (w * h) as usize];
    for top in (4..h.saturating_sub(16)).step_by(24) {
        let mut x = 8 + rng.next() % 16;
        while x + 12 < w.saturating_sub(8) {
            for _ in 0..3 + rng.next() % 3 {
                let (gx, gy) = (rng.next() % 9, rng.next() % 12);
                let (gw, gh) = (1 + rng.next() % 3, 2 + rng.next() % 6);
                for yy in top + gy..(top + gy + gh).min(top + 14).min(h) {
                    for xx in x + gx..(x + gx + gw).min(x + 10) {
                        px[(yy * w + xx) as usize] = 0;
                    }
                }
            }
            x += 11 + if rng.next().is_multiple_of(6) { 8 } else { 0 };
        }
    }
    Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap()
}

#[test]
fn bilevel_and_group4() {
    let g4 = EncodeOptions { compression: Compression::Group4, ..EncodeOptions::default() };
    for (w, h) in [(1u32, 1u32), (7, 3), (64, 9), (300, 200), (2700, 40)] {
        let r = text_page(w, h, w as u64);
        for layout in [EncodeLayout::Strips, EncodeLayout::StripRows(7), EncodeLayout::Tiles { width: 64, height: 32 }]
        {
            for big_endian in [false, true] {
                let o = EncodeOptions { layout, big_endian, ..g4 };
                let (f, d) = round(&r, &o);
                assert_eq!(d.raster, r, "{w} x {h} {layout:?}");
                let p = &d.header;
                assert_eq!(
                    (p.compression, p.photometric, p.bits_per_sample),
                    (Compression::Group4, Photometric::WhiteIsZero, 1)
                );
                if w == 2700 && layout == EncodeLayout::Strips {
                    // text compresses far below one bit per pixel
                    assert!((f.len() as u32) < w * h / 8 / 4, "{} bytes", f.len());
                }
            }
        }
    }
    // a random bilevel page (every kind of run and mode)
    let r = grey_of(333, 50, &[0, 255], 4);
    let (_, d) = round(&r, &g4);
    assert_eq!(d.raster, r);
    // all white and all black
    for v in [0u8, 255] {
        let r = Raster::from_bytes(100, 5, PixelFormat::GREY8, &[v; 500]).unwrap();
        assert_eq!(round(&r, &g4).1.raster, r);
    }
    // Group 4 needs a 1-bit page
    for r in [image(PixelFormat::GREY8, 8, 8, 1), grey_of(8, 8, &[0, 85], 1), image(PixelFormat::RGB8, 8, 8, 1)] {
        let e = tiff::encode(&r, &ImageMeta::default(), &g4).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
    }
    let bilevel = grey_of(8, 8, &[0, 255], 1);
    let e = tiff::encode(&bilevel, &ImageMeta::default(), &EncodeOptions { reduce: false, ..g4 }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    // 1-bit pages without Group 4 are BlackIsZero
    let (_, d) = round(&bilevel, &EncodeOptions::default());
    assert_eq!((d.header.photometric, d.header.bits_per_sample), (Photometric::BlackIsZero, 1));
}

#[test]
fn several_pages() {
    let a = image(PixelFormat::RGB8, 30, 20, 1);
    let b = grey_of(17, 40, &[0, 255], 2);
    let c = image(PixelFormat::RGBA_F32, 5, 5, 3);
    let ix = indexed(9, 9, 4, 4);
    let m = ImageMeta::default();
    let mut d_meta = ImageMeta::default();
    d_meta.text.push(TextEntry::new("Description", "page four"));
    for big_tiff in [BigTiff::Auto, BigTiff::Always] {
        for big_endian in [false, true] {
            let o = EncodeOptions { big_tiff, big_endian, ..EncodeOptions::default() };
            let f = tiff::encode_pages(&[(&a, &m), (&b, &m), (&c, &m), (&ix, &d_meta)], &o).unwrap();
            let ps = tiff::pages(&f).unwrap();
            assert_eq!(ps.len(), 4);
            for (i, p) in ps.iter().enumerate() {
                assert_eq!(p.page_number, Some((i as u16, 4)));
                assert_eq!(p.subfile_type, 2);
                assert_eq!(p.big_tiff, big_tiff == BigTiff::Always);
            }
            for (i, r) in [&a, &b, &c, &ix].into_iter().enumerate() {
                let d = tiff::decode_page(&f, i, &strict()).unwrap();
                assert!(d.warnings.is_empty());
                assert_eq!(&d.raster, r, "page {i}");
                assert_eq!(d.trailing_bytes, 0);
            }
            assert_eq!(tiff::decode_page(&f, 3, &strict()).unwrap().meta.text, d_meta.text);
        }
    }
    // one page: no page marks
    let p = tiff::probe(&tiff::encode(&a, &m, &EncodeOptions::default()).unwrap()).unwrap();
    assert_eq!((p.page_number, p.subfile_type), (None, 0));
    let e = tiff::encode_pages(&[], &EncodeOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
}

#[test]
fn same_bytes_for_any_thread_count() {
    let r = image(fmt(Mode::Rgb, Depth::U16), 400, 300, 8);
    let t = text_page(600, 400, 8);
    for (img, compression) in [
        (&r, Compression::None),
        (&r, Compression::PackBits),
        (&r, Compression::Lzw),
        (&r, Compression::Deflate),
        (&t, Compression::Group4),
    ] {
        for layout in [EncodeLayout::Strips, EncodeLayout::Tiles { width: 64, height: 64 }] {
            let o = |threads| EncodeOptions { compression, layout, threads, ..EncodeOptions::default() };
            let one = tiff::encode(img, &ImageMeta::default(), &o(1)).unwrap();
            for threads in [2, 3, 8, 0] {
                assert_eq!(tiff::encode(img, &ImageMeta::default(), &o(threads)).unwrap(), one, "{compression:?}");
            }
            assert_eq!(&tiff::decode(&one, &strict()).unwrap().raster, img);
        }
    }
}

/// A little-endian EXIF block: IFD0 (Orientation, Make, Model, Software), the EXIF directory (with an
/// interoperability directory) and the GPS directory.
fn exif_block(be: bool) -> Vec<u8> {
    let u16b = |v: u16| if be { v.to_be_bytes() } else { v.to_le_bytes() };
    let u32b = |v: u32| if be { v.to_be_bytes() } else { v.to_le_bytes() };
    let rat = |n: u32, d: u32| [u32b(n), u32b(d)].concat();
    // (tag, type, count, value, or the directory it points to)
    type E = (u16, u16, u32, Vec<u8>, Option<usize>);
    let dirs: Vec<Vec<E>> = vec![
        vec![
            (271, 2, 6, b"Maker\0".to_vec(), None),
            (272, 2, 4, b"M10\0".to_vec(), None),
            (274, 3, 1, u16b(6).to_vec(), None),
            (305, 2, 3, b"sw\0".to_vec(), None),
            (34665, 4, 1, vec![], Some(1)),
            (34853, 4, 1, vec![], Some(3)),
        ],
        vec![
            (33434, 5, 1, rat(1, 250), None),
            (34855, 3, 1, u16b(400).to_vec(), None),
            (37510, 7, 13, b"ASCII\0\0\0hello".to_vec(), None),
            (37377, 10, 1, [(-3i32 as u32).to_ne_bytes(), 1u32.to_ne_bytes()].concat(), None),
            (40965, 4, 1, vec![], Some(2)),
        ],
        vec![(1, 2, 4, b"R98\0".to_vec(), None), (2, 7, 4, b"0100".to_vec(), None)],
        vec![(1, 2, 2, b"N\0".to_vec(), None), (2, 5, 3, [rat(37, 1), rat(48, 1), rat(1234, 100)].concat(), None)],
    ];
    // fix the signed rational's byte order
    let mut dirs = dirs;
    dirs[1][3].3 = [u32b(-3i32 as u32), u32b(1)].concat();
    let size = |d: &Vec<E>| {
        2 + d.len() * 12
            + 4
            + d.iter().map(|e| if e.3.len() > 4 { e.3.len().next_multiple_of(2) } else { 0 }).sum::<usize>()
    };
    let mut at = vec![8usize];
    for d in &dirs[..dirs.len() - 1] {
        at.push(at.last().unwrap() + size(d));
    }
    let mut out = Vec::new();
    out.extend_from_slice(if be { b"MM\0*" } else { b"II*\0" });
    out.extend_from_slice(&u32b(8));
    for (i, d) in dirs.iter().enumerate() {
        let mut values_at = at[i] + 2 + d.len() * 12 + 4;
        let mut values = Vec::new();
        out.extend_from_slice(&u16b(d.len() as u16));
        for (t, typ, count, v, ptr) in d {
            out.extend_from_slice(&u16b(*t));
            out.extend_from_slice(&u16b(*typ));
            out.extend_from_slice(&u32b(*count));
            if let Some(p) = ptr {
                out.extend_from_slice(&u32b(at[*p] as u32));
            } else if v.len() <= 4 {
                let mut f = v.clone();
                f.resize(4, 0);
                out.extend_from_slice(&f);
            } else {
                out.extend_from_slice(&u32b(values_at as u32));
                values.extend_from_slice(v);
                if !v.len().is_multiple_of(2) {
                    values.push(0);
                }
                values_at += v.len().next_multiple_of(2);
            }
        }
        out.extend_from_slice(&u32b(0));
        out.extend_from_slice(&values);
    }
    out
}

fn full_meta() -> ImageMeta {
    let mut m = ImageMeta {
        icc: Some(IccProfile { name: String::new(), data: (0..300u32).map(|i| (i * 7) as u8).collect() }),
        density: Some(Density { x: 300, y: 150, unit: DensityUnit::Inch }),
        modified: Some(Timestamp { year: 2026, month: 11, day: 15, hour: 16, minute: 47, second: 5 }),
        orientation: Orientation::Rotate90,
        exif: Some(exif_block(false)),
        ..ImageMeta::default()
    };
    for (k, v) in [
        ("Description", "a test\nimage"),
        ("Author", "Ünïcode Åuthor"),
        ("Software", "brightkiln"),
        ("Copyright", "(c) nobody"),
    ] {
        m.text.push(TextEntry::new(k, v));
    }
    let mut x = TextEntry::new("XML:com.adobe.xmp", "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"></x:xmpmeta>");
    x.kind = TextKind::Utf8;
    m.text.push(x);
    m
}

#[test]
fn metadata_round_trips() {
    let r = image(PixelFormat::RGB8, 12, 8, 1);
    let keep = DecodeOptions { apply_orientation: false, ..strict() };
    let first = {
        let f = tiff::encode(&r, &full_meta(), &EncodeOptions::default()).unwrap();
        tiff::decode(&f, &keep).unwrap()
    };
    let m = &first.meta;
    let want = full_meta();
    assert_eq!(m.icc, want.icc);
    assert_eq!(m.text, want.text);
    assert_eq!(m.density, want.density);
    assert_eq!(m.modified, want.modified);
    assert_eq!(m.orientation, Orientation::Rotate90);
    let exif = m.exif.clone().unwrap();
    assert_ne!(exif, exif_block(false)); // rebuilt: the first directory holds only orientation, Make and Model
                                         // the decoder's own form comes back exactly, in every layout and for BigTIFF
    for big_tiff in [BigTiff::Auto, BigTiff::Always] {
        for layout in [EncodeLayout::Strips, EncodeLayout::Tiles { width: 16, height: 16 }] {
            let o = EncodeOptions { big_tiff, layout, ..EncodeOptions::default() };
            let f = tiff::encode(&r, m, &o).unwrap();
            let d = tiff::decode(&f, &keep).unwrap();
            assert!(d.warnings.is_empty());
            assert_eq!(d.meta, *m, "{big_tiff:?} {layout:?}");
            assert_eq!(d.raster, r);
        }
    }
    // the other byte order: the block comes back big-endian, and turns back into the same little-endian one
    let be = EncodeOptions { big_endian: true, ..EncodeOptions::default() };
    let d_be = tiff::decode(&tiff::encode(&r, m, &be).unwrap(), &keep).unwrap();
    assert_eq!(&d_be.meta.exif.as_ref().unwrap()[..4], b"MM\0*");
    let back = tiff::decode(&tiff::encode(&r, &d_be.meta, &EncodeOptions::default()).unwrap(), &keep).unwrap();
    assert_eq!(back.meta, *m);
    // a big-endian block in, the same result
    let mb = ImageMeta { exif: Some(exif_block(true)), ..full_meta() };
    let d = tiff::decode(&tiff::encode(&r, &mb, &EncodeOptions::default()).unwrap(), &keep).unwrap();
    assert_eq!(d.meta.exif.as_ref(), Some(&exif));
    // applying the orientation turns the image and keeps the EXIF orientation at 1
    let d = tiff::decode(&tiff::encode(&r, m, &EncodeOptions::default()).unwrap(), &DecodeOptions::default()).unwrap();
    assert_eq!((d.raster.width(), d.meta.orientation), (8, Orientation::Normal));
    // what is dropped
    let mut odd = ImageMeta {
        gamma: Some(45455),
        icc: Some(IccProfile { name: "named".into(), data: vec![1, 2, 3] }),
        exif: Some(vec![1, 2, 3]), // not a TIFF block
        density: Some(Density { x: 0, y: 5, unit: DensityUnit::Inch }),
        modified: Some(Timestamp { year: 2026, month: 13, day: 1, hour: 0, minute: 0, second: 0 }),
        ..ImageMeta::default()
    };
    odd.text.push(TextEntry::new("Title", "not a TIFF tag"));
    odd.text.push(TextEntry::new("Author", ""));
    odd.text.push(TextEntry::new("Author", "second"));
    odd.text.push(TextEntry::new("Author", "third"));
    odd.text.push(TextEntry::new("Copyright", "a\0b"));
    let d = tiff::decode(&tiff::encode(&r, &odd, &EncodeOptions::default()).unwrap(), &strict()).unwrap();
    assert!(d.warnings.is_empty());
    let texts: Vec<(&str, &str)> = d.meta.text.iter().map(|t| (t.key.as_str(), t.value.as_str())).collect();
    assert_eq!(texts, [("Author", "second"), ("Copyright", "a\nb")]);
    assert_eq!(d.meta.icc.unwrap().data, [1, 2, 3]);
    assert_eq!((d.meta.gamma, d.meta.exif, d.meta.density, d.meta.modified), (None, None, None, None));
    // densities in every unit
    for den in [
        Density { x: 11811, y: 5905, unit: DensityUnit::Meter },
        Density { x: 1, y: 2, unit: DensityUnit::Unknown },
        Density { x: 72, y: 72, unit: DensityUnit::Inch },
    ] {
        let m = ImageMeta { density: Some(den), ..ImageMeta::default() };
        let d = tiff::decode(&tiff::encode(&r, &m, &EncodeOptions::default()).unwrap(), &strict()).unwrap();
        assert_eq!(d.meta.density, Some(den));
    }
}

#[test]
fn option_errors() {
    let r = image(PixelFormat::RGB8, 8, 8, 1);
    let m = ImageMeta::default();
    let bad = [
        EncodeOptions { compression: Compression::OldJpeg, ..EncodeOptions::default() },
        EncodeOptions { compression: Compression::Group3, ..EncodeOptions::default() },
        EncodeOptions { compression: Compression::Ccitt1D, ..EncodeOptions::default() },
        EncodeOptions { compression: Compression::Other(9), ..EncodeOptions::default() },
        EncodeOptions { deflate_level: 10, ..EncodeOptions::default() },
        EncodeOptions { predictor: Some(Predictor::Other(4)), ..EncodeOptions::default() },
        EncodeOptions { predictor: Some(Predictor::Float), ..EncodeOptions::default() },
        EncodeOptions {
            compression: Compression::None,
            predictor: Some(Predictor::Horizontal),
            ..EncodeOptions::default()
        },
        EncodeOptions {
            compression: Compression::PackBits,
            predictor: Some(Predictor::Horizontal),
            ..EncodeOptions::default()
        },
        EncodeOptions { layout: EncodeLayout::StripRows(0), ..EncodeOptions::default() },
        EncodeOptions { layout: EncodeLayout::Tiles { width: 0, height: 16 }, ..EncodeOptions::default() },
        EncodeOptions { layout: EncodeLayout::Tiles { width: 24, height: 16 }, ..EncodeOptions::default() },
        EncodeOptions { layout: EncodeLayout::Tiles { width: 16, height: 65552 }, ..EncodeOptions::default() },
        EncodeOptions { compression: Compression::Group4, ..EncodeOptions::default() },
    ];
    for o in bad {
        let e = tiff::encode(&r, &m, &o).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid, "{o:?}");
    }
    // the horizontal predictor on 1-bit grey (reduce is skipped then), the float one on integers
    let bilevel = grey_of(8, 8, &[0, 255], 1);
    let o = EncodeOptions { predictor: Some(Predictor::Horizontal), ..EncodeOptions::default() };
    assert_eq!(round(&bilevel, &o).1.header.bits_per_sample, 8);
    // an empty raster
    if let Ok(empty) = Raster::new(0, 4, PixelFormat::RGB8) {
        assert_eq!(tiff::encode(&empty, &m, &EncodeOptions::default()).unwrap_err().kind, ErrorKind::Invalid);
    }
    // Deflate at every level reads back
    for deflate_level in 0..=9 {
        let o = EncodeOptions { compression: Compression::Deflate, deflate_level, ..EncodeOptions::default() };
        assert_eq!(round(&r, &o).1.raster, r);
    }
}

#[test]
fn save_and_open_through_the_file_api() {
    let dir = std::env::temp_dir().join(format!("bk_tiff_save_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let r = image(PixelFormat::RGBA16, 20, 9, 4);
    let mut m = ImageMeta::default();
    m.text.push(TextEntry::new("Artist", "ignored")); // not a key TIFF writes
    m.text.push(TextEntry::new("Author", "me"));
    for name in ["a.tif", "b.tiff"] {
        let path = dir.join(name);
        let o = imaging::EncodeOptions::for_path(&path).unwrap();
        assert_eq!(o.format(), imaging::Format::Tiff);
        imaging::save(&path, &r, &m, &o).unwrap();
        let back = imaging::open(&path, &OpenOptions::default()).unwrap();
        assert_eq!((back.format, &back.raster), (imaging::Format::Tiff, &r));
        assert_eq!(back.meta.text, vec![TextEntry::new("Author", "me")]);
    }
    let bytes = imaging::encode(&r, &m, &imaging::EncodeOptions::Tiff(EncodeOptions::default())).unwrap();
    assert_eq!(bytes, tiff::encode(&r, &m, &EncodeOptions::default()).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

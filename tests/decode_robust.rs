//! "Fuzz-lite": deterministic mutation of valid inputs. Decoders must return Err or a valid
//! surface, never panic, hang or over-allocate. (Real coverage-guided fuzzing lives in fuzz/.)
use brightkiln::{imageio, Color, Surface};
use std::ptr::null;
use std::time::{Duration, Instant};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(src: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut v = src.to_vec();
    for _ in 0..1 + rng.below(8) {
        if v.is_empty() {
            break;
        }
        match rng.below(4) {
            0 => {
                let i = rng.below(v.len());
                v[i] ^= 1 << rng.below(8);
            }
            1 => {
                let i = rng.below(v.len());
                v[i] = rng.next() as u8;
            }
            2 => v.truncate(rng.below(v.len())),
            _ => {
                let i = rng.below(v.len() + 1);
                v.insert(i, rng.next() as u8);
            }
        }
    }
    v
}

fn sample_png() -> Vec<u8> {
    let mut s = Surface::new(16, 12);
    s.fill(Color::new(30, 60, 90, 255));
    s.circle(8, 6, 4, Color::new(255, 0, 0, 255));
    imageio::encode_png(&s).unwrap()
}

#[test]
fn mutated_pngs_never_panic() {
    let base = sample_png();
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let t = Instant::now();
    let mut ok = 0;
    for _ in 0..4000 {
        if imageio::decode(&mutate(&base, &mut rng)).is_ok() {
            ok += 1;
        }
    }
    assert!(t.elapsed() < Duration::from_secs(60), "decoder too slow on mutated input");
    eprintln!("mutated PNGs decoding successfully: {ok}/4000");
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A PNG whose header claims enormous dimensions (valid CRC) must be refused by our limits.
#[test]
fn decompression_bomb_headers_are_refused() {
    let mut png = sample_png();
    for (w, h) in [(16385u32, 16385u32), (u32::MAX >> 1, 1 << 20), (1 << 30, 1 << 30)] {
        png[16..20].copy_from_slice(&w.to_be_bytes());
        png[20..24].copy_from_slice(&h.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        let t = Instant::now();
        assert!(imageio::decode(&png).is_err(), "{w}x{h} should be refused");
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn mutated_fonts_are_handled_by_the_ffi_boundary() {
    let ttf = include_bytes!("assets/DejaVuSans.ttf");
    let mut rng = Rng(0xDEADBEEFCAFEF00D);
    let mut loaded = 0;
    for _ in 0..150 {
        // mutate only the header/table directory region, where parsers are most fragile
        let mut v = ttf[..4096].to_vec();
        for _ in 0..1 + rng.below(6) {
            let i = rng.below(v.len());
            v[i] = rng.next() as u8;
        }
        unsafe {
            let mut f = std::ptr::null_mut();
            brightkiln::bk_font_load(v.as_ptr(), v.len(), &mut f);
            if !f.is_null() {
                loaded += 1;
                brightkiln::bk_font_free(f);
            }
        }
    }
    eprintln!("truncated/mutated fonts that still loaded: {loaded}/150");
    let _ = null::<u8>();
}

// ---------------------------------------------------------------------------------------------------------
// Fonts with broken metrics. These run with overflow checks on (debug builds, like the fuzzer), which is how a
// subtraction overflow inside the font library showed up as a panic.

mod font_metrics {
    use brightkiln::{Color, Font, Surface};

    const DEJAVU: &[u8] = include_bytes!("assets/DejaVuSans.ttf");

    /// What the fuzz target does with a font it manages to load.
    fn use_font(data: &[u8]) -> bool {
        match Font::from_bytes(data) {
            Ok(mut f) => {
                let mut s = Surface::new(64, 64);
                f.draw(&mut s, "Hello, fuzz!\nline 2", 0, 0, 20.0, Color::new(255, 255, 255, 255));
                let _ = f.measure("Hello", 20.0);
                true
            }
            Err(_) => false,
        }
    }

    /// Where a table's bytes start in an sfnt font file.
    fn table_offset(font: &[u8], tag: &[u8; 4]) -> Option<usize> {
        let n = u16::from_be_bytes([font[4], font[5]]) as usize;
        (0..n).find_map(|i| {
            let rec = 12 + i * 16;
            (&font[rec..rec + 4] == tag)
                .then(|| u32::from_be_bytes(font[rec + 8..rec + 12].try_into().unwrap()) as usize)
        })
    }

    #[test]
    fn the_input_the_fuzzer_found_is_refused_without_panicking() {
        // "OTTO" plus two bytes: a font header with no tables at all
        assert!(!use_font(&[0x4f, 0x54, 0x54, 0x4f, 0x74, 0x0a]));
    }

    #[test]
    fn a_real_font_still_loads_and_measures() {
        assert!(use_font(DEJAVU));
        let mut f = Font::from_bytes(DEJAVU).unwrap();
        assert!(f.measure("Hello", 20.0).0 > 20);
    }

    #[test]
    fn a_font_whose_metric_count_is_zero_is_refused() {
        let mut bad = DEJAVU.to_vec();
        let hhea = table_offset(&bad, b"hhea").expect("DejaVu has an hhea table");
        bad[hhea + 34] = 0;
        bad[hhea + 35] = 0; // numberOfHMetrics = 0
        assert!(!use_font(&bad));
    }

    #[test]
    fn a_font_without_horizontal_metrics_tables_is_refused() {
        for tag in [b"hhea", b"hmtx"] {
            let mut bad = DEJAVU.to_vec();
            let n = u16::from_be_bytes([bad[4], bad[5]]) as usize;
            let rec = (0..n).map(|i| 12 + i * 16).find(|r| &bad[*r..*r + 4] == tag).unwrap();
            bad[rec..rec + 4].copy_from_slice(b"xxxx"); // the table is no longer found under its name
            assert!(!use_font(&bad), "a font without {} must be refused", String::from_utf8_lossy(tag));
        }
    }

    #[test]
    fn damaging_the_font_header_and_metrics_never_panics() {
        let hhea = table_offset(DEJAVU, b"hhea").unwrap();
        let head = table_offset(DEJAVU, b"head").unwrap();
        let ranges = [0..400, hhea..hhea + 36, head..head + 54];
        for range in ranges {
            for i in range {
                for value in [0x00u8, 0xff, 0x01, 0x80] {
                    let mut data = DEJAVU.to_vec();
                    data[i] = value;
                    // may load or be refused; it must not panic
                    if std::panic::catch_unwind(|| use_font(&data)).is_err() {
                        panic!("byte {i} set to {value:#04x} makes the font code panic");
                    }
                }
            }
        }
    }
}

/// BMP and QOI files of several kinds (palette, RLE, bit fields, V5 with a profile; QOI RGB and RGBA), mutated:
/// their decoders and `imaging::decode` return errors or images, never panic, and stay fast.
#[test]
fn mutated_bmp_and_qoi_never_panic() {
    use brightkiln::imaging::{self, bmp, qoi, IccProfile, ImageMeta, Mode, OpenOptions, PixelFormat, Raster};
    let mut rng = Rng(0x2545F4914F6CDD1D);
    let mut rgba = Raster::new(19, 11, PixelFormat::RGBA8).unwrap();
    for y in 0..11 {
        for x in 0..19 {
            rgba.set_pixel(x, y, [x as f32 / 19.0, y as f32 / 11.0, 0.5, (x + y) as f32 / 30.0]);
        }
    }
    let idx: Vec<u8> = (0..19 * 11).map(|i| (i % 7) as u8).collect();
    let mut ix =
        Raster::from_bytes(19, 11, PixelFormat::new(Mode::Indexed, brightkiln::imaging::Depth::U8), &idx).unwrap();
    ix.set_palette((0..7).map(|i| [i * 30, 255 - i * 30, 9, 255]).collect()).unwrap();
    let meta = ImageMeta { icc: Some(IccProfile { name: String::new(), data: vec![7; 64] }), ..ImageMeta::default() };
    // a small RLE8 file: runs, an absolute run, a delta, end of line and end of bitmap
    let mut rle = b"BM\0\0\0\0\0\0\0\0".to_vec();
    let mut info = Vec::new();
    for v in [40u32, 6, 3] {
        info.extend_from_slice(&v.to_le_bytes());
    }
    info.extend_from_slice(&[1, 0, 8, 0]);
    for v in [1u32, 0, 0, 0, 3, 0] {
        info.extend_from_slice(&v.to_le_bytes());
    }
    let pal = [0u8, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0];
    let pixels = [3u8, 1, 0, 3, 2, 1, 2, 0, 0, 0, 0, 2, 1, 1, 2, 2, 0, 0, 6, 1, 0, 1];
    rle.extend_from_slice(&((14 + info.len() + pal.len()) as u32).to_le_bytes());
    rle.extend_from_slice(&info);
    rle.extend_from_slice(&pal);
    rle.extend_from_slice(&pixels);
    let bases = [
        bmp::encode(&rgba, &bmp::EncodeOptions::default()).unwrap(),
        bmp::encode_with(&rgba.convert(PixelFormat::RGB8, &Default::default()).unwrap(), &meta, &Default::default())
            .unwrap(),
        bmp::encode(&ix, &bmp::EncodeOptions::default()).unwrap(),
        rle,
        qoi::encode(&rgba).unwrap(),
        qoi::encode(&ix).unwrap(),
    ];
    let partial = OpenOptions { allow_partial: true, ..OpenOptions::default() };
    let t = Instant::now();
    let mut ok = 0;
    for (k, base) in bases.iter().enumerate() {
        assert!(imaging::decode(base, &OpenOptions::default()).is_ok(), "base {k}");
        for i in 0..1500u32 {
            let m = mutate(base, &mut rng);
            let o = if i.is_multiple_of(2) { OpenOptions::default() } else { partial };
            if imaging::decode(&m, &o).is_ok() {
                ok += 1;
            }
            let _ = bmp::decode(&m, &bmp::DecodeOptions { strict: true, ..Default::default() });
            let _ = qoi::decode(&m, &qoi::DecodeOptions { strict: true, ..Default::default() });
        }
    }
    assert!(t.elapsed() < Duration::from_secs(60), "decoders too slow on mutated input");
    eprintln!("mutated BMP/QOI files decoding successfully: {ok}/9000");
}

/// BMP and QOI headers claiming enormous sizes are refused by the limits before anything large is allocated.
#[test]
fn huge_bmp_and_qoi_headers_are_refused() {
    use brightkiln::imaging::{self, ErrorKind, OpenOptions};
    let mut bmp = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
    bmp.extend_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    bmp.extend_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    bmp.extend_from_slice(&[1, 0, 24, 0]);
    bmp.resize(54, 0);
    let mut qoi = b"qoif".to_vec();
    qoi.extend_from_slice(&u32::MAX.to_be_bytes());
    qoi.extend_from_slice(&u32::MAX.to_be_bytes());
    qoi.extend_from_slice(&[4, 0]);
    for f in [bmp, qoi] {
        let t = Instant::now();
        assert_eq!(imaging::decode(&f, &OpenOptions::default()).unwrap_err().kind, ErrorKind::Limit);
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}

#[path = "support/tiff_fix.rs"]
mod tiff_fix;

type MadeJpeg = (&'static str, &'static [u8], u16, (usize, usize), (usize, usize), bool, &'static [(usize, usize)]);

include!("support/tiff_libtiff_jpeg.rs");

/// TIFF files of several kinds (LZW + predictor strips, Deflate tiles, planar, a 4-bit palette, floats with the
/// float predictor, BigTIFF, several pages, metadata, CCITT Modified Huffman, Group 3 2D and Group 4 tiles, JPEG
/// strips and tiles made by libtiff), mutated: the decoder, `pages` and `imaging::decode` return errors or images,
/// never panic, and stay fast.
#[test]
fn mutated_tiff_never_panics() {
    use brightkiln::imaging::{self, tiff, OpenOptions};
    use tiff_fix::{
        deflate, fax, fpredict, hpredict, lzw, packbits, page, strips, text_rows, tiles, FaxKind, BE, BIG_BE, BIG_LE,
        LE, V,
    };
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let (w, h) = (21u32, 13u32);
    let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 7 % 251) as u8).collect();
    let rb = w as usize * 3;
    let mut bases = Vec::new();
    let mut p = page(w, h, 8, 3, 2).short(259, 5).short(317, 2).long(278, 4);
    p.units = strips(&rgb, rb, 4).into_iter().map(|s| lzw(&hpredict(LE, &s, rb, 3, 8))).collect();
    let p = p.tag(306, V::Ascii(b"2026:11:15 10:00:00\0".to_vec())).tag(282, V::Rational(vec![(72, 1)]));
    let p = p.tag(283, V::Rational(vec![(72, 1)])).short(274, 5).tag(34675, V::Undef(vec![3; 40]));
    bases.push(LE.build(&[p.clone(), p]));
    let mut t = page(w, h, 8, 3, 2).short(259, 8).long(322, 16).long(323, 16);
    t.tiled = true;
    t.units = tiles(&rgb, w as usize, h as usize, 3, 16, 16).into_iter().map(|t| deflate(&t)).collect();
    bases.push(BE.build(&[t.clone()]));
    bases.push(BIG_BE.build(&[t]));
    let mut pl = page(w, h, 8, 3, 2).short(259, 32773).short(284, 2).long(278, 7);
    pl.units = (0..3)
        .flat_map(|c| {
            let plane: Vec<u8> = rgb.iter().skip(c).step_by(3).copied().collect();
            strips(&plane, w as usize, 7).into_iter().map(|s| packbits(&s)).collect::<Vec<_>>()
        })
        .collect();
    bases.push(BIG_LE.build(&[pl]));
    let idx: Vec<u32> = (0..w * h).map(|i| i % 16).collect();
    let mut pal = page(w, h, 4, 1, 3).tag(320, V::Short((0..48).map(|i| i * 1300).collect()));
    pal.units = vec![LE.pack(&idx, w as usize, 4)];
    bases.push(LE.build(&[pal]));
    let vals: Vec<f32> = (0..w * h).map(|i| i as f32 / 9.0).collect();
    let mut fl = page(w, h, 32, 1, 1).short(259, 8).short(317, 3).short(339, 3);
    fl.units = vec![deflate(&fpredict(&vals, w as usize, 1))];
    bases.push(LE.build(&[fl]));
    // CCITT: Modified Huffman strips, Group 3 2D with fill bits (FillOrder 2), Group 4 tiles
    let bw = 40usize;
    let rows = text_rows(bw, 40, &mut tiff_fix::Rng(3));
    let mut mh = page(bw as u32, 40, 1, 1, 0).short(259, 2).long(278, 16);
    mh.units = rows.chunks(16).map(|c| fax(c, FaxKind::Mh).data).collect();
    bases.push(LE.build(&[mh]));
    let mut g3 = page(bw as u32, 40, 1, 1, 1).short(259, 3).long(292, 5).short(266, 2).long(278, 20);
    g3.units = rows
        .chunks(20)
        .map(|c| {
            fax(c, FaxKind::G3 { k: 4, eol: true, fill: true, rtc: true })
                .data
                .iter()
                .map(|b| b.reverse_bits())
                .collect()
        })
        .collect();
    bases.push(BE.build(&[g3]));
    let mut g4 = page(bw as u32, 40, 1, 1, 0).short(259, 4).long(322, 16).long(323, 16);
    g4.tiled = true;
    for ty in 0..3 {
        for tx in 0..3 {
            let t: Vec<Vec<bool>> = (0..16)
                .map(|y| {
                    (0..16)
                        .map(|x| rows.get(ty * 16 + y).and_then(|r| r.get(tx * 16 + x)).copied().unwrap_or(false))
                        .collect()
                })
                .collect();
            g4.units.push(fax(&t, FaxKind::G4 { eofb: true }).data);
        }
    }
    bases.push(LE.build(&[g4]));
    // JPEG: YCbCr 2 x 2 strips, RGB tiles, CMYK strips
    for &(name, file, ..) in LIBTIFF_JPEG {
        if matches!(name, "rgb_17x9_jpeg.tif" | "rgb_40x40_jpegrawtiles.tif" | "jpeg_CMYK_17x9_0.tif") {
            bases.push(file.to_vec());
        }
    }
    assert_eq!(bases.len(), 12);
    let partial = OpenOptions { allow_partial: true, ..OpenOptions::default() };
    let strict = tiff::DecodeOptions { strict: true, ..tiff::DecodeOptions::default() };
    let t = Instant::now();
    let mut ok = 0;
    for (k, base) in bases.iter().enumerate() {
        assert!(imaging::decode(base, &OpenOptions::default()).is_ok(), "base {k}");
        for i in 0..1500u32 {
            let m = mutate(base, &mut rng);
            let o = if i.is_multiple_of(2) { OpenOptions::default() } else { partial };
            if imaging::decode(&m, &o).is_ok() {
                ok += 1;
            }
            let _ = tiff::decode(&m, &strict);
            let _ = tiff::decode_page(&m, 1, &tiff::DecodeOptions::default());
            let _ = tiff::pages(&m);
        }
    }
    assert!(t.elapsed() < Duration::from_secs(60), "decoder too slow on mutated input");
    eprintln!("mutated TIFF files decoding successfully: {ok}/{}", bases.len() * 1500);
}

/// TIFF pages claiming enormous sizes, strip counts or tiles are refused before anything large is allocated.
#[test]
fn huge_tiff_headers_are_refused() {
    use brightkiln::imaging::{self, ErrorKind, OpenOptions};
    use tiff_fix::{page, LE};
    let mut big = page(0x7FFF_FFFF, 0x7FFF_FFFF, 8, 3, 2);
    big.units = vec![vec![0; 8]];
    // a million strips needed, one in the file
    let mut many = page(16, 1_000_000, 8, 1, 1).long(278, 1);
    many.units = vec![vec![0; 16]];
    for f in [LE.build(&[big]), LE.build(&[many])] {
        let t = Instant::now();
        let e = imaging::decode(&f, &OpenOptions::default()).unwrap_err();
        assert!(matches!(e.kind, ErrorKind::Limit | ErrorKind::Format), "{e}");
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}

#[path = "support/webp_fix.rs"]
mod webp_fix;
#[path = "support/webp_vp8_fix.rs"]
mod webp_vp8_fix;

mod webp_libwebp {
    include!("support/webp_libwebp.rs");
}

/// WebP files: hand-built streams using every VP8L feature (each transform, the colour cache, LZ77 with both kinds
/// of distance, a meta prefix-code image, normal codes with max_symbol), VP8X files with metadata, an animated file
/// and the libwebp-made files, mutated: the decoder, `probe` and `imaging::decode` return errors or images, never
/// panic, and stay fast.
#[test]
fn mutated_webp_never_panics() {
    use brightkiln::imaging::{self, webp, OpenOptions};
    use webp_fix::{
        anim, anmf, palette_art, photo, riff, simple, vp8l, vp8x, Entropy, Form, Groups, Modes, Opts, ALPHA, ANIM,
        EXIF, ICC, T, XMP,
    };
    let img = photo(23, 17, true, 1);
    let art = palette_art(21, 13, 11, true, 2);
    let pred = T::Predictor { bits: 2, modes: Modes::Cycle((0..14).collect()) };
    let s = |im, o: Opts| vp8l(im, &o).0;
    let full = s(
        &img,
        Opts {
            transforms: vec![T::SubtractGreen, pred.clone(), T::Color { bits: 2, k: (5, 6, 7) }],
            main: Entropy { cache_bits: 3, ..Entropy::default() },
            groups: Some(Groups { bits: 2, index: vec![0, 2, 3] }),
            ..Opts::default()
        },
    );
    let normal = s(
        &img,
        Opts {
            main: Entropy { form: Form::Normal, max_symbol: true, plane: false, ..Entropy::default() },
            ..Opts::default()
        },
    );
    let pal = s(&art, Opts { transforms: vec![T::Palette, pred], ..Opts::default() });
    let small =
        s(&palette_art(9, 5, 3, false, 3), Opts { transforms: vec![T::Palette], alpha: false, ..Opts::default() });
    let exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
    let mut bases = vec![
        simple(&full),
        simple(&normal),
        simple(&pal),
        riff(&[
            (b"VP8X", &vp8x(ICC | EXIF | XMP | ALPHA, 23, 17)),
            (b"ICCP", &[3; 40]),
            (b"VP8L", &full),
            (b"EXIF", &exif),
            (b"XMP ", b"<x/>"),
        ]),
        riff(&[
            (b"VP8X", &vp8x(ANIM | ALPHA, 30, 20)),
            (b"ANIM", &anim()),
            (b"ANMF", &anmf(2, 4, 9, 5, &[(b"VP8L", &small)])),
            (b"ANMF", &anmf(0, 0, 21, 13, &[(b"VP8L", &pal)])),
        ]),
    ];
    bases.extend(webp_libwebp::FILES.iter().map(|f| f.1.to_vec()));
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let partial = OpenOptions { allow_partial: true, ..OpenOptions::default() };
    let strict = webp::DecodeOptions { strict: true, threads: 2, ..Default::default() };
    let t = Instant::now();
    let mut ok = 0;
    for (k, base) in bases.iter().enumerate() {
        assert!(imaging::decode(base, &OpenOptions::default()).is_ok(), "base {k}");
        for i in 0..1000u32 {
            let m = mutate(base, &mut rng);
            let o = if i.is_multiple_of(2) { OpenOptions::default() } else { partial };
            if imaging::decode(&m, &o).is_ok() {
                ok += 1;
            }
            let _ = webp::decode(&m, &strict);
            let _ = webp::probe(&m);
        }
    }
    assert!(t.elapsed() < Duration::from_secs(90), "decoder too slow on mutated input");
    eprintln!("mutated WebP files decoding successfully: {ok}/{}", bases.len() * 1000);
}

/// WebP files claiming sizes over the limits are refused before anything large is allocated.
#[test]
fn huge_webp_headers_are_refused() {
    use brightkiln::imaging::{self, webp, ErrorKind, Limits, OpenOptions};
    use webp_fix::{riff, simple, vp8x, BitW};
    // the largest VP8L image (16384 x 16384) with smaller limits, and a VP8X canvas of 2^24 x 2^7
    let mut bw = BitW::default();
    bw.put(0x2F, 8);
    bw.put(16383, 14);
    bw.put(16383, 14);
    bw.put(0, 4);
    bw.put(0, 8);
    let big = simple(&bw.finish());
    let limits = Limits { max_pixels: 1 << 24, ..Limits::default() };
    let e = webp::decode(&big, &webp::DecodeOptions { limits, ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    let canvas = riff(&[(b"VP8X", &vp8x(0, 1 << 24, 1 << 7)), (b"VP8L", &[0x2F, 0, 0, 0, 0])]);
    let t = Instant::now();
    let e = imaging::decode(&canvas, &OpenOptions::default()).unwrap_err();
    assert!(matches!(e.kind, ErrorKind::Limit | ErrorKind::Format), "{e}");
    assert!(t.elapsed() < Duration::from_secs(1));
    // a transform's sub-image is checked too: a predictor image of 16384 x 16384 blocks is never asked for, but
    // the main image's size is, before the transforms are read
    let mut bw = BitW::default();
    bw.put(0x2F, 8);
    bw.put(16383, 14);
    bw.put(16383, 14);
    bw.put(0, 4);
    bw.put(1, 1);
    bw.put(0, 2);
    bw.put(0, 3);
    let pred = simple(&bw.finish());
    let e = webp::decode(&pred, &webp::DecodeOptions { limits, ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
}

/// Lossy WebP files: frames from the test-side writer (segments, both filters with deltas, four partitions,
/// probability updates, skipped macroblocks, every mode), with raw and VP8L-compressed ALPH chunks, an animated
/// file and the libwebp-made lossy files, mutated: errors or images, never a panic.
#[test]
fn mutated_lossy_webp_never_panics() {
    use brightkiln::imaging::{self, webp, OpenOptions};
    use webp_fix::{anim, anmf, photo, riff, vp8x, ALPHA, ANIM};
    use webp_vp8_fix::{alph, encode, lossy, lossy_alpha, write, Deltas, EncOpts, Filt};
    let img = photo(37, 29, false, 4);
    let normal = EncOpts {
        segments: true,
        parts: 2,
        filt: Filt {
            simple: false,
            level: 30,
            sharpness: 3,
            deltas: Some(Deltas { update: true, refs: [Some(4); 4], modes: [Some(-6); 4] }),
        },
        ..EncOpts::default()
    };
    let simple_f =
        EncOpts { q: 90, filt: Filt { simple: true, level: 50, sharpness: 0, deltas: None }, ..EncOpts::default() };
    let (a, _, _) = write(&encode(&img, &normal));
    let (b, _, _) = write(&encode(&img, &simple_f));
    let plane: Vec<u8> = (0..37 * 29).map(|i| (i * 7 % 256) as u8).collect();
    let raw = alph(&plane, 37, 29, 0, 3, 1, &Default::default());
    let comp = alph(&plane, 37, 29, 1, 1, 0, &Default::default());
    let frame = anmf(2, 2, 37, 29, &[(b"ALPH", &comp), (b"VP8 ", &a)]);
    let mut bases = vec![
        lossy(&a),
        lossy(&b),
        lossy_alpha(&a, &raw, 37, 29),
        lossy_alpha(&b, &comp, 37, 29),
        riff(&[(b"VP8X", &vp8x(ANIM | ALPHA, 41, 33)), (b"ANIM", &anim()), (b"ANMF", &frame)]),
    ];
    bases.extend(webp_libwebp::LOSSY.iter().map(|f| f.1.to_vec()));
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let partial = OpenOptions { allow_partial: true, ..OpenOptions::default() };
    let nofancy = webp::DecodeOptions { strict: true, fancy_upsampling: false, threads: 2, ..Default::default() };
    let t = Instant::now();
    let mut ok = 0;
    for (k, base) in bases.iter().enumerate() {
        assert!(imaging::decode(base, &OpenOptions::default()).is_ok(), "base {k}");
        for i in 0..1000u32 {
            let m = mutate(base, &mut rng);
            let o = if i.is_multiple_of(2) { OpenOptions::default() } else { partial };
            if imaging::decode(&m, &o).is_ok() {
                ok += 1;
            }
            let _ = webp::decode(&m, &nofancy);
            let _ = webp::probe(&m);
        }
    }
    assert!(t.elapsed() < Duration::from_secs(90), "decoder too slow on mutated input");
    eprintln!("mutated lossy WebP files decoding successfully: {ok}/{}", bases.len() * 1000);
}

/// Lossy files over the limits are refused before the frame is allocated; a frame cut short after its header only
/// fills the rows it decodes.
#[test]
fn huge_lossy_webp_headers_are_refused() {
    use brightkiln::imaging::{webp, ErrorKind, Limits};
    use webp_vp8_fix::{lossy, write, Frame, Luma, Mb};
    let (mut p, _, _) = write(&Frame::uniform(16, 16, Mb::new(Luma::I16(0), 0)));
    p[6..10].copy_from_slice(&[0xFF, 0x3F, 0xFF, 0x3F]);
    let file = lossy(&p);
    let limits = Limits { max_pixels: 1 << 24, ..Limits::default() };
    let e = webp::decode(&file, &webp::DecodeOptions { limits, ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    let t = Instant::now();
    let e = webp::decode(&file, &webp::DecodeOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Format, "{e}");
    assert!(t.elapsed() < Duration::from_secs(1));
}

#[test]
fn webp_encoding_never_panics() {
    use brightkiln::imaging::{webp, ColorSpace, Depth, ImageMeta, Mode, PixelFormat, Raster};
    let mut rng = Rng(77);
    let fmts = [
        PixelFormat::new(Mode::Grey, Depth::U8),
        PixelFormat::new(Mode::GreyAlpha, Depth::U8),
        PixelFormat::RGB8,
        PixelFormat::RGBA8,
        PixelFormat::new(Mode::Indexed, Depth::U8),
        PixelFormat::RGBA16,
        PixelFormat::new(Mode::Rgb, Depth::F32).with_space(ColorSpace::Linear),
        PixelFormat::new(Mode::Cmyk, Depth::U8),
    ];
    for round in 0..160u32 {
        let fmt = fmts[rng.below(fmts.len())];
        let (w, h) = (rng.below(40) as u32, rng.below(30) as u32);
        let Ok(mut r) = Raster::new(w, h, fmt) else { continue };
        let n = w as usize * h as usize * fmt.bytes_per_pixel();
        // flat areas, a few colours or noise
        let kind = rng.below(3);
        let mut bytes: Vec<u8> = (0..n)
            .map(|i| match kind {
                0 => (i / 97) as u8,
                1 => [0u8, 255, 17, 128][rng.below(4)],
                _ => rng.next() as u8,
            })
            .collect();
        if fmt.depth == Depth::F32 {
            for c in bytes.as_chunks_mut::<4>().0 {
                *c = (rng.below(1000) as f32 / 999.0).to_le_bytes();
            }
        }
        if let Ok(x) = Raster::from_bytes(w, h, fmt, &bytes) {
            r = x;
        }
        if fmt.mode == Mode::Indexed {
            // palettes shorter than the indices used, empty, or full
            let k = rng.below(258);
            let _ = r.set_palette((0..k).map(|i| [i as u8, 3, 7, (i * 31) as u8]).collect());
        }
        let o = webp::EncodeOptions {
            effort: rng.below(11) as u8,
            exact: rng.below(2) == 0,
            reduce: rng.below(3) != 0,
            threads: rng.below(3),
            ..Default::default()
        };
        match webp::encode(&r, &ImageMeta::default(), &o) {
            Ok(f) => {
                let d = webp::decode(&f, &Default::default()).unwrap_or_else(|e| panic!("round {round}: {e}"));
                assert_eq!((d.raster.width(), d.raster.height()), (w, h));
            }
            Err(e) => assert!(w == 0 || h == 0 || o.effort > 9, "round {round}: {e}"),
        }
    }
}

/// GIF files (still, interlaced, with metadata, and animations with every disposal and local tables), mutated:
/// `gif::decode`, `gif::decode_animated` and composing what they read return errors or images, never panic, and
/// stay fast.
#[test]
fn mutated_gif_never_panics() {
    use brightkiln::imaging::{
        gif, AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, Dispose, IccProfile, ImageMeta, Limits,
        PixelFormat, Raster, TextEntry,
    };
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut rgba = Raster::new(23, 13, PixelFormat::RGBA8).unwrap();
    for y in 0..13 {
        for x in 0..23 {
            rgba.set_pixel(x, y, [x as f32 / 23.0, y as f32 / 13.0, 0.5, if (x + y) % 5 == 0 { 0.0 } else { 1.0 }]);
        }
    }
    let mut meta =
        ImageMeta { icc: Some(IccProfile { name: String::new(), data: vec![3; 40] }), ..ImageMeta::default() };
    meta.text.push(TextEntry::new("Comment", "kiln"));
    meta.text.push(TextEntry::new("XML:com.adobe.xmp", "<x/>"));
    let mut anim = AnimatedRaster::new(23, 13);
    anim.plays = 0;
    anim.frames.push(AnimFrame::new(rgba.clone(), Delay::from_ms(30)));
    for (k, d) in [Dispose::None, Dispose::Background, Dispose::Previous].into_iter().enumerate() {
        let mut f = Raster::new(7, 5, PixelFormat::RGBA8).unwrap();
        f.fill([0.2 * k as f32, 1.0, 0.0, 1.0]);
        anim.frames.push(AnimFrame {
            x: 3 * k as u32,
            y: k as u32,
            dispose: d,
            blend: Blend::Over,
            ..AnimFrame::new(f, Delay::from_ms(40))
        });
    }
    let bases = [
        gif::encode(&rgba, &meta, &Default::default()).unwrap(),
        gif::encode(&rgba, &ImageMeta::default(), &gif::EncodeOptions { interlace: true, ..Default::default() })
            .unwrap(),
        gif::encode_animated(&anim, &Default::default()).unwrap(),
        gif::encode_animated(&anim, &gif::EncodeOptions { tables: gif::Tables::Local, ..Default::default() }).unwrap(),
    ];
    let small = Limits { max_pixels: 1 << 20, ..Limits::default() };
    let opts = [
        gif::DecodeOptions { limits: small, ..Default::default() },
        gif::DecodeOptions { limits: small, allow_partial: true, ..Default::default() },
        gif::DecodeOptions { limits: small, strict: true, expand_palette: true, ..Default::default() },
    ];
    let t = Instant::now();
    let mut ok = 0;
    for (k, base) in bases.iter().enumerate() {
        assert!(gif::decode_animated(base, &opts[0]).is_ok(), "base {k}");
        for i in 0..1500u32 {
            let m = mutate(base, &mut rng);
            let o = &opts[i as usize % 3];
            let _ = gif::decode(&m, o);
            let _ = gif::header(&m);
            if let Ok(a) = gif::decode_animated(&m, o) {
                ok += 1;
                for c in a.animation.canvases(&ComposeOptions::default()).unwrap() {
                    c.unwrap();
                }
            }
        }
    }
    assert!(t.elapsed() < Duration::from_secs(60), "GIF decoder too slow on mutated input");
    eprintln!("mutated GIF files decoding successfully: {ok}/6000");
}

/// GIF files claiming enormous screens and frames are refused before anything large is allocated.
#[test]
fn huge_gif_headers_are_refused() {
    use brightkiln::imaging::{self, gif, ErrorKind, Limits, OpenOptions};
    let mut f = b"GIF89a\xFF\xFF\xFF\xFF\x80\0\0\0\0\0\xFF\xFF\xFF".to_vec();
    f.extend_from_slice(&[0x2C, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 2, 2, 0x4C, 1, 0]);
    let t = Instant::now();
    assert_eq!(imaging::decode(&f, &OpenOptions::default()).unwrap_err().kind, ErrorKind::Limit);
    assert_eq!(imaging::decode_animated(&f, &OpenOptions::default()).unwrap_err().kind, ErrorKind::Limit);
    // many frames, each small but adding up
    let mut many = b"GIF89a\x10\0\x10\0\x80\0\0\0\0\0\xFF\xFF\xFF".to_vec();
    for _ in 0..2000 {
        many.extend_from_slice(&[0x2C, 0, 0, 0, 0, 0x10, 0, 0x10, 0, 0, 2, 2, 0x4C, 1, 0]);
    }
    many.push(0x3B);
    // (each frame's data is one pixel, so partial frames are allowed)
    let limits = Limits { max_animation_bytes: 100_000, ..Limits::default() };
    let o = gif::DecodeOptions { limits, allow_partial: true, ..Default::default() };
    assert_eq!(gif::decode_animated(&many, &o).unwrap_err().kind, ErrorKind::Limit);
    assert!(t.elapsed() < Duration::from_secs(2));
}

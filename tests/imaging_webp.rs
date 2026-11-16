//! Lossless WebP decoding: streams built by hand with the test-side writer (each feature checked to be really used),
//! files made by libwebp, metadata, animation, damage and the `image` crate as a second reader.

#[path = "support/webp_fix.rs"]
mod webp_fix;

use brightkiln::imaging::{self, webp, ErrorKind, Format, Limits, Mode, OpenOptions, Orientation, PixelFormat};
use webp_fix::*;

fn opts() -> webp::DecodeOptions {
    webp::DecodeOptions::default()
}

fn dec(file: &[u8]) -> webp::Decoded {
    webp::decode(file, &opts()).unwrap_or_else(|e| panic!("{e}"))
}

/// The pixels as RGBA bytes, whatever the raster's mode.
fn rgba(d: &webp::Decoded) -> Vec<u8> {
    d.raster.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes()
}

/// Encodes `img` with `o`, decodes it and checks the pixels (RGBA with the alpha hint, RGB without).
fn roundtrip(img: &Img, o: &Opts) -> (Stats, webp::Decoded) {
    let (stream, st) = vp8l(img, o);
    let d = dec(&simple(&stream));
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!((d.raster.width(), d.raster.height()), (img.w, img.h));
    if o.alpha {
        assert_eq!(rgba(&d), img.rgba(), "{st:?}");
    } else {
        let rgb = d.raster.convert(PixelFormat::RGB8, &Default::default()).unwrap().to_bytes();
        assert_eq!(rgb, img.rgb(), "{st:?}");
    }
    (st, d)
}

fn all_modes() -> Modes {
    Modes::Cycle((0..14).collect())
}

#[test]
fn each_transform_alone_and_together() {
    let img = photo(37, 23, true, 1);
    let art = palette_art(29, 17, 40, true, 2);
    let pred = |bits| T::Predictor { bits, modes: all_modes() };
    let color = |bits| T::Color { bits, k: (3, 200, 77) };
    let cases: Vec<(&Img, Vec<T>, Vec<u8>)> = vec![
        (&img, vec![], vec![]),
        (&img, vec![pred(2)], vec![0]),
        (&img, vec![color(3)], vec![1]),
        (&img, vec![T::SubtractGreen], vec![2]),
        (&art, vec![T::Palette], vec![3]),
        // libwebp's order, and others
        (&img, vec![T::SubtractGreen, pred(3), color(2)], vec![2, 0, 1]),
        (&img, vec![color(4), T::SubtractGreen, pred(2)], vec![1, 2, 0]),
        (&img, vec![pred(4), color(2), T::SubtractGreen], vec![0, 1, 2]),
        (&art, vec![T::Palette, pred(2)], vec![3, 0]),
        (&art, vec![T::Palette, T::SubtractGreen, color(2), pred(3)], vec![3, 2, 1, 0]),
    ];
    for (im, ts, want) in cases {
        let o = Opts { transforms: ts, ..Opts::default() };
        let (st, d) = roundtrip(im, &o);
        assert_eq!(st.transforms, want);
        let indexed = want.first() == Some(&3);
        assert_eq!(d.raster.format().mode == Mode::Indexed, indexed, "{want:?}");
    }
}

#[test]
fn every_predictor_mode_and_block_size() {
    let img = photo(70, 41, true, 3);
    for bits in [2, 3, 5, 9] {
        let o = Opts { transforms: vec![T::Predictor { bits, modes: all_modes() }], ..Opts::default() };
        let (st, _) = roundtrip(&img, &o);
        let blocks = 70usize.div_ceil(1 << bits) * 41usize.div_ceil(1 << bits);
        let want = if blocks >= 14 { 14 } else { blocks };
        assert_eq!(st.modes[..14].iter().filter(|&&n| n > 0).count(), want, "bits {bits}: {:?}", st.modes);
    }
    // the spec's blocks are rows of whole blocks: every mode alone, on an image whose right edge is mid-block
    for m in 0..14 {
        let o = Opts { transforms: vec![T::Predictor { bits: 2, modes: Modes::All(m) }], ..Opts::default() };
        let (st, _) = roundtrip(&photo(13, 9, true, m as u64), &o);
        assert!(st.modes[m as usize] > 0);
    }
}

#[test]
fn undefined_predictor_modes_are_black_with_a_warning() {
    let img = photo(20, 12, true, 4);
    let o =
        Opts { transforms: vec![T::Predictor { bits: 2, modes: Modes::Cycle(vec![14, 15, 1]) }], ..Opts::default() };
    let (stream, st) = vp8l(&img, &o);
    assert!(st.modes[14] > 0 && st.modes[15] > 0);
    let file = simple(&stream);
    let d = dec(&file);
    assert_eq!(rgba(&d), img.rgba());
    assert_eq!(d.warnings.len(), 1);
    assert!(d.warnings[0].message.contains("predictor mode 14 or 15"), "{}", d.warnings[0]);
    let e = webp::decode(&file, &webp::DecodeOptions { strict: true, ..opts() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Format);
}

#[test]
fn colour_cache_of_every_size() {
    let img = palette_art(61, 19, 90, true, 5);
    for bits in 1..=11 {
        let main = Entropy { cache_bits: bits, lz: Lz::None, ..Entropy::default() };
        let o = Opts { main, ..Opts::default() };
        let (st, _) = roundtrip(&img, &o);
        assert!(st.cache_hits > 0, "{bits} bits");
        assert_eq!(st.cache_bits, vec![bits]);
    }
    // sub-images may have their own cache
    let sub = Entropy { cache_bits: 2, lz: Lz::None, ..Entropy::default() };
    let o = Opts {
        transforms: vec![T::Predictor { bits: 2, modes: Modes::Cycle(vec![1, 2, 1, 2, 3]) }],
        sub,
        ..Opts::default()
    };
    let (st, _) = roundtrip(&photo(40, 40, false, 6), &o);
    assert_eq!(st.cache_bits, vec![2, 0]);
    assert!(st.cache_hits > 0);
}

#[test]
fn copies_with_distance_codes_and_long_overlapping_spans() {
    // rows repeat (a copy from the row above) and runs repeat (overlapping copies)
    let img =
        Img::new(97, 70, |x, y| if y % 9 == 8 { 0xFF00_0000 | (x * 2) } else { 0xFF10_2030 + ((x / 5) % 3) * 0x0101 });
    let (st, _) = roundtrip(&img, &Opts::default());
    assert!(st.plane_copies > 0 && st.overlapping_copies > 0, "{st:?}");
    let plain = Opts { main: Entropy { plane: false, ..Entropy::default() }, ..Opts::default() };
    let (st, _) = roundtrip(&img, &plain);
    assert!(st.far_copies > 0 && st.plane_copies == 0, "{st:?}");
    // a flat image: copies of the longest length (4096)
    let flat = Img::new(300, 50, |_, _| 0x8011_2233);
    let (st, _) = roundtrip(&flat, &Opts::default());
    assert_eq!(st.longest_copy, 4096);
    // narrow images: short distance codes that reach left of the image are clamped to 1
    for w in [1, 2, 3] {
        let img = Img::new(w, 40, |x, y| 0xFF00_0000 | (((x + y / 3) % 2) * 0x00FF_0000));
        let (st, _) = roundtrip(&img, &Opts::default());
        assert!(st.plane_copies > 0, "width {w}");
    }
}

#[test]
fn meta_prefix_image_with_unused_groups() {
    let img = photo(50, 33, true, 7);
    for (bits, index) in [(2, vec![0, 1, 2, 3]), (3, vec![0, 2, 5]), (4, vec![1]), (9, vec![0, 1])] {
        let groups = Some(Groups { bits, index: index.clone() });
        let o = Opts { groups, main: Entropy { cache_bits: 4, ..Entropy::default() }, ..Opts::default() };
        let (st, _) = roundtrip(&img, &o);
        // the writer's map: block (bx, by) uses index[(bx + 3 * by) % len]
        let (mw, mh) = (50usize.div_ceil(1 << bits), 33usize.div_ceil(1 << bits));
        let map: Vec<u32> = (0..mw * mh).map(|i| index[(i % mw + 3 * (i / mw)) % index.len()]).collect();
        let used = map.iter().collect::<std::collections::HashSet<_>>().len() as u32;
        assert_eq!(st.groups, *map.iter().max().unwrap() + 1);
        assert_eq!(st.groups_used, used, "{index:?}");
    }
    // groups that no block uses are written (and must be valid) but not kept
    let o = Opts { groups: Some(Groups { bits: 2, index: vec![0, 2, 5] }), ..Opts::default() };
    let (st, _) = roundtrip(&img, &o);
    assert_eq!((st.groups, st.groups_used), (6, 3));
}

#[test]
fn every_palette_packing_width() {
    for (n, wbits) in [(1, 3), (2, 3), (3, 2), (4, 2), (5, 1), (16, 1), (17, 0), (200, 0), (256, 0)] {
        for alpha in [false, true] {
            let img = palette_art(37, 20 + n % 3, n, alpha, n as u64);
            let o = Opts { transforms: vec![T::Palette], alpha, ..Opts::default() };
            let (st, d) = roundtrip(&img, &o);
            assert_eq!(st.wbits, Some(wbits), "{n} colours");
            assert_eq!(d.raster.format().mode, Mode::Indexed);
            assert_eq!(d.raster.format().depth, imaging::Depth::U8);
            // the palette is the table in order of first appearance, opaque without the alpha hint
            let mut table: Vec<u32> = Vec::new();
            for &v in &img.px {
                if !table.contains(&v) {
                    table.push(v);
                }
            }
            let want: Vec<[u8; 4]> = table
                .iter()
                .map(|&v| [(v >> 16) as u8, (v >> 8) as u8, v as u8, if alpha { (v >> 24) as u8 } else { 255 }])
                .collect();
            assert_eq!(d.raster.palette(), &want[..]);
            let ex = webp::decode(&simple(&vp8l(&img, &o).0), &webp::DecodeOptions { expand_palette: true, ..opts() })
                .unwrap();
            assert_eq!(ex.raster.format(), PixelFormat::RGBA8);
            assert_eq!(ex.raster.to_bytes(), rgba(&d));
        }
    }
}

#[test]
fn indices_past_the_colour_table_are_transparent_black() {
    // 3 colours pack 4 to a byte (2 bits): index 3 is past the table
    let table = [0xFF11_2233, 0x8044_5566, 0x0077_8899];
    let idx: Vec<u8> = (0..30).map(|i| (i % 4) as u8).collect();
    let (s, st) = vp8l_indexed(6, 5, &table, &idx, &Opts::default());
    assert_eq!(st.wbits, Some(2));
    let d = dec(&simple(&s));
    assert_eq!(
        d.raster.palette(),
        &[[0x11, 0x22, 0x33, 0xFF], [0x44, 0x55, 0x66, 0x80], [0x77, 0x88, 0x99, 0], [0; 4]]
    );
    assert_eq!(d.raster.to_bytes(), idx);
    // 20 colours, one byte per pixel: index 250 is past the table, so the palette goes up to it
    let table: Vec<u32> = (0..20).map(|i| 0xFF00_0000 | (i * 0x0001_0307)).collect();
    let idx: Vec<u8> = vec![0, 5, 250, 19, 7, 7];
    let d = dec(&simple(&vp8l_indexed(3, 2, &table, &idx, &Opts::default()).0));
    assert_eq!(d.raster.palette().len(), 251);
    assert_eq!(d.raster.palette()[250], [0; 4]);
    assert_eq!(d.raster.palette()[20], [0; 4]);
    assert_eq!(d.raster.to_bytes(), idx);
}

#[test]
fn simple_and_normal_prefix_codes() {
    // two colours: simple codes (one and two symbols, 1-bit and 8-bit first symbols)
    let two = Img::new(9, 4, |x, y| if (x + y) % 3 == 0 { 0xFF00_0001 } else { 0xFF00_0100 });
    let none = Entropy { lz: Lz::None, ..Entropy::default() };
    let (st, _) = roundtrip(&two, &Opts { main: none, ..Opts::default() });
    assert!(st.simple_codes >= 5 && st.normal_codes == 0, "{st:?}");
    let normal = Entropy { form: Form::Normal, ..none };
    let (st, _) = roundtrip(&two, &Opts { main: normal, sub: normal, ..Opts::default() });
    assert!(st.simple_codes == 0 && st.single_normal > 0, "{st:?}");
    // every green value once: all lengths 8, so the code lengths start with a repeat of the initial 8
    let all = Img::new(256, 3, |x, y| 0xFF00_0000 | (((x + 85 * y) & 0xFF) << 8));
    let (st, _) = roundtrip(&all, &Opts { main: none, ..Opts::default() });
    assert!(st.initial_repeats > 0, "{st:?}");
    // runs of zeros (17 and 18) and of the previous length (16), with and without max_symbol
    for max_symbol in [false, true] {
        let e = Entropy { form: Form::Normal, max_symbol, ..Entropy::default() };
        let mut repeats = [0; 3];
        for img in [photo(64, 30, true, 8), palette_art(64, 30, 120, true, 8)] {
            let (st, _) = roundtrip(&img, &Opts { main: e, sub: e, ..Opts::default() });
            assert_eq!(st.max_symbol > 0, max_symbol);
            for (r, n) in repeats.iter_mut().zip(st.repeats) {
                *r += n;
            }
        }
        assert!(repeats.iter().all(|&n| n > 0), "{repeats:?}");
    }
}

#[test]
fn the_alpha_hint_picks_rgb_or_rgba() {
    let img = photo(11, 7, true, 9);
    let (_, d) = roundtrip(&img, &Opts { alpha: false, ..Opts::default() });
    assert_eq!(d.raster.format(), PixelFormat::RGB8);
    assert!(!d.header.alpha);
    let (_, d) = roundtrip(&img, &Opts::default());
    assert_eq!(d.raster.format(), PixelFormat::RGBA8);
    assert!(d.header.alpha);
    // in an extended file, the stream's hint wins (as in libwebp); a VP8X flag that disagrees is a warning
    let (s, _) = vp8l(&img, &Opts { alpha: false, ..Opts::default() });
    let file = riff(&[(b"VP8X", &vp8x(ALPHA, 11, 7)), (b"VP8L", &s)]);
    let d = dec(&file);
    assert_eq!(d.raster.format(), PixelFormat::RGB8);
    assert!(!d.header.alpha && d.header.extended);
    assert_eq!(d.warnings.len(), 1, "{:?}", d.warnings);
    assert_eq!(d.warnings[0].offset, Some(20));
    assert!(webp::decode(&file, &webp::DecodeOptions { strict: true, ..opts() }).is_err());
}

/// EXIF data (no prefix) holding an orientation and a 300 dpi resolution.
fn exif(orientation: u16) -> Vec<u8> {
    let mut v = b"II*\0\x08\0\0\0".to_vec();
    // the directory: 2 + 4 * 12 + 4 bytes from 8, then the two rationals at 62 and 70
    let entries: [(u16, u16, u32, u32); 4] =
        [(0x0112, 3, 1, orientation as u32), (0x011A, 5, 1, 62), (0x011B, 5, 1, 70), (0x0128, 3, 1, 2)];
    v.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, ty, n, val) in entries {
        v.extend_from_slice(&tag.to_le_bytes());
        v.extend_from_slice(&ty.to_le_bytes());
        v.extend_from_slice(&n.to_le_bytes());
        v.extend_from_slice(&val.to_le_bytes());
    }
    v.extend_from_slice(&0u32.to_le_bytes());
    for _ in 0..2 {
        v.extend_from_slice(&300u32.to_le_bytes());
        v.extend_from_slice(&1u32.to_le_bytes());
    }
    v
}

#[test]
fn vp8x_metadata() {
    let img = photo(6, 4, false, 10);
    let (s, _) = vp8l(&img, &Opts { alpha: false, ..Opts::default() });
    let icc = vec![7u8; 131];
    let xmp = "<x:xmpmeta>\u{2190}</x:xmpmeta>".as_bytes().to_vec();
    let mut prefixed = b"Exif\0\0".to_vec();
    prefixed.extend(exif(6));
    for ex in [exif(6), prefixed] {
        let file = riff(&[
            (b"VP8X", &vp8x(ICC | EXIF | XMP, 6, 4)),
            (b"ICCP", &icc),
            (b"VP8L", &s),
            (b"EXIF", &ex),
            (b"XMP ", &xmp),
        ]);
        let d = dec(&file);
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        assert_eq!(d.meta.icc.as_ref().unwrap().data, icc);
        let e = d.meta.exif.as_ref().unwrap();
        assert!(e.starts_with(b"II*\0"));
        assert_eq!(d.meta.text.len(), 1);
        assert_eq!(d.meta.text[0].key, "XML:com.adobe.xmp");
        assert_eq!(d.meta.text[0].value.as_bytes(), &xmp[..]);
        assert_eq!(d.meta.density.and_then(|v| v.dpi()), Some((300.0, 300.0)));
        // turned: 6 is a quarter turn clockwise, so the image is 4 x 6
        assert_eq!((d.raster.width(), d.raster.height()), (4, 6));
        assert_eq!(d.meta.orientation, Orientation::Normal);
        let r = rgba(&d);
        let src = img.rgba();
        for y in 0..6usize {
            for x in 0..4usize {
                let (sx, sy) = (y, 3 - x);
                assert_eq!(r[(y * 4 + x) * 4..][..4], src[(sy * 6 + sx) * 4..][..4]);
            }
        }
        let back = webp::decode(&file, &webp::DecodeOptions { apply_orientation: false, ..opts() }).unwrap();
        assert_eq!((back.raster.width(), back.meta.orientation), (6, Orientation::Rotate90));
        assert_eq!(rgba(&back), img.rgba());
        let bare = webp::decode(&file, &webp::DecodeOptions { keep_metadata: false, ..opts() }).unwrap();
        assert!(bare.meta.icc.is_none() && bare.meta.exif.is_none() && bare.meta.text.is_empty());
        assert_eq!(bare.raster.width(), 4);
        let small = Limits { max_metadata: 100, ..Limits::default() };
        let e = webp::decode(&file, &webp::DecodeOptions { limits: small, ..opts() }).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Limit);
    }
    // missing flags and a cut XMP chunk are warnings
    let mut file = riff(&[(b"VP8X", &vp8x(0, 6, 4)), (b"VP8L", &s), (b"XMP ", &xmp)]);
    file.truncate(file.len() - 5);
    let d = dec(&file);
    assert!(d.meta.text.is_empty());
    assert_eq!(d.warnings.len(), 3, "{:?}", d.warnings); // RIFF size, XMP flag, cut chunk
}

#[test]
fn animated_files_give_their_first_frame_on_the_canvas() {
    let f1 = photo(9, 7, true, 11);
    let f2 = photo(20, 16, false, 12);
    let (s1, _) = vp8l(&f1, &Opts::default());
    let (s2, _) = vp8l(&f2, &Opts::default());
    let file = riff(&[
        (b"VP8X", &vp8x(ANIM | ALPHA, 20, 16)),
        (b"ANIM", &anim()),
        (b"ANMF", &anmf(4, 2, 9, 7, &[(b"VP8L", &s1)])),
        (b"ANMF", &anmf(0, 0, 20, 16, &[(b"VP8L", &s2)])),
    ]);
    let h = webp::probe(&file).unwrap();
    assert_eq!((h.width, h.height, h.animated, h.frames, h.lossless, h.alpha), (20, 16, true, 2, true, true));
    let d = dec(&file);
    assert_eq!(d.raster.format(), PixelFormat::RGBA8);
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.warnings[0].to_string(), "animated WebP: only the first frame was read at byte 44");
    let r = d.raster.to_bytes();
    let src = f1.rgba();
    for y in 0..16usize {
        for x in 0..20usize {
            let got = &r[(y * 20 + x) * 4..][..4];
            if (4..13).contains(&x) && (2..9).contains(&y) {
                assert_eq!(got, &src[((y - 2) * 9 + x - 4) * 4..][..4]);
            } else {
                assert_eq!(got, [0; 4]);
            }
        }
    }
    // a palette frame that covers the canvas stays indexed
    let art = palette_art(20, 16, 7, false, 13);
    let (s, _) = vp8l(&art, &Opts { transforms: vec![T::Palette], alpha: false, ..Opts::default() });
    let file =
        riff(&[(b"VP8X", &vp8x(ANIM, 20, 16)), (b"ANIM", &anim()), (b"ANMF", &anmf(0, 0, 20, 16, &[(b"VP8L", &s)]))]);
    let d = dec(&file);
    assert_eq!(d.raster.format().mode, Mode::Indexed);
    assert_eq!(d.raster.convert(PixelFormat::RGB8, &Default::default()).unwrap().to_bytes(), art.rgb());
    assert_eq!(d.header.frames, 1);
}

#[test]
fn errors_name_the_problem_and_its_byte() {
    let img = photo(10, 6, true, 14);
    let (s, _) = vp8l(&img, &Opts { transforms: vec![T::SubtractGreen], ..Opts::default() });
    let file = simple(&s);
    let err = |f: &[u8]| webp::decode(f, &opts()).unwrap_err();
    let mut f = file.clone();
    f[20] = 0x2E;
    assert_eq!(err(&f).to_string(), "VP8L signature byte is 0x2E, not 0x2F at byte 20");
    let mut f = file.clone();
    f[24] |= 0x20;
    assert_eq!(err(&f).to_string(), "VP8L version 1 is not 0 at byte 24");
    let e = err(&file[..file.len() - 3]);
    assert_eq!(e.to_string(), format!("VP8L data ends early at byte {}", file.len() - 3));
    assert_eq!(
        err(b"RIFF\x0c\0\0\0WEBPABCD\0\0\0\0").to_string(),
        "WebP file starts with chunk ABCD, not VP8, VP8L or VP8X at byte 12"
    );
    let lossy = riff(&[(b"VP8 ", &[0x10, 0x02, 0, 0x9D, 0x01, 0x2A, 4, 0, 4, 0])]);
    assert_eq!(err(&lossy).to_string(), "lossy WebP (VP8 chunk) is not supported yet at byte 12");
    let h = webp::probe(&lossy).unwrap();
    assert_eq!((h.width, h.height, h.lossless), (4, 4, false));
    let canvas = riff(&[(b"VP8X", &vp8x(ALPHA, 11, 6)), (b"VP8L", &s)]);
    assert_eq!(err(&canvas).to_string(), "VP8X canvas is 11 x 6, but the image is 10 x 6 at byte 38");
    let e =
        webp::decode(&file, &webp::DecodeOptions { limits: Limits { max_pixels: 59, ..Limits::default() }, ..opts() })
            .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    // a transform used twice, a colour cache of 12 bits
    let mut bw = BitW::default();
    bw.put(0x2F, 8);
    bw.put(3, 14);
    bw.put(3, 14);
    bw.put(0, 4);
    bw.put(0b101101, 6); // subtract green twice: 1, type 2, 1, type 2
    let e = err(&simple(&bw.finish()));
    assert_eq!(e.to_string(), "VP8L transform is used twice at byte 25");
    let mut bw = BitW::default();
    bw.put(0x2F, 8);
    bw.put(3, 14);
    bw.put(3, 14);
    bw.put(0, 4);
    bw.put(0, 1);
    bw.put(1, 1);
    bw.put(12, 4);
    assert_eq!(err(&simple(&bw.finish())).to_string(), "VP8L colour cache size of 12 bits is not 1 to 11 at byte 25");
}

/// A 4 x 4 stream with no transforms, no cache and no meta image, whose green code has `green` lengths.
fn stream_with_green(green: &[u8], dist: u32) -> Vec<u8> {
    let mut bw = BitW::default();
    let mut st = Stats::default();
    bw.put(0x2F, 8);
    bw.put(3, 14);
    bw.put(3, 14);
    bw.put(0, 4);
    bw.put(0, 3); // no transform, no cache, no meta image
    put_lengths(&mut bw, green, false, &mut st);
    for _ in 0..3 {
        write_code(&mut bw, &[1], Form::Auto, false, &mut st);
    }
    let mut df = vec![0u32; 40];
    df[dist as usize] = 1;
    write_code(&mut bw, &df, Form::Auto, false, &mut st);
    bw.finish()
}

#[test]
fn bad_prefix_codes_and_copies() {
    let err = |s: &[u8]| webp::decode(&simple(s), &opts()).unwrap_err().to_string();
    let mut lens = vec![0u8; 280];
    lens[0] = 1;
    lens[1] = 2;
    assert!(err(&stream_with_green(&lens, 0)).starts_with("VP8L prefix code is incomplete at byte 25"));
    lens[2] = 1;
    assert!(err(&stream_with_green(&lens, 0)).starts_with("VP8L prefix code is over-subscribed at byte 25"));
    // green has only the length code 256 (a copy of 1 pixel, no bits): the first pixel copies from before itself
    let mut lens = vec![0u8; 280];
    lens[256] = 1;
    assert!(err(&stream_with_green(&lens, 0)).starts_with("VP8L back-reference reaches before the first pixel"));
}

#[test]
fn damage_keeps_the_rows_before_it_with_allow_partial() {
    let img = photo(40, 30, true, 15);
    let o =
        Opts { transforms: vec![T::SubtractGreen, T::Predictor { bits: 3, modes: all_modes() }], ..Opts::default() };
    let (s, _) = vp8l(&img, &o);
    let full = simple(&s);
    let cut = &full[..full.len() * 2 / 3];
    assert_eq!(webp::decode(cut, &opts()).unwrap_err().kind, ErrorKind::Format);
    let d = webp::decode(cut, &webp::DecodeOptions { allow_partial: true, ..opts() }).unwrap();
    assert!(d.warnings.iter().any(|w| w.message == "VP8L data ends early"), "{:?}", d.warnings);
    let (got, want) = (d.raster.to_bytes(), img.rgba());
    let row = 40 * 4;
    let rows = (0..30).take_while(|&y| got[y * row..(y + 1) * row] == want[y * row..(y + 1) * row]).count();
    assert!(rows > 5 && rows < 30, "{rows} rows");
    assert!(got[rows * row..].iter().all(|&b| b == 0), "rows after the damage are zero");
    // damage before the pixels is an error even so
    let e = webp::decode(&full[..30], &webp::DecodeOptions { allow_partial: true, ..opts() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Format);
}

#[test]
fn thread_count_never_changes_the_result() {
    let img = photo(600, 300, true, 16);
    let o = Opts {
        transforms: vec![
            T::SubtractGreen,
            T::Predictor { bits: 4, modes: all_modes() },
            T::Color { bits: 5, k: (9, 8, 7) },
        ],
        main: Entropy { cache_bits: 6, lz: Lz::Greedy { window: 2000, tries: 2, min: 3 }, ..Entropy::default() },
        ..Opts::default()
    };
    let file = simple(&vp8l(&img, &o).0);
    let one = webp::decode(&file, &webp::DecodeOptions { threads: 1, ..opts() }).unwrap();
    assert_eq!(one.raster.to_bytes(), img.rgba());
    for t in [2, 3, 8] {
        assert_eq!(webp::decode(&file, &webp::DecodeOptions { threads: t, ..opts() }).unwrap().raster, one.raster);
    }
}

#[test]
fn read_through_imaging_decode() {
    let art = palette_art(12, 9, 6, true, 17);
    let file = simple(&vp8l(&art, &Opts { transforms: vec![T::Palette], ..Opts::default() }).0);
    assert!(Format::WebP.can_decode() && !Format::WebP.can_encode());
    let d = imaging::decode(&file, &OpenOptions::default()).unwrap();
    assert_eq!((d.format, d.raster.format().mode), (Format::WebP, Mode::Indexed));
    let d = imaging::decode(&file, &OpenOptions { expand_palette: true, ..OpenOptions::default() }).unwrap();
    assert_eq!(d.raster.to_bytes(), art.rgba());
    let e = imaging::decode(&file, &OpenOptions { page: 1, ..OpenOptions::default() }).unwrap_err();
    assert_eq!(e.message, "page 1 asked for, but WebP files have one page");
}

#[test]
fn trailing_bytes_and_odd_chunks() {
    let img = photo(3, 3, false, 18);
    let (s, _) = vp8l(&img, &Opts { alpha: false, ..Opts::default() });
    let mut file = simple(&s);
    file.extend_from_slice(b"junk!");
    let d = dec(&file);
    assert_eq!(d.trailing_bytes, 5);
    assert!(d.warnings.is_empty());
    assert_eq!(
        rgba(&d),
        img.rgba().as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect::<Vec<_>>()
    );
}

/// The `image` crate (its WebP support is the pure-Rust `image-webp` 0.1.3) as a second reader: it reads every
/// libwebp file of the development corpus as we do, and these hand-built streams too.
#[test]
fn image_crate_reads_the_same() {
    let img = photo(45, 31, true, 19);
    let art = palette_art(33, 21, 12, true, 20);
    let pred = T::Predictor { bits: 2, modes: all_modes() };
    let cases = vec![
        (
            img.clone(),
            Opts {
                transforms: vec![T::SubtractGreen, pred.clone(), T::Color { bits: 3, k: (1, 2, 3) }],
                ..Opts::default()
            },
        ),
        (
            img.clone(),
            Opts {
                main: Entropy { cache_bits: 5, ..Entropy::default() },
                groups: Some(Groups { bits: 2, index: vec![0, 2, 3] }),
                ..Opts::default()
            },
        ),
        (
            img.clone(),
            Opts { main: Entropy { form: Form::Normal, max_symbol: true, ..Entropy::default() }, ..Opts::default() },
        ),
        (art.clone(), Opts { transforms: vec![T::Palette, pred], ..Opts::default() }),
        (
            art.clone(),
            Opts {
                transforms: vec![T::Palette],
                main: Entropy { plane: false, ..Entropy::default() },
                ..Opts::default()
            },
        ),
    ];
    for (im, o) in cases {
        let file = simple(&vp8l(&im, &o).0);
        let theirs =
            image::load_from_memory_with_format(&file, image::ImageFormat::WebP).unwrap().to_rgba8().into_raw();
        assert_eq!(theirs, rgba(&dec(&file)), "{:?}", o.transforms);
    }
}

mod libwebp {
    include!("support/webp_libwebp.rs");
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &v| (h ^ v as u64).wrapping_mul(0x100_0000_01b3))
}

/// Files made by libwebp's cwebp, webpmux and img2webp, with the FNV-1a hash of dwebp's RGBA output.
#[test]
fn libwebp_files_decode_as_dwebp_does() {
    for (name, file, w, h, mode, hash) in libwebp::FILES {
        let d = webp::decode(file, &webp::DecodeOptions { apply_orientation: false, ..opts() })
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((d.raster.width(), d.raster.height()), (*w, *h), "{name}");
        assert_eq!(format!("{:?}", d.raster.format().mode), *mode, "{name}");
        assert_eq!(fnv(&rgba(&d)), *hash, "{name}");
    }
}

//! Lossless WebP encoding: round trips through our decoder (and the `image` crate) at every effort level, each
//! transform and feature forced on and checked to be really used, every input mode, metadata, odd sizes, `exact`,
//! the limits and the `imaging::encode` dispatch.

#[path = "support/webp_fix.rs"]
mod webp_fix;

use brightkiln::imaging::webp::{self, EncodeOptions, EncodeStats, Force, TransformKind};
use brightkiln::imaging::{
    self, ColorSpace, Depth, ErrorKind, IccProfile, ImageMeta, Mode, OpenOptions, Orientation, PixelFormat, Raster,
    TextEntry,
};
use webp_fix::{palette_art, photo, Img, Rng};

/// An RGBA (or RGB without `alpha`) raster of an ARGB test image.
fn raster(img: &Img, alpha: bool) -> Raster {
    if alpha {
        Raster::from_bytes(img.w, img.h, PixelFormat::RGBA8, &img.rgba()).unwrap()
    } else {
        Raster::from_bytes(img.w, img.h, PixelFormat::RGB8, &img.rgb()).unwrap()
    }
}

fn rgba(r: &Raster) -> Vec<u8> {
    r.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes()
}

fn dec(f: &[u8]) -> webp::Decoded {
    let d = webp::decode(f, &Default::default()).unwrap_or_else(|e| panic!("{e}"));
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    d
}

/// Encodes `r`, checks that our decoder and `image` give back its pixels (transparent pixels' colours aside
/// unless `exact`), and returns the file and the stats.
fn check(r: &Raster, o: &EncodeOptions, force: &Force) -> (Vec<u8>, EncodeStats) {
    let (f, st) = webp::encode_forced(r, &ImageMeta::default(), o, force).unwrap_or_else(|e| panic!("{e}"));
    let at = f.windows(4).position(|w| w == b"VP8L").unwrap();
    assert_eq!(st.bytes as usize, u32::from_le_bytes(f[at + 4..at + 8].try_into().unwrap()) as usize);
    let d = dec(&f);
    assert_eq!((d.raster.width(), d.raster.height()), (r.width(), r.height()));
    let (want, got) = (rgba(r), rgba(&d.raster));
    for (i, (a, b)) in want.chunks(4).zip(got.chunks(4)).enumerate() {
        if o.exact || a[3] != 0 {
            assert_eq!(a, b, "pixel {i} ({st:?})");
        } else {
            assert_eq!(b[3], 0, "pixel {i}");
        }
    }
    // image-webp 0.1.3 refuses images 16 384 wide
    if r.width() < 16384 {
        let im = image::load_from_memory_with_format(&f, image::ImageFormat::WebP).unwrap().to_rgba8();
        assert_eq!(im.as_raw(), &got, "image-webp");
    }
    (f, st)
}

fn eff(effort: u8) -> EncodeOptions {
    EncodeOptions { effort, ..Default::default() }
}

#[test]
fn every_effort_round_trips() {
    let ph = raster(&photo(97, 61, false, 1), false);
    let pa = raster(&photo(64, 50, true, 2), true);
    let art = raster(&palette_art(83, 45, 30, false, 3), false);
    let many = raster(&photo(300, 1, false, 4), false);
    for e in 0..=9 {
        for r in [&ph, &pa, &art, &many] {
            let (_, st) = check(r, &eff(e), &Force::default());
            assert!(st.bytes > 5);
        }
    }
    // effort pays: the photo is smaller at 9 than at 0
    let s0 = check(&ph, &eff(0), &Force::default()).1.bytes;
    let s9 = check(&ph, &eff(9), &Force::default()).1.bytes;
    assert!(s9 < s0, "{s9} {s0}");
}

#[test]
fn each_transform_forced_is_used() {
    let r = raster(&photo(70, 45, true, 5), true);
    use TransformKind::*;
    let cases: Vec<(Force, Vec<TransformKind>)> = vec![
        (
            Force {
                predictor: Some(false),
                cross_colour: Some(false),
                subtract_green: Some(false),
                ..Force::default()
            },
            vec![],
        ),
        (Force { predictor: Some(false), subtract_green: Some(true), ..Force::default() }, vec![SubtractGreen]),
        (
            Force { predictor: Some(true), cross_colour: Some(false), subtract_green: Some(false), ..Force::default() },
            vec![Predictor],
        ),
        (
            Force { predictor: Some(true), cross_colour: Some(true), subtract_green: Some(false), ..Force::default() },
            vec![Predictor, CrossColor],
        ),
        (
            Force { predictor: Some(true), cross_colour: Some(true), subtract_green: Some(true), ..Force::default() },
            vec![SubtractGreen, Predictor, CrossColor],
        ),
    ];
    for (f, want) in cases {
        for e in [1, 6] {
            let (_, st) = check(&r, &eff(e), &f);
            assert_eq!(st.transforms, want, "{f:?}");
        }
    }
    // block sizes
    for bits in [2, 4, 9] {
        let f = Force {
            predictor: Some(true),
            cross_colour: Some(true),
            predictor_bits: Some(bits),
            cross_colour_bits: Some(bits + 1 - bits / 9),
            ..Force::default()
        };
        let (_, st) = check(&r, &eff(5), &f);
        assert_eq!((st.predictor_bits, st.cross_colour_bits), (bits as u32, (bits + 1 - bits / 9) as u32));
    }
}

#[test]
fn every_predictor_mode_can_be_chosen() {
    // blocks of different structure, so that different modes win
    let mut rng = Rng(9);
    let img = Img::new(256, 256, |x, y| {
        let (bx, by) = (x / 32, y / 32);
        let v = match (bx + by * 8) % 7 {
            0 => x * 3,
            1 => y * 5,
            2 => x + y,
            3 => (x * 7) ^ (y * 3),
            4 => x.wrapping_sub(y).wrapping_mul(2),
            5 => (x * x + y) / 7,
            _ => rng.below(256),
        } & 0xFF;
        0xFF00_0000 | (v << 16) | (((v + bx * 9) & 0xFF) << 8) | ((v * 3 + by) & 0xFF)
    });
    let r = raster(&img, false);
    let f = Force { predictor: Some(true), predictor_bits: Some(3), ..Force::default() };
    let (_, st) = check(&r, &eff(6), &f);
    let used = st.modes_used.iter().filter(|&&n| n > 0).count();
    assert!(used >= 10, "{:?}", st.modes_used);
}

#[test]
fn palettes_bundling_and_indexed_rasters() {
    for (n, bundle) in [(2u32, 3u32), (3, 2), (4, 2), (5, 1), (16, 1), (17, 0), (256, 0)] {
        let mut rng = Rng(n as u64);
        let cols: Vec<u32> = (0..n).map(|i| 0xFF00_0000 | (rng.next_u32() & 0xFF_FF00) | i).collect();
        let img = Img::new(37, 19, |x, y| cols[((x / 2 + y * 19) % n) as usize]);
        let r = raster(&img, false);
        let (f, st) = check(&r, &eff(6), &Force { palette: Some(true), ..Force::default() });
        assert_eq!(st.transforms.first(), Some(&TransformKind::ColorIndexing));
        assert_eq!((st.bundle_bits, st.palette_len), (bundle, n), "{n} colours");
        assert_eq!(dec(&f).raster.format().mode, Mode::Indexed);
    }
    // an indexed raster keeps its palette (order, unused and transparent entries included) and indices
    let mut rng = Rng(3);
    let idx: Vec<u8> = (0..41 * 23).map(|_| rng.below(6) as u8).collect();
    let mut ix = Raster::from_bytes(41, 23, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
    ix.set_palette(vec![
        [9, 9, 9, 255],
        [200, 0, 0, 255],
        [0, 0, 0, 0],
        [1, 2, 3, 128],
        [9, 9, 9, 255],
        [7, 7, 7, 255],
        [5, 5, 5, 255],
    ])
    .unwrap();
    for e in [0, 6, 9] {
        let (f, st) = check(&ix, &EncodeOptions { exact: true, ..eff(e) }, &Force::default());
        assert_eq!(st.palette_len, 7);
        assert_eq!(dec(&f).raster, ix);
    }
    // a predictor on the indices, forced
    let (_, st) = check(
        &raster(&palette_art(50, 40, 60, false, 1), false),
        &eff(6),
        &Force { palette: Some(true), predictor: Some(true), ..Force::default() },
    );
    assert_eq!(st.transforms, vec![TransformKind::ColorIndexing, TransformKind::Predictor]);
    // reduce off: no palette, RGB back
    let r = raster(&palette_art(30, 30, 5, false, 2), false);
    let o = EncodeOptions { reduce: false, ..eff(6) };
    let (f, st) = check(&r, &o, &Force::default());
    assert_eq!(st.palette_len, 0);
    assert_eq!(dec(&f).raster, r);
}

#[test]
fn cache_lz77_and_meta_codes() {
    let r = raster(&palette_art(120, 90, 200, false, 7), false);
    for bits in [1u8, 4, 10, 11] {
        let (_, st) = check(&r, &eff(4), &Force { cache_bits: Some(bits), ..Force::default() });
        assert_eq!(st.cache_bits, bits as u32);
        assert!(st.cache_hits > 0, "{bits}");
    }
    let (_, st) = check(&r, &eff(4), &Force { cache_bits: Some(0), lz77: Some(false), ..Force::default() });
    assert_eq!((st.cache_bits, st.backrefs, st.cache_hits), (0, 0, 0));
    assert_eq!(st.literals as usize, if st.bundle_bits > 0 { 0 } else { 120 * 90 }.max(st.literals as usize));
    // repeated rows: short (plane) distances
    let img = Img::new(64, 40, |x, y| 0xFF00_0000 | ((x * 37) ^ ((y % 5) * 101)) & 0xFF_FFFF);
    let (_, st) = check(&raster(&img, false), &eff(6), &Force { palette: Some(false), ..Force::default() });
    assert!(st.backrefs > 0 && st.short_distances > 0, "{st:?}");
    // far distances
    let mut rng = Rng(1);
    let row: Vec<u32> = (0..500).map(|_| 0xFF00_0000 | rng.next_u32() & 0xFF_FFFF).collect();
    let img = Img::new(500, 6, |x, y| if y < 3 { row[x as usize] } else { row[((x + 250) % 500) as usize] });
    let (_, st) = check(&raster(&img, false), &eff(6), &Force::default());
    assert!(st.backrefs > st.short_distances, "{st:?}");
    // the meta prefix image: two halves with nothing in common
    let ph = photo(128, 128, false, 3);
    let img =
        Img::new(
            128,
            128,
            |x, y| if x < 64 { ph.px[(y * 128 + x) as usize] } else { 0xFF00_0000 | ((x * 3) & 0xFF) << 8 },
        );
    for bits in [2u8, 5, 9] {
        let (_, st) = check(&raster(&img, false), &eff(6), &Force { entropy_bits: Some(bits), ..Force::default() });
        assert_eq!(st.entropy_bits, bits as u32);
    }
    let (_, st) = check(&raster(&img, false), &eff(6), &Force::default());
    assert!(st.groups > 1, "{st:?}");
    // simple codes: a two-colour image
    let img = Img::new(9, 5, |x, _| if x.is_multiple_of(2) { 0xFF00_0000 } else { 0xFF01_0101 });
    let (_, st) = check(&raster(&img, false), &eff(6), &Force { palette: Some(false), ..Force::default() });
    assert!(st.simple_codes > 0, "{st:?}");
}

#[test]
fn every_input_mode() {
    let img = photo(33, 21, true, 11);
    let rgba8 = raster(&img, true);
    let fmts = [
        PixelFormat::new(Mode::Grey, Depth::U8),
        PixelFormat::new(Mode::GreyAlpha, Depth::U8),
        PixelFormat::RGB8,
        PixelFormat::RGBA8,
        PixelFormat::new(Mode::Grey, Depth::U16),
        PixelFormat::new(Mode::Rgb, Depth::U16),
        PixelFormat::RGBA16,
        PixelFormat::new(Mode::Rgba, Depth::F32).with_space(ColorSpace::Linear),
        PixelFormat::new(Mode::Rgb, Depth::U8).with_space(ColorSpace::Linear),
        PixelFormat::new(Mode::Cmyk, Depth::U8),
        PixelFormat::new(Mode::GreyAlpha, Depth::U16),
    ];
    for fmt in fmts {
        let r = rgba8.convert(fmt, &Default::default()).unwrap();
        let want_alpha = fmt.mode.has_alpha();
        let to = PixelFormat::new(if want_alpha { Mode::Rgba } else { Mode::Rgb }, Depth::U8);
        let want = r.convert(to, &Default::default()).unwrap();
        let o = EncodeOptions { exact: true, reduce: false, ..Default::default() };
        let f = webp::encode(&r, &ImageMeta::default(), &o).unwrap();
        let d = dec(&f);
        assert_eq!(d.raster, want, "{fmt:?}");
    }
    // 16-bit samples that are multiples of 257 are exact
    let r16 = rgba8.convert(PixelFormat::RGBA16, &Default::default()).unwrap();
    let f = webp::encode(&r16, &ImageMeta::default(), &EncodeOptions { exact: true, ..Default::default() }).unwrap();
    assert_eq!(dec(&f).raster, rgba8);
    // all opaque RGBA decodes as RGB
    let op = raster(&photo(10, 10, false, 1), true);
    let f = webp::encode(&op, &ImageMeta::default(), &EncodeOptions { reduce: false, ..Default::default() }).unwrap();
    assert_eq!(dec(&f).raster.format(), PixelFormat::RGB8);
}

#[test]
fn exact_keeps_hidden_colours() {
    let mut rng = Rng(4);
    let img = Img::new(60, 40, |x, y| {
        let a = if (x / 10 + y / 10).is_multiple_of(2) { 0 } else { 255 };
        (a << 24) | (rng.next_u32() & 0xFF_FFFF)
    });
    let r = raster(&img, true);
    for e in [0, 5, 9] {
        let (fe, _) = check(&r, &EncodeOptions { exact: true, ..eff(e) }, &Force::default());
        assert_eq!(dec(&fe).raster, r);
        let (fl, _) = check(&r, &eff(e), &Force::default());
        assert_ne!(dec(&fl).raster, r);
        assert!(fl.len() < fe.len(), "effort {e}: {} {}", fl.len(), fe.len());
    }
}

#[test]
fn metadata_and_switches() {
    let r = raster(&photo(20, 10, false, 2), false);
    let exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x01\0\0\0\0\0\0".to_vec();
    let meta = ImageMeta {
        icc: Some(IccProfile { name: String::new(), data: vec![7; 133] }),
        exif: Some(exif),
        orientation: Orientation::Rotate90,
        text: vec![TextEntry::new("XML:com.adobe.xmp", "<x:xmpmeta>hi</x:xmpmeta>")],
        ..ImageMeta::default()
    };
    let f = webp::encode(&r, &meta, &Default::default()).unwrap();
    assert_eq!(&f[12..16], b"VP8X");
    assert_eq!(f[20], 0x20 | 0x08 | 0x04);
    let o = webp::DecodeOptions { apply_orientation: false, ..Default::default() };
    let d = webp::decode(&f, &o).unwrap();
    assert!(d.warnings.is_empty());
    assert_eq!(d.meta.icc.as_ref().unwrap().data, vec![7; 133]);
    assert_eq!(d.meta.orientation, Orientation::Rotate90);
    assert_eq!(d.meta.text.iter().find(|t| t.key == "XML:com.adobe.xmp").unwrap().value, "<x:xmpmeta>hi</x:xmpmeta>");
    assert_eq!(d.raster, r);
    // applied on decode
    assert_eq!(dec(&f).raster.width(), 10);
    // each switch
    let off = EncodeOptions { write_icc: false, write_exif: false, write_xmp: false, ..Default::default() };
    let f2 = webp::encode(&r, &meta, &off).unwrap();
    assert_eq!(&f2[12..16], b"VP8L");
    let only = EncodeOptions { write_icc: false, write_xmp: false, ..Default::default() };
    let d = webp::decode(&webp::encode(&r, &meta, &only).unwrap(), &o).unwrap();
    assert!(d.meta.icc.is_none() && d.meta.text.is_empty());
    assert_eq!(d.meta.orientation, Orientation::Rotate90);
    // an orientation alone makes a small EXIF block
    let m = ImageMeta { orientation: Orientation::MirrorHorizontal, ..ImageMeta::default() };
    let d = webp::decode(&webp::encode(&r, &m, &Default::default()).unwrap(), &o).unwrap();
    assert_eq!(d.meta.orientation, Orientation::MirrorHorizontal);
    // alpha flag with metadata
    let ra = raster(&photo(20, 10, true, 2), true);
    let f = webp::encode(&ra, &meta, &Default::default()).unwrap();
    assert_eq!(f[20] & 0x10, 0x10);
    assert!(webp::decode(&f, &o).unwrap().warnings.is_empty());
}

#[test]
fn odd_sizes_and_limits() {
    let mut rng = Rng(8);
    for (w, h) in [(1, 1), (1, 2), (2, 1), (1, 300), (300, 1), (3, 3), (7, 5), (129, 3), (16384, 1)] {
        let img = Img::new(w, h, |_, _| rng.next_u32() | 0xFF00_0000);
        for e in [0, 6] {
            check(&raster(&img, false), &eff(e), &Force::default());
        }
    }
    let one = raster(&Img::new(1, 1, |_, _| 0x8012_3456), true);
    for e in 0..=9 {
        check(&one, &EncodeOptions { exact: true, ..eff(e) }, &Force::default());
    }
    let wide = Raster::new(16385, 1, PixelFormat::RGB8).unwrap();
    assert_eq!(webp::encode(&wide, &ImageMeta::default(), &Default::default()).unwrap_err().kind, ErrorKind::Invalid);
    let r = raster(&photo(4, 4, false, 1), false);
    let e = webp::encode(&r, &ImageMeta::default(), &eff(10)).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    if let Ok(empty) = Raster::new(0, 5, PixelFormat::RGB8) {
        assert_eq!(
            webp::encode(&empty, &ImageMeta::default(), &Default::default()).unwrap_err().kind,
            ErrorKind::Invalid
        );
    }
}

#[test]
fn same_bytes_for_any_thread_count() {
    let r = raster(&photo(300, 200, true, 6), true);
    for e in [3, 6, 9] {
        let a = webp::encode(&r, &ImageMeta::default(), &EncodeOptions { threads: 1, ..eff(e) }).unwrap();
        let b = webp::encode(&r, &ImageMeta::default(), &EncodeOptions { threads: 4, ..eff(e) }).unwrap();
        assert_eq!(a, b, "effort {e}");
    }
}

#[test]
fn dispatch_and_files() {
    let r = raster(&photo(30, 20, false, 3), false);
    let o = imaging::EncodeOptions::for_format(imaging::Format::WebP).unwrap();
    assert_eq!(o.format(), imaging::Format::WebP);
    let f = imaging::encode(&r, &ImageMeta::default(), &o).unwrap();
    assert_eq!(imaging::Format::detect(&f), Some(imaging::Format::WebP));
    let dir = std::env::temp_dir().join(format!("bk_webp_enc_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("x.webp");
    imaging::save(&path, &r, &ImageMeta::default(), &imaging::EncodeOptions::for_path(&path).unwrap()).unwrap();
    assert_eq!(imaging::open(&path, &OpenOptions::default()).unwrap().raster, r);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_tiny_file_stays_the_same() {
    // a 2 x 2 image at the default options: its bytes, which dwebp 1.3.2 decodes to the same four pixels
    let r = Raster::from_bytes(2, 2, PixelFormat::RGB8, &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]).unwrap();
    let f = webp::encode(&r, &ImageMeta::default(), &Default::default()).unwrap();
    assert_eq!(dec(&f).raster.convert(PixelFormat::RGB8, &Default::default()).unwrap(), r);
    assert_eq!(f, TINY.to_vec(), "{f:02X?}");
}

#[rustfmt::skip]
const TINY: &[u8] = &[
    0x52, 0x49, 0x46, 0x46, 0x1E, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38, 0x4C,
    0x11, 0x00, 0x00, 0x00, 0x2F, 0x01, 0x40, 0x00, 0x00, 0x99, 0x88, 0xE8, 0x7F, 0x60, 0xFE, 0xF7,
    0x7F, 0xFE, 0x23, 0x14, 0x1E, 0x00,
];

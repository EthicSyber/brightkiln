//! The lossy WebP encoder (`webp::EncodeOptions::lossy`): every option read back by our decoder and from the frame
//! header, quality and size in ranges, the same bytes for every thread count, alpha, input modes, metadata,
//! errors, and the `image` crate reading the alpha plane.

#[path = "support/webp_fix.rs"]
mod webp_fix;

use brightkiln::imaging::webp::{self, AlphaFilter, AlphaOptions, EncodeOptions, LossyOptions};
use brightkiln::imaging::{self, ErrorKind, ImageMeta, Mode, PixelFormat, Raster};
use webp_fix::{photo, Rng};

fn lossy(l: LossyOptions) -> EncodeOptions {
    EncodeOptions { lossy: Some(l), ..EncodeOptions::default() }
}

fn q(quality: f32, effort: u8) -> EncodeOptions {
    lossy(LossyOptions { quality, effort, ..LossyOptions::default() })
}

/// A smooth photo-like picture with edges and a little noise (gradients, waves, a disc).
fn picture(w: u32, h: u32, seed: u64) -> Raster {
    let mut r = Rng(seed);
    let mut b = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let n = r.below(7) as i32 - 3;
            let wave = (30.0 * ((x as f32 / 9.0).sin() * (y as f32 / 13.0).cos())) as i32;
            let disc = if (x as i32 - w as i32 / 2).pow(2) + (y as i32 - h as i32 / 3).pow(2) < (h as i32 / 4).pow(2) {
                60
            } else {
                0
            };
            for c in [x * 255 / w.max(1), y * 255 / h.max(1), (x + y) * 100 / (w + h).max(1) + 60] {
                b.push((c as i32 + n + wave + disc).clamp(0, 255) as u8);
            }
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGB8, &b).unwrap()
}

fn rgb_of(r: &Raster) -> Vec<u8> {
    r.convert(PixelFormat::RGB8, &Default::default()).unwrap().to_bytes()
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let mse = a.iter().zip(b).map(|(&x, &y)| (x as f64 - y as f64).powi(2)).sum::<f64>() / a.len() as f64;
    if mse == 0.0 {
        99.0
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    }
}

fn enc(r: &Raster, o: &EncodeOptions) -> Vec<u8> {
    webp::encode(r, &ImageMeta::default(), o).unwrap()
}

fn dec(f: &[u8]) -> Raster {
    webp::decode(f, &Default::default()).unwrap().raster
}

/// The `VP8 ` chunk's payload.
fn vp8_chunk(f: &[u8]) -> &[u8] {
    let mut i = 12;
    while i + 8 <= f.len() {
        let n = u32::from_le_bytes(f[i + 4..i + 8].try_into().unwrap()) as usize;
        if &f[i..i + 4] == b"VP8 " {
            return &f[i + 8..i + 8 + n];
        }
        i += 8 + n + (n & 1);
    }
    panic!("no VP8 chunk");
}

/// A chunk's payload by id.
fn chunk<'a>(f: &'a [u8], id: &[u8; 4]) -> Option<&'a [u8]> {
    let mut i = 12;
    while i + 8 <= f.len() {
        let n = u32::from_le_bytes(f[i + 4..i + 8].try_into().unwrap()) as usize;
        if &f[i..i + 4] == id {
            return Some(&f[i + 8..i + 8 + n]);
        }
        i += 8 + n + (n & 1);
    }
    None
}

/// RFC 6386's boolean decoder, for reading frame headers here.
struct BoolDec<'a> {
    d: &'a [u8],
    pos: usize,
    value: u32,
    range: u32,
    bits: i32,
}

impl BoolDec<'_> {
    fn new(d: &[u8]) -> BoolDec<'_> {
        let mut b = BoolDec { d, pos: 0, value: 0, range: 255, bits: 0 };
        for _ in 0..2 {
            b.value = (b.value << 8) | b.byte();
        }
        b
    }
    fn byte(&mut self) -> u32 {
        let v = self.d.get(self.pos).copied().unwrap_or(0) as u32;
        self.pos += 1;
        v
    }
    fn bit(&mut self, p: u8) -> bool {
        let split = 1 + (((self.range - 1) * p as u32) >> 8);
        let big = split << 8;
        let r = if self.value >= big {
            self.range -= split;
            self.value -= big;
            true
        } else {
            self.range = split;
            false
        };
        while self.range < 128 {
            self.value <<= 1;
            self.range <<= 1;
            self.bits += 1;
            if self.bits == 8 {
                self.bits = 0;
                self.value |= self.byte();
            }
        }
        r
    }
    fn lit(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| (v << 1) | self.bit(128) as u32)
    }
    fn signed(&mut self, n: u32) -> i32 {
        let v = self.lit(n) as i32;
        if self.bit(128) {
            -v
        } else {
            v
        }
    }
}

/// What a frame header says: segments (0 when off), their quantizers and filter levels, filter type (0 simple,
/// 1 normal), frame level, sharpness, partition count.
#[derive(Debug)]
struct Header {
    segments: usize,
    seg_q: [i32; 4],
    seg_f: [i32; 4],
    simple: bool,
    level: u32,
    sharpness: u32,
    partitions: usize,
    base_q: u32,
}

fn header(f: &[u8]) -> Header {
    let d = vp8_chunk(f);
    assert_eq!(d[0] & 1, 0, "a key frame");
    assert_eq!(&d[3..6], &[0x9D, 0x01, 0x2A]);
    let first = (u32::from_le_bytes([d[0], d[1], d[2], 0]) >> 5) as usize;
    let mut b = BoolDec::new(&d[10..10 + first]);
    b.lit(2);
    let mut h = Header {
        segments: 0,
        seg_q: [0; 4],
        seg_f: [0; 4],
        simple: false,
        level: 0,
        sharpness: 0,
        partitions: 0,
        base_q: 0,
    };
    if b.bit(128) {
        let update_map = b.bit(128);
        assert!(b.bit(128), "segment data");
        assert!(b.bit(128), "absolute values");
        for v in &mut h.seg_q {
            *v = if b.bit(128) { b.signed(7) } else { 0 };
        }
        for v in &mut h.seg_f {
            *v = if b.bit(128) { b.signed(6) } else { 0 };
        }
        h.segments = 4;
        if update_map {
            for _ in 0..3 {
                if b.bit(128) {
                    b.lit(8);
                }
            }
        }
    }
    h.simple = b.bit(128);
    h.level = b.lit(6);
    h.sharpness = b.lit(3);
    assert!(!b.bit(128), "no filter deltas");
    h.partitions = 1 << b.lit(2);
    h.base_q = b.lit(7);
    h
}

#[test]
fn every_effort_and_quality_decodes_close_to_the_source() {
    let img = picture(97, 61, 1);
    let src = rgb_of(&img);
    let mut last = 0;
    for quality in [0.0, 25.0, 50.0, 75.0, 90.0, 100.0] {
        let mut sizes = Vec::new();
        for effort in 0..=6 {
            let f = enc(&img, &q(quality, effort));
            assert_eq!(&f[12..16], b"VP8 ");
            let d = dec(&f);
            assert_eq!((d.width(), d.height(), d.format().mode), (97, 61, Mode::Rgb));
            let p = psnr(&src, &d.to_bytes());
            // quality 0 is very coarse; the rest stays recognizable, and high qualities close
            let floor = match quality as u32 {
                0 => 18.0,
                25 => 26.0,
                50 => 29.0,
                75 => 31.0,
                90 => 34.0,
                _ => 38.0,
            };
            assert!(p > floor, "quality {quality} effort {effort}: PSNR {p:.2}");
            sizes.push(f.len());
        }
        let mean = sizes.iter().sum::<usize>() / sizes.len();
        assert!(mean > last, "size grows with quality ({quality}: {sizes:?})");
        last = mean;
    }
}

#[test]
fn sizes_and_psnr_stay_in_fixed_ranges() {
    // fixed image, fixed settings: our own record (872, 1 130 and 2 660 bytes; 36.97, 38.02 and 41.48 dB), so a
    // change in the encoder shows up here
    let img = picture(160, 120, 2);
    let src = rgb_of(&img);
    for (quality, bytes, db) in [(50.0, (700, 1_050), 36.0), (75.0, (900, 1_350), 37.0), (90.0, (2_100, 3_200), 40.5)] {
        let f = enc(&img, &q(quality, 4));
        let p = psnr(&src, &dec(&f).to_bytes());
        assert!((bytes.0..=bytes.1).contains(&f.len()), "quality {quality}: {} bytes", f.len());
        assert!(p > db, "quality {quality}: PSNR {p:.2}");
    }
}

#[test]
fn same_bytes_for_every_thread_count() {
    let img = picture(150, 90, 3);
    let mut with_alpha = Raster::new(150, 90, PixelFormat::RGBA8).unwrap();
    let px: Vec<u8> =
        img.to_bytes().chunks(3).enumerate().flat_map(|(i, p)| [p[0], p[1], p[2], (i * 7 % 256) as u8]).collect();
    with_alpha.write_rect(brightkiln::Rect { x: 0, y: 0, w: 150, h: 90 }, PixelFormat::RGBA8, &px, 600).unwrap();
    for r in [&img, &with_alpha] {
        for effort in [0, 3, 6] {
            let base = lossy(LossyOptions {
                effort,
                auto_filter: effort == 6,
                alpha: AlphaOptions { filter: AlphaFilter::Best, ..AlphaOptions::default() },
                ..LossyOptions::default()
            });
            let one = enc(r, &EncodeOptions { threads: 1, ..base.clone() });
            for threads in 2..=8 {
                assert_eq!(
                    enc(r, &EncodeOptions { threads, ..base.clone() }),
                    one,
                    "effort {effort}, {threads} threads"
                );
            }
        }
    }
}

#[test]
fn the_frame_header_says_what_was_asked() {
    let img = picture(128, 96, 4);
    // segments
    let h = header(&enc(&img, &q(75.0, 4)));
    assert_eq!(h.segments, 4, "{h:?}");
    assert!(h.seg_q.iter().all(|&v| (0..=127).contains(&v)), "{h:?}");
    let h = header(&enc(&img, &lossy(LossyOptions { segments: 1, ..LossyOptions::default() })));
    assert_eq!(h.segments, 0, "one segment: no segment header");
    // without SNS the segments have one quantizer, so they are merged into one
    let h = header(&enc(&img, &lossy(LossyOptions { sns: 0, filter_strength: 0, ..LossyOptions::default() })));
    assert_eq!(h.segments, 0, "{h:?}");
    // filter type, strength, sharpness
    let h = header(&enc(&img, &lossy(LossyOptions { strong_filter: false, ..LossyOptions::default() })));
    assert!(h.simple && h.level > 0, "{h:?}");
    let h = header(&enc(&img, &lossy(LossyOptions { sharpness: 5, ..LossyOptions::default() })));
    assert!(!h.simple && h.sharpness == 5, "{h:?}");
    let h = header(&enc(&img, &lossy(LossyOptions { filter_strength: 0, ..LossyOptions::default() })));
    assert_eq!(h.level, 0, "{h:?}");
    // (at effort 2: from effort 3 on, blocky macroblocks can raise the level further)
    let weak = header(&enc(
        &img,
        &lossy(LossyOptions { filter_strength: 20, segments: 1, effort: 2, ..LossyOptions::default() }),
    ));
    let strong = header(&enc(
        &img,
        &lossy(LossyOptions { filter_strength: 100, segments: 1, effort: 2, ..LossyOptions::default() }),
    ));
    assert!(weak.level < strong.level, "{weak:?} {strong:?}");
    // partitions
    for p in 0..=3u8 {
        let f = enc(&img, &lossy(LossyOptions { partitions: p, ..LossyOptions::default() }));
        assert_eq!(header(&f).partitions, 1 << p);
        assert!(psnr(&rgb_of(&img), &dec(&f).to_bytes()) > 30.0);
    }
    // quality sets the quantizer (lower index is finer)
    let lo = header(&enc(&img, &lossy(LossyOptions { quality: 20.0, segments: 1, ..LossyOptions::default() })));
    let hi = header(&enc(&img, &lossy(LossyOptions { quality: 95.0, segments: 1, ..LossyOptions::default() })));
    assert!(lo.base_q > hi.base_q, "{lo:?} {hi:?}");
    let top = header(&enc(&img, &lossy(LossyOptions { quality: 100.0, segments: 1, ..LossyOptions::default() })));
    assert_eq!(top.base_q, 0);
    let bottom = header(&enc(&img, &lossy(LossyOptions { quality: 0.0, segments: 1, ..LossyOptions::default() })));
    assert_eq!(bottom.base_q, 127);
}

#[test]
fn every_option_decodes() {
    let img = picture(83, 47, 5);
    let src = rgb_of(&img);
    let cases = [
        LossyOptions { auto_filter: true, ..LossyOptions::default() },
        LossyOptions { auto_filter: true, strong_filter: false, ..LossyOptions::default() },
        LossyOptions { sns: 100, ..LossyOptions::default() },
        LossyOptions { segments: 2, sns: 80, ..LossyOptions::default() },
        LossyOptions { segments: 3, ..LossyOptions::default() },
        LossyOptions { sharpness: 7, filter_strength: 100, ..LossyOptions::default() },
        LossyOptions { quality: 37.5, effort: 5, partitions: 2, ..LossyOptions::default() },
        LossyOptions { quality: 99.9, effort: 6, ..LossyOptions::default() },
    ];
    for l in cases {
        let f = enc(&img, &lossy(l.clone()));
        let p = psnr(&src, &dec(&f).to_bytes());
        assert!(p > 28.0, "{l:?}: {p:.2}");
    }
}

#[test]
fn auto_filter_does_not_make_it_worse() {
    let img = picture(128, 128, 6);
    let src = rgb_of(&img);
    for quality in [30.0, 70.0] {
        let plain = enc(&img, &lossy(LossyOptions { quality, filter_strength: 0, ..LossyOptions::default() }));
        let auto = enc(&img, &lossy(LossyOptions { quality, auto_filter: true, ..LossyOptions::default() }));
        let (pp, pa) = (psnr(&src, &dec(&plain).to_bytes()), psnr(&src, &dec(&auto).to_bytes()));
        assert!(pa >= pp - 0.05, "quality {quality}: auto {pa:.3}, off {pp:.3}");
    }
}

#[test]
fn odd_and_tiny_sizes() {
    for (w, h) in [(1, 1), (1, 9), (9, 1), (15, 17), (16, 16), (17, 15), (33, 2), (200, 3)] {
        let img = picture(w, h, (w * 31 + h) as u64);
        for effort in [0, 4, 6] {
            let f = enc(&img, &q(80.0, effort));
            let d = dec(&f);
            assert_eq!((d.width(), d.height()), (w, h));
            // (two rows half the range apart lose much to the 4:2:0 chroma, as with cwebp: 17.7 dB at 33 x 2)
            let p = psnr(&rgb_of(&img), &d.to_bytes());
            assert!(p > 15.0, "{w} x {h}: {p:.2}");
        }
    }
}

/// An RGBA picture: the photo with a disc of soft alpha, clear outside (with noise under it).
fn cutout(w: u32, h: u32) -> Raster {
    let img = picture(w, h, 9);
    let rgb = img.to_bytes();
    let mut r = Rng(3);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 3) as usize;
            let d = (((x as f32 - w as f32 / 2.0).powi(2) + (y as f32 - h as f32 / 2.0).powi(2)).sqrt()) as i32;
            let a = ((h as i32 * 2 / 5 - d) * 6).clamp(0, 255) as u8;
            if a == 0 {
                px.extend_from_slice(&[r.below(256) as u8, r.below(256) as u8, r.below(256) as u8, 0]);
            } else {
                px.extend_from_slice(&[rgb[i], rgb[i + 1], rgb[i + 2], a]);
            }
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

/// The visible colour (premultiplied) and the alpha of RGBA bytes.
fn visible(px: &[u8]) -> Vec<u8> {
    px.chunks(4)
        .flat_map(|p| [0, 1, 2].map(|c| (p[c] as u32 * p[3] as u32 / 255) as u8).into_iter().chain([p[3]]))
        .collect()
}

#[test]
fn alpha_is_kept_exactly_and_filtered_every_way() {
    let img = cutout(120, 90);
    let src = img.to_bytes();
    let alpha: Vec<u8> = src.chunks(4).map(|p| p[3]).collect();
    let mut sizes = Vec::new();
    for filter in [AlphaFilter::None, AlphaFilter::Fast, AlphaFilter::Best] {
        for effort in [0, 1] {
            let f = enc(
                &img,
                &lossy(LossyOptions {
                    alpha: AlphaOptions { filter, effort, quality: 100 },
                    ..LossyOptions::default()
                }),
            );
            assert!(chunk(&f, b"ALPH").is_some());
            assert_eq!(&f[12..16], b"VP8X");
            assert_eq!(f[20] & 0x10, 0x10, "the alpha flag");
            let hd = chunk(&f, b"ALPH").unwrap()[0];
            assert_eq!(hd & 3, effort, "method");
            if filter == AlphaFilter::None || effort == 0 {
                assert_eq!((hd >> 2) & 3, 0);
            }
            let d = dec(&f);
            assert_eq!(d.format().mode, Mode::Rgba);
            let got = d.to_bytes();
            assert_eq!(got.chunks(4).map(|p| p[3]).collect::<Vec<_>>(), alpha, "{filter:?} {effort}");
            assert!(psnr(&visible(&src), &visible(&got)) > 30.0);
            sizes.push((filter, effort, f.len()));
        }
    }
    // raw levels are the largest; "best" is never larger than the others
    let get = |fi: AlphaFilter, e: u8| sizes.iter().find(|s| s.0 == fi && s.1 == e).unwrap().2;
    assert!(get(AlphaFilter::None, 0) > get(AlphaFilter::None, 1));
    assert!(get(AlphaFilter::Best, 1) <= get(AlphaFilter::Fast, 1).min(get(AlphaFilter::None, 1)));
}

#[test]
fn alpha_quality_reduces_the_levels() {
    let img = cutout(100, 100);
    let src = img.to_bytes();
    let levels = |px: &[u8]| {
        let mut seen = [false; 256];
        for p in px.chunks(4) {
            seen[p[3] as usize] = true;
        }
        seen.iter().filter(|&&s| s).count()
    };
    let full = levels(&src);
    assert!(full > 20);
    for (aq, most) in [(0u8, 2usize), (20, 6), (50, 12), (70, 16), (90, 176)] {
        let f = enc(
            &img,
            &lossy(LossyOptions {
                alpha: AlphaOptions { quality: aq, ..AlphaOptions::default() },
                ..LossyOptions::default()
            }),
        );
        assert_eq!((chunk(&f, b"ALPH").unwrap()[0] >> 4) & 3, 1, "the pre-processing bit");
        let got = dec(&f).to_bytes();
        let n = levels(&got);
        assert!(n <= most.min(full), "alpha quality {aq}: {n} levels");
        // clear and opaque stay put where the source has them
        for (s, g) in src.chunks(4).zip(got.chunks(4)) {
            if s[3] == 0 || s[3] == 255 {
                assert!((s[3] as i32 - g[3] as i32).abs() <= 40, "alpha quality {aq}");
            }
        }
    }
}

#[test]
fn exact_keeps_the_colour_under_clear_pixels() {
    let img = cutout(64, 64);
    let a = enc(&img, &lossy(LossyOptions::default()));
    let b = enc(&img, &EncodeOptions { exact: true, ..lossy(LossyOptions::default()) });
    // the noise under the clear pixels costs bytes when kept, and is smoothed away otherwise
    assert!(a.len() < b.len(), "{} {}", a.len(), b.len());
    let src = img.to_bytes();
    let got = dec(&b).to_bytes();
    let clear: Vec<(u8, u8)> =
        src.chunks(4).zip(got.chunks(4)).filter(|(s, _)| s[3] == 0).map(|(s, g)| (s[0], g[0])).collect();
    let err = clear.iter().map(|&(s, g)| (s as f64 - g as f64).abs()).sum::<f64>() / clear.len() as f64;
    assert!(err < 60.0, "exact keeps the noise roughly: mean error {err:.1}");
    // an opaque RGBA raster has no alpha chunk and decodes as RGB
    let rgba = img.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
    let mut opaque = rgba.to_bytes();
    for p in opaque.chunks_mut(4) {
        p[3] = 255;
    }
    let o = Raster::from_bytes(64, 64, PixelFormat::RGBA8, &opaque).unwrap();
    let f = enc(&o, &lossy(LossyOptions::default()));
    assert_eq!(&f[12..16], b"VP8 ");
    assert_eq!(dec(&f).format().mode, Mode::Rgb);
}

#[test]
fn image_crate_reads_the_alpha_plane() {
    let img = cutout(90, 70);
    for aq in [100, 60] {
        for filter in [AlphaFilter::None, AlphaFilter::Fast, AlphaFilter::Best] {
            let f = enc(
                &img,
                &lossy(LossyOptions {
                    alpha: AlphaOptions { quality: aq, filter, effort: 1 },
                    ..LossyOptions::default()
                }),
            );
            let ours = dec(&f).to_bytes();
            let theirs =
                image::load_from_memory_with_format(&f, image::ImageFormat::WebP).unwrap().to_rgba8().into_raw();
            let a: Vec<u8> = ours.chunks(4).map(|p| p[3]).collect();
            let b: Vec<u8> = theirs.chunks(4).map(|p| p[3]).collect();
            assert_eq!(a, b, "alpha quality {aq}, {filter:?}");
        }
    }
}

#[test]
fn every_input_mode_is_converted() {
    let img = picture(40, 30, 8);
    let want = rgb_of(&img);
    let fmts = [
        PixelFormat::new(Mode::Grey, imaging::Depth::U8),
        PixelFormat::new(Mode::GreyAlpha, imaging::Depth::U8),
        PixelFormat::new(Mode::Rgb, imaging::Depth::U16),
        PixelFormat::new(Mode::Rgba, imaging::Depth::U16),
        PixelFormat::new(Mode::Rgb, imaging::Depth::F32),
        PixelFormat::new(Mode::Cmyk, imaging::Depth::U8),
        PixelFormat::RGBA8,
    ];
    for fmt in fmts {
        let r = img.convert(fmt, &Default::default()).unwrap();
        let f = enc(&r, &q(90.0, 4));
        let d = dec(&f);
        let expect = rgb_of(&r);
        assert!(psnr(&expect, &rgb_of(&d)) > 33.0, "{fmt:?}");
        if fmt.mode == Mode::Rgb || fmt == PixelFormat::RGBA8 {
            assert!(psnr(&want, &rgb_of(&d)) > 33.0, "{fmt:?}");
        }
    }
    // indexed: expanded
    let pal = palette(&img);
    let f = enc(&pal, &q(90.0, 4));
    assert!(psnr(&rgb_of(&pal), &rgb_of(&dec(&f))) > 30.0);
}

fn palette(img: &Raster) -> Raster {
    let q = imaging::QuantizeOptions { colors: 64, ..Default::default() };
    img.to_indexed(&q).unwrap()
}

#[test]
fn metadata_is_written_as_for_lossless_files() {
    let img = picture(30, 20, 10);
    let mut meta = ImageMeta { orientation: imaging::Orientation::Rotate90, ..ImageMeta::default() };
    meta.icc = Some(imaging::IccProfile { name: String::new(), data: vec![7; 300] });
    meta.text.push(imaging::TextEntry::new("XML:com.adobe.xmp", "<x/>"));
    let f = webp::encode(&img, &meta, &q(75.0, 4)).unwrap();
    assert_eq!(&f[12..16], b"VP8X");
    assert_eq!(f[20] & 0x10, 0, "no alpha flag");
    assert!(chunk(&f, b"ICCP").is_some() && chunk(&f, b"EXIF").is_some() && chunk(&f, b"XMP ").is_some());
    let d = webp::decode(&f, &webp::DecodeOptions { apply_orientation: false, ..Default::default() }).unwrap();
    assert_eq!(d.meta.icc.unwrap().data, vec![7; 300]);
    assert_eq!(d.meta.orientation, imaging::Orientation::Rotate90);
    assert!(d.meta.text.iter().any(|t| t.value == "<x/>"));
    let o = EncodeOptions { write_icc: false, write_exif: false, write_xmp: false, ..q(75.0, 4) };
    let f = webp::encode(&img, &meta, &o).unwrap();
    assert_eq!(&f[12..16], b"VP8 ");
}

#[test]
fn bad_options_and_sizes_are_errors() {
    let img = picture(8, 8, 11);
    let cases: Vec<(LossyOptions, &str)> = vec![
        (LossyOptions { quality: 100.5, ..LossyOptions::default() }, "lossy WebP quality 100.5 is not 0 to 100"),
        (LossyOptions { quality: -1.0, ..LossyOptions::default() }, "lossy WebP quality -1 is not 0 to 100"),
        (LossyOptions { quality: f32::NAN, ..LossyOptions::default() }, "lossy WebP quality NaN is not 0 to 100"),
        (LossyOptions { effort: 7, ..LossyOptions::default() }, "lossy WebP effort 7 is not 0 to 6"),
        (
            LossyOptions { filter_strength: 101, ..LossyOptions::default() },
            "lossy WebP filter strength 101 is not 0 to 100",
        ),
        (LossyOptions { sharpness: 8, ..LossyOptions::default() }, "lossy WebP sharpness 8 is not 0 to 7"),
        (LossyOptions { segments: 0, ..LossyOptions::default() }, "lossy WebP segment count 0 is not 1 to 4"),
        (LossyOptions { segments: 5, ..LossyOptions::default() }, "lossy WebP segment count 5 is not 1 to 4"),
        (LossyOptions { sns: 101, ..LossyOptions::default() }, "lossy WebP SNS 101 is not 0 to 100"),
        (LossyOptions { partitions: 4, ..LossyOptions::default() }, "lossy WebP partitions 4 is not 0 to 3"),
        (
            LossyOptions { alpha: AlphaOptions { quality: 101, ..AlphaOptions::default() }, ..LossyOptions::default() },
            "lossy WebP alpha quality 101 is not 0 to 100",
        ),
        (
            LossyOptions { alpha: AlphaOptions { effort: 2, ..AlphaOptions::default() }, ..LossyOptions::default() },
            "lossy WebP alpha effort 2 is not 0 or 1",
        ),
    ];
    for (l, msg) in cases {
        let e = webp::encode(&img, &ImageMeta::default(), &lossy(l)).unwrap_err();
        assert_eq!((e.kind, e.to_string().as_str()), (ErrorKind::Invalid, msg));
    }
    let wide = Raster::new(16384, 1, PixelFormat::RGB8).unwrap();
    let e = webp::encode(&wide, &ImageMeta::default(), &lossy(LossyOptions::default())).unwrap_err();
    assert_eq!(e.to_string(), "a lossy WebP image is at most 16383 x 16383 pixels; this one is 16384 x 1");
    // the lossless limit is unchanged
    assert!(webp::encode(&wide, &ImageMeta::default(), &EncodeOptions::default()).is_ok());
    let wide = Raster::new(16383, 1, PixelFormat::RGB8).unwrap();
    assert!(webp::encode(&wide, &ImageMeta::default(), &lossy(LossyOptions::default())).is_ok());
}

#[test]
fn imaging_encode_and_the_lossless_default() {
    let img = picture(20, 20, 12);
    let o = imaging::EncodeOptions::WebP(q(75.0, 4));
    let f = imaging::encode(&img, &ImageMeta::default(), &o).unwrap();
    assert_eq!(&f[12..16], b"VP8 ");
    let d = imaging::decode(&f, &Default::default()).unwrap();
    assert_eq!(d.format, imaging::Format::WebP);
    // the default is lossless and gives the pixels back
    let f = webp::encode(&img, &ImageMeta::default(), &EncodeOptions::default()).unwrap();
    assert_eq!(&f[12..16], b"VP8L");
    assert_eq!(dec(&f), img);
}

#[test]
fn photos_of_the_test_writer_decode() {
    // the VP8L test writer's photo (sharp sawtooth gradients), with and without alpha
    for alpha in [false, true] {
        let im = photo(70, 50, alpha, 13);
        let fmt = if alpha { PixelFormat::RGBA8 } else { PixelFormat::RGB8 };
        let px = if alpha { im.rgba() } else { im.rgb() };
        let r = Raster::from_bytes(70, 50, fmt, &px).unwrap();
        let f = enc(&r, &q(85.0, 4));
        let d = dec(&f);
        assert_eq!(d.format().mode, if alpha { Mode::Rgba } else { Mode::Rgb });
        if alpha {
            assert_eq!(
                d.to_bytes().chunks(4).map(|p| p[3]).collect::<Vec<_>>(),
                px.chunks(4).map(|p| p[3]).collect::<Vec<_>>()
            );
        }
    }
}

// ------------------------------------------------------------------------------------------------------------
// 4i2: targets and lossy animation frames

use brightkiln::imaging::webp::{FrameCoding, FrameKind, Target};
use brightkiln::imaging::{AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, Dispose, OverMath};

fn target(t: Target, passes: u8) -> EncodeOptions {
    lossy(LossyOptions { target: t, passes, ..LossyOptions::default() })
}

#[test]
fn a_size_target_keeps_the_largest_file_that_fits() {
    let img = picture(160, 120, 20);
    let free = |quality: f32| enc(&img, &q(quality, 4)).len() as u64;
    let (small, big) = (free(20.0), free(95.0));
    for want in [small + 50, (small + big) / 2, big - 100] {
        let f = enc(&img, &target(Target::Size(want), 8));
        assert!(f.len() as u64 <= want, "target {want}: {} bytes", f.len());
        assert!(f.len() as u64 > want * 8 / 10, "target {want}: only {} bytes", f.len());
        assert!(psnr(&rgb_of(&img), &dec(&f).to_bytes()) > 25.0);
    }
    // more passes come closer
    let want = (small + big) / 2;
    let few = enc(&img, &target(Target::Size(want), 2)).len();
    let many = enc(&img, &target(Target::Size(want), 10)).len();
    assert!(many >= few && many as u64 <= want, "{few} {many} {want}");
    // one pass: the options' quality, even when it does not fit
    assert_eq!(enc(&img, &target(Target::Size(10), 1)), enc(&img, &q(75.0, 4)));
    // unreachable: the smallest file tried
    let f = enc(&img, &target(Target::Size(10), 6));
    assert!(f.len() as u64 <= small, "{} {small}", f.len());
    // a huge target: quality up to 100
    let f = enc(&img, &target(Target::Size(u64::MAX), 10));
    assert!(f.len() as u64 >= big * 9 / 10);
}

#[test]
fn a_psnr_target_keeps_the_smallest_file_reaching_it() {
    let img = picture(160, 120, 21);
    let src = rgb_of(&img);
    for db in [30.0f32, 36.0, 40.0] {
        let f = enc(&img, &target(Target::Psnr(db), 8));
        let p = psnr(&src, &dec(&f).to_bytes());
        assert!(p >= db as f64 - 1e-9, "target {db}: {p:.3}");
        assert!(p < db as f64 + 3.0, "target {db}: {p:.3}, more than needed");
    }
    let lo = enc(&img, &target(Target::Psnr(30.0), 8)).len();
    let hi = enc(&img, &target(Target::Psnr(40.0), 8)).len();
    assert!(lo < hi);
    // unreachable: the closest one (quality 100's region)
    let f = enc(&img, &target(Target::Psnr(99.0), 6));
    assert!(psnr(&src, &dec(&f).to_bytes()) > 40.0);
    // with alpha: of the colour times alpha, and the alpha
    let c = cutout(100, 80);
    let f = enc(&c, &target(Target::Psnr(35.0), 8));
    let p = psnr(&visible(&c.to_bytes()), &visible(&dec(&f).to_bytes()));
    assert!(p >= 34.0, "{p:.3}");
    // the same bytes for every thread count
    let one = enc(&img, &EncodeOptions { threads: 1, ..target(Target::Psnr(36.0), 6) });
    for threads in 2..=4 {
        assert_eq!(enc(&img, &EncodeOptions { threads, ..target(Target::Psnr(36.0), 6) }), one);
    }
}

#[test]
fn bad_targets_are_errors() {
    let img = picture(8, 8, 22);
    for (t, passes, msg) in [
        (Target::Size(0), 6, "lossy WebP target size 0 is not at least 1 byte"),
        (Target::Psnr(0.5), 6, "lossy WebP target PSNR 0.5 is not 1 to 99 dB"),
        (Target::Psnr(f32::INFINITY), 6, "lossy WebP target PSNR inf is not 1 to 99 dB"),
        (Target::None, 0, "lossy WebP passes 0 is not 1 to 10"),
        (Target::None, 11, "lossy WebP passes 11 is not 1 to 10"),
    ] {
        let e = webp::encode(&img, &ImageMeta::default(), &target(t, passes)).unwrap_err();
        assert_eq!(e.to_string(), msg);
    }
}

/// Three frames: a photo, a sprite of few colours drawn over it, and the photo moved.
fn animation(alpha_sprite: bool) -> AnimatedRaster {
    let mut a = AnimatedRaster::new(96, 64);
    a.frames.push(AnimFrame::new(picture(96, 64, 30), Delay::from_ms(80)));
    let mut px = Vec::new();
    for y in 0..32u32 {
        for x in 0..40u32 {
            let c = if (x / 8 + y / 8) % 2 == 0 { [200, 30, 30] } else { [20, 20, 180] };
            let al = if alpha_sprite && (x < 4 || y < 4) { 0 } else { 255 };
            px.extend_from_slice(&[c[0], c[1], c[2], al]);
        }
    }
    let sprite = Raster::from_bytes(40, 32, PixelFormat::RGBA8, &px).unwrap();
    a.frames.push(AnimFrame { x: 10, y: 8, blend: Blend::Over, ..AnimFrame::new(sprite, Delay::from_ms(80)) });
    a.frames.push(AnimFrame { dispose: Dispose::None, ..AnimFrame::new(picture(96, 64, 31), Delay::from_ms(80)) });
    a
}

/// The image chunk ids of each `ANMF` frame.
fn frame_kinds(f: &[u8]) -> Vec<Vec<[u8; 4]>> {
    let mut out = Vec::new();
    let mut i = 12;
    while i + 8 <= f.len() {
        let n = u32::from_le_bytes(f[i + 4..i + 8].try_into().unwrap()) as usize;
        if &f[i..i + 4] == b"ANMF" {
            let d = &f[i + 8 + 16..i + 8 + n];
            let mut j = 0;
            let mut ids = Vec::new();
            while j + 8 <= d.len() {
                let m = u32::from_le_bytes(d[j + 4..j + 8].try_into().unwrap()) as usize;
                ids.push(d[j..j + 4].try_into().unwrap());
                j += 8 + m + (m & 1);
            }
            out.push(ids);
        }
        i += 8 + n + (n & 1);
    }
    out
}

fn canvases(a: &AnimatedRaster) -> Vec<Vec<u8>> {
    let o = ComposeOptions { over: OverMath::Libwebp, ..ComposeOptions::default() };
    a.canvases(&o).unwrap().map(|c| c.unwrap().to_bytes()).collect()
}

#[test]
fn animation_frames_lossy_lossless_or_the_smaller() {
    let anim = animation(true);
    let want = canvases(&anim);
    let back = |f: &[u8]| webp::decode_animated(f, &webp::DecodeOptions::default()).unwrap().animation;
    // lossless (default): the same canvases
    let f = webp::encode_animated(&anim, &EncodeOptions::default()).unwrap();
    assert!(frame_kinds(&f).iter().all(|k| k == &[*b"VP8L"]));
    assert_eq!(canvases(&back(&f)), want);
    // as stills with lossy set: every frame lossy, the sprite with alpha
    let o = lossy(LossyOptions { quality: 90.0, ..LossyOptions::default() });
    let f = webp::encode_animated(&anim, &o).unwrap();
    let k = frame_kinds(&f);
    assert_eq!(k, vec![vec![*b"VP8 "], vec![*b"ALPH", *b"VP8 "], vec![*b"VP8 "]]);
    for (a, b) in canvases(&back(&f)).iter().zip(&want) {
        // (the photos about 42 dB; the frame with the red and blue checkered sprite about 30: 4:2:0 chroma)
        let p = psnr(&visible(a), &visible(b));
        assert!(p > 27.0, "{p:.2}");
    }
    // the smaller: the photos lossy, the sprite of few colours lossless
    let f = webp::encode_animated(&anim, &EncodeOptions { frames: FrameCoding::Smaller, ..EncodeOptions::default() })
        .unwrap();
    assert_eq!(frame_kinds(&f), vec![vec![*b"VP8 "], vec![*b"VP8L"], vec![*b"VP8 "]]);
    let lossless = webp::encode_animated(&anim, &EncodeOptions::default()).unwrap();
    assert!(f.len() < lossless.len());
    // one kind per frame
    let each = FrameCoding::Each(vec![FrameKind::Lossless, FrameKind::Lossy, FrameKind::Lossless]);
    let f = webp::encode_animated(&anim, &EncodeOptions { frames: each, ..EncodeOptions::default() }).unwrap();
    assert_eq!(frame_kinds(&f), vec![vec![*b"VP8L"], vec![*b"ALPH", *b"VP8 "], vec![*b"VP8L"]]);
    let c = canvases(&back(&f));
    assert_eq!(c[0], want[0]);
    assert_eq!(c[2], want[2], "a lossless frame covering the canvas restores it exactly");
    // a list of the wrong length
    let e = webp::encode_animated(
        &anim,
        &EncodeOptions { frames: FrameCoding::Each(vec![FrameKind::Lossy]), ..EncodeOptions::default() },
    )
    .unwrap_err();
    assert_eq!(e.to_string(), "FrameCoding::Each lists 1 frame kinds for 3 frames");
    // a target is not used for animations, and options are checked
    let o = lossy(LossyOptions { target: Target::Size(1), ..LossyOptions::default() });
    assert_eq!(
        webp::encode_animated(&anim, &o).unwrap(),
        webp::encode_animated(&anim, &lossy(LossyOptions::default())).unwrap()
    );
    let o = lossy(LossyOptions { effort: 9, ..LossyOptions::default() });
    assert_eq!(webp::encode_animated(&anim, &o).unwrap_err().to_string(), "lossy WebP effort 9 is not 0 to 6");
    // the same bytes for every thread count
    let o = EncodeOptions { frames: FrameCoding::Smaller, threads: 1, ..EncodeOptions::default() };
    let one = webp::encode_animated(&anim, &o).unwrap();
    assert_eq!(webp::encode_animated(&anim, &EncodeOptions { threads: 3, ..o }).unwrap(), one);
}

#[test]
fn lossy_frames_through_imaging_encode_animated() {
    let anim = animation(false);
    let o = imaging::EncodeOptions::WebP(lossy(LossyOptions::default()));
    let f = imaging::encode_animated(&anim, &o).unwrap();
    let d = imaging::decode_animated(&f, &Default::default()).unwrap();
    assert_eq!(d.animation.frames.len(), 3);
    assert!(frame_kinds(&f).iter().all(|k| k.contains(b"VP8 ")));
}

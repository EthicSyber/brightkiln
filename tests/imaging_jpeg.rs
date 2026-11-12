//! JPEG decoding: every sampling, colour and precision against a float reference; pieces against whole files;
//! metadata; damage; structural errors and warnings; lossless files decoded exactly; heights set by DNL markers;
//! scaled output. Files come from a test-side writer.
#![allow(clippy::needless_range_loop)]

mod jpeg_writer;

use brightkiln::imaging::jpeg::{self, DecodeOptions, JpegColor, JpegDecoder, Process, Scale};
use brightkiln::imaging::{Density, DensityUnit, Depth, ErrorKind, Limits, Mode, Orientation, PixelFormat, Raster};
use proptest::prelude::*;

use jpeg_writer::*;

#[test]
fn every_colour_and_common_sampling() {
    let samplings: [&[(usize, usize)]; 5] =
        [&[(1, 1)], &[(2, 1), (1, 1)], &[(2, 2), (1, 1)], &[(1, 2), (1, 1)], &[(4, 1), (1, 1)]];
    for (i, color) in COLORS.into_iter().enumerate() {
        for (j, smp) in samplings.iter().enumerate() {
            let n = color.comps();
            let hv: Vec<_> =
                (0..n).map(|c| if c == 0 || c == 3 { smp[0] } else { *smp.get(1).unwrap_or(&smp[0]) }).collect();
            for precision in [8u8, 12] {
                let s = Spec {
                    hv: hv.clone(),
                    precision,
                    seed: (i * 10 + j) as u64,
                    kind: j as u32,
                    ..Spec::new(37, 21, color)
                };
                check_against_reference(&s, false);
                check_against_reference(&s, true);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]
    #[test]
    fn random_files_match_the_reference(w in 1..50usize, h in 1..50usize, ci in 0..8usize, hv in prop::collection::vec((1..5usize, 1..5usize), 4),
                                        twelve: bool, interleave: bool, restart in 0..6u16, quality in 1..400u32,
                                        seed: u64, kind in 0..3u32, nearest: bool, std: bool) {
        let color = COLORS[ci];
        let hv = hv[..color.comps()].to_vec();
        let precision = if twelve { 12 } else { 8 };
        let s = Spec { hv, precision, interleave, restart, quality, seed, kind, std_tables: std && !twelve, ..Spec::new(w, h, color) };
        check_against_reference(&s, nearest);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn pieces_match_whole_files_even_damaged(w in 1..40usize, h in 1..40usize, ci in 0..8usize, restart in 0..4u16,
                                             seed: u64, damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
                                             cut in prop::option::of(any::<prop::sample::Index>()),
                                             sizes in prop::collection::vec(1..300usize, 1..5), partial: bool, strict: bool) {
        let s = Spec { restart, seed, hv: vec![(2, 1); 1].into_iter().chain(std::iter::repeat((1, 1))).take(COLORS[ci].comps()).collect(), ..Spec::new(w, h, COLORS[ci]) };
        let mut f = encode(&s).file;
        for (i, v) in damage {
            let at = i.index(f.len());
            f[at] = v;
        }
        if let Some(c) = cut {
            f.truncate(c.index(f.len() + 1));
        }
        let o = DecodeOptions { allow_partial: partial, strict, ..DecodeOptions::default() };
        let whole = jpeg::decode(&f, &o);
        same(&whole, &in_pieces(&f, &sizes, &o));
        same(&whole, &in_pieces(&f, &[1], &o));
    }
}

#[test]
fn damaged_data_is_an_error_or_skipped() {
    let (s, e) = restart_file();
    let partial = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    // a bad code in the first interval
    let mut f = e.file.clone();
    let at = e.scans[0] + 1;
    f[at..at + 4].copy_from_slice(&[0xFF, 0, 0xFF, 0]);
    let err = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Format);
    assert_eq!(err.message, "bad Huffman code in the scan data");
    let d = jpeg::decode(&f, &partial).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert!(d.warnings[0].message.ends_with("; the damaged blocks were skipped"));
    let ok = good_blocks(&s, &e, &d.raster);
    assert_eq!(ok.len(), 16);
    assert!(ok[2..].iter().all(|&b| b), "{ok:?}");

    // RST1 and the data of intervals 2 and 3 lost: decoding goes on after RST3
    let mut f = e.file.clone();
    let r1 = find(&f, &[0xFF, 0xD1]);
    let r3 = find(&f, &[0xFF, 0xD3]);
    f.drain(r1..r3);
    let err = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(err.message, "restart marker RST3 where RST1 was expected");
    assert_eq!(err.offset, Some(r1 as u64));
    let d = jpeg::decode(&f, &partial).unwrap();
    let ok = good_blocks(&s, &e, &d.raster);
    assert_eq!(
        ok,
        [true, true, true, true, false, false, false, false, true, true, true, true, true, true, true, true]
    );
    assert_eq!(d.raster.to_bytes()[8 * 4 + 1], 128);

    // RST1 removed: the data of interval 2 reads as junk up to RST2
    let mut f = e.file.clone();
    f.drain(r1..r1 + 2);
    let err = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(err.message, "restart marker RST2 where RST1 was expected");
    let d = jpeg::decode(&f, &partial).unwrap();
    let ok = good_blocks(&s, &e, &d.raster);
    assert_eq!(ok, [true, true, true, true, false, false, true, true, true, true, true, true, true, true, true, true]);

    // the file cut inside the scan
    let f = &e.file[..e.scans[0] + 20];
    let err = jpeg::decode(f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(err.message, "the file ends inside the scan data");
    let d = jpeg::decode(f, &partial).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert_eq!((d.raster.width(), d.raster.height()), (64, 16));
    assert_eq!(*d.raster.to_bytes().last().unwrap(), 128);

    // with no restart markers the rest of the scan is lost
    let s2 = Spec { restart: 0, ..s.clone() };
    let e2 = encode(&s2);
    let mut f = e2.file.clone();
    let at = e2.scans[0] + 1;
    f[at..at + 4].copy_from_slice(&[0xFF, 0, 0xFF, 0]);
    let d = jpeg::decode(&f, &partial).unwrap();
    let ok = good_blocks(&s2, &e2, &d.raster);
    assert!(!ok[15]);
}

#[test]
fn structural_errors() {
    assert_eq!(err_of(b"GIF89a").to_string(), "not a JPEG file at byte 0");
    assert_eq!(err_of(&[0xFF]).to_string(), "not a JPEG file at byte 0");
    let f = grey_file();
    let sof = find(&f, &[0xFF, 0xC0]);
    let with = |i: usize, v: u8| {
        let mut g = f.clone();
        g[i] = v;
        g
    };
    for (code, msg) in [
        (0xCA, "arithmetic-coded progressive JPEG is not supported yet"),
        (0xCB, "arithmetic-coded lossless JPEG is not supported yet"),
        (0xC5, "hierarchical JPEG is not supported"),
        (0xF7, "JPEG-LS files are not supported"),
    ] {
        let e = err_of(&with(sof + 1, code));
        assert_eq!(e.message, msg);
        assert_eq!(e.offset, Some(sof as u64));
    }
    assert_eq!(err_of(&with(sof + 4, 12)).message, "a baseline JPEG must have 8-bit precision");
    assert_eq!(err_of(&with(sof + 4, 10)).message, "10-bit precision is not supported (8 or 12 bits)");
    let mut g = f.clone();
    g[sof + 5..sof + 7].fill(0);
    assert_eq!(err_of(&g).message, "the frame's height is zero and no DNL marker follows the first scan");
    let mut g = f.clone();
    g[sof + 7..sof + 9].fill(0);
    assert_eq!(err_of(&g).message, "the image width is zero");
    assert_eq!(err_of(&with(sof + 11, 0x51)).message, "sampling factors must be 1 to 4");
    let dht = find(&f, &[0xFF, 0xC4]);
    let mut g = f.clone();
    g[dht + 5] = 3; // three one-bit codes
    assert!(err_of(&g).message.starts_with("bad Huffman table"));
    let sos = find(&f, &[0xFF, 0xDA]);
    assert_eq!(err_of(&with(sos + 6, 0x22)).message, "Huffman table DC 2 is not defined");
    assert_eq!(err_of(&with(sos + 5, 9)).message, "the scan names component 9, which the frame does not have");
    let mut g = f[..sof].to_vec();
    g.extend(&f[sos..]);
    assert_eq!(err_of(&g).message, "a scan comes before the frame header");
    let mut g = f[..sos].to_vec();
    g.extend(&f[sof..sos]);
    g.extend(&f[sos..]);
    assert_eq!(err_of(&g).message, "a second frame header");
    let e = jpeg::decode(
        &f,
        &DecodeOptions { limits: Limits { max_pixels: 100, ..Limits::default() }, ..DecodeOptions::default() },
    )
    .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    assert_eq!(err_of(&f[..sos]).message, "the file has no image data (no scan)");
    assert_eq!(err_of(&f[..sof]).message, "the file ends before the frame header");
    let mut two = Spec::new(8, 8, Color::Plain);
    two.hv = vec![(1, 1); 3];
    let g = encode(&two).file;
    let sof = find(&g, &[0xFF, 0xC0]);
    let mut h = g.clone();
    h[sof + 9] = 2;
    assert!(err_of(&h).message.starts_with("the frame header's length"));
}

#[test]
fn soft_problems_warn_or_fail_when_strict() {
    let f = grey_file();
    let good = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
    let strict = DecodeOptions { strict: true, ..DecodeOptions::default() };
    let sos = find(&f, &[0xFF, 0xDA]);
    let mut cases: Vec<(Vec<u8>, &str)> = vec![
        ([&f[..sos], b"xyz".as_slice(), &f[sos..]].concat(), "3 junk bytes before marker 0xFFDA"),
        (f[..f.len() - 2].to_vec(), "the file ends without an EOI marker"),
        ([&f[..], b"more"].concat(), "data after the EOI marker"),
        ([&f[..sos], &[0xFF, 0xD3], &f[sos..]].concat(), "unexpected restart marker RST3"),
    ];
    let (m, b) = jfif(1, 72, 72);
    let mut short = vec![];
    seg(&mut short, m, &b[..9]);
    cases.push(([&f[..2], &short, &f[2..]].concat(), "bad JFIF segment"));
    let mut icc = vec![];
    seg(&mut icc, 0xE2, &[b"ICC_PROFILE\0".as_slice(), &[2, 2], b"half"].concat());
    cases.push((
        [&f[..2], &icc, &f[2..]].concat(),
        "the ICC profile's chunks are incomplete or inconsistent; the profile was dropped",
    ));
    for (g, msg) in cases {
        let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
        assert_eq!(d.warnings.len(), 1, "{msg}: {:?}", d.warnings);
        assert_eq!(d.warnings[0].message, msg);
        assert_eq!(d.raster, good.raster);
        assert_eq!(jpeg::decode(&g, &strict).unwrap_err().message, msg);
    }
    // no Huffman tables: the standard ones
    let s = Spec { std_tables: true, ..Spec::new(30, 20, Color::Jfif) };
    let with_dht = jpeg::decode(&encode(&s).file, &DecodeOptions::default()).unwrap();
    let without = jpeg::decode(&encode(&Spec { no_dht: true, ..s }).file, &DecodeOptions::default()).unwrap();
    assert_eq!(without.raster, with_dht.raster);
    assert_eq!(without.warnings[0].message, "the file has no Huffman tables; the standard ones are used");
}

#[test]
fn metadata_is_read() {
    let icc: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
    let chunk = |i: u8, part: &[u8]| (0xE2, [b"ICC_PROFILE\0".as_slice(), &[i, 3], part].concat());
    // EXIF: orientation 6 and 300 dpi
    let n = 3u32;
    let off = 8 + 2 + 12 * n + 4;
    let exif = tiff(
        &[(0x0112, 3, 1, 6), (0x011A, 5, 1, off), (0x011B, 5, 1, off + 8)],
        &[0, 0, 1, 44, 0, 0, 0, 1, 0, 0, 1, 44, 0, 0, 0, 1],
    );
    let mut s = Spec::new(24, 16, Color::Grey);
    s.pre = vec![
        jfif(2, 40, 50),
        (0xE1, [b"Exif\0\0".as_slice(), &exif].concat()),
        chunk(2, &icc[100..200]),
        chunk(1, &icc[..100]),
        chunk(3, &icc[200..]),
        (0xE1, [b"http://ns.adobe.com/xap/1.0/\0".as_slice(), "<x:xmpmeta>é</x:xmpmeta>".as_bytes()].concat()),
        (0xFE, b"caf\xe9".to_vec()),
        (0xFE, "café".as_bytes().to_vec()),
        (0xE3, b"Meta\0data".to_vec()),
    ];
    let e = encode(&s);
    let d = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let m = &d.meta;
    assert_eq!(m.density, Some(Density { x: 4000, y: 5000, unit: DensityUnit::Meter }));
    assert_eq!(m.icc.as_ref().unwrap().data, icc);
    assert_eq!(m.text_value("XML:com.adobe.xmp"), Some("<x:xmpmeta>é</x:xmpmeta>"));
    let comments: Vec<&str> = m.text.iter().filter(|t| t.key == "Comment").map(|t| t.value.as_str()).collect();
    assert_eq!(comments, ["café", "café"]);
    assert_eq!(m.jpeg_segments.len(), 1);
    assert_eq!(m.jpeg_segments[0].app_number(), Some(3));
    assert_eq!(m.orientation, Orientation::Normal);
    assert_eq!((d.raster.width(), d.raster.height()), (16, 24));
    let plain = jpeg::decode(&e.file, &DecodeOptions { apply_orientation: false, ..DecodeOptions::default() }).unwrap();
    assert_eq!(plain.meta.orientation, Orientation::Rotate90);
    assert_eq!(plain.raster.orient(Orientation::Rotate90).unwrap(), d.raster);
    assert_eq!(plain.meta.exif.as_ref().unwrap(), &exif);
    // the orientation tag reads 1 once applied
    let mut fixed = exif.clone();
    fixed[8 + 2 + 8 + 1] = 1;
    assert_eq!(m.exif.as_ref().unwrap(), &fixed);

    let bare = jpeg::decode(&e.file, &DecodeOptions { keep_metadata: false, ..DecodeOptions::default() }).unwrap();
    assert!(bare.meta.text.is_empty() && bare.meta.icc.is_none() && bare.meta.exif.is_none());
    assert!(bare.meta.jpeg_segments.is_empty());
    assert_eq!(bare.meta.density, m.density);
    assert_eq!(bare.raster, d.raster);

    // density from EXIF when there is no JFIF segment
    s.pre.remove(0);
    let d = jpeg::decode(&encode(&s).file, &DecodeOptions::default()).unwrap();
    assert_eq!(d.meta.density, Some(Density { x: 300, y: 300, unit: DensityUnit::Inch }));

    let small = DecodeOptions { limits: Limits { max_metadata: 200, ..Limits::default() }, ..DecodeOptions::default() };
    let e2 = jpeg::decode(&encode(&s).file, &small).unwrap_err();
    assert_eq!((e2.kind, e2.message.as_str()), (ErrorKind::Limit, "metadata is larger than the limits allow"));
}

#[test]
fn colour_rules_and_header() {
    let cases = [
        (Color::Grey, JpegColor::Grey, Mode::Grey),
        (Color::Jfif, JpegColor::YCbCr, Mode::Rgb),
        (Color::Plain, JpegColor::YCbCr, Mode::Rgb),
        (Color::RgbIds, JpegColor::Rgb, Mode::Rgb),
        (Color::RgbApp14, JpegColor::Rgb, Mode::Rgb),
        (Color::CmykApp14, JpegColor::Cmyk, Mode::Rgb),
        (Color::CmykPlain, JpegColor::Cmyk, Mode::Rgb),
        (Color::Ycck, JpegColor::Ycck, Mode::Rgb),
    ];
    for (c, jc, mode) in cases {
        let s = Spec { restart: 3, ..Spec::new(20, 12, c) };
        let f = encode(&s).file;
        let h = jpeg::probe(&f).unwrap();
        assert_eq!(h.color, jc);
        assert_eq!((h.width, h.height, h.precision, h.process, h.restart_interval), (20, 12, 8, Process::Baseline, 3));
        assert_eq!(h.jfif, c == Color::Jfif);
        let d = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
        assert_eq!(d.raster.format(), PixelFormat::new(mode, Depth::U8));
        assert_eq!(d.header, h);
        if c.comps() == 4 {
            let ink = jpeg::decode(&f, &opts_keep()).unwrap().raster;
            assert_eq!(ink.format().mode, Mode::Cmyk);
            let (a, b) = (ink.to_bytes(), d.raster.to_bytes());
            for i in 0..20 * 12 {
                let k = a[i * 4 + 3] as u32;
                for ch in 0..3 {
                    let want = ((255 - a[i * 4 + ch] as u32) * (255 - k) + 127) / 255;
                    assert_eq!(b[i * 3 + ch] as u32, want);
                }
            }
        }
    }
    // an APP14 segment after the frame header still counts
    let f = encode(&Spec::new(8, 8, Color::Plain)).file;
    let sos = find(&f, &[0xFF, 0xDA]);
    let mut seg14 = vec![];
    let (m, b) = app14(0);
    seg(&mut seg14, m, &b);
    let g = [&f[..sos], &seg14, &f[sos..]].concat();
    assert_eq!(jpeg::probe(&g).unwrap().color, JpegColor::Rgb);
    assert_eq!(jpeg::decode(&g, &DecodeOptions::default()).unwrap().header.color_transform, Some(0));
}

#[test]
fn twelve_bit_output_and_readers() {
    let s = Spec { precision: 12, ..Spec::new(19, 9, Color::Jfif) };
    let f = encode(&s).file;
    let d = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::new(Mode::Rgb, Depth::U16));
    assert_eq!(d.header.process, Process::Extended);
    assert_eq!(d.meta.significant_bits, Some([12, 12, 12, 0]));
    for c in d.raster.to_bytes().chunks(2) {
        let v = u16::from_ne_bytes([c[0], c[1]]);
        assert_eq!(v, (v >> 4) << 4 | v >> 12);
    }
    let r = jpeg::decode_reader(std::io::Cursor::new(&f), &DecodeOptions::default()).unwrap();
    assert_eq!(r.raster, d.raster);
}

#[test]
fn cmyk_rasters_convert_through_rgb() {
    let mut r = Raster::new(3, 1, PixelFormat::new(Mode::Cmyk, Depth::U8)).unwrap();
    assert!(r.format().mode.has_color() && !r.format().mode.has_alpha());
    r.fill([1.0, 0.0, 0.0, 1.0]);
    assert_eq!(r.to_bytes()[..4], [0, 255, 255, 0]);
    let rgb = r.convert(PixelFormat::RGB8, &Default::default()).unwrap();
    assert_eq!(rgb.to_bytes()[..3], [255, 0, 0]);
    let back = rgb.convert(r.format(), &Default::default()).unwrap();
    assert_eq!(back, r);
    let ink = Raster::from_bytes(1, 1, PixelFormat::new(Mode::Cmyk, Depth::U8), &[0, 0, 0, 255]).unwrap();
    assert_eq!(ink.get_pixel(0, 0), Some([0.0, 0.0, 0.0, 1.0]));
    let png = brightkiln::imaging::png::encode(&ink, &Default::default()).unwrap();
    let p = brightkiln::imaging::png::decode(&png, &Default::default()).unwrap();
    assert_eq!(p.raster.get_pixel(0, 0), Some([0.0, 0.0, 0.0, 1.0]));
    assert_eq!(brightkiln::imaging::pnm::encode(&ink).unwrap()[..2], *b"P6");
}

#[test]
fn agrees_with_the_dev_reference_decoder() {
    use image::codecs::jpeg::JpegEncoder;
    use image::ExtendedColorType;
    let mut files = Vec::new();
    for (i, smp) in [[(1, 1), (1, 1), (1, 1)], [(2, 1), (1, 1), (1, 1)], [(2, 2), (1, 1), (1, 1)]].iter().enumerate() {
        let s = Spec { hv: smp.to_vec(), seed: i as u64, kind: 2, ..Spec::new(45, 33, Color::Jfif) };
        files.push((encode(&s).file, 3));
    }
    files.push((encode(&Spec { seed: 4, ..Spec::new(45, 33, Color::Grey) }).file, 1));
    let mut r = Lcg(8);
    for (ct, n) in [(ExtendedColorType::Rgb8, 3), (ExtendedColorType::L8, 1)] {
        let px: Vec<u8> = (0..61 * 47 * n).map(|i| ((i / n % 61) as u32 * 4 + r.below(16)) as u8).collect();
        for q in [50u8, 90] {
            let mut out = Vec::new();
            JpegEncoder::new_with_quality(&mut out, q).encode(&px, 61, 47, ct).unwrap();
            files.push((out, n));
        }
    }
    for (k, (f, n)) in files.iter().enumerate() {
        let ours = jpeg::decode(f, &DecodeOptions::default()).unwrap().raster.to_bytes();
        let theirs = image::load_from_memory_with_format(f, image::ImageFormat::Jpeg).unwrap();
        let theirs = if *n == 3 { theirs.to_rgb8().into_raw() } else { theirs.to_luma8().into_raw() };
        assert_eq!(ours.len(), theirs.len());
        let worst = ours.iter().zip(&theirs).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        let mean = ours.iter().zip(&theirs).map(|(a, b)| (*a as i32 - *b as i32).abs()).sum::<i32>() as f64
            / ours.len() as f64;
        assert!(worst <= 3 && mean <= 0.3, "file {k}: worst {worst}, mean {mean}");
    }
}

#[test]
fn offsets_count_bytes_after_the_end() {
    let f = grey_file();
    let sos = find(&f, &[0xFF, 0xDA]);
    let g = [&f[..sos], &[0xFF, 0xD9], b"trailing data"].concat();
    let whole = jpeg::decode(&g, &DecodeOptions::default());
    assert_eq!(whole.as_ref().unwrap_err().offset, Some(g.len() as u64));
    same(&whole, &in_pieces(&g, &[3], &DecodeOptions::default()));
}

#[test]
fn progressive_files_equal_their_sequential_twins() {
    let samplings: [&[(usize, usize)]; 4] = [&[(1, 1)], &[(2, 1), (1, 1)], &[(2, 2), (1, 1)], &[(1, 2), (1, 1)]];
    for (i, color) in COLORS.into_iter().enumerate() {
        for (j, smp) in samplings.iter().enumerate() {
            let n = color.comps();
            let hv: Vec<_> =
                (0..n).map(|c| if c == 0 || c == 3 { smp[0] } else { *smp.get(1).unwrap_or(&smp[0]) }).collect();
            for precision in [8u8, 12] {
                for restart in [0u16, 3] {
                    for interleave in [true, false] {
                        let s = Spec {
                            hv: hv.clone(),
                            precision,
                            restart,
                            interleave,
                            seed: (i * 10 + j) as u64,
                            kind: j as u32,
                            ..Spec::new(37, 21, color)
                        };
                        check_prog_twin(&s, &std_script(&s));
                    }
                }
            }
        }
    }
    // the decoder counts the scans
    let s = Spec::new(16, 16, Color::Jfif);
    let p = prog_file(&s, &encode(&s), &std_script(&s), 0);
    let mut d = JpegDecoder::new(&DecodeOptions::default());
    d.feed(&p.file).unwrap();
    assert_eq!(d.scans_done(), 10);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn random_progressive_scripts_match_the_twin(w in 1..50usize, h in 1..50usize, ci in 0..8usize,
                                                 hv in prop::collection::vec((1..5usize, 1..5usize), 4), twelve: bool,
                                                 restart in 0..6u16, seed: u64, script: u64,
                                                 sizes in prop::collection::vec(1..400usize, 1..4)) {
        random_prog(prog_case(w, h, ci, hv, twelve, restart, seed), script, sizes);
    }

    #[test]
    fn damaged_progressive_files_give_the_same_whole_or_in_pieces(w in 1..40usize, h in 1..40usize, ci in 0..8usize,
                                                                  restart in 0..4u16, seed: u64,
                                                                  damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
                                                                  cut in prop::option::of(any::<prop::sample::Index>()),
                                                                  sizes in prop::collection::vec(1..300usize, 1..5), partial: bool, strict: bool) {
        let s = prog_case(w, h, ci, vec![(2, 1), (1, 1), (1, 1), (2, 1)], false, restart, seed);
        damaged_prog(s, damage, cut, sizes, partial, strict);
    }
}

#[test]
fn snapshots_show_the_image_as_it_arrives() {
    // grey, DC only at full precision first: after that scan every 8 x 8 block is flat
    let s = Spec { kind: 1, ..Spec::new(40, 24, Color::Grey) };
    let e = encode(&s);
    let script = [ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 0)];
    let p = prog_file(&s, &e, &script, 0);
    let mut d = JpegDecoder::new(&DecodeOptions::default());
    let second = find(&p.file[p.scans[0]..], &[0xFF, 0xC4]) + p.scans[0];
    assert!(second < p.scans[1]);
    d.feed(&p.file[..second + 2]).unwrap();
    assert_eq!(d.scans_done(), 1);
    let snap = d.snapshot().unwrap().unwrap();
    let px = snap.to_bytes();
    for y in 0..24 {
        for x in 0..40 {
            assert_eq!(px[y * 40 + x], px[(y / 8 * 8) * 40 + x / 8 * 8], "({x}, {y})");
        }
    }
    // the mean of each block is about that of the final image's block
    d.feed(&p.file[second + 2..]).unwrap();
    let fin = d.finish().unwrap().raster.to_bytes();
    for by in 0..3 {
        for bx in 0..5 {
            let sum: i32 = (0..64).map(|i| fin[(by * 8 + i / 8) * 40 + bx * 8 + i % 8] as i32).sum();
            assert!((sum / 64 - px[by * 8 * 40 + bx * 8] as i32).abs() <= 4);
        }
    }
    // blocks not reached yet are mid grey; a sequential file shows its rows as they arrive
    let s = Spec { restart: 5, seed: 3, ..Spec::new(40, 40, Color::Grey) };
    let e = encode(&s);
    let rst2 = find(&e.file, &[0xFF, 0xD1]);
    let mut d = JpegDecoder::new(&DecodeOptions::default());
    d.feed(&e.file[..rst2 + 2]).unwrap();
    let px = d.snapshot().unwrap().unwrap().to_bytes();
    let whole = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap().raster.to_bytes();
    assert_eq!(px[..40 * 16], whole[..40 * 16]);
    assert!(px[40 * 16..].iter().all(|&v| v == 128));
    // after an error the snapshot still shows what was read
    let mut g = e.file.clone();
    let at = find(&g, &[0xFF, 0xD3]);
    g[at + 1] = 0xD5;
    let mut d = JpegDecoder::new(&DecodeOptions::default());
    assert!(d.feed(&g).is_err());
    let px = d.snapshot().unwrap().unwrap().to_bytes();
    assert_eq!(px[..40 * 16], whole[..40 * 16]);
}

#[test]
fn progressive_scan_problems() {
    let s = Spec { restart: 0, seed: 5, ..Spec::new(24, 16, Color::Jfif) };
    let e = encode(&s);
    let p = prog_file(&s, &e, &std_script(&s), 0);
    let strict = DecodeOptions { strict: true, ..DecodeOptions::default() };
    // hard errors in a scan header (Ss, Se, Ah/Al are the 3 bytes before the data)
    let patch = |scan: usize, ss: u8, se: u8, a: u8| {
        let mut f = p.file.clone();
        let at = p.scans[scan];
        f[at - 3..at].copy_from_slice(&[ss, se, a]);
        (f, at)
    };
    for (scan, ss, se, a, msg) in [
        (0, 0, 5, 0x01, "spectral selection 0 to 5 is not valid"),
        (1, 1, 64, 0x02, "spectral selection 1 to 64 is not valid"),
        (1, 6, 5, 0x02, "spectral selection 6 to 5 is not valid"),
        (1, 1, 5, 0x0E, "successive approximation 0, 14 is not valid"),
        (5, 1, 63, 0x30, "successive approximation 3, 0 is not valid"),
    ] {
        let (f, at) = patch(scan, ss, se, a);
        let err = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
        assert_eq!(err.message, msg);
        let sos = f[..at].windows(2).rposition(|w| w == [0xFF, 0xDA]).unwrap();
        assert_eq!(err.offset, Some(sos as u64));
    }
    let bad = prog_file(&s, &e, &[ps(&[0, 1, 2], 0, 0, 0, 0), ps(&[0, 1], 1, 63, 0, 0)], 0);
    assert_eq!(err_msg(&bad.file), "an AC scan must have exactly one component");
    // soft: an AC scan before its DC scan, a band coded twice, a refinement that does not follow
    for (script, msg) in [
        (vec![ps(&[0], 1, 63, 0, 0), ps(&[0], 0, 0, 0, 0)], "an AC scan of component 1 comes before its DC scan"),
        (
            vec![ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 0), ps(&[0], 1, 63, 0, 0)],
            "coefficients 1 to 63 of component 1 are coded twice",
        ),
        (
            vec![ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 2), ps(&[0], 1, 63, 1, 0)],
            "a refinement scan of component 1 does not follow the earlier scans",
        ),
    ] {
        let g = Spec::new(16, 16, Color::Grey);
        let f = prog_file(&g, &encode(&g), &script, 0).file;
        let err = jpeg::decode(&f, &strict).unwrap_err();
        assert_eq!(err.message, msg);
        let d = jpeg::decode(&f, &DecodeOptions { allow_partial: true, ..DecodeOptions::default() }).unwrap();
        assert_eq!(d.warnings[0].message, msg);
    }
    // an end-of-band run past the end of the scan: a warning, the image is fine
    let g = Spec { seed: 2, ..Spec::new(32, 32, Color::Grey) };
    let ge = encode(&g);
    let f = prog_file(&g, &ge, &[ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 0)], 5).file;
    let d = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.warnings[0].message, "an end-of-band run goes past the end of its scan");
    assert_eq!(d.raster, jpeg::decode(&ge.file, &DecodeOptions::default()).unwrap().raster);
    assert!(jpeg::decode(&f, &strict).is_err());
    // too many scans
    let o = DecodeOptions { max_scans: 9, ..DecodeOptions::default() };
    let err = jpeg::decode(&p.file, &o).unwrap_err();
    assert_eq!((err.kind, err.message.as_str()), (ErrorKind::Limit, "the file has more than 9 scans"));
    assert!(jpeg::decode(&p.file, &DecodeOptions { max_scans: 10, ..o }).is_ok());
}

#[test]
fn damaged_progressive_scans_keep_the_earlier_scans() {
    let s = Spec { restart: 2, seed: 11, kind: 1, ..Spec::new(64, 16, Color::Grey) };
    let e = encode(&s);
    let script = [ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 0)];
    let p = prog_file(&s, &e, &script, 0);
    // the AC scan's first restart interval goes missing
    let r0 = find(&p.file[p.scans[1]..], &[0xFF, 0xD0]) + p.scans[1];
    let f = [&p.file[..p.scans[1]], &p.file[r0..]].concat();
    assert!(jpeg::decode(&f, &DecodeOptions::default()).is_err());
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    let d = jpeg::decode(&f, &o).unwrap();
    assert!(d.warnings[0].message.ends_with("; the damaged blocks were skipped"), "{:?}", d.warnings);
    // the blocks after the damaged interval are exact; the damaged ones still have their DC (no mid grey)
    let twin = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap().raster.to_bytes();
    let got = d.raster.to_bytes();
    for y in 0..16 {
        for x in 0..64 {
            let block = (y / 8) * 8 + x / 8;
            if block >= 2 {
                assert_eq!(got[y * 64 + x], twin[y * 64 + x]);
            }
        }
    }
    let flat = (0..2).all(|b| {
        let v = got[b * 8];
        (0..64).all(|i| got[(i / 8) * 64 + b * 8 + i % 8] == v)
    });
    assert!(flat, "a block of the damaged interval should show only its DC");
}

#[test]
fn progressive_agrees_with_the_dev_reference_decoder() {
    for (i, smp) in [[(1, 1), (1, 1), (1, 1)], [(2, 2), (1, 1), (1, 1)]].iter().enumerate() {
        for restart in [0u16, 4] {
            let s = Spec { hv: smp.to_vec(), seed: i as u64, kind: 2, restart, ..Spec::new(45, 33, Color::Jfif) };
            let e = encode(&s);
            for script in [std_script(&s), random_script(&s, 7 + i as u64)] {
                let f = prog_file(&s, &e, &script, 0).file;
                let ours = jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster.to_bytes();
                let theirs = image::load_from_memory_with_format(&f, image::ImageFormat::Jpeg).unwrap().to_rgb8();
                let theirs = theirs.into_raw();
                assert_eq!(ours.len(), theirs.len());
                let worst = ours.iter().zip(&theirs).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
                let mean = ours.iter().zip(&theirs).map(|(a, b)| (*a as i32 - *b as i32).abs()).sum::<i32>() as f64
                    / ours.len() as f64;
                assert!(worst <= 3 && mean <= 0.3, "worst {worst}, mean {mean}");
            }
        }
    }
}

#[test]
fn lossless_files_decode_exactly() {
    let mut k = 0u64;
    for color in COLORS {
        for precision in [2u8, 7, 8, 9, 12, 16] {
            for pred in 1..=7u8 {
                let n = color.comps();
                let hv = if k.is_multiple_of(2) {
                    vec![(1, 1); n]
                } else {
                    (0..n).map(|c| if c == 0 || c == 3 { (2, 1 + (k % 3) as usize % 2) } else { (1, 1) }).collect()
                };
                let s = Spec {
                    hv,
                    precision,
                    restart: (k % 4) as u16 * 3,
                    interleave: !k.is_multiple_of(5),
                    seed: k,
                    kind: (k % 3) as u32,
                    ..Spec::new(23, 13, color)
                };
                check_lossless(&s, pred, (k % 3) as u8 % (precision - 1), !k.is_multiple_of(2));
                k += 1;
            }
        }
    }
    // whole-row restart intervals, the case encoders write
    let s = Spec { restart: 23, seed: 3, ..Spec::new(23, 13, Color::Grey) };
    check_lossless(&s, 6, 0, false);
    let s = Spec { restart: 12 * 2, interleave: true, seed: 4, ..Spec::new(23, 13, Color::RgbIds) };
    check_lossless(&s, 7, 2, false);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn random_lossless_files_decode_exactly(w in 1..40usize, h in 1..40usize, ci in 0..8usize,
                                            hv in prop::collection::vec((1..5usize, 1..5usize), 4),
                                            precision in 2..=16u8, pred in 1..=7u8, pt_seed: u8, interleave: bool,
                                            restart in 0..6u16, seed: u64, kind in 0..3u32, nearest: bool,
                                            sizes in prop::collection::vec(1..300usize, 1..4)) {
        let color = COLORS[ci];
        let hv = hv[..color.comps()].to_vec();
        let s = Spec { hv, precision, interleave, restart, seed, kind, ..Spec::new(w, h, color) };
        random_lossless(s, pred, pt_seed, nearest, sizes);
    }
}

#[test]
fn damaged_lossless_intervals_are_mid_grey() {
    let s = Spec { restart: 20, seed: 5, kind: 1, ..Spec::new(20, 6, Color::Grey) };
    let e = encode_lossless(&s, 4, 0);
    let st = e.scans[0];
    let r0 = find(&e.file[st..], &[0xFF, 0xD0]) + st;
    let r1 = find(&e.file[st..], &[0xFF, 0xD1]) + st;
    // the second interval's data goes missing; its restart marker stays
    let f = [&e.file[..r0 + 2], &e.file[r1..]].concat();
    assert_eq!(err_msg(&f), "the scan data ends early");
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    let d = jpeg::decode(&f, &o).unwrap();
    assert_eq!(d.warnings.len(), 1, "{:?}", d.warnings);
    assert_eq!(d.warnings[0].message, "the scan data ends early; the damaged blocks were skipped");
    let got = samples(&d.raster, 8);
    for y in 0..6 {
        for x in 0..20 {
            let want = if y == 1 { 128 } else { e.planes[0].0[y * 20 + x] };
            assert_eq!(got[y * 20 + x], want, "({x}, {y})");
        }
    }
    same(&jpeg::decode(&f, &o), &in_pieces(&f, &[1, 7, 64], &o));
    same(&jpeg::decode(&f, &o), &pieces_with_snapshots(&f, &[3, 50], &o));
}

#[test]
fn lossless_problems() {
    let s = Spec { seed: 2, kind: 1, ..Spec::new(9, 7, Color::Grey) };
    let e = encode_lossless(&s, 1, 0);
    let f = e.file.clone();
    let with = |i: usize, v: u8| {
        let mut g = f.clone();
        g[i] = v;
        g
    };
    let sos = find(&f, &[0xFF, 0xDA]);
    assert_eq!(err_msg(&with(sos + 7, 0)), "predictor 0 is only for hierarchical files");
    assert_eq!(err_msg(&with(sos + 7, 8)), "predictor 8 is not valid");
    assert_eq!(err_msg(&with(sos + 8, 1)), "a lossless scan's Se must be 0");
    assert_eq!(err_msg(&with(sos + 9, 8)), "point transform 8 is not valid for 8-bit precision");
    let e2 = err_of(&with(sos + 7, 8));
    assert_eq!(e2.offset, Some(sos as u64));
    // Ah is ignored, with a warning (an error when strict)
    let g = with(sos + 9, 0x10);
    let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.warnings[0].message, "a lossless scan's Ah is not 0 (ignored)");
    assert_eq!(d.raster, jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster);
    let strict = DecodeOptions { strict: true, ..DecodeOptions::default() };
    assert_eq!(jpeg::decode(&g, &strict).unwrap_err().message, "a lossless scan's Ah is not 0 (ignored)");
    let sof = find(&f, &[0xFF, 0xC3]);
    assert_eq!(err_msg(&with(sof + 4, 1)), "1-bit precision is not supported for lossless JPEG (2 to 16 bits)");
    assert_eq!(err_msg(&with(sof + 4, 17)), "17-bit precision is not supported for lossless JPEG (2 to 16 bits)");
    assert_eq!(err_msg(&with(sof + 1, 0xCB)), "arithmetic-coded lossless JPEG is not supported yet");
    assert_eq!(jpeg::probe(&f).unwrap().process, Process::Lossless);
    // a difference category past 16: the first sample's symbol renamed in the table
    let s0 = size_of(e.planes[0].0[0] - 128) as u8;
    let dht = find(&f, &[0xFF, 0xC4]);
    let nvals: usize = f[dht + 5..dht + 21].iter().map(|&c| c as usize).sum();
    let vi = (dht + 21..dht + 21 + nvals).find(|&i| f[i] == s0).unwrap();
    let g = with(vi, 17);
    assert_eq!(err_msg(&g), "bad lossless difference category 17");
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    let d = jpeg::decode(&g, &o).unwrap();
    assert_eq!(d.warnings[0].message, "bad lossless difference category 17; the damaged blocks were skipped");
    assert!(d.raster.to_bytes().iter().all(|&v| v == 128));
    // 8-bit data read as 2-bit: the samples overflow and are clamped, reported once
    let g = with(sof + 4, 2);
    let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
    let msgs: Vec<_> = d.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(msgs, ["lossless samples out of range were clamped"]);
    assert!(samples(&d.raster, 2).iter().all(|&v| v <= 3));
    assert_eq!(jpeg::decode(&g, &strict).unwrap_err().message, "lossless samples out of range were clamped");
}

#[test]
fn lossless_sixteen_bit_extremes() {
    // random 16-bit samples: differences near +-32768 and prediction that wraps
    let mut s = Spec { seed: 9, kind: 1, ..Spec::new(17, 5, Color::Grey) };
    s.precision = 16;
    for pred in 1..=7 {
        check_lossless(&s, pred, 0, false);
        check_lossless(&s, pred, 15, false);
    }
}

#[test]
fn dnl_files_decode_like_their_twins() {
    let samplings: [&[(usize, usize)]; 4] = [&[(1, 1)], &[(2, 1), (1, 1)], &[(2, 2), (1, 1)], &[(1, 2), (1, 1)]];
    let mut k = 0u64;
    for color in [Color::Grey, Color::Jfif, Color::RgbIds, Color::CmykApp14] {
        for smp in samplings {
            let n = color.comps();
            let hv: Vec<_> =
                (0..n).map(|c| if c == 0 || c == 3 { smp[0] } else { *smp.get(1).unwrap_or(&smp[0]) }).collect();
            for restart in [0u16, 2, 5] {
                for interleave in [true, false] {
                    k += 1;
                    let s = Spec {
                        hv: hv.clone(),
                        precision: if k.is_multiple_of(2) { 12 } else { 8 },
                        restart,
                        interleave,
                        seed: k,
                        kind: (k % 3) as u32,
                        ..Spec::new(29 + (k % 5) as usize, 17 + (k % 7) as usize, color)
                    };
                    let o = opts_keep();
                    let sizes = [1 + (k % 50) as usize, 97, 300];
                    let e = encode(&s);
                    check_dnl_twin(&e.file, &o, &sizes);
                    check_dnl_twin(&prog_file(&s, &e, &std_script(&s), 0).file, &o, &sizes);
                    let ls = Spec { precision: 2 + (k % 15) as u8, ..s.clone() };
                    let pt = (k % 3) as u8 % (ls.precision - 1);
                    check_dnl_twin(&encode_lossless(&ls, 1 + (k % 7) as u8, pt).file, &o, &sizes);
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn random_dnl_files_decode_like_their_twins(w in 1..40usize, h in 1..40usize, ci in 0..8usize,
                                                hv in prop::collection::vec((1..5usize, 1..5usize), 4),
                                                kind in 0..3u8, restart in 0..6u16, seed: u64,
                                                sizes in prop::collection::vec(1..300usize, 1..4)) {
        random_dnl(w, h, ci, hv, kind, restart, seed, sizes);
    }
}

#[test]
fn dnl_problems() {
    // 30 x 20 grey: three rows of blocks (heights 17 to 24)
    let s = Spec { seed: 9, ..Spec::new(30, 20, Color::Grey) };
    let f = encode(&s).file;
    let twin = jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster.to_bytes();
    let rows_equal = |d: &jpeg::Decoded, n: usize| assert_eq!(d.raster.to_bytes()[..30 * n], twin[..30 * n]);
    let missing = "the frame's height is zero and no DNL marker follows the first scan";

    // no DNL marker: an error, or the decoded rows
    let g = with_dnl(&f, Dnl::Absent);
    let e = err_of(&g);
    assert_eq!(e.message, missing);
    assert_eq!(e.offset, Some(first_scan(&g).1 as u64));
    let d = jpeg::decode(&g, &partial()).unwrap();
    assert_eq!(warning_messages(&d), vec![format!("{missing}; the decoded rows were kept")]);
    assert_eq!((d.raster.height(), d.header.height), (24, 24));
    rows_equal(&d, 20);
    // the file ends right after the first scan
    let cut = &g[..first_scan(&g).1];
    let e = err_of(cut);
    assert_eq!((e.message.as_str(), e.offset), (missing, Some(cut.len() as u64)));

    // a height past the decoded rows: an error, or the missing rows mid grey
    let g = with_dnl(&f, Dnl::Right(40));
    let e = err_of(&g);
    assert_eq!(e.message, "the DNL marker's height 40 needs more rows than the first scan decoded (24)");
    assert_eq!(e.offset, Some(first_scan(&g).1 as u64));
    let d = jpeg::decode(&g, &partial()).unwrap();
    assert_eq!(warning_messages(&d), vec![format!("{}; the missing rows are mid grey", e.message)]);
    assert_eq!(d.raster.height(), 40);
    rows_equal(&d, 20);
    assert!(d.raster.to_bytes()[30 * 24..].iter().all(|&v| v == 128));

    // a height short of the decoded rows: a warning (error when strict), extra rows dropped
    let g = with_dnl(&f, Dnl::Right(8));
    let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
    let short = "the DNL marker's height 8 is short of the decoded rows (17); the extra rows were dropped";
    assert_eq!(warning_messages(&d), vec![short.to_string()]);
    assert_eq!(d.raster.height(), 8);
    rows_equal(&d, 8);
    let strict = DecodeOptions { strict: true, ..DecodeOptions::default() };
    assert_eq!(jpeg::decode(&g, &strict).unwrap_err().message, short);
    // every height that needs three rows is exact
    for h in 17..=24 {
        let d = jpeg::decode(&with_dnl(&f, Dnl::Right(h)), &DecodeOptions::default()).unwrap();
        assert!(d.warnings.is_empty());
        assert_eq!(d.raster.height(), h as u32);
    }

    // bad DNL segments
    assert_eq!(err_of(&with_dnl(&f, Dnl::Before)).message, "the DNL marker must follow the first scan");
    assert_eq!(err_of(&with_dnl(&f, Dnl::Raw(&[0, 20, 0]))).message, "the DNL segment's length is not 4");
    assert_eq!(err_of(&with_dnl(&f, Dnl::Raw(&[0, 0]))).message, "the DNL marker's height is zero");
    // a late DNL: the height was missing where it was due
    let g = with_dnl(&f, Dnl::Late(20));
    assert_eq!(err_of(&g).message, missing);
    let d = jpeg::decode(&g, &partial()).unwrap();
    assert_eq!(
        warning_messages(&d),
        vec![format!("{missing}; the decoded rows were kept"), "unexpected DNL marker".to_string()]
    );
    assert_eq!(d.raster.height(), 24);

    // the rows grow within the limits
    let small = DecodeOptions { limits: Limits { max_height: 16, ..Limits::default() }, ..DecodeOptions::default() };
    let e = jpeg::decode(&with_dnl(&f, Dnl::Right(16)), &small).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);

    // restart intervals of two MCUs (four per row): the data ends at a row start or in the middle of a row
    let s = Spec { restart: 2, seed: 9, ..Spec::new(30, 20, Color::Grey) };
    let g = with_dnl(&encode(&s).file, Dnl::Right(20));
    let (start, end) = first_scan(&g);
    let rst: Vec<usize> = (start..end).filter(|&i| g[i] == 0xFF && (0xD0..=0xD7).contains(&g[i + 1])).collect();
    assert_eq!(rst.len(), 5);
    // the data after the fourth marker (MCU 8, the start of the last row) removed: two rows
    let mut h = g.clone();
    h.drain(rst[3] + 2..end);
    assert_eq!(err_of(&h).message, "the DNL marker's height 20 needs more rows than the first scan decoded (16)");
    // the data after the fifth marker (MCU 10, mid row) removed: damage
    let mut h = g.clone();
    h.drain(rst[4] + 2..end);
    let e = err_of(&h);
    assert_eq!((e.message.as_str(), e.offset), ("the scan data ends early", Some(rst[4] as u64 + 2)));
    let d = jpeg::decode(&h, &partial()).unwrap();
    assert_eq!(warning_messages(&d), vec!["the scan data ends early; the damaged blocks were skipped".to_string()]);
    assert_eq!(d.raster.height(), 20);
    assert_eq!(d.raster.to_bytes()[..30 * 16], twin[..30 * 16]);

    // a height past 65535: a lossless 1-pixel-wide file with 65536 rows of zero differences
    let mut f = vec![0xFF, 0xD8, 0xFF, 0xC3, 0, 11, 8, 0, 0, 0, 1, 1, 1, 0x11, 0];
    f.extend([0xFF, 0xC4, 0, 20, 0x00, 1]);
    f.extend([0u8; 16]);
    f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0x00, 1, 0, 0]);
    let ok_rows = |n: usize| {
        let mut g = f.clone();
        g.extend(vec![0u8; n / 8]);
        g.extend(dnl_seg(&(n as u16).to_be_bytes()));
        g.extend([0xFF, 0xD9]);
        g
    };
    let d = jpeg::decode(&ok_rows(65528), &DecodeOptions::default()).unwrap();
    assert_eq!((d.raster.width(), d.raster.height()), (1, 65528));
    f.extend(vec![0u8; 65536 / 8]);
    f.extend([0xFF, 0xD9]);
    assert_eq!(err_of(&f).message, "the image data goes past 65535 rows");
}

#[test]
fn scaled_output_matches_the_reference() {
    let samplings: [&[(usize, usize)]; 4] = [&[(1, 1)], &[(2, 1), (1, 1)], &[(2, 2), (1, 1)], &[(1, 2), (1, 1)]];
    let mut k = 0u64;
    for color in COLORS {
        for smp in samplings {
            let n = color.comps();
            let hv: Vec<_> =
                (0..n).map(|c| if c == 0 || c == 3 { smp[0] } else { *smp.get(1).unwrap_or(&smp[0]) }).collect();
            for scale in SCALES {
                k += 1;
                let s = Spec {
                    hv: hv.clone(),
                    precision: if k.is_multiple_of(3) { 12 } else { 8 },
                    seed: k,
                    kind: (k % 3) as u32,
                    ..Spec::new(37, 21, color)
                };
                check_scaled(&s, scale, k.is_multiple_of(2));
            }
        }
    }
    // the default is full size, and lossless files ignore the scale
    assert_eq!((Scale::default(), Scale::Full.divisor()), (Scale::Full, 1));
    let s = Spec { seed: 2, ..Spec::new(23, 13, Color::Jfif) };
    let f = encode_lossless(&s, 1, 0).file;
    let full = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
    let small = jpeg::decode(&f, &DecodeOptions { scale: Scale::Eighth, ..DecodeOptions::default() }).unwrap();
    assert!(full.raster == small.raster);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn random_scaled_files_match_the_reference(w in 1..50usize, h in 1..50usize, ci in 0..8usize,
                                               hv in prop::collection::vec((1..5usize, 1..5usize), 4),
                                               si in 0..3usize, twelve: bool, nearest: bool, seed: u64,
                                               sizes in prop::collection::vec(1..300usize, 1..4)) {
        random_scaled(w, h, ci, hv, SCALES[si], twelve, nearest, seed, sizes);
    }
}

#[test]
fn scaled_previews_and_orientation() {
    // at an eighth, a progressive file's DC scans already give the final image
    let s = Spec { hv: vec![(2, 2), (1, 1), (1, 1)], seed: 4, ..Spec::new(40, 24, Color::Jfif) };
    let mut script = dc_scans(&s, 0, 0);
    let n_dc = script.len();
    script.extend((0..3).map(|c| ps(&[c], 1, 63, 0, 0)));
    let p = prog_file(&s, &encode(&s), &script, 0);
    let o = DecodeOptions { scale: Scale::Eighth, ..DecodeOptions::default() };
    let full = jpeg::decode(&p.file, &o).unwrap();
    assert_eq!((full.raster.width(), full.raster.height()), (5, 3));
    let mut dec = JpegDecoder::new(&o);
    dec.feed(&p.file[..p.scans[n_dc]]).unwrap();
    assert_eq!(dec.scans_done(), n_dc as u32);
    assert!(dec.snapshot().unwrap().unwrap() == full.raster);
    // the orientation is applied after scaling
    let mut s = Spec { seed: 5, ..Spec::new(40, 24, Color::Grey) };
    let plain = jpeg::decode(&encode(&s).file, &o).unwrap().raster;
    s.pre = vec![(0xE1, [b"Exif\0\0".as_slice(), &tiff(&[(0x0112, 3, 1, 6)], &[])].concat())];
    let turned = jpeg::decode(&encode(&s).file, &o).unwrap().raster;
    assert!(turned == plain.orient(Orientation::Rotate90).unwrap());
}

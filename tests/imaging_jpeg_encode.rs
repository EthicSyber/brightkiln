//! The JPEG encoder (`jpeg::encode`): every colour, subsampling, process and restart setting read back by our
//! decoder, the same pixels from baseline and progressive files, the same bytes for any thread count, quality and
//! size in fixed ranges, quantization and Huffman tables as written, metadata, input modes and alpha, errors, the
//! `image` crate reading every file, and the wiring through `imaging::encode` and batch runs.

use brightkiln::imaging::batch::{Batch, DryRun, Input, Output, OutputFormat, Pipeline, RunOptions};
use brightkiln::imaging::jpeg::{
    self, AlphaFill, CmykOutput, DecodeOptions, EncodeOptions, JpegColor, Process, QuantTables, Restart, Subsampling,
};
use brightkiln::imaging::{
    self, ColorSpace, Density, DensityUnit, Depth, Format, IccProfile, ImageMeta, Mode, Orientation, PixelFormat,
    Raster, RawSegment, TextEntry,
};

/// A deterministic test picture: smooth gradients and waves, a hard-edged square and a little noise.
fn picture(w: u32, h: u32, fmt: PixelFormat, seed: u32) -> Raster {
    let mut r = Raster::new(w, h, fmt).unwrap();
    for y in 0..h {
        for x in 0..w {
            let n = ((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503) ^ seed.wrapping_mul(97)) >> 24) as f32;
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let sq = if (w / 4..w / 2).contains(&x) && (h / 3..2 * h / 3).contains(&y) { 0.3 } else { 0.0 };
            r.set_pixel(
                x,
                y,
                [
                    0.5 + 0.35 * (fx * 7.0 + seed as f32).sin() + 0.02 * (n / 255.0),
                    0.15 + 0.6 * fy + sq,
                    0.5 + 0.3 * (fx * fy * 12.0).cos(),
                    0.2 + 0.8 * fx,
                ],
            );
        }
    }
    r
}

fn keep() -> DecodeOptions {
    DecodeOptions { cmyk: CmykOutput::Keep, apply_orientation: false, strict: true, ..DecodeOptions::default() }
}

fn enc(r: &Raster, o: &EncodeOptions) -> Vec<u8> {
    jpeg::encode(r, &ImageMeta::default(), o).unwrap()
}

fn dec(f: &[u8]) -> jpeg::Decoded {
    let d = jpeg::decode(f, &keep()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    d
}

/// PSNR over the samples of two rasters of the same format.
fn psnr_bytes(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let mse = a.iter().zip(b).map(|(&x, &y)| (x as f64 - y as f64).powi(2)).sum::<f64>() / a.len() as f64;
    if mse == 0.0 {
        return 99.0;
    }
    10.0 * (255.0 * 255.0 / mse).log10()
}

fn rgb8(r: &Raster) -> Vec<u8> {
    r.convert(PixelFormat::RGB8, &Default::default()).unwrap().to_bytes()
}

const CMYK8: PixelFormat = PixelFormat { mode: Mode::Cmyk, depth: Depth::U8, space: ColorSpace::Srgb };
const SUBS: [Subsampling; 5] =
    [Subsampling::S444, Subsampling::S422, Subsampling::S420, Subsampling::S440, Subsampling::S411];

/// The segments of a file up to the first scan: (marker, body).
fn segments(f: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 2;
    while i + 4 <= f.len() && f[i] == 0xFF {
        let m = f[i + 1];
        let len = u16::from_be_bytes([f[i + 2], f[i + 3]]) as usize;
        out.push((m, f[i + 4..i + 2 + len].to_vec()));
        if m == 0xDA {
            break;
        }
        i += 2 + len;
    }
    out
}

#[test]
fn every_colour_and_subsampling_reads_back() {
    let rgb = picture(61, 37, PixelFormat::RGB8, 1);
    let grey = rgb.convert(PixelFormat::GREY8, &Default::default()).unwrap();
    let cmyk = rgb.convert(CMYK8, &Default::default()).unwrap();
    let cases: Vec<(&Raster, Option<JpegColor>, JpegColor, Mode)> = vec![
        (&rgb, None, JpegColor::YCbCr, Mode::Rgb),
        (&grey, None, JpegColor::Grey, Mode::Grey),
        (&cmyk, None, JpegColor::Ycck, Mode::Cmyk),
        (&rgb, Some(JpegColor::Rgb), JpegColor::Rgb, Mode::Rgb),
        (&rgb, Some(JpegColor::Grey), JpegColor::Grey, Mode::Grey),
        (&cmyk, Some(JpegColor::Cmyk), JpegColor::Cmyk, Mode::Cmyk),
        (&rgb, Some(JpegColor::Cmyk), JpegColor::Cmyk, Mode::Cmyk),
        (&cmyk, Some(JpegColor::YCbCr), JpegColor::YCbCr, Mode::Rgb),
    ];
    for (src, color, want, mode) in cases {
        for sub in SUBS {
            for progressive in [false, true] {
                let o = EncodeOptions { quality: 92, color, subsampling: sub, progressive, ..Default::default() };
                let d = dec(&enc(src, &o));
                let what = format!("{color:?} {sub:?} progressive {progressive}");
                assert_eq!(d.header.color, want, "{what}");
                assert_eq!(d.raster.format().mode, mode, "{what}");
                assert_eq!((d.raster.width(), d.raster.height()), (61, 37), "{what}");
                let process = if progressive { Process::Progressive } else { Process::Baseline };
                assert_eq!(d.header.process, process, "{what}");
                // what the file should hold, in the decoded raster's format
                // (grey is the luma of JPEG's YCbCr, with Rec. 601 weights)
                let co = imaging::ConvertOptions { luma_weights: [0.299, 0.587, 0.114], ..Default::default() };
                let target = src.convert(d.raster.format(), &co).unwrap();
                let p = psnr_bytes(&target.to_bytes(), &d.raster.to_bytes());
                let reduced = matches!(want, JpegColor::YCbCr | JpegColor::Ycck) && sub != Subsampling::S444;
                let floor = if want == JpegColor::Grey {
                    38.0
                } else if reduced {
                    30.0
                } else {
                    36.0
                };
                assert!(p > floor, "{what}: PSNR {p:.2}");
                // the sampling factors written
                let (h, v) = if matches!(want, JpegColor::YCbCr | JpegColor::Ycck) { sub.factors() } else { (1, 1) };
                assert_eq!((d.header.components[0].h, d.header.components[0].v), (h, v), "{what}");
            }
        }
    }
}

#[test]
fn processes_tables_and_restarts_give_the_same_pixels() {
    let sizes = [(1, 1), (7, 9), (17, 33), (65, 3), (40, 24)];
    for (k, &(w, h)) in sizes.iter().enumerate() {
        let rgb = picture(w, h, PixelFormat::RGB8, k as u32);
        let srcs = [
            rgb.clone(),
            rgb.convert(PixelFormat::GREY8, &Default::default()).unwrap(),
            rgb.convert(CMYK8, &Default::default()).unwrap(),
        ];
        for src in &srcs {
            for sub in SUBS {
                let base = EncodeOptions { subsampling: sub, quality: 80, ..Default::default() };
                let want = dec(&enc(src, &base)).raster;
                let variants = [
                    EncodeOptions { progressive: true, ..base.clone() },
                    EncodeOptions { optimize: false, ..base.clone() },
                    EncodeOptions { restart: Restart::Rows(1), ..base.clone() },
                    EncodeOptions { restart: Restart::Mcus(3), progressive: true, ..base.clone() },
                    EncodeOptions { restart: Restart::Mcus(1), optimize: false, ..base.clone() },
                    EncodeOptions { restart: Restart::Rows(2), progressive: true, ..base.clone() },
                ];
                for o in variants {
                    let f = enc(src, &o);
                    assert_eq!(dec(&f).raster, want, "{w} x {h} {:?} {o:?}", src.format().mode);
                    // a restart interval is set exactly when one is asked for
                    let dri = segments(&f).iter().any(|(m, _)| *m == 0xDD);
                    assert_eq!(dri, o.restart != Restart::None);
                }
            }
        }
    }
}

#[test]
fn optimized_tables_are_smaller_than_the_standard_ones() {
    let r = picture(160, 120, PixelFormat::RGB8, 3);
    let opt = enc(&r, &EncodeOptions::default());
    let std = enc(&r, &EncodeOptions { optimize: false, ..Default::default() });
    assert!(opt.len() < std.len(), "{} vs {}", opt.len(), std.len());
    // the standard tables are written as the standard gives them
    let dht: Vec<u8> = segments(&std).into_iter().filter(|(m, _)| *m == 0xC4).flat_map(|(_, b)| b).collect();
    assert_eq!(&dht[..17], &[0x00, 0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0]);
    assert!(dht.windows(17).any(|w| w == [0x11, 0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77]));
}

#[test]
fn the_same_bytes_for_any_thread_count() {
    let r = picture(203, 517, PixelFormat::RGB8, 4);
    let c = r.convert(CMYK8, &Default::default()).unwrap();
    for (src, sub) in [(&r, Subsampling::S420), (&r, Subsampling::S411), (&c, Subsampling::S440)] {
        for progressive in [false, true] {
            let o = |threads| EncodeOptions { threads, subsampling: sub, progressive, ..Default::default() };
            let one = enc(src, &o(1));
            for t in [0, 2, 3, 8] {
                assert_eq!(enc(src, &o(t)), one, "{t} threads");
            }
        }
    }
}

#[test]
fn quality_gives_sizes_and_psnr_in_range() {
    let r = picture(256, 192, PixelFormat::RGB8, 5);
    let mut last = 0;
    let mut rows = Vec::new();
    for q in [5u8, 10, 25, 50, 75, 90, 95, 100] {
        let f = enc(&r, &EncodeOptions { quality: q, ..Default::default() });
        let p = psnr_bytes(&rgb8(&r), &rgb8(&dec(&f).raster));
        assert!(f.len() > last, "quality {q}: {} bytes, not more than {last}", f.len());
        last = f.len();
        rows.push((q, f.len(), p));
    }
    // fixed ranges around what this encoder gives (sizes within about 10%, PSNR within about 1 dB)
    let want = [(50u8, 1600, 1950, 39.5, 41.5), (75, 2090, 2560, 41.5, 43.5), (90, 3400, 4150, 42.6, 44.6)];
    for (q, lo, hi, plo, phi) in want {
        let &(_, n, p) = rows.iter().find(|r| r.0 == q).unwrap();
        assert!((lo..=hi).contains(&n) && (plo..=phi).contains(&p), "quality {q}: {n} bytes, PSNR {p:.2}: {rows:?}");
    }
}

#[test]
fn quantization_tables_are_written_as_asked() {
    let r = picture(32, 32, PixelFormat::RGB8, 6);
    let zz = |f: &[u8], id: u8| -> Vec<u8> {
        let dqt: Vec<u8> = segments(f).into_iter().filter(|(m, _)| *m == 0xDB).flat_map(|(_, b)| b).collect();
        let at = dqt.chunks(65).position(|c| c[0] == id).unwrap();
        dqt[at * 65 + 1..at * 65 + 65].to_vec()
    };
    // quality 50 is the standard's table itself; its first values in zigzag order
    let f = enc(&r, &EncodeOptions { quality: 50, ..Default::default() });
    assert_eq!(&zz(&f, 0)[..6], &[16, 11, 12, 14, 12, 10]);
    assert_eq!(&zz(&f, 1)[..3], &[17, 18, 18]);
    // a chroma quality of its own
    let f = enc(&r, &EncodeOptions { quality: 50, chroma_quality: Some(100), ..Default::default() });
    assert_eq!(zz(&f, 1), vec![1; 64]);
    // custom tables, row order, written in zigzag order
    let luma: [u8; 64] = std::array::from_fn(|i| 1 + i as u8);
    let t = QuantTables { luma, chroma: [200; 64] };
    let f = enc(&r, &EncodeOptions { tables: Some(t), ..Default::default() });
    assert_eq!(&zz(&f, 0)[..6], &[1, 2, 9, 17, 10, 3]);
    assert_eq!(zz(&f, 1), vec![200; 64]);
    // grey files hold one table
    let g = enc(&r.convert(PixelFormat::GREY8, &Default::default()).unwrap(), &EncodeOptions::default());
    let dqt: usize = segments(&g).iter().filter(|(m, _)| *m == 0xDB).map(|(_, b)| b.len()).sum();
    assert_eq!(dqt, 65);
}

#[test]
fn metadata_is_written() {
    let r = picture(24, 16, PixelFormat::RGB8, 7);
    let exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x01\0\0\0\0\0\0\0".to_vec();
    let icc: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
    let long: String = "é".repeat(40_000); // 80 000 bytes: split over two segments, between characters
    let meta = ImageMeta {
        exif: Some(exif),
        orientation: Orientation::Rotate90,
        icc: Some(IccProfile { name: "p".into(), data: icc.clone() }),
        density: Some(Density { x: 300, y: 150, unit: DensityUnit::Inch }),
        text: vec![
            TextEntry::new("XML:com.adobe.xmp", "<x:xmpmeta/>"),
            TextEntry::new("Comment", "hello"),
            TextEntry::new("Comment", long.clone()),
            TextEntry::new("Title", "not written"),
        ],
        jpeg_segments: vec![
            RawSegment { marker: 0xED, data: b"Photoshop 3.0\0abc".to_vec() },
            RawSegment { marker: 0xE0, data: b"JFIF\0\x01\x02\0\0\x01\0\x01\0\0".to_vec() },
            RawSegment { marker: 0xEE, data: b"Adobe\0d\0\0\0\0\x01".to_vec() },
        ],
        ..ImageMeta::default()
    };
    let f = jpeg::encode(&r, &meta, &EncodeOptions::default()).unwrap();
    let markers: Vec<u8> = segments(&f).iter().map(|(m, _)| *m).collect();
    assert_eq!(markers, [0xE0, 0xE1, 0xE1, 0xE2, 0xE2, 0xE2, 0xED, 0xFE, 0xFE, 0xFE, 0xDB, 0xC0, 0xC4, 0xDA]);
    let d = dec(&f);
    assert_eq!(d.meta.orientation, Orientation::Rotate90);
    assert_eq!(d.meta.icc.as_ref().unwrap().data, icc);
    assert_eq!(d.meta.density, Some(Density { x: 300, y: 150, unit: DensityUnit::Inch }));
    assert_eq!(d.meta.text_value("XML:com.adobe.xmp"), Some("<x:xmpmeta/>"));
    let comments: Vec<&str> = d.meta.text.iter().filter(|t| t.key == "Comment").map(|t| t.value.as_str()).collect();
    assert_eq!(comments.len(), 3);
    assert_eq!((comments[0], [comments[1], comments[2]].concat()), ("hello", long));
    assert_eq!(d.meta.jpeg_segments, vec![RawSegment { marker: 0xED, data: b"Photoshop 3.0\0abc".to_vec() }]);
    // the decoder applies the orientation it finds
    let turned = jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster;
    assert_eq!((turned.width(), turned.height()), (16, 24));

    // every switch off: only what the colour needs
    let off = EncodeOptions {
        write_jfif: false,
        write_icc: false,
        write_exif: false,
        write_xmp: false,
        write_comments: false,
        write_segments: false,
        ..Default::default()
    };
    let f = jpeg::encode(&r, &meta, &off).unwrap();
    assert_eq!(segments(&f).iter().map(|(m, _)| *m).collect::<Vec<_>>(), [0xDB, 0xC0, 0xC4, 0xDA]);
    let d = dec(&f);
    assert!(d.meta.icc.is_none() && d.meta.exif.is_none() && d.meta.text.is_empty());
    // RGB and CMYK files say how they are stored even then
    let f = jpeg::encode(&r, &meta, &EncodeOptions { color: Some(JpegColor::Rgb), ..off.clone() }).unwrap();
    assert_eq!(segments(&f)[0], (0xEE, b"Adobe\0\x64\0\0\0\0\0".to_vec()));
    // an orientation without EXIF gets EXIF of its own; metres become centimetres
    let m2 = ImageMeta {
        orientation: Orientation::Rotate180,
        density: Some(Density { x: 11811, y: 5905, unit: DensityUnit::Meter }),
        ..ImageMeta::default()
    };
    let d = dec(&jpeg::encode(&r, &m2, &EncodeOptions::default()).unwrap());
    assert_eq!(d.meta.orientation, Orientation::Rotate180);
    assert_eq!(d.meta.density, Some(Density { x: 11800, y: 5900, unit: DensityUnit::Meter }));
    // a JPEG read and written again keeps its metadata
    let again = jpeg::encode(&d.raster, &d.meta, &EncodeOptions::default()).unwrap();
    assert_eq!(dec(&again).meta, d.meta);
}

#[test]
fn input_modes_and_alpha() {
    let rgb = picture(30, 20, PixelFormat::RGB8, 8);
    let o = EncodeOptions { quality: 95, subsampling: Subsampling::S444, ..Default::default() };
    // deeper, float and linear rasters are converted to 8-bit sRGB first: the same file as the 8-bit raster's
    for fmt in [
        PixelFormat::new(Mode::Rgb, Depth::U16),
        PixelFormat::new(Mode::Rgb, Depth::F32),
        PixelFormat { mode: Mode::Rgb, depth: Depth::F32, space: ColorSpace::Linear },
    ] {
        let deep = rgb.convert(fmt, &Default::default()).unwrap();
        let back8 = deep.convert(PixelFormat::RGB8, &Default::default()).unwrap();
        assert_eq!(enc(&deep, &o), enc(&back8, &o), "{fmt:?}");
    }
    // an opaque palette is expanded
    let mut ix = Raster::new(2, 1, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    ix.set_palette(vec![[255, 0, 0, 255], [0, 0, 255, 255]]).unwrap();
    let rgb_ix = ix.convert(PixelFormat::RGB8, &Default::default()).unwrap();
    assert_eq!(enc(&ix, &o), enc(&rgb_ix, &o));

    // alpha: flattened over the colour, dropped, or refused
    let mut half = Raster::new(16, 16, PixelFormat::RGBA8).unwrap();
    half.fill([0.0, 0.0, 0.0, 0.5]);
    let px = |f: &[u8]| dec(f).raster.get_pixel(8, 8).unwrap();
    let white = px(&enc(&half, &o));
    assert!(white[..3].iter().all(|v| (v - 0.5).abs() < 0.01), "{white:?}");
    let red = px(&enc(&half, &EncodeOptions { alpha: AlphaFill::Flatten([255, 0, 0]), ..o.clone() }));
    assert!((red[0] - 0.5).abs() < 0.02 && red[1] < 0.02, "{red:?}");
    let dropped = px(&enc(&half, &EncodeOptions { alpha: AlphaFill::Ignore, ..o.clone() }));
    assert!(dropped[..3].iter().all(|&v| v < 0.01), "{dropped:?}");
    let e = jpeg::encode(&half, &ImageMeta::default(), &EncodeOptions { alpha: AlphaFill::Error, ..o.clone() });
    assert_eq!(e.unwrap_err().message, "pixel (0, 0) is not opaque, and JPEG cannot hold alpha (AlphaFill::Error)");
    // Error refuses only pixels that are not opaque
    let opaque = rgb.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
    assert_eq!(enc(&opaque, &EncodeOptions { alpha: AlphaFill::Error, ..o.clone() }), enc(&rgb, &o));
    // grey with alpha is flattened over the colour's luma and stays grey
    let ga = Raster::new(8, 8, PixelFormat::new(Mode::GreyAlpha, Depth::U8)).unwrap();
    let d = dec(&enc(&ga, &o));
    assert_eq!(d.raster.format().mode, Mode::Grey);
    assert_eq!(d.raster.to_bytes(), vec![255; 64]);
    // a transparent palette entry is alpha too
    let mut tix = Raster::new(8, 8, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    tix.set_palette(vec![[0, 0, 0, 0]]).unwrap();
    assert_eq!(dec(&enc(&tix, &o)).raster.to_bytes(), vec![255; 64 * 3]);
}

#[test]
fn ycck_files_match_libjpeg() {
    // made by libjpeg (jpeg_set_colorspace JCS_YCCK, quality 100, 1 x 1 sampling) from the stored samples
    // C = 16 * (x % 16), M = 40, Y = 200, K = 10; Pillow reads its ink as 255 minus those (Adobe files are inverted)
    let f = include_bytes!("assets/libjpeg_ycck.jpg");
    let d = jpeg::decode(f, &keep()).unwrap();
    assert_eq!(d.header.color, JpegColor::Ycck);
    let px = d.raster.to_bytes();
    for x in 0..16 {
        let ink = [255 - 16 * x as i32, 215, 55, 245];
        for (c, &want) in ink.iter().enumerate() {
            let got = px[x * 4 + c] as i32;
            assert!((got - want).abs() <= 2, "pixel {x}, component {c}: {got} for {want}");
        }
    }
    // and our YCCK file of the same ink reads back as that ink
    let ink = Raster::from_bytes(16, 1, CMYK8, &px[..64]).unwrap();
    let o = EncodeOptions { quality: 100, subsampling: Subsampling::S444, ..Default::default() };
    let back = dec(&enc(&ink, &o)).raster.to_bytes();
    assert!(back.iter().zip(&px[..64]).all(|(&a, &b)| (a as i32 - b as i32).abs() <= 2), "{back:?}");
}

#[test]
fn errors() {
    let r = Raster::new(8, 8, PixelFormat::RGB8).unwrap();
    let err = |r: &Raster, meta: &ImageMeta, o: EncodeOptions| jpeg::encode(r, meta, &o).unwrap_err().message;
    let m = ImageMeta::default();
    let d = EncodeOptions::default;
    assert_eq!(err(&r, &m, EncodeOptions { quality: 101, ..d() }), "JPEG quality 101 is not 1 to 100");
    assert_eq!(err(&r, &m, EncodeOptions { chroma_quality: Some(0), ..d() }), "JPEG chroma quality 0 is not 1 to 100");
    let mut t = QuantTables { luma: [1; 64], chroma: [1; 64] };
    t.chroma[9] = 0;
    assert_eq!(
        err(&r, &m, EncodeOptions { tables: Some(t), ..d() }),
        "JPEG chroma quantization value 9 is 0 (1 to 255)"
    );
    assert_eq!(
        err(&r, &m, EncodeOptions { restart: Restart::Rows(0), ..d() }),
        "a JPEG restart interval of 0 is not allowed (Restart::None has none)"
    );
    let wide = Raster::new(20_000, 1, PixelFormat::GREY8).unwrap();
    assert_eq!(
        err(&wide, &m, EncodeOptions { restart: Restart::Rows(30), ..d() }),
        "a restart interval of 75000 MCUs is over the 65 535 a JPEG file can say (use fewer rows)"
    );
    let empty = Raster::new(0, 3, PixelFormat::RGB8).unwrap();
    assert_eq!(err(&empty, &m, d()), "a JPEG image cannot be empty (0 x 3)");
    let huge = Raster::new(65_536, 1, PixelFormat::GREY8).unwrap();
    assert_eq!(err(&huge, &m, d()), "a JPEG image is at most 65 535 x 65 535 pixels; this one is 65536 x 1");
    let big_exif = ImageMeta { exif: Some(vec![0; 70_000]), ..ImageMeta::default() };
    assert_eq!(err(&r, &big_exif, d()), "EXIF data of 70000 bytes does not fit in a JPEG segment (65527 at most)");
    let big_xmp =
        ImageMeta { text: vec![TextEntry::new("XML:com.adobe.xmp", "x".repeat(65_505))], ..ImageMeta::default() };
    // since 4k3b a long packet is written as extended XMP; a main packet too long beside an extended entry is not
    assert!(jpeg::encode(&r, &big_xmp, &d()).is_ok());
    let note = format!("HasExtendedXMP=\"{}\"{}", "0".repeat(32), "x".repeat(65_505));
    let both = ImageMeta {
        text: vec![TextEntry::new("XML:com.adobe.xmp", note), TextEntry::new("XML:com.adobe.xmp.extended", "y")],
        ..ImageMeta::default()
    };
    assert_eq!(
        err(&r, &both, d()),
        "the main XMP packet of 65554 bytes does not fit in a JPEG segment (65504 at most)"
    );
    let big_icc = ImageMeta {
        icc: Some(IccProfile { name: "p".into(), data: vec![0; 255 * 65519 + 1] }),
        ..ImageMeta::default()
    };
    assert_eq!(err(&r, &big_icc, d()), "an ICC profile of 16707346 bytes needs 256 JPEG segments (255 at most)");
    let big_seg =
        ImageMeta { jpeg_segments: vec![RawSegment { marker: 0xE5, data: vec![0; 65_534] }], ..ImageMeta::default() };
    assert_eq!(err(&r, &big_seg, d()), "an APP5 segment of 65534 bytes does not fit in a JPEG segment (65533 at most)");
    // the switches skip what is too long
    let off = EncodeOptions { write_exif: false, write_xmp: false, write_icc: false, write_segments: false, ..d() };
    for meta in [big_exif, big_xmp, big_icc, big_seg] {
        assert!(jpeg::encode(&r, &meta, &off).is_ok());
    }
}

#[test]
fn the_image_crate_reads_every_file() {
    let rgb = picture(45, 31, PixelFormat::RGB8, 9);
    let grey = rgb.convert(PixelFormat::GREY8, &Default::default()).unwrap();
    for (src, color) in [(&rgb, None), (&grey, None), (&rgb, Some(JpegColor::Rgb))] {
        for sub in SUBS {
            for (progressive, restart) in [(false, Restart::None), (true, Restart::None), (false, Restart::Rows(1))] {
                let o =
                    EncodeOptions { quality: 90, color, subsampling: sub, progressive, restart, ..Default::default() };
                let f = enc(src, &o);
                let ours = rgb8(&dec(&f).raster);
                let theirs = image::load_from_memory_with_format(&f, image::ImageFormat::Jpeg)
                    .unwrap_or_else(|e| panic!("{o:?}: {e}"))
                    .to_rgb8()
                    .into_raw();
                let p = psnr_bytes(&ours, &theirs);
                // the decoders differ in their inverse DCT and in how they upsample chroma
                let floor = match sub {
                    _ if color.is_some() || src.format().mode == Mode::Grey => 44.0,
                    Subsampling::S444 => 44.0,
                    Subsampling::S411 => 28.0,
                    _ => 33.0,
                };
                assert!(p > floor, "{o:?}: our decoder and image's differ, PSNR {p:.2}");
            }
        }
    }
}

#[test]
fn written_through_imaging_and_batches() {
    assert!(Format::Jpeg.can_encode());
    let o = imaging::EncodeOptions::for_format(Format::Jpeg).unwrap();
    assert_eq!(o, imaging::EncodeOptions::Jpeg(EncodeOptions::default()));
    assert_eq!(imaging::EncodeOptions::for_path("a/b.JPEG").unwrap(), o);
    let r = picture(20, 10, PixelFormat::RGB8, 10);
    let f = imaging::encode(&r, &ImageMeta::default(), &o).unwrap();
    assert_eq!(f, enc(&r, &EncodeOptions::default()));
    let opened = imaging::decode(&f, &Default::default()).unwrap();
    assert_eq!(opened.format, Format::Jpeg);
    // an animation of one frame is written as its canvas; longer ones are refused
    let mut anim = imaging::AnimatedRaster::new(20, 10);
    anim.frames.push(imaging::AnimFrame::new(r.clone(), imaging::Delay::from_ms(100)));
    assert_eq!(imaging::encode_animated(&anim, &o).unwrap(), f);
    anim.frames.push(imaging::AnimFrame::new(r.clone(), imaging::Delay::from_ms(100)));
    assert_eq!(imaging::encode_animated(&anim, &o).unwrap_err().message, "JPEG files cannot hold animations");
    // a batch writing JPEG input as JPEG
    let mut b = Batch::new(Pipeline::new(), Output::Memory).input(Input::Bytes { name: "a.jpg".into(), bytes: f });
    b.format = OutputFormat::SameAsInput { options: vec![o], fallback: imaging::EncodeOptions::Qoi };
    let rep = b.run(&RunOptions { dry_run: DryRun::Plan, ..Default::default() });
    assert_eq!(rep.items[0].outputs[0].name.as_deref(), Some("a.jpg"));
}

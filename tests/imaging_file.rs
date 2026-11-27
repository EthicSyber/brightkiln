//! One way in and out: format detection, `imaging::decode` / `open` for every format, `encode` / `save`.

use brightkiln::imaging::{
    self, bmp, jpeg, png, pnm, qoi, tiff, EncodeOptions, ErrorKind, Format, ImageMeta, Limits, OpenOptions,
    PixelFormat, Raster,
};

fn sample() -> Raster {
    // 384 different colours, so PNG keeps RGB
    let b: Vec<u8> =
        (0..24u32 * 16).flat_map(|i| [(i % 24 * 10) as u8, (i / 24 * 15) as u8, (i * 7 % 256) as u8]).collect();
    Raster::from_bytes(24, 16, PixelFormat::RGB8, &b).unwrap()
}

fn jpeg_file() -> Vec<u8> {
    let img = sample();
    let mut out = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90),
        &img.to_bytes(),
        24,
        16,
        image::ExtendedColorType::Rgb8,
    )
    .unwrap();
    out
}

#[test]
fn detect_by_content() {
    let img = sample();
    let files = [
        (pnm::encode(&img).unwrap(), Format::Pnm),
        (pnm::encode_pfm(&img).unwrap(), Format::Pnm),
        (png::encode(&img, &Default::default()).unwrap(), Format::Png),
        (jpeg_file(), Format::Jpeg),
        (bmp::encode(&img, &Default::default()).unwrap(), Format::Bmp),
        (qoi::encode(&img).unwrap(), Format::Qoi),
        (b"II*\0\x08\0\0\0".to_vec(), Format::Tiff),
        (b"MM\0*\0\0\0\x08".to_vec(), Format::Tiff),
        (b"II+\0\x08\0\0\0".to_vec(), Format::Tiff),
        (b"RIFF\0\0\0\0WEBPVP8L".to_vec(), Format::WebP),
        (b"GIF87a\x01\0".to_vec(), Format::Gif),
    ];
    for (f, want) in &files {
        assert_eq!(Format::detect(f), Some(*want));
    }
    for junk in [&b""[..], b"BM", b"BMxxxxxxxxxxxx\x07\0\0\0", b"P9 ", b"RIFF\0\0\0\0WAVE", b"\xFF\xD8"] {
        assert_eq!(Format::detect(junk), None, "{junk:?}");
    }
    // the name never decides
    let bmp_file = bmp::encode(&img, &Default::default()).unwrap();
    assert_eq!(imaging::decode(&bmp_file, &OpenOptions::default()).unwrap().format, Format::Bmp);
    for &f in Format::all() {
        assert_eq!(Format::from_extension(f.extension()), Some(f));
        assert_eq!(f.can_encode(), EncodeOptions::for_format(f).is_ok(), "{}", f.name());
    }
}

#[test]
fn decode_matches_each_codec() {
    let img = sample();
    let o = OpenOptions::default();
    let png_file = png::encode(&img, &Default::default()).unwrap();
    let d = imaging::decode(&png_file, &o).unwrap();
    assert_eq!(d.raster, png::decode(&png_file, &Default::default()).unwrap().raster);
    let jf = jpeg_file();
    let d = imaging::decode(&jf, &o).unwrap();
    assert_eq!(d.format, Format::Jpeg);
    assert_eq!(d.raster, jpeg::decode(&jf, &Default::default()).unwrap().raster);
    for (opts, fmt) in [
        (EncodeOptions::Pnm, Format::Pnm),
        (EncodeOptions::Png(png::EncodeOptions::default()), Format::Png),
        (EncodeOptions::Bmp(bmp::EncodeOptions::default()), Format::Bmp),
        (EncodeOptions::Qoi, Format::Qoi),
    ] {
        let f = imaging::encode(&img, &ImageMeta::default(), &opts).unwrap();
        let d = imaging::decode(&f, &o).unwrap();
        assert_eq!((d.format, &d.raster), (fmt, &img));
    }
    let pfm = imaging::encode(&img, &ImageMeta::default(), &EncodeOptions::Pfm).unwrap();
    assert_eq!(imaging::decode(&pfm, &o).unwrap().raster.format().depth, brightkiln::imaging::Depth::F32);
    // options reach the codec: limits, expand_palette, allow_partial
    let small = OpenOptions { limits: Limits { max_width: 8, ..Limits::default() }, ..o };
    for f in [png_file.clone(), jf.clone(), qoi::encode(&img).unwrap(), bmp::encode(&img, &Default::default()).unwrap()]
    {
        assert_eq!(imaging::decode(&f, &small).unwrap_err().kind, ErrorKind::Limit);
    }
    let mut ix = Raster::from_bytes(
        2,
        1,
        PixelFormat::new(brightkiln::imaging::Mode::Indexed, brightkiln::imaging::Depth::U8),
        &[0, 1],
    )
    .unwrap();
    ix.set_palette(vec![[1, 2, 3, 255], [4, 5, 6, 255]]).unwrap();
    let f = bmp::encode(&ix, &Default::default()).unwrap();
    assert_eq!(
        imaging::decode(&f, &OpenOptions { expand_palette: true, ..o }).unwrap().raster.format(),
        PixelFormat::RGBA8
    );
    let q = qoi::encode(&img).unwrap();
    let cut = &q[..q.len() / 2];
    assert!(imaging::decode(cut, &o).is_err());
    assert_eq!(imaging::decode(cut, &OpenOptions { allow_partial: true, ..o }).unwrap().warnings.len(), 1);
    // every recognized format is read now: a GIF too short to read says so
    let e = imaging::decode(b"GIF89a\x01\0\x01\0", &o).unwrap_err();
    assert_eq!(e.to_string(), "GIF header ends early at byte 10");
}

#[test]
fn save_and_open() {
    let dir = std::env::temp_dir().join(format!("bk_imaging_file_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let img = sample();
    for name in ["a.png", "b.BMP", "c.qoi", "d.ppm", "e.pfm"] {
        let path = dir.join(name);
        imaging::save(&path, &img, &ImageMeta::default(), &EncodeOptions::for_path(&path).unwrap()).unwrap();
        let back = imaging::open(&path, &OpenOptions::default()).unwrap();
        if name.ends_with("pfm") {
            assert_eq!(back.raster.convert(PixelFormat::RGB8, &Default::default()).unwrap(), img);
        } else {
            assert_eq!(back.raster, img, "{name}");
        }
        // saving again replaces the file
        imaging::save(&path, &img, &ImageMeta::default(), &EncodeOptions::for_path(&path).unwrap()).unwrap();
    }
    // no temporary files are left
    let mut names: Vec<String> =
        std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["a.png", "b.BMP", "c.qoi", "d.ppm", "e.pfm"]);
    // a file that is too large, a missing file, a folder that does not exist, an unknown extension
    let path = dir.join("a.png");
    let e = imaging::open(&path, &OpenOptions { max_file_bytes: 10, ..OpenOptions::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    assert_eq!(imaging::open(dir.join("nope.png"), &OpenOptions::default()).unwrap_err().kind, ErrorKind::Io);
    let e = imaging::save(dir.join("no/such/dir/x.png"), &img, &ImageMeta::default(), &EncodeOptions::Qoi).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Io);
    assert_eq!(EncodeOptions::for_path("x.xyz").unwrap_err().kind, ErrorKind::Invalid);
    for name in ["x.tif", "x.TIFF"] {
        assert_eq!(EncodeOptions::for_path(name).unwrap(), EncodeOptions::Tiff(tiff::EncodeOptions::default()));
    }
    assert_eq!(EncodeOptions::for_path("x.jpg").unwrap(), EncodeOptions::Jpeg(jpeg::EncodeOptions::default()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_pnm_without_pixels_is_an_error() {
    // found by the decode_animation fuzz target: a 5 x 0 PNM decoded to an empty image, and decode_animated gave
    // an animation its own validate refused
    for f in [
        &b"P5\r5\r0\r\r5\r5\r\r"[..],
        b"P5 0 3 255 ",
        b"P2 4 0 9 ",
        b"P4 0 1 ",
        b"Pf 0 2 -1.0 ",
        b"P7\nWIDTH 3\nHEIGHT 0\nDEPTH 1\nMAXVAL 255\nENDHDR\n",
    ] {
        let o = brightkiln::imaging::OpenOptions::default();
        let e = brightkiln::imaging::decode(f, &o).unwrap_err();
        assert_eq!(e.message, "PNM image has no pixels", "{f:?}");
        assert!(brightkiln::imaging::decode_animated(f, &o).is_err());
        assert!(brightkiln::imaging::probe(f).is_err());
    }
}

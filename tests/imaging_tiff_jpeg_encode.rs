//! TIFF files written with JPEG compression (`tiff::Compression::Jpeg`, piece 4k1): each strip or tile decodes to
//! exactly the pixels of a standalone JPEG file of the same rectangle with the same tables (for grey, YCbCr and
//! RGB), the tags, strips of whole MCU rows, tiles, threads, the options' errors and the text form.

use brightkiln::imaging::jpeg::{self, AlphaFill, JpegColor, Subsampling, Upsampling};
use brightkiln::imaging::tiff::{
    self, Compression, DecodeOptions, EncodeLayout, EncodeOptions, JpegOptions, Layout, Photometric,
};
use brightkiln::imaging::{ColorSpace, ConvertOptions, Depth, ErrorKind, ImageMeta, Mode, PixelFormat, Raster};
use brightkiln::Rect;

/// A smooth picture with some noise (photo-like), `w` x `h`, in `f`.
fn photo(f: PixelFormat, w: u32, h: u32, seed: u32) -> Raster {
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let n = (s >> 27) as i32 - 16;
            let r = (x * 255 / w.max(1)) as i32 + n;
            let g = (y * 255 / h.max(1)) as i32 - n;
            let b = (((x + y) * 3) % 256) as i32;
            let a = if (x / 5 + y / 3).is_multiple_of(4) { 90 } else { 255 };
            px.extend([r.clamp(0, 255) as u8, g.clamp(0, 255) as u8, b as u8, a]);
        }
    }
    let rgba = Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap();
    if f == PixelFormat::RGBA8 {
        rgba
    } else {
        rgba.convert(f, &ConvertOptions::default()).unwrap()
    }
}

/// The rectangle (`x`, `y`, `w`, `h`) of `r`, filled out to `fw` x `fh` by repeating its last column and row.
fn padded(r: &Raster, (x, y, w, h): (u32, u32, u32, u32), (fw, fh): (u32, u32)) -> Raster {
    let f = r.format();
    let bpp = f.bytes_per_pixel();
    let mut part = vec![0u8; (w * h) as usize * bpp];
    r.read_rect(Rect { x: x as i32, y: y as i32, w: w as i32, h: h as i32 }, f, &mut part, w as usize * bpp).unwrap();
    let mut out = Vec::with_capacity((fw * fh) as usize * bpp);
    for yy in 0..fh {
        let row = &part[(yy.min(h - 1) * w) as usize * bpp..][..w as usize * bpp];
        for xx in 0..fw {
            out.extend_from_slice(&row[xx.min(w - 1) as usize * bpp..][..bpp]);
        }
    }
    Raster::from_bytes(fw, fh, f, &out).unwrap()
}

fn strict() -> DecodeOptions {
    DecodeOptions { strict: true, ..DecodeOptions::default() }
}

fn jpeg_opts(o: &JpegOptions) -> jpeg::EncodeOptions {
    jpeg::EncodeOptions {
        quality: o.quality,
        chroma_quality: o.chroma_quality,
        tables: o.tables,
        subsampling: o.subsampling,
        color: o.color,
        optimize: o.optimize,
        alpha: o.alpha,
        ..jpeg::EncodeOptions::default()
    }
}

/// `r` as a standalone JPEG file decoded as TIFF pages are (linear upsampling), in `fmt`.
fn standalone(r: &Raster, o: &JpegOptions, fmt: PixelFormat) -> Vec<u8> {
    let f = jpeg::encode(r, &ImageMeta::default(), &jpeg_opts(o)).unwrap();
    let d = jpeg::decode(&f, &jpeg::DecodeOptions { upsampling: Upsampling::Linear, ..jpeg::DecodeOptions::default() })
        .unwrap();
    d.raster.convert(fmt, &ConvertOptions::default()).unwrap().to_bytes()
}

/// Decodes `f` and checks each unit's pixels against a standalone file of the same rectangle.
fn check_units(r: &Raster, f: &[u8], o: &JpegOptions) {
    let d = tiff::decode(f, &strict()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let out = d.raster.format();
    let (w, h) = (r.width(), r.height());
    assert_eq!((d.raster.width(), d.raster.height()), (w, h));
    let bpp = out.bytes_per_pixel();
    let got = d.raster.to_bytes();
    let (uw, uh, tiled) = match d.header.layout {
        Layout::Strips { rows_per_strip } => (w, rows_per_strip, false),
        Layout::Tiles { width, height } => (width, height, true),
        l => panic!("{l:?}"),
    };
    for y0 in (0..h).step_by(uh as usize) {
        for x0 in (0..w).step_by(uw as usize) {
            let (cw, ch) = ((w - x0).min(uw), (h - y0).min(uh));
            let frame = if tiled { (uw, uh) } else { (cw, ch) };
            let want = standalone(&padded(r, (x0, y0, cw, ch), frame), o, out);
            for yy in 0..ch {
                let g = &got[(((y0 + yy) * w + x0) as usize) * bpp..][..cw as usize * bpp];
                let e = &want[((yy * frame.0) as usize) * bpp..][..cw as usize * bpp];
                assert_eq!(g, e, "unit at ({x0}, {y0}), row {yy}, {o:?}");
            }
        }
    }
}

fn opts(jpeg: JpegOptions, layout: EncodeLayout) -> EncodeOptions {
    EncodeOptions { compression: Compression::Jpeg, jpeg, layout, ..EncodeOptions::default() }
}

#[test]
fn units_decode_as_standalone_files() {
    let m = ImageMeta::default();
    let layouts = [
        EncodeLayout::Strips,
        EncodeLayout::StripRows(1),
        EncodeLayout::StripRows(16),
        EncodeLayout::StripRows(40),
        EncodeLayout::Tiles { width: 32, height: 16 },
        EncodeLayout::Tiles { width: 64, height: 48 },
    ];
    let cases: [(PixelFormat, Option<JpegColor>, Subsampling); 9] = [
        (PixelFormat::RGB8, None, Subsampling::S420),
        (PixelFormat::RGB8, None, Subsampling::S444),
        (PixelFormat::RGB8, None, Subsampling::S422),
        (PixelFormat::RGB8, None, Subsampling::S411),
        (PixelFormat::RGB8, Some(JpegColor::Rgb), Subsampling::S420),
        (PixelFormat::RGB8, Some(JpegColor::Grey), Subsampling::S420),
        (PixelFormat::GREY8, None, Subsampling::S420),
        (PixelFormat::RGBA16, None, Subsampling::S420),
        (PixelFormat::new(Mode::GreyAlpha, Depth::U8), None, Subsampling::S444),
    ];
    for (i, (f, color, subsampling)) in cases.into_iter().enumerate() {
        for (w, h) in [(77, 53), (8, 8), (1, 33), (130, 9)] {
            let r = photo(f, w, h, i as u32 + w);
            for layout in layouts {
                let jo = JpegOptions { color, subsampling, quality: 60 + i as u8 * 4, ..JpegOptions::default() };
                let file = tiff::encode(&r, &m, &opts(jo, layout)).unwrap();
                check_units(&r, &file, &jo);
            }
        }
    }
}

#[test]
fn tags_and_colours() {
    let m = ImageMeta::default();
    let ph = |r: &Raster, jo: JpegOptions| {
        let f = tiff::encode(r, &m, &opts(jo, EncodeLayout::Strips)).unwrap();
        let p = tiff::probe(&f).unwrap();
        assert_eq!((p.compression, p.bits_per_sample), (Compression::Jpeg, 8));
        (p.photometric, p.samples_per_pixel, f)
    };
    let rgb = photo(PixelFormat::RGB8, 40, 20, 1);
    assert_eq!(ph(&rgb, JpegOptions::default()).0, Photometric::YCbCr);
    assert_eq!(ph(&rgb, JpegOptions { color: Some(JpegColor::Rgb), ..JpegOptions::default() }).0, Photometric::Rgb);
    let grey = ph(&photo(PixelFormat::GREY16, 40, 20, 2), JpegOptions::default());
    assert_eq!((grey.0, grey.1), (Photometric::BlackIsZero, 1));
    // CMYK: ink as it is, near the raster's
    let cmyk = photo(PixelFormat::RGB8, 40, 24, 3)
        .convert(PixelFormat::new(Mode::Cmyk, Depth::U8), &ConvertOptions::default())
        .unwrap();
    let (p, spp, f) = ph(&cmyk, JpegOptions { quality: 95, ..JpegOptions::default() });
    assert_eq!((p, spp), (Photometric::Separated, 4));
    let back = tiff::decode(&f, &strict()).unwrap().raster;
    assert_eq!(back.format().mode, Mode::Cmyk);
    let (a, b) = (cmyk.to_bytes(), back.to_bytes());
    let err: u64 = a.iter().zip(&b).map(|(&x, &y)| (x as i64 - y as i64).unsigned_abs().pow(2)).sum();
    assert!(err / (a.len() as u64) < 12, "mean squared error {}", err / a.len() as u64);
    // the YCbCr tags: subsampling as the frames are, so a strict decode gives no warning
    for s in [Subsampling::S444, Subsampling::S422, Subsampling::S420, Subsampling::S411] {
        let (_, _, f) = ph(&rgb, JpegOptions { subsampling: s, ..JpegOptions::default() });
        assert!(tiff::decode(&f, &strict()).unwrap().warnings.is_empty());
    }
    // an indexed raster with clear entries is flattened over the fill colour, like any alpha
    let mut ix = Raster::new(16, 16, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    ix.set_palette(vec![[0, 0, 0, 0], [200, 10, 10, 255]]).unwrap();
    let f = tiff::encode(&ix, &m, &opts(JpegOptions::default(), EncodeLayout::Strips)).unwrap();
    let back = tiff::decode(&f, &strict()).unwrap().raster;
    assert!(back.to_bytes().iter().all(|&v| v >= 250), "clear pixels drawn over white");
    // a linear raster is converted to sRGB first, as jpeg::encode does
    let lin = photo(PixelFormat::RGB8, 24, 16, 4);
    let lin16 = lin
        .convert(
            PixelFormat { space: ColorSpace::Linear, ..PixelFormat::new(Mode::Rgb, Depth::U16) },
            &ConvertOptions::default(),
        )
        .unwrap();
    let jo = JpegOptions::default();
    let a = tiff::decode(&tiff::encode(&lin, &m, &opts(jo, EncodeLayout::Strips)).unwrap(), &strict()).unwrap();
    let b = tiff::decode(&tiff::encode(&lin16, &m, &opts(jo, EncodeLayout::Strips)).unwrap(), &strict()).unwrap();
    let diff = a.raster.to_bytes().iter().zip(b.raster.to_bytes()).map(|(&x, y)| x.abs_diff(y)).max().unwrap();
    assert!(diff <= 2, "{diff}");
}

#[test]
fn strips_are_whole_mcu_rows() {
    let m = ImageMeta::default();
    let r = photo(PixelFormat::RGB8, 50, 70, 5);
    let rows = |jo: JpegOptions, layout| match tiff::probe(&tiff::encode(&r, &m, &opts(jo, layout)).unwrap())
        .unwrap()
        .layout
    {
        Layout::Strips { rows_per_strip } => rows_per_strip,
        l => panic!("{l:?}"),
    };
    let s444 = JpegOptions { subsampling: Subsampling::S444, ..JpegOptions::default() };
    assert_eq!(rows(JpegOptions::default(), EncodeLayout::StripRows(10)), 16);
    assert_eq!(rows(s444, EncodeLayout::StripRows(10)), 16);
    assert_eq!(rows(s444, EncodeLayout::StripRows(1)), 8);
    assert_eq!(rows(JpegOptions::default(), EncodeLayout::StripRows(17)), 32);
    assert_eq!(rows(JpegOptions::default(), EncodeLayout::StripRows(69)), 70);
    assert_eq!(rows(JpegOptions::default(), EncodeLayout::StripRows(500)), 70);
    // the default strips are about 64 KiB of samples, rounded to MCU rows
    let wide = photo(PixelFormat::RGB8, 1000, 300, 6);
    let f = tiff::encode(&wide, &m, &opts(JpegOptions::default(), EncodeLayout::Strips)).unwrap();
    assert_eq!(tiff::probe(&f).unwrap().layout, Layout::Strips { rows_per_strip: 32 });
    // tiles: whole MCUs wide; 4:1:1 needs 32
    let s411 = JpegOptions { subsampling: Subsampling::S411, ..JpegOptions::default() };
    let e = tiff::encode(&r, &m, &opts(s411, EncodeLayout::Tiles { width: 16, height: 16 })).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    let f = tiff::encode(&r, &m, &opts(s411, EncodeLayout::Tiles { width: 32, height: 16 })).unwrap();
    check_units(&r, &f, &s411);
    // a narrow image's tile is cut to whole MCUs: 4:1:1 to 32 even for a 20-pixel image
    let narrow = photo(PixelFormat::RGB8, 20, 20, 7);
    let f = tiff::encode(&narrow, &m, &opts(s411, EncodeLayout::Tiles { width: 64, height: 64 })).unwrap();
    assert_eq!(tiff::probe(&f).unwrap().layout, Layout::Tiles { width: 32, height: 32 });
    check_units(&narrow, &f, &s411);
}

#[test]
fn same_file_for_any_thread_count_and_pages() {
    let a = photo(PixelFormat::RGB8, 150, 130, 8);
    let b = photo(PixelFormat::GREY8, 90, 40, 9);
    let m = ImageMeta::default();
    for layout in [EncodeLayout::StripRows(16), EncodeLayout::Tiles { width: 32, height: 32 }] {
        for optimize in [true, false] {
            let jo = JpegOptions { optimize, ..JpegOptions::default() };
            let one = EncodeOptions { threads: 1, ..opts(jo, layout) };
            let f1 = tiff::encode_pages(&[(&a, &m), (&b, &m)], &one).unwrap();
            for threads in [2, 3, 8] {
                let f = tiff::encode_pages(&[(&a, &m), (&b, &m)], &EncodeOptions { threads, ..one }).unwrap();
                assert_eq!(f, f1, "{threads} threads, {layout:?}, optimize {optimize}");
            }
            let p1 = tiff::decode_page(&f1, 1, &strict()).unwrap();
            assert_eq!(p1.raster.format(), PixelFormat::GREY8);
        }
    }
    // optimized tables make a smaller file with the same pixels
    let o = opts(JpegOptions::default(), EncodeLayout::Strips);
    let small = tiff::encode(&a, &m, &o).unwrap();
    let std = tiff::encode(&a, &m, &EncodeOptions { jpeg: JpegOptions { optimize: false, ..o.jpeg }, ..o }).unwrap();
    assert!(small.len() < std.len(), "{} {}", small.len(), std.len());
    assert_eq!(tiff::decode(&small, &strict()).unwrap().raster, tiff::decode(&std, &strict()).unwrap().raster);
}

#[test]
fn option_errors() {
    let m = ImageMeta::default();
    let r = photo(PixelFormat::RGBA8, 16, 16, 10);
    let bad = [
        JpegOptions { color: Some(JpegColor::Ycck), ..JpegOptions::default() },
        JpegOptions { subsampling: Subsampling::S440, ..JpegOptions::default() },
        JpegOptions { quality: 0, ..JpegOptions::default() },
        JpegOptions { chroma_quality: Some(101), ..JpegOptions::default() },
        JpegOptions { tables: Some(jpeg::QuantTables { luma: [0; 64], chroma: [1; 64] }), ..JpegOptions::default() },
        JpegOptions { alpha: AlphaFill::Error, ..JpegOptions::default() },
    ];
    for jo in bad {
        let e = tiff::encode(&r, &m, &opts(jo, EncodeLayout::Strips)).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid, "{jo:?}");
    }
    // a predictor needs LZW or Deflate
    let o = EncodeOptions {
        predictor: Some(tiff::Predictor::Horizontal),
        ..opts(JpegOptions::default(), EncodeLayout::Strips)
    };
    assert_eq!(tiff::encode(&r, &m, &o).unwrap_err().kind, ErrorKind::Invalid);
    // tiles of 65 536 cannot be JPEG frames
    let wide = Raster::new(65_530, 1, PixelFormat::GREY8).unwrap();
    let o = opts(JpegOptions::default(), EncodeLayout::Tiles { width: 65536, height: 16 });
    assert_eq!(tiff::encode(&wide, &m, &o).unwrap_err().kind, ErrorKind::Invalid);
    // the options are checked whatever the compression says
    assert!(tiff::encode(&r, &m, &EncodeOptions { jpeg: bad[0], ..EncodeOptions::default() }).is_ok());
}

#[test]
fn opaque_alpha_with_error_and_ignore() {
    let m = ImageMeta::default();
    let mut r = photo(PixelFormat::RGBA8, 24, 24, 11);
    let ignore = JpegOptions { alpha: AlphaFill::Ignore, ..JpegOptions::default() };
    let f = tiff::encode(&r, &m, &opts(ignore, EncodeLayout::Strips)).unwrap();
    assert_eq!(tiff::decode(&f, &strict()).unwrap().raster.format(), PixelFormat::RGB8);
    r.fill([0.2, 0.4, 0.6, 1.0]);
    let err = JpegOptions { alpha: AlphaFill::Error, ..JpegOptions::default() };
    assert!(tiff::encode(&r, &m, &opts(err, EncodeLayout::Strips)).is_ok());
}

#![no_main]
use brightkiln::imaging::jpeg::{AlphaFill, JpegColor, Subsampling};
use brightkiln::imaging::tiff::{
    self, BigTiff, Compression, DecodeOptions, EncodeLayout, EncodeOptions, JpegOptions, Predictor,
};
use brightkiln::imaging::{
    ColorSpace, ConvertOptions, Density, DensityUnit, Depth, ErrorKind, ImageMeta, Limits, Mode, Orientation,
    PixelFormat, Raster, TextEntry,
};
use libfuzzer_sys::fuzz_target;

/// The raster the decoder should give back for `r` (see `tiff::EncodeOptions`).
fn expected(r: &Raster) -> Raster {
    let f = r.format();
    let c = |f| r.convert(f, &ConvertOptions::default()).unwrap();
    match (f.mode, f.depth) {
        (Mode::Indexed, _) if r.palette().iter().any(|p| p[3] != 255) => c(PixelFormat::RGBA8),
        (Mode::Indexed, _) => r.clone(),
        (Mode::Cmyk, Depth::F32) => c(PixelFormat { depth: Depth::U16, ..f }),
        (Mode::Cmyk, _) => r.clone(),
        (_, Depth::F32) if f.space != ColorSpace::Linear => c(PixelFormat { space: ColorSpace::Linear, ..f }),
        (_, Depth::U8 | Depth::U16) if f.space != ColorSpace::Srgb => c(PixelFormat { space: ColorSpace::Srgb, ..f }),
        _ => r.clone(),
    }
}

fn options(b: &[u8]) -> EncodeOptions {
    let g = |i: usize| b.get(i).copied().unwrap_or(0);
    let compressions = [
        Compression::Lzw,
        Compression::None,
        Compression::PackBits,
        Compression::Deflate,
        Compression::Group4,
        Compression::Jpeg,
    ];
    let predictor = match g(1) % 5 {
        0 | 1 => None,
        2 => Some(Predictor::None),
        3 => Some(Predictor::Horizontal),
        _ => Some(Predictor::Float),
    };
    let layout = match g(2) % 3 {
        0 => EncodeLayout::Strips,
        1 => EncodeLayout::StripRows(1 + g(3) as u32 % 20),
        _ => EncodeLayout::Tiles { width: 16 * (1 + g(3) as u32 % 4), height: 16 * (1 + g(4) as u32 % 4) },
    };
    EncodeOptions {
        compression: compressions[g(0) as usize % 6],
        deflate_level: g(5) % 10,
        predictor,
        layout,
        big_endian: g(6) & 1 == 1,
        big_tiff: if g(6) & 2 == 2 { BigTiff::Always } else { BigTiff::Auto },
        reduce: g(6) & 4 == 0,
        threads: 1 + (g(6) >> 3) as usize % 3,
        jpeg: JpegOptions {
            quality: 1 + g(7) % 100,
            subsampling: [Subsampling::S444, Subsampling::S422, Subsampling::S420, Subsampling::S411]
                [g(5) as usize % 4],
            color: [None, None, Some(JpegColor::Rgb), Some(JpegColor::Grey), Some(JpegColor::Cmyk)][g(1) as usize % 5],
            optimize: g(7) & 0x80 == 0,
            alpha: if g(4) & 0x80 == 0 { AlphaFill::default() } else { AlphaFill::Ignore },
            ..JpegOptions::default()
        },
    }
}

/// JPEG pages: every strip or tile must decode strictly, without warnings, at the raster's size.
fn check_jpeg(r: &Raster, meta: &ImageMeta, o: &EncodeOptions) {
    let file = match tiff::encode(r, meta, o) {
        Ok(f) => f,
        Err(e) => {
            assert_eq!(e.kind, ErrorKind::Invalid, "{e}");
            // a predictor, or tiles not a whole number of MCUs wide
            assert!(
                o.predictor.is_some_and(|p| p != Predictor::None) || matches!(o.layout, EncodeLayout::Tiles { .. }),
                "{e}"
            );
            return;
        }
    };
    let opts = DecodeOptions { apply_orientation: false, strict: true, ..DecodeOptions::default() };
    let back = tiff::decode(&file, &opts).unwrap();
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    assert_eq!((back.raster.width(), back.raster.height()), (r.width(), r.height()));
    // what decodes writes again
    let again = tiff::encode(&back.raster, &back.meta, o).unwrap();
    assert!(tiff::decode(&again, &opts).is_ok());
}

/// Writes, reads back and compares; option errors must be `Invalid` and only where the rules allow them.
fn check(r: &Raster, meta: &ImageMeta, o: &EncodeOptions) {
    if o.compression == Compression::Jpeg {
        return check_jpeg(r, meta, o);
    }
    let file = match tiff::encode(r, meta, o) {
        Ok(f) => f,
        Err(e) => {
            assert_eq!(e.kind, ErrorKind::Invalid, "{e}");
            // only predictor and Group 4 choices can fail on a valid raster
            assert!(o.predictor.is_some() || o.compression == Compression::Group4, "{e}");
            return;
        }
    };
    let opts = DecodeOptions { apply_orientation: false, strict: true, ..DecodeOptions::default() };
    let back = tiff::decode(&file, &opts).unwrap();
    assert!(back.warnings.is_empty());
    assert_eq!(back.trailing_bytes, 0);
    let want = expected(r);
    // indexed and CMYK samples are written as stored and read back as sRGB
    let space = if want.format().depth == Depth::F32 { ColorSpace::Linear } else { ColorSpace::Srgb };
    assert_eq!(back.raster.format(), PixelFormat { space, ..want.format() });
    assert_eq!(back.raster.to_bytes(), want.to_bytes());
    if want.format().mode == Mode::Indexed {
        let n = want.palette().len();
        assert_eq!(&back.raster.palette()[..n], want.palette());
        assert!(back.raster.palette()[n..].iter().all(|&c| c == [0, 0, 0, 255]));
    }
    // once written, metadata is stable
    let again = tiff::encode(&back.raster, &back.meta, o).unwrap();
    let back2 = tiff::decode(&again, &opts).unwrap();
    assert_eq!(back2.meta, back.meta);
    assert_eq!(back2.raster, back.raster);
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let (head, rest) = data.split_at(12);
    let o = options(&head[4..]);
    if head[0] & 1 == 1 {
        // a TIFF file: whatever decodes writes back
        let limits = Limits { max_pixels: 1 << 18, max_metadata: 1 << 16, ..Limits::default() };
        let dopts = DecodeOptions { limits, allow_partial: true, ..DecodeOptions::default() };
        let Ok(d) = tiff::decode(rest, &dopts) else { return };
        check(&d.raster, &d.meta, &o);
        return;
    }
    // a raster from the bytes
    let modes = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Cmyk, Mode::Indexed];
    let mode = modes[head[1] as usize % 6];
    let depth =
        if mode == Mode::Indexed { Depth::U8 } else { [Depth::U8, Depth::U16, Depth::F32][head[2] as usize % 3] };
    let space = if head[2] & 0x80 == 0x80 { ColorSpace::Linear } else { ColorSpace::Srgb };
    let (w, h) = (1 + head[3] as u32 % 70, 1 + (head[0] >> 1) as u32 % 40);
    let f = PixelFormat { mode, depth, space };
    let n = (w * h) as usize * f.bytes_per_pixel();
    let src = if rest.is_empty() { &[0u8][..] } else { rest };
    let colours = 1 + src[0] as usize;
    let mut px: Vec<u8> = (0..n).map(|i| src[i % src.len()]).collect();
    if mode == Mode::Indexed {
        px.iter_mut().for_each(|v| *v = (*v as usize % colours) as u8);
    } else if mode == Mode::Grey && depth == Depth::U8 && head[2] & 0x40 == 0x40 {
        // bilevel, 2 or 4-bit levels
        let step = [255u8, 85, 17][(head[2] >> 4) as usize % 3];
        px.iter_mut().for_each(|v| *v = (*v / step).saturating_mul(step));
    }
    let Ok(mut r) = Raster::from_bytes(w, h, f, &px) else { return };
    if mode == Mode::Indexed {
        let pal = (0..colours)
            .map(|i| {
                [src[i % src.len()], i as u8, (i * 5) as u8, if head[1] & 0x80 == 0x80 && i == 1 { 7 } else { 255 }]
            })
            .collect();
        r.set_palette(pal).unwrap();
    }
    let mut meta = ImageMeta::default();
    if head[1] & 0x40 == 0x40 {
        meta.text.push(TextEntry::new("Description", String::from_utf8_lossy(&src[..src.len().min(20)])));
        meta.density = Some(Density { x: src[0] as u32, y: 1 + w, unit: DensityUnit::Meter });
        meta.orientation = Orientation::from_exif(1 + (h % 8) as u16).unwrap_or(Orientation::Normal);
    }
    check(&r, &meta, &o);
});

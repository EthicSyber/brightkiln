#![no_main]
//! The JPEG encoder: any raster (every mode, depth and space, palettes short or long, any alpha) with any options
//! never panics; whatever encodes decodes strictly with our decoder at the same size, without warnings, and the
//! progressive file decodes to the same pixels as the baseline one, at 8 and 12 bits; lossless files decode to the
//! raster's own samples where they hold them unchanged; arithmetic-coded files decode to the pixels of their
//! Huffman-coded twins. JPEG files that decode are written again too.
use brightkiln::imaging::jpeg::{
    self, AlphaFill, Coding, DecodeOptions, EncodeOptions, JpegColor, Lossless, QuantTables, Restart, Scan,
    ScanScript, Subsampling,
};
use brightkiln::imaging::{ColorSpace, Depth, ImageMeta, Limits, Mode, PixelFormat, Raster};
use libfuzzer_sys::fuzz_target;

fn check(r: &Raster, meta: &ImageMeta, o: &EncodeOptions) {
    let file = match jpeg::encode(r, meta, o) {
        Ok(f) => f,
        // the errors the options or the image can cause; anything else is a failure
        Err(e) => {
            let m = &e.message;
            let lossless = m.contains("lossless") || m.contains("point transform") || m.contains("scan script");
            assert!(
                m.contains("not opaque") || m.contains("restart interval") || m.contains("does not fit") || lossless,
                "{m}"
            );
            return;
        }
    };
    let opts = DecodeOptions { strict: true, cmyk: jpeg::CmykOutput::Keep, ..DecodeOptions::default() };
    let d = jpeg::decode(&file, &opts).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!((d.raster.width(), d.raster.height()), (r.width(), r.height()));
    if o.lossless.is_some() {
        // exact when the samples are the raster's own: its depth, no point transform, no alpha changed
        let f = r.format();
        let plain = matches!(f.mode, Mode::Grey | Mode::Rgb | Mode::Cmyk)
            && f.depth != Depth::F32
            && f.space == ColorSpace::Srgb
            && o.precision == 0
            && o.color.is_none();
        if plain && o.lossless.is_some_and(|l| l.point_transform == 0) {
            assert_eq!(d.raster.to_bytes(), r.to_bytes());
        }
        let coded = if o.coding == Coding::Huffman { Coding::Arithmetic } else { Coding::Huffman };
        let twin = jpeg::encode(r, meta, &EncodeOptions { coding: coded, ..o.clone() }).unwrap();
        assert_eq!(jpeg::decode(&twin, &opts).unwrap().raster, d.raster);
        return;
    }
    assert_eq!(d.header.precision, if o.precision == 12 { 12 } else { 8 });
    assert_eq!(d.header.coding, o.coding);
    // the other coding gives the same pixels
    let coded = if o.coding == Coding::Huffman { Coding::Arithmetic } else { Coding::Huffman };
    let twin = jpeg::encode(r, meta, &EncodeOptions { coding: coded, ..o.clone() }).unwrap();
    assert_eq!(jpeg::decode(&twin, &opts).unwrap().raster, d.raster);
    let other = if o.scans.is_some() {
        EncodeOptions { scans: None, progressive: false, ..o.clone() }
    } else {
        EncodeOptions { progressive: !o.progressive, ..o.clone() }
    };
    match jpeg::encode(r, meta, &other) {
        Ok(f) => assert_eq!(jpeg::decode(&f, &opts).unwrap().raster, d.raster),
        // a progressive file's scans of one component count restart rows in blocks, not MCUs
        Err(e) => assert!(e.message.contains("restart interval"), "{}", e.message),
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 10 {
        return;
    }
    let (head, rest) = data.split_at(10);
    let colors = [
        None,
        Some(JpegColor::Grey),
        Some(JpegColor::YCbCr),
        Some(JpegColor::Rgb),
        Some(JpegColor::Cmyk),
        Some(JpegColor::Ycck),
    ];
    let subs = [Subsampling::S444, Subsampling::S422, Subsampling::S420, Subsampling::S440, Subsampling::S411];
    let restart = match head[8] % 4 {
        0 => Restart::None,
        1 => Restart::Rows(1 + head[9] as u16 % 4),
        2 => Restart::Mcus(1 + head[9] as u16 % 7),
        _ => Restart::Rows(u16::MAX),
    };
    let alpha = [AlphaFill::Flatten([head[9], 7, 200]), AlphaFill::Ignore, AlphaFill::Error][head[7] as usize % 3];
    let tables = (head[6] & 0x40 == 0x40).then(|| QuantTables {
        luma: std::array::from_fn(|i| 1 + (head[9] as usize + i * 3) as u8 % 255),
        chroma: [1 + head[5] % 255; 64],
    });
    let o = EncodeOptions {
        quality: 1 + head[4] % 100,
        chroma_quality: (head[6] & 0x80 == 0x80).then_some(1 + head[5] % 100),
        tables,
        subsampling: subs[head[6] as usize % 5],
        color: colors[(head[6] >> 3) as usize % 6],
        progressive: head[7] & 0x10 == 0x10,
        optimize: head[7] & 0x20 == 0,
        restart,
        alpha,
        threads: 1 + (head[7] >> 6) as usize,
        precision: if head[2] & 0x40 == 0x40 { 12 } else { 0 },
        coding: if head[3] & 0x80 == 0x80 { Coding::Arithmetic } else { Coding::Huffman },
        ..EncodeOptions::default()
    };
    // a scan script from the data: mostly refused, and those that pass decode as the sequential file
    let o = if head[8] & 0x80 == 0x80 && rest.len() >= 10 {
        let n = 1 + rest[0] as usize % 12;
        let scans: Vec<Scan> = rest[1..]
            .chunks_exact(4)
            .take(n)
            .map(|b| {
                let start = if b[1] & 0x80 == 0 { 0 } else { 1 + b[1] % 63 };
                let end = if start == 0 { 0 } else { (start + b[2] % 64).min(63) };
                Scan { components: 1 + b[0] % 15, start, end, high: (b[3] >> 4) % 4, low: (b[3] & 15) % 4 }
            })
            .collect();
        EncodeOptions { progressive: true, scans: ScanScript::new(&scans).ok(), lossless: None, ..o }
    } else {
        o
    };
    // lossless files: any predictor and point transform, precisions 2 to 16 or the raster's
    let o = if head[2] & 0x20 == 0x20 {
        let p = head[5] % 20;
        EncodeOptions {
            lossless: Some(Lossless { predictor: 1 + head[9] % 7, point_transform: (head[9] >> 3) % 4 }),
            precision: if p > 16 || p == 1 { 0 } else { p },
            progressive: false,
            color: o.color.filter(|c| !matches!(c, JpegColor::YCbCr | JpegColor::Ycck)),
            ..o
        }
    } else {
        o
    };
    if head[0] & 1 == 1 {
        // a JPEG file: whatever decodes is written back (with its metadata)
        let limits = Limits { max_pixels: 1 << 16, ..Limits::default() };
        let dopts = DecodeOptions { limits, cmyk: jpeg::CmykOutput::Keep, ..DecodeOptions::default() };
        let Ok(d) = jpeg::decode(rest, &dopts) else { return };
        check(&d.raster, &d.meta, &o);
        return;
    }
    let modes = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Cmyk, Mode::Indexed];
    let mode = modes[head[1] as usize % 6];
    let depth = if mode == Mode::Indexed {
        Depth::U8
    } else {
        [Depth::U8, Depth::U8, Depth::U16, Depth::F32][head[2] as usize % 4]
    };
    let space = if head[2] & 0x80 == 0x80 { ColorSpace::Linear } else { ColorSpace::Srgb };
    let (w, h) = (1 + head[3] as u32 % 70, 1 + (head[0] >> 1) as u32 % 50);
    let f = PixelFormat { mode, depth, space };
    let n = (w * h) as usize * f.bytes_per_pixel();
    let src = if rest.is_empty() { &[0u8][..] } else { rest };
    let mut px: Vec<u8> = (0..n).map(|i| src[i % src.len()]).collect();
    if depth == Depth::F32 {
        for c in px.as_chunks_mut::<4>().0 {
            *c = (c[0] as f32 / 255.0 * 1.2 - 0.1).to_le_bytes();
        }
    }
    let Ok(mut r) = Raster::from_bytes(w, h, f, &px) else { return };
    if mode == Mode::Indexed {
        let k = src[0] as usize;
        let pal = (0..k)
            .map(|i| [src[i % src.len()], i as u8, (i * 5) as u8, if i % 3 == 1 { (i * 7) as u8 } else { 255 }])
            .collect();
        let _ = r.set_palette(pal);
    }
    check(&r, &ImageMeta::default(), &o);
});

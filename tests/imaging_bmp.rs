//! BMP reading and writing: every header, depth and compression; round trips; cross-checks; damage and limits.

use brightkiln::imaging::bmp::{self, BmpBits, BmpCompression, DecodeOptions, EncodeOptions};
use brightkiln::imaging::{
    Density, DensityUnit, Depth, ErrorKind, IccProfile, ImageMeta, Limits, Mode, PixelFormat, Raster, RenderingIntent,
};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

fn raster(w: u32, h: u32, fmt: PixelFormat, seed: u64) -> Raster {
    let mut rng = Rng(seed);
    Raster::from_bytes(w, h, fmt, &rng.bytes((w * h) as usize * fmt.bytes_per_pixel())).unwrap()
}

fn indexed(w: u32, h: u32, colors: usize, seed: u64) -> Raster {
    let mut rng = Rng(seed);
    let idx: Vec<u8> = (0..w * h).map(|_| (rng.next() as usize % colors) as u8).collect();
    let mut r = Raster::from_bytes(w, h, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
    let pal = (0..colors).map(|_| [rng.next() as u8, rng.next() as u8, rng.next() as u8, 255]).collect();
    r.set_palette(pal).unwrap();
    r
}

fn dec(b: &[u8]) -> bmp::Decoded {
    bmp::decode(b, &DecodeOptions::default()).unwrap()
}

/// A hand-made BMP file.
struct Fix {
    header_size: usize,
    width: i32,
    height: i32,
    bits: u16,
    comp: u32,
    /// Masks written after a 40-byte header, or inside a longer one.
    masks: Vec<u32>,
    /// Palette entries as RGB.
    palette: Vec<[u8; 3]>,
    /// The pixel data as stored.
    data: Vec<u8>,
    /// Extra bytes after the pixel data.
    tail: Vec<u8>,
    xppm: i32,
    /// Bytes 56.. of a V4/V5 header (colour space onward), when given.
    v4: Vec<u8>,
}

impl Default for Fix {
    fn default() -> Self {
        Fix {
            header_size: 40,
            width: 1,
            height: 1,
            bits: 24,
            comp: 0,
            masks: vec![],
            palette: vec![],
            data: vec![],
            tail: vec![],
            xppm: 0,
            v4: vec![],
        }
    }
}

impl Fix {
    fn build(&self) -> Vec<u8> {
        let mut h = Vec::new();
        let hs = self.header_size;
        h.extend_from_slice(&(hs as u32).to_le_bytes());
        if hs == 12 {
            h.extend_from_slice(&(self.width as u16).to_le_bytes());
            h.extend_from_slice(&(self.height as u16).to_le_bytes());
            h.extend_from_slice(&1u16.to_le_bytes());
            h.extend_from_slice(&self.bits.to_le_bytes());
        } else {
            h.extend_from_slice(&self.width.to_le_bytes());
            h.extend_from_slice(&self.height.to_le_bytes());
            h.extend_from_slice(&1u16.to_le_bytes());
            h.extend_from_slice(&self.bits.to_le_bytes());
            for v in
                [self.comp, self.data.len() as u32, self.xppm as u32, self.xppm as u32, self.palette.len() as u32, 0]
            {
                h.extend_from_slice(&v.to_le_bytes());
            }
            if hs >= 52 && hs != 64 {
                for i in 0..((hs.min(56) - 40) / 4) {
                    h.extend_from_slice(&self.masks.get(i).copied().unwrap_or(0).to_le_bytes());
                }
            }
            h.extend_from_slice(&self.v4);
            h.resize(hs, 0);
            if hs == 40 || hs == 64 {
                for m in &self.masks {
                    h.extend_from_slice(&m.to_le_bytes());
                }
            }
        }
        for p in &self.palette {
            h.extend_from_slice(&[p[2], p[1], p[0]]);
            if hs != 12 {
                h.push(0);
            }
        }
        let off = 14 + h.len();
        let mut f = b"BM".to_vec();
        f.extend_from_slice(&((off + self.data.len() + self.tail.len()) as u32).to_le_bytes());
        f.extend_from_slice(&[0; 4]);
        f.extend_from_slice(&(off as u32).to_le_bytes());
        f.extend_from_slice(&h);
        f.extend_from_slice(&self.data);
        f.extend_from_slice(&self.tail);
        f
    }
}

/// Packs rows (top row first) into bottom-up padded rows of `bits` per pixel.
fn pack(rows: &[Vec<u32>], bits: usize) -> Vec<u8> {
    let w = rows[0].len();
    let stride = (w * bits).div_ceil(32) * 4;
    let mut out = Vec::new();
    for row in rows.iter().rev() {
        let mut line = vec![0u8; stride];
        for (x, &v) in row.iter().enumerate() {
            match bits {
                1 | 2 | 4 => line[x * bits / 8] |= (v as u8) << (8 - bits * (x % (8 / bits) + 1)),
                8 => line[x] = v as u8,
                16 => line[x * 2..x * 2 + 2].copy_from_slice(&(v as u16).to_le_bytes()),
                24 => line[x * 3..x * 3 + 3].copy_from_slice(&v.to_le_bytes()[..3]),
                _ => line[x * 4..x * 4 + 4].copy_from_slice(&v.to_le_bytes()),
            }
        }
        out.extend_from_slice(&line);
    }
    out
}

fn px(r: &Raster, x: u32, y: u32) -> Vec<u8> {
    let bpp = r.format().bytes_per_pixel();
    let mut b = vec![0u8; bpp];
    r.read_rect(brightkiln::Rect { x: x as i32, y: y as i32, w: 1, h: 1 }, r.format(), &mut b, bpp).unwrap();
    b
}

#[test]
fn round_trips_are_exact() {
    let cases = [
        ("grey", raster(37, 21, PixelFormat::GREY8, 1), 8),
        ("rgb", raster(37, 21, PixelFormat::RGB8, 2), 24),
        ("rgba", raster(37, 21, PixelFormat::RGBA8, 3), 32),
        ("rgb across tiles", raster(300, 260, PixelFormat::RGB8, 4), 24),
        ("2 colours", indexed(33, 7, 2, 5), 1),
        ("16 colours", indexed(33, 7, 16, 6), 4),
        ("13 colours", indexed(31, 9, 13, 7), 4),
        ("200 colours", indexed(29, 11, 200, 8), 8),
        ("256 colours", indexed(29, 11, 256, 9), 8),
    ];
    for (name, img, bits) in cases {
        for w in [img.width(), 1, 2, 3, 5] {
            let img = if w == img.width() {
                img.clone()
            } else {
                img.crop(brightkiln::Rect { x: 0, y: 0, w: w as i32, h: 3 }).unwrap()
            };
            let file = bmp::encode(&img, &EncodeOptions::default()).unwrap();
            let d = dec(&file);
            assert_eq!(d.header.bits, bits, "{name} width {w}");
            assert_eq!(d.raster, img, "{name} width {w}");
            assert!(d.warnings.is_empty(), "{name}");
            assert_eq!(d.trailing_bytes, 0, "{name}");
        }
    }
}

#[test]
fn other_formats_are_converted_and_forced_kinds_work() {
    let img = raster(9, 4, PixelFormat::RGBA16, 11);
    let d = dec(&bmp::encode(&img, &EncodeOptions::default()).unwrap());
    assert_eq!(d.raster.format(), PixelFormat::RGBA8);
    let want = img.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
    assert_eq!(d.raster, want);
    // RGBA forced to 24 bits drops alpha
    let d = dec(&bmp::encode(&want, &EncodeOptions { bits: BmpBits::Rgb }).unwrap());
    assert_eq!(d.header.bits, 24);
    assert_eq!(d.raster.format(), PixelFormat::RGB8);
    // RGB forced to 32 bits gains opaque alpha
    let rgb = raster(9, 4, PixelFormat::RGB8, 12);
    let d = dec(&bmp::encode(&rgb, &EncodeOptions { bits: BmpBits::Rgba }).unwrap());
    assert_eq!(d.header.bits, 32);
    assert_eq!(d.raster.convert(PixelFormat::RGB8, &Default::default()).unwrap(), rgb);
    // 16-bit grey becomes an 8-bit grey palette
    let g = raster(9, 4, PixelFormat::GREY16, 13);
    let d = dec(&bmp::encode(&g, &EncodeOptions::default()).unwrap());
    assert_eq!(d.raster, g.convert(PixelFormat::GREY8, &Default::default()).unwrap());
    // a translucent palette is written as 32 bits
    let mut t = indexed(5, 5, 4, 14);
    let mut pal = t.palette().to_vec();
    pal[1][3] = 100;
    t.set_palette(pal).unwrap();
    let d = dec(&bmp::encode(&t, &EncodeOptions::default()).unwrap());
    assert_eq!(d.header.bits, 32);
    assert_eq!(d.raster, t.convert(PixelFormat::RGBA8, &Default::default()).unwrap());
    let e = bmp::encode(&t, &EncodeOptions { bits: BmpBits::Palette }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
}

#[test]
fn metadata_round_trips() {
    let img = raster(6, 5, PixelFormat::RGB8, 20);
    let icc = IccProfile { name: String::new(), data: (0..300).map(|i| i as u8).collect() };
    let meta = ImageMeta {
        density: Some(Density { x: 3780, y: 2835, unit: DensityUnit::Meter }),
        icc: Some(icc),
        ..ImageMeta::default()
    };
    let file = bmp::encode_with(&img, &meta, &EncodeOptions::default()).unwrap();
    let d = dec(&file);
    assert_eq!(d.header.header_size, 124);
    assert_eq!(d.raster, img);
    assert_eq!(d.meta, meta);
    assert_eq!(d.trailing_bytes, 0);
    let no_meta = bmp::decode(&file, &DecodeOptions { keep_metadata: false, ..DecodeOptions::default() }).unwrap();
    assert!(no_meta.meta.icc.is_none());
    // inches become pixels per metre
    let meta = ImageMeta { density: Some(Density { x: 300, y: 300, unit: DensityUnit::Inch }), ..ImageMeta::default() };
    let d = dec(&bmp::encode_with(&img, &meta, &EncodeOptions::default()).unwrap());
    assert_eq!(d.meta.density, Some(Density { x: 11811, y: 11811, unit: DensityUnit::Meter }));
    // the sRGB intent
    for intent in [RenderingIntent::Perceptual, RenderingIntent::Saturation, RenderingIntent::AbsoluteColorimetric] {
        let meta = ImageMeta { srgb_intent: Some(intent), ..ImageMeta::default() };
        let d = dec(&bmp::encode_with(&img, &meta, &EncodeOptions::default()).unwrap());
        assert_eq!(d.meta, meta);
    }
    // a 32-bit file without metadata reads back without any
    let d = dec(&bmp::encode(&raster(3, 3, PixelFormat::RGBA8, 21), &EncodeOptions::default()).unwrap());
    assert!(d.meta.is_empty());
}

fn rgba_of(r: &Raster) -> Vec<u8> {
    r.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes()
}

#[test]
fn cross_check_with_image_both_ways() {
    use image::ImageFormat;
    for img in [
        raster(41, 17, PixelFormat::RGB8, 30),
        raster(41, 17, PixelFormat::RGBA8, 31),
        raster(41, 17, PixelFormat::GREY8, 32),
        indexed(41, 17, 2, 33),
        indexed(41, 17, 16, 34),
        indexed(41, 17, 100, 35),
    ] {
        let file = bmp::encode(&img, &EncodeOptions::default()).unwrap();
        let theirs = image::load_from_memory_with_format(&file, ImageFormat::Bmp).unwrap().to_rgba8();
        assert_eq!(theirs.as_raw(), &rgba_of(&img), "{:?}", img.format());
    }
    // their encoder, our decoder
    for (img, color) in [
        (raster(23, 9, PixelFormat::RGB8, 40), image::ExtendedColorType::Rgb8),
        (raster(23, 9, PixelFormat::RGBA8, 41), image::ExtendedColorType::Rgba8),
        (raster(23, 9, PixelFormat::GREY8, 42), image::ExtendedColorType::L8),
    ] {
        let mut file = Vec::new();
        image::codecs::bmp::BmpEncoder::new(&mut file).encode(&img.to_bytes(), 23, 9, color).unwrap();
        let d = dec(&file);
        assert_eq!(rgba_of(&d.raster), rgba_of(&img), "{color:?}");
    }
}

/// Checks a hand-made file against the expected RGBA pixels, and against `image` when it reads the file.
fn check(name: &str, file: &[u8], want: &[[u8; 4]], w: u32) -> bmp::Decoded {
    check_with(name, file, want, w, true)
}

/// As [`check`]; `with_image` false for files with RLE-skipped pixels, which `image` fills with palette entry 0
/// where this decoder makes them transparent.
fn check_with(name: &str, file: &[u8], want: &[[u8; 4]], w: u32, with_image: bool) -> bmp::Decoded {
    let d = dec(file);
    let got = rgba_of(&d.raster);
    let want_bytes: Vec<u8> = want.iter().flatten().copied().collect();
    assert_eq!(got, want_bytes, "{name}");
    assert_eq!(d.raster.width(), w, "{name}");
    if !with_image {
        return d;
    }
    if let Ok(theirs) = image::load_from_memory_with_format(file, image::ImageFormat::Bmp) {
        assert_eq!(theirs.to_rgba8().as_raw(), &want_bytes, "{name} (image)");
    } else {
        eprintln!("{name}: image does not read this variant");
    }
    d
}

#[test]
fn palette_depths_and_headers() {
    let pal4 = vec![[255, 0, 0], [0, 255, 0], [0, 0, 255], [9, 9, 9]];
    let rows = vec![vec![0u32, 1, 2, 3, 2], vec![3, 2, 1, 0, 1]];
    let want: Vec<[u8; 4]> = rows
        .iter()
        .flatten()
        .map(|&i| {
            let p = pal4[i as usize];
            [p[0], p[1], p[2], 255]
        })
        .collect();
    for bits in [2u16, 4, 8] {
        let f = Fix {
            width: 5,
            height: 2,
            bits,
            palette: pal4.clone(),
            data: pack(&rows, bits as usize),
            ..Fix::default()
        };
        let d = check(&format!("{bits}-bit palette"), &f.build(), &want, 5);
        assert_eq!(d.raster.format().mode, Mode::Indexed);
        assert_eq!(d.header.palette_len, 4);
    }
    // OS/2 1.x: 12-byte header, 3-byte palette entries
    let f = Fix {
        header_size: 12,
        width: 5,
        height: 2,
        bits: 8,
        palette: pal4.clone(),
        data: pack(&rows, 8),
        ..Fix::default()
    };
    let d = check("OS/2 1.x 8-bit", &f.build(), &want, 5);
    assert_eq!(d.header.header_size, 12);
    // OS/2 2.x: 64-byte header
    let f = Fix {
        header_size: 64,
        width: 5,
        height: 2,
        bits: 4,
        palette: pal4.clone(),
        data: pack(&rows, 4),
        ..Fix::default()
    };
    assert_eq!(check("OS/2 2.x 4-bit", &f.build(), &want, 5).header.header_size, 64);
    // OS/2 2.x short header (16 bytes: width, height, planes, depth only)
    let f = Fix {
        header_size: 16,
        width: 5,
        height: 2,
        bits: 8,
        palette: pal4.clone(),
        data: pack(&rows, 8),
        ..Fix::default()
    };
    let file = f.build();
    // the short header has no palette count: the palette fills the room before the pixels
    assert_eq!(dec(&file).header.palette_len, 4);
    assert_eq!(rgba_of(&dec(&file).raster), want.iter().flatten().copied().collect::<Vec<_>>());
    // top-down
    let mut td = pack(&rows, 8);
    let stride = td.len() / 2;
    td.rotate_left(stride);
    let f = Fix { width: 5, height: -2, bits: 8, palette: pal4.clone(), data: td, ..Fix::default() };
    let d = check("top-down 8-bit", &f.build(), &want, 5);
    assert!(d.header.top_down);
    // the 256-step grey ramp gives grey
    let ramp: Vec<[u8; 3]> = (0..=255u8).map(|i| [i, i, i]).collect();
    let f = Fix { width: 5, height: 2, bits: 8, palette: ramp, data: pack(&rows, 8), ..Fix::default() };
    let d = dec(&f.build());
    assert_eq!(d.raster.format(), PixelFormat::GREY8);
    // expand_palette
    let f = Fix { width: 5, height: 2, bits: 4, palette: pal4.clone(), data: pack(&rows, 4), ..Fix::default() };
    let d = bmp::decode(&f.build(), &DecodeOptions { expand_palette: true, ..DecodeOptions::default() }).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::RGBA8);
}

#[test]
fn direct_colour_and_bit_fields() {
    // 16-bit default 5-5-5
    let rows = vec![vec![0x7C00u32, 0x03E0, 0x001F, 0x7FFF, 0x4210]];
    let v5 = |v: u32| ((v * 255 + 15) / 31) as u8;
    let want: Vec<[u8; 4]> = rows[0].iter().map(|&p| [v5(p >> 10 & 31), v5(p >> 5 & 31), v5(p & 31), 255]).collect();
    let f = Fix { width: 5, height: 1, bits: 16, data: pack(&rows, 16), ..Fix::default() };
    check("16-bit 555", &f.build(), &want, 5);
    // 16-bit 5-6-5 bit fields after a 40-byte header
    let rows = vec![vec![0xF800u32, 0x07E0, 0x001F, 0xFFFF, 0x8410]];
    let v6 = |v: u32| ((v * 255 + 31) / 63) as u8;
    let want: Vec<[u8; 4]> = rows[0].iter().map(|&p| [v5(p >> 11 & 31), v6(p >> 5 & 63), v5(p & 31), 255]).collect();
    let f = Fix {
        width: 5,
        height: 1,
        bits: 16,
        comp: 3,
        masks: vec![0xF800, 0x07E0, 0x001F],
        data: pack(&rows, 16),
        ..Fix::default()
    };
    let d = check("16-bit 565", &f.build(), &want, 5);
    assert_eq!(d.header.compression, BmpCompression::Bitfields);
    // 16-bit 4-4-4-4 with alpha in a V3 (56-byte) header
    let rows = vec![vec![0xF000u32, 0x0F00, 0x00F0, 0x000F, 0x8421]];
    let v4 = |v: u32| (v * 17) as u8;
    let want: Vec<[u8; 4]> =
        rows[0].iter().map(|&p| [v4(p >> 8 & 15), v4(p >> 4 & 15), v4(p & 15), v4(p >> 12 & 15)]).collect();
    let f = Fix {
        header_size: 56,
        width: 5,
        height: 1,
        bits: 16,
        comp: 3,
        masks: vec![0x0F00, 0x00F0, 0x000F, 0xF000],
        data: pack(&rows, 16),
        ..Fix::default()
    };
    let d = check("16-bit 4444 alpha", &f.build(), &want, 5);
    assert_eq!(d.raster.format().mode, Mode::Rgba);
    // 24-bit
    let rows = vec![vec![0x112233u32, 0xAABBCC], vec![0x010203, 0xFFFFFF]];
    let want = [[0x11, 0x22, 0x33, 255], [0xAA, 0xBB, 0xCC, 255], [1, 2, 3, 255], [255, 255, 255, 255]];
    check("24-bit", &Fix { width: 2, height: 2, data: pack(&rows, 24), ..Fix::default() }.build(), &want, 2);
    // 32-bit plain: the fourth byte is not alpha
    let rows = vec![vec![0x80112233u32, 0x00AABBCC]];
    let want = [[0x11, 0x22, 0x33, 255], [0xAA, 0xBB, 0xCC, 255]];
    let d = check(
        "32-bit plain",
        &Fix { width: 2, height: 1, bits: 32, data: pack(&rows, 32), ..Fix::default() }.build(),
        &want,
        2,
    );
    assert_eq!(d.raster.format(), PixelFormat::RGB8);
    // 32-bit ALPHABITFIELDS after a 40-byte header, in an unusual order (A B G R)
    let rows = vec![vec![0x11223344u32, 0xFF000080]];
    let want = [[0x44, 0x33, 0x22, 0x11], [0x80, 0, 0, 0xFF]];
    let f = Fix {
        width: 2,
        height: 1,
        bits: 32,
        comp: 6,
        masks: vec![0x0000_00FF, 0x0000_FF00, 0x00FF_0000, 0xFF00_0000],
        data: pack(&rows, 32),
        ..Fix::default()
    };
    assert_eq!(
        check("32-bit alpha bit fields", &f.build(), &want, 2).header.compression,
        BmpCompression::AlphaBitfields
    );
    // 32-bit 10-10-10-2: wider than 8 bits, so 16-bit samples
    let rows = vec![vec![(1023u32 << 20) | (512 << 10) | 1 | (2 << 30)]];
    let f = Fix {
        header_size: 56,
        width: 1,
        height: 1,
        bits: 32,
        comp: 3,
        masks: vec![0x3FF0_0000, 0x000F_FC00, 0x0000_03FF, 0xC000_0000],
        data: pack(&rows, 32),
        ..Fix::default()
    };
    let d = dec(&f.build());
    assert_eq!(d.raster.format(), PixelFormat::RGBA16);
    let s = |v: u64, m: u64| ((v * 65535 + m / 2) / m) as u16;
    let want: Vec<u8> =
        [s(1023, 1023), s(512, 1023), s(1, 1023), s(2, 3)].iter().flat_map(|v| v.to_ne_bytes()).collect();
    assert_eq!(px(&d.raster, 0, 0), want);
}

#[test]
fn run_length_files() {
    let pal: Vec<[u8; 3]> = vec![[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]];
    let pal_c = pal.clone();
    let c = move |i: usize| [pal_c[i][0], pal_c[i][1], pal_c[i][2], 255];
    const T: [u8; 4] = [0, 0, 0, 0];
    // RLE8, bottom row first: run of 3 x idx1, absolute 3 pixels (2,3,1) padded, end of line; then a delta that
    // skips 2 pixels of the next row, a run of 1 x idx2, then end of bitmap (leaving the rest skipped)
    let data = vec![3, 1, 0, 3, 2, 3, 1, 0, 0, 0, 0, 2, 2, 0, 1, 2, 0, 1];
    let f = Fix { width: 6, height: 2, bits: 8, comp: 1, palette: pal.clone(), data, ..Fix::default() };
    let want = [T, T, c(2), T, T, T, c(1), c(1), c(1), c(2), c(3), c(1)];
    let d = check_with("RLE8", &f.build(), &want, 6, false);
    assert_eq!(d.raster.format().mode, Mode::Indexed);
    assert_eq!(d.raster.palette().len(), 5, "a transparent entry was added for the skipped pixels");
    assert_eq!(d.raster.palette()[4], [0, 0, 0, 0]);
    assert!(d.warnings.is_empty());
    // RLE4: a run of 5 alternating (1, 2), an absolute run of 3 nibbles (3, 0, 1), end of line, then a full row
    let data = vec![5, 0x12, 0, 3, 0x30, 0x10, 0, 0, 8, 0x33, 0, 1];
    let f = Fix { width: 8, height: 2, bits: 4, comp: 2, palette: pal.clone(), data, ..Fix::default() };
    let mut want = vec![c(3); 8];
    want.extend_from_slice(&[c(1), c(2), c(1), c(2), c(1), c(3), c(0), c(1)]);
    let d = check("RLE4", &f.build(), &want, 8);
    assert_eq!(d.raster.palette().len(), 4, "no pixel was skipped, so no transparent entry");
    // 256 colours and a skipped pixel: RGBA
    let full: Vec<[u8; 3]> = (0..256).map(|i| [i as u8, 255 - i as u8, 7]).collect();
    let data = vec![1, 200, 0, 1];
    let f = Fix { width: 2, height: 1, bits: 8, comp: 1, palette: full, data, ..Fix::default() };
    let d = dec(&f.build());
    assert_eq!(d.raster.format(), PixelFormat::RGBA8);
    assert_eq!(rgba_of(&d.raster), vec![200, 55, 7, 255, 0, 0, 0, 0]);
    // no end-of-bitmap code after the last row: a warning (an error when strict)
    let data = vec![2, 1, 0, 0];
    let f = Fix { width: 2, height: 1, bits: 8, comp: 1, palette: pal.clone(), data, ..Fix::default() };
    let d = dec(&f.build());
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.warnings[0].message, "BMP run-length data has no end-of-bitmap code");
    assert!(bmp::decode(&f.build(), &DecodeOptions { strict: true, ..DecodeOptions::default() }).is_err());
    // data that stops mid-way: an error, or with allow_partial the rest is transparent
    let data = vec![2, 1];
    let f = Fix { width: 2, height: 2, bits: 8, comp: 1, palette: pal, data, ..Fix::default() };
    let file = f.build();
    let e = bmp::decode(&file, &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.offset, Some(file.len() as u64));
    let d = bmp::decode(&file, &DecodeOptions { allow_partial: true, ..DecodeOptions::default() }).unwrap();
    assert_eq!(rgba_of(&d.raster), [T, T, c(1), c(1)].concat());
}

#[test]
fn embedded_png_and_v5_profile() {
    // BI_PNG: a PNG file as the pixel data
    let img = raster(7, 3, PixelFormat::RGBA8, 50);
    let png = brightkiln::imaging::png::encode(
        &img,
        &brightkiln::imaging::png::EncodeOptions { reduce: false, ..Default::default() },
    )
    .unwrap();
    let f = Fix { header_size: 124, width: 7, height: 3, bits: 0, comp: 5, data: png, ..Fix::default() };
    let d = dec(&f.build());
    assert_eq!(d.header.compression, BmpCompression::Png);
    assert_eq!(d.raster, img);
    // V5 with an embedded profile in a 24-bit file, profile after the pixels
    let rows = vec![vec![0x010203u32]];
    let data = pack(&rows, 24);
    let profile = b"fake profile bytes".to_vec();
    let mut v4 = 0x4D42_4544u32.to_le_bytes().to_vec(); // 'MBED' at 56
    v4.resize(108 - 56, 0);
    let poff = (124 + data.len()) as u32;
    for v in [4u32, poff, profile.len() as u32, 0] {
        v4.extend_from_slice(&v.to_le_bytes());
    }
    let f = Fix { header_size: 124, width: 1, height: 1, data, tail: profile.clone(), v4, ..Fix::default() };
    let d = dec(&f.build());
    assert_eq!(d.meta.icc.as_ref().map(|p| p.data.clone()), Some(profile));
    assert_eq!(d.trailing_bytes, 0);
}

#[test]
fn damage_and_limits() {
    let img = indexed(9, 6, 4, 60);
    let file = bmp::encode(&img, &EncodeOptions::default()).unwrap();
    // cut into the pixels
    let cut = &file[..file.len() - 5];
    let e = bmp::decode(cut, &DecodeOptions::default()).unwrap_err();
    assert_eq!((e.kind, e.offset), (ErrorKind::Format, Some(cut.len() as u64)));
    let d = bmp::decode(cut, &DecodeOptions { allow_partial: true, ..DecodeOptions::default() }).unwrap();
    assert_eq!(d.warnings[0].message, "BMP pixel data ends early");
    // bottom-up: the bottom rows are intact, the top row is zero
    assert_eq!(px(&d.raster, 0, 5), px(&img, 0, 5));
    assert_eq!(px(&d.raster, 8, 0), vec![0]);
    // an index past the palette: a warning and black, an error when strict
    let rows = vec![vec![0u32, 7]];
    let f = Fix { width: 2, height: 1, bits: 8, palette: vec![[9, 9, 9]], data: pack(&rows, 8), ..Fix::default() };
    let d = dec(&f.build());
    assert_eq!(d.warnings[0].message, "BMP pixel index is past the end of the palette");
    assert_eq!(rgba_of(&d.raster), vec![9, 9, 9, 255, 0, 0, 0, 255]);
    assert!(bmp::decode(&f.build(), &DecodeOptions { strict: true, ..DecodeOptions::default() }).is_err());
    // unsupported kinds
    let f = Fix { header_size: 64, bits: 1, comp: 3, ..Fix::default() };
    assert_eq!(dec_err(&f.build()), "OS/2 Huffman-coded BMP files are not supported at byte 30");
    let f = Fix { bits: 64, ..Fix::default() };
    assert_eq!(dec_err(&f.build()), "64-bit BMP files are not supported at byte 28");
    let f = Fix { bits: 24, comp: 1, ..Fix::default() };
    assert_eq!(dec_err(&f.build()), "BMP depth 24 does not fit compression 1 at byte 28");
    let f = Fix { bits: 16, comp: 3, masks: vec![0xF0F0, 0x0F00, 0x000F], ..Fix::default() };
    assert!(dec_err(&f.build()).starts_with("BMP bit field mask is not one run of bits"));
    // limits
    let f = Fix { width: 100_000, height: 100_000, ..Fix::default() };
    let e = bmp::decode(&f.build(), &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    let small = Limits { max_width: 4, ..Limits::default() };
    let e = bmp::decode(&file, &DecodeOptions { limits: small, ..DecodeOptions::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    // a huge RLE image is refused before any allocation
    let f = Fix { width: 1 << 20, height: 1 << 20, bits: 8, comp: 1, palette: vec![[0, 0, 0]], ..Fix::default() };
    assert_eq!(bmp::decode(&f.build(), &DecodeOptions::default()).unwrap_err().kind, ErrorKind::Limit);
    // every prefix of a file errors cleanly or decodes
    for n in 0..file.len() {
        let _ = bmp::decode(&file[..n], &DecodeOptions::default());
        let _ = bmp::decode(&file[..n], &DecodeOptions { allow_partial: true, ..DecodeOptions::default() });
    }
}

fn dec_err(b: &[u8]) -> String {
    bmp::decode(b, &DecodeOptions::default()).unwrap_err().to_string()
}

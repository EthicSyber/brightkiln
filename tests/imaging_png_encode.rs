//! PNG encoding: round trips through the decoder for every mode, depth and option, reduction choices, errors and
//! cross-checks with another decoder.

use brightkiln::compress::Strategy as Strat;
use brightkiln::imaging::png::{
    self, ColorType, Compression, DecodeOptions, EncodeOptions, Filter, OutputDepth, PngHeader,
};
use brightkiln::imaging::{
    Background, Chromaticities, ChunkPlace, ColorSpace, ConvertOptions, Density, DensityUnit, Depth, Dither,
    IccProfile, ImageMeta, Mode, Orientation, PixelFormat, Raster, RawChunk, RenderingIntent, TextEntry, TextKind,
    Timestamp,
};
use proptest::prelude::*;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

const MODES: [Mode; 5] = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed];
const DEPTHS: [Depth; 3] = [Depth::U8, Depth::U16, Depth::F32];
const FILTERS: [Filter; 6] = [Filter::None, Filter::Sub, Filter::Up, Filter::Average, Filter::Paeth, Filter::Adaptive];

/// A raster of a given kind: 0 noise, 1 grey colours, 2 a few colours, 3 grey at 1/2/4-bit values, 4 opaque
/// with a transparent key colour, 5 samples that all fit in 8 bits, 6 partial alpha from a few values.
fn gen(w: u32, h: u32, mode: Mode, depth: Depth, kind: u8, seed: u64) -> Raster {
    let mut rng = Rng(seed);
    let n = 1 + rng.below(20);
    let pal: Vec<[u16; 4]> = (0..n)
        .map(|_| {
            let mut c = [0u16; 4];
            for v in &mut c {
                *v = rng.below(65536) as u16;
            }
            c
        })
        .collect();
    let step = [255u16, 85, 17][rng.below(3) as usize];
    let key = [rng.below(65536) as u16, rng.below(65536) as u16, rng.below(65536) as u16];
    let mut px = Vec::new();
    for _ in 0..w * h {
        let mut c = [0u16; 4];
        for v in &mut c {
            *v = rng.below(65536) as u16;
        }
        match kind {
            1 => (c[1], c[2]) = (c[0], c[0]),
            2 => c = pal[rng.below(n) as usize],
            3 => {
                let g = (rng.below(256) as u16 / step * step) * 257;
                c = [g, g, g, 65535];
            }
            4 => {
                c[3] = 65535;
                if c == [key[0], key[1], key[2], 65535] || rng.below(4) == 0 {
                    c = [key[0], key[1], key[2], 0];
                }
            }
            5 => {
                for v in &mut c {
                    *v = (*v >> 8) * 257;
                }
            }
            6 => c[3] = [0, 65535, 32896][rng.below(3) as usize],
            _ => {}
        }
        px.push(c);
    }
    make(w, h, mode, depth, &px, seed)
}

/// Builds a raster from RGBA samples in 16-bit scale.
fn make(w: u32, h: u32, mode: Mode, depth: Depth, px: &[[u16; 4]], seed: u64) -> Raster {
    if mode == Mode::Indexed {
        let mut pal: Vec<[u8; 4]> = Vec::new();
        let mut idx = Vec::new();
        for c in px {
            let c8 = c.map(|v| (v >> 8) as u8);
            let i = match pal.iter().position(|p| *p == c8) {
                Some(i) => i,
                None if pal.len() < 256 => {
                    pal.push(c8);
                    pal.len() - 1
                }
                None => (c8[0] as usize) % pal.len(),
            };
            idx.push(i as u8);
        }
        // some unused entries at the end, sometimes
        if seed.is_multiple_of(3) && pal.len() < 250 {
            pal.extend([[1, 2, 3, 255], [9, 9, 9, 9]]);
        }
        let mut r = Raster::from_bytes(w, h, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
        r.set_palette(pal).unwrap();
        return r;
    }
    let chans: &[usize] = match mode {
        Mode::Grey => &[0],
        Mode::GreyAlpha => &[0, 3],
        Mode::Rgb => &[0, 1, 2],
        _ => &[0, 1, 2, 3],
    };
    let mut bytes = Vec::new();
    for c in px {
        for &i in chans {
            match depth {
                Depth::U8 => bytes.push((c[i] >> 8) as u8),
                Depth::U16 => bytes.extend(c[i].to_ne_bytes()),
                Depth::F32 => bytes.extend((c[i] as f32 / 65535.0 * 1.25 - 0.1).to_ne_bytes()),
            }
        }
    }
    Raster::from_bytes(w, h, PixelFormat::new(mode, depth), &bytes).unwrap()
}

fn rgba(r: &Raster, depth: Depth) -> Vec<u8> {
    let f = PixelFormat::new(Mode::Rgba, depth).with_space(r.format().space);
    r.convert(f, &ConvertOptions::default()).unwrap().to_bytes()
}

/// The raster the encoder should write, in the depth and space it should use.
fn expected(r: &Raster, o: &EncodeOptions) -> Raster {
    let f = r.format();
    if f.mode == Mode::Indexed && o.depth != OutputDepth::Sixteen {
        return r.clone();
    }
    let depth = match (o.depth, f.depth) {
        (OutputDepth::Auto, Depth::U8) | (OutputDepth::Eight, _) => Depth::U8,
        _ => Depth::U16,
    };
    let mode = if f.mode == Mode::Indexed { Mode::Rgba } else { f.mode };
    let space = o.space.unwrap_or(if f.depth == Depth::F32 { ColorSpace::Srgb } else { f.space });
    let to = PixelFormat::new(mode, depth).with_space(space);
    r.convert(to, &ConvertOptions { dither: o.dither, ..ConvertOptions::default() }).unwrap()
}

/// Encodes, decodes and checks the pixels came back; returns the file and its header.
fn round_trip(r: &Raster, o: &EncodeOptions) -> (Vec<u8>, PngHeader) {
    let file = png::encode(r, o).unwrap();
    let d = png::decode(&file, &DecodeOptions { strict: true, ..DecodeOptions::default() }).unwrap();
    assert!(d.warnings.is_empty());
    assert_eq!(d.header.interlaced, o.interlace);
    let exp = expected(r, o);
    let back = d.raster;
    assert_eq!((back.width(), back.height()), (r.width(), r.height()));
    if exp.format().mode == Mode::Indexed {
        assert_eq!(rgba(&back, Depth::U8), rgba(&exp, Depth::U8));
    } else {
        if o.write_color_tag {
            assert_eq!(back.format().space, exp.format().space);
        }
        if !o.reduce {
            assert_eq!(back.format().mode, exp.format().mode);
            assert_eq!(back.format().depth, exp.format().depth);
        }
        assert_eq!(rgba(&back, Depth::U16), rgba(&exp, Depth::U16));
    }
    (file, d.header)
}

fn opts_from(bits: u32) -> EncodeOptions {
    EncodeOptions {
        depth: [OutputDepth::Auto, OutputDepth::Eight, OutputDepth::Sixteen][(bits % 3) as usize],
        space: [None, None, Some(ColorSpace::Srgb), Some(ColorSpace::Linear)][(bits / 3 % 4) as usize],
        reduce: !(bits / 12).is_multiple_of(4),
        filter: FILTERS[(bits / 48 % 6) as usize],
        compression: [
            Compression::Default,
            Compression::Fast,
            Compression::Custom { level: (bits / 288 % 10) as u8, strategy: Strat::Default },
        ][(bits / 2880 % 3) as usize],
        interlace: (bits / 8640).is_multiple_of(3),
        idat_size: 1 + bits / 25920 % 300,
        write_color_tag: !(bits / 7_776_000).is_multiple_of(5),
        dither: if bits.is_multiple_of(7) { Dither::Ordered { size: 4, amount: None } } else { Dither::None },
        ..EncodeOptions::default()
    }
}

fn check_any(w: u32, h: u32, m: usize, d: usize, kind: u8, seed: u64, bits: u32) {
    let mode = MODES[m];
    let mut r = gen(w, h, mode, DEPTHS[d], kind, seed);
    let mut o = opts_from(bits);
    if mode == Mode::Indexed && o.space == Some(ColorSpace::Linear) {
        o.space = None;
    }
    if mode != Mode::Indexed && seed % 4 == 1 && DEPTHS[d] != Depth::F32 {
        let f = r.format().with_space(ColorSpace::Linear);
        r = Raster::from_bytes(w, h, f, &r.to_bytes()).unwrap();
    }
    round_trip(&r, &o);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, ..ProptestConfig::default() })]

    #[test]
    fn every_mode_depth_and_option_round_trips(
        w in 1u32..40, h in 1u32..24, m in 0usize..5, d in 0usize..3, kind in 0u8..7, seed in any::<u64>(),
        bits in any::<u32>(),
    ) {
        check_any(w, h, m, d, kind, seed, bits);
    }
}

fn header_of(r: &Raster, o: &EncodeOptions) -> (ColorType, u8) {
    let h = round_trip(r, o).1;
    (h.color_type, h.bit_depth)
}

fn solid(w: u32, h: u32, fmt: PixelFormat, px: &[[u16; 4]]) -> Raster {
    let all: Vec<[u16; 4]> = (0..w * h).map(|i| px[i as usize % px.len()]).collect();
    make(w, h, fmt.mode, fmt.depth, &all, 1)
}

#[test]
fn reduction_picks_the_smallest_lossless_form() {
    let d = EncodeOptions::default();
    let white = [65535, 65535, 65535, 65535];
    let black = [0, 0, 0, 65535];
    // opaque black and white: 1-bit grey
    assert_eq!(header_of(&solid(9, 5, PixelFormat::RGBA8, &[white, black]), &d), (ColorType::Grey, 1));
    // grey steps of 85 and 17
    let g85 = [85 * 257, 85 * 257, 85 * 257, 65535];
    let g17 = [17 * 257, 17 * 257, 17 * 257, 65535];
    assert_eq!(header_of(&solid(9, 5, PixelFormat::RGB8, &[white, g85]), &d), (ColorType::Grey, 2));
    assert_eq!(header_of(&solid(9, 5, PixelFormat::RGBA16, &[g17, g85]), &d), (ColorType::Grey, 4));
    // 16-bit samples that fit 8 bits, many colours: RGB at 8 bits
    let many: Vec<[u16; 4]> = (0..400u32).map(|i| [(i % 256) as u16 * 257, (i / 256) as u16 * 257, 0, 65535]).collect();
    assert_eq!(header_of(&solid(40, 10, PixelFormat::RGBA16, &many), &d), (ColorType::Rgb, 8));
    // 16-bit samples that need 16 bits stay 16
    let fine: Vec<[u16; 4]> = (0..400u32).map(|i| [i as u16, (i * 7) as u16, 3, 65535]).collect();
    assert_eq!(header_of(&solid(40, 10, PixelFormat::RGBA16, &fine), &d), (ColorType::Rgb, 16));
    // a transparent key colour, with many opaque colours
    let mut keyed = many.clone();
    keyed[5] = [7 * 257, 7 * 257, 7 * 257, 0];
    keyed[77] = [7 * 257, 7 * 257, 7 * 257, 0];
    let (file, h) = round_trip(&solid(40, 10, PixelFormat::RGBA8, &keyed), &d);
    assert_eq!((h.color_type, h.bit_depth), (ColorType::Rgb, 8));
    assert!(file.windows(4).any(|w| w == b"tRNS"));
    // the key colour also opaque somewhere: alpha needed
    keyed[100] = [7 * 257, 7 * 257, 7 * 257, 65535];
    assert_eq!(header_of(&solid(40, 10, PixelFormat::RGBA8, &keyed), &d), (ColorType::Rgba, 8));
    // two different transparent colours: alpha needed (their colours are kept)
    keyed[100] = [8 * 257, 7 * 257, 7 * 257, 0];
    assert_eq!(header_of(&solid(40, 10, PixelFormat::RGBA8, &keyed), &d), (ColorType::Rgba, 8));
    // three colours on a larger image: a 2-bit palette
    let three = [[65535, 0, 0, 65535], [0, 65535, 0, 65535], [0, 0, 65535, 32896]];
    assert_eq!(header_of(&solid(64, 64, PixelFormat::RGBA8, &three), &d), (ColorType::Indexed, 2));
    // a 2 x 1 image: the palette costs more than it saves
    assert_eq!(header_of(&solid(2, 1, PixelFormat::RGBA8, &[three[0], three[2]]), &d), (ColorType::Rgba, 8));
    // linear rasters never get a palette (a palette always reads as sRGB)
    let lin = solid(64, 64, PixelFormat::RGBA8, &three).to_bytes();
    let lin = Raster::from_bytes(64, 64, PixelFormat::RGBA8.with_space(ColorSpace::Linear), &lin).unwrap();
    assert_eq!(header_of(&lin, &d), (ColorType::Rgba, 8));
    // Sixteen keeps 16 bits but still removes channels
    let s16 = EncodeOptions { depth: OutputDepth::Sixteen, ..EncodeOptions::default() };
    assert_eq!(header_of(&solid(9, 5, PixelFormat::RGBA8, &[white, black]), &s16), (ColorType::Grey, 16));
    // no reduction: the raster's own mode and depth
    let raw = EncodeOptions { reduce: false, ..EncodeOptions::default() };
    assert_eq!(header_of(&solid(9, 5, PixelFormat::RGBA8, &[white, black]), &raw), (ColorType::Rgba, 8));
}

#[test]
fn indexed_rasters_keep_their_palette_unless_another_form_is_smaller() {
    let d = EncodeOptions::default();
    let mut idx: Vec<u8> = (0..64 * 64).map(|i| (i % 7) as u8).collect();
    let mut r = Raster::from_bytes(64, 64, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
    let pal: Vec<[u8; 4]> = (0..10).map(|i| [i * 20, 255 - i * 20, i, 255]).collect();
    r.set_palette(pal.clone()).unwrap();
    let (file, h) = round_trip(&r, &d);
    assert_eq!((h.color_type, h.bit_depth), (ColorType::Indexed, 4));
    // the unused entries 7..9 are trimmed, the order kept
    let back = png::decode(&file, &DecodeOptions::default()).unwrap().raster;
    assert_eq!(back.palette(), &pal[..7]);
    assert_eq!(back.to_bytes(), r.to_bytes());
    // a grey palette of 256 entries: 8-bit grey has the same rows without the palette chunk, so grey wins
    let greys: Vec<[u8; 4]> = (0..=255).map(|v| [v, v, v, 255]).collect();
    idx = (0..64 * 64).map(|i| (i % 256) as u8).collect();
    let mut g = Raster::from_bytes(64, 64, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
    g.set_palette(greys).unwrap();
    assert_eq!(header_of(&g, &d), (ColorType::Grey, 8));
    // without the palette's size counted, ties stay: a 16-entry colour palette at 4 bits beats 8-bit RGB
    let colours: Vec<[u8; 4]> = (0..16).map(|i| [i * 16, 3, 200 - i, 255]).collect();
    idx = (0..64 * 64).map(|i| (i % 16) as u8).collect();
    let mut c = Raster::from_bytes(64, 64, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
    c.set_palette(colours).unwrap();
    assert_eq!(header_of(&c, &d), (ColorType::Indexed, 4));
    // black and white entries: 1-bit grey is smaller than a 1-bit palette
    g.set_palette(vec![[0, 0, 0, 255], [255, 255, 255, 255]]).unwrap();
    let bw: Vec<u8> = (0..64 * 64).map(|i| (i % 2) as u8).collect();
    let g = {
        let mut r = Raster::from_bytes(64, 64, PixelFormat::new(Mode::Indexed, Depth::U8), &bw).unwrap();
        r.set_palette(g.palette().to_vec()).unwrap();
        r
    };
    assert_eq!(header_of(&g, &d), (ColorType::Grey, 1));
    // without reduction the full palette is written at the depth its size needs
    let raw = EncodeOptions { reduce: false, ..EncodeOptions::default() };
    let back = png::decode(&png::encode(&r, &raw).unwrap(), &DecodeOptions::default()).unwrap();
    assert_eq!((back.header.color_type, back.header.bit_depth), (ColorType::Indexed, 4));
    assert_eq!(back.raster.palette(), &pal[..]);
}

#[test]
fn palette_trns_is_trimmed_and_non_opaque_entries_come_first() {
    let px = [[65535, 0, 0, 65535], [0, 65535, 0, 0], [0, 0, 65535, 65535], [5 * 257, 5 * 257, 5 * 257, 32896]];
    let file = png::encode(&solid(32, 32, PixelFormat::RGBA8, &px), &EncodeOptions::default()).unwrap();
    let d = png::decode(&file, &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.palette(), &[[0, 255, 0, 0], [5, 5, 5, 128], [255, 0, 0, 255], [0, 0, 255, 255]]);
    let at = file.windows(4).position(|w| w == b"tRNS").unwrap();
    assert_eq!(&file[at - 4..at], &2u32.to_be_bytes());
}

#[test]
fn idat_chunks_have_the_size_asked_for() {
    let r = gen(50, 40, Mode::Rgba, Depth::U8, 0, 9);
    for size in [1u32, 7, 1000, 65536] {
        let o = EncodeOptions { idat_size: size, ..EncodeOptions::default() };
        let file = round_trip(&r, &o).0;
        let mut pos = 8;
        let mut sizes = Vec::new();
        while pos < file.len() {
            let len = u32::from_be_bytes(file[pos..pos + 4].try_into().unwrap());
            if &file[pos + 4..pos + 8] == b"IDAT" {
                sizes.push(len);
            }
            pos += 12 + len as usize;
        }
        let last = sizes.pop().unwrap();
        assert!(last >= 1 && last <= size);
        assert!(sizes.iter().all(|&s| s == size));
    }
}

#[test]
fn output_is_the_same_every_time_and_through_a_writer() {
    for kind in 0..7 {
        let r = gen(37, 29, Mode::Rgba, Depth::U16, kind, kind as u64);
        for c in [Compression::Fast, Compression::Default, Compression::Small] {
            let o = EncodeOptions { compression: c, ..EncodeOptions::default() };
            let a = png::encode(&r, &o).unwrap();
            assert_eq!(a, png::encode(&r.clone(), &o).unwrap());
            let mut b = Vec::new();
            let n = png::encode_to(&mut b, &r, &ImageMeta::default(), &o).unwrap();
            assert_eq!((a, n), (b.clone(), b.len() as u64));
        }
    }
}

#[test]
fn small_is_no_larger_than_the_forms_it_tries() {
    for (kind, m) in [(0u8, Mode::Rgb), (2, Mode::Rgba), (3, Mode::Grey), (4, Mode::Rgba), (2, Mode::Indexed)] {
        let r = gen(60, 50, m, Depth::U8, kind, 3);
        let small = round_trip(&r, &EncodeOptions { compression: Compression::Small, ..EncodeOptions::default() }).0;
        for filter in [Filter::Adaptive, Filter::None, Filter::Paeth] {
            for compression in [Compression::Default, Compression::Custom { level: 9, strategy: Strat::Default }] {
                let o = EncodeOptions { filter, compression, ..EncodeOptions::default() };
                assert!(small.len() <= png::encode(&r, &o).unwrap().len());
            }
        }
    }
}

#[test]
fn float_rasters_become_16_bit_srgb_unless_told_otherwise() {
    let r = gen(20, 10, Mode::Rgb, Depth::F32, 0, 5);
    let d = png::decode(&png::encode(&r, &EncodeOptions::default()).unwrap(), &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::new(Mode::Rgb, Depth::U16));
    let o = EncodeOptions { space: Some(ColorSpace::Linear), ..EncodeOptions::default() };
    let d = png::decode(&png::encode(&r, &o).unwrap(), &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::new(Mode::Rgb, Depth::U16).with_space(ColorSpace::Linear));
    round_trip(&r, &o);
}

#[test]
fn invalid_options_and_rasters_are_errors() {
    let msg = |r: &Raster, o: &EncodeOptions| png::encode(r, o).unwrap_err().to_string();
    let r = Raster::new(2, 2, PixelFormat::RGB8).unwrap();
    let o = EncodeOptions { idat_size: 0, ..EncodeOptions::default() };
    assert_eq!(msg(&r, &o), "idat_size must be 1 to 2147483647");
    let o = EncodeOptions { idat_size: 1 << 31, ..EncodeOptions::default() };
    assert_eq!(msg(&r, &o), "idat_size must be 1 to 2147483647");
    let o =
        EncodeOptions { compression: Compression::Custom { level: 10, strategy: Strat::Rle }, ..Default::default() };
    assert_eq!(msg(&r, &o), "the level must be 0 to 9");
    if let Ok(z) = Raster::new(0, 3, PixelFormat::RGB8) {
        assert_eq!(msg(&z, &EncodeOptions::default()), "a PNG image must be at least 1 x 1 pixels");
    }
    let fmt = PixelFormat::new(Mode::Indexed, Depth::U8);
    let mut ix = Raster::from_bytes(2, 1, fmt, &[0, 3]).unwrap();
    assert_eq!(msg(&ix, &EncodeOptions::default()), "an Indexed raster needs a palette");
    ix.set_palette(vec![[0, 0, 0, 255], [1, 1, 1, 255]]).unwrap();
    assert_eq!(msg(&ix, &EncodeOptions::default()), "palette index 3 is past the end of the palette");
    let o = EncodeOptions { space: Some(ColorSpace::Linear), ..EncodeOptions::default() };
    assert_eq!(msg(&ix, &o), "an Indexed raster cannot be written in linear space");
}

#[test]
fn color_tags_follow_the_space() {
    let r = gen(4, 4, Mode::Rgb, Depth::U16, 0, 1);
    let has = |f: &[u8], n: &[u8]| f.windows(4).any(|w| w == n);
    let f = png::encode(&r, &EncodeOptions::default()).unwrap();
    assert!(has(&f, b"sRGB") && !has(&f, b"gAMA"));
    let lin = Raster::from_bytes(4, 4, r.format().with_space(ColorSpace::Linear), &r.to_bytes()).unwrap();
    let f = png::encode(&lin, &EncodeOptions::default()).unwrap();
    assert!(has(&f, b"gAMA") && !has(&f, b"sRGB"));
    let f = png::encode(&lin, &EncodeOptions { write_color_tag: false, ..EncodeOptions::default() }).unwrap();
    assert!(!has(&f, b"gAMA") && !has(&f, b"sRGB"));
}

/// Another decoder reads our files to the same pixels.
#[test]
fn another_decoder_agrees() {
    let mut n = 0;
    for (m, &mode) in MODES.iter().enumerate() {
        for (d, &depth) in DEPTHS[..2].iter().enumerate() {
            for kind in 0..7u8 {
                for interlace in [false, true] {
                    let r = gen(23, 17, mode, depth, kind, n);
                    n += 1;
                    let o = EncodeOptions { interlace, ..EncodeOptions::default() };
                    let file = png::encode(&r, &o).unwrap();
                    let ours = png::decode(&file, &DecodeOptions::default()).unwrap().raster;
                    let other = image::load_from_memory(&file).unwrap().to_rgba16();
                    let mine: Vec<u16> =
                        rgba(&ours, Depth::U16).chunks(2).map(|b| u16::from_ne_bytes([b[0], b[1]])).collect();
                    assert_eq!(mine, other.into_raw(), "mode {m} depth {d} kind {kind} interlace {interlace}");
                }
            }
        }
    }
}

fn text(key: &str, value: &str, kind: TextKind, compressed: bool, lang: &str, tkey: &str) -> TextEntry {
    TextEntry {
        key: key.into(),
        value: value.into(),
        language: lang.into(),
        translated_key: tkey.into(),
        kind,
        compressed,
    }
}

fn full_meta(srgb: bool) -> ImageMeta {
    let mut m = ImageMeta {
        gamma: Some(45455),
        chromaticities: Some(Chromaticities {
            white: [31270, 32900],
            red: [64000, 33000],
            green: [30000, 60000],
            blue: [15000, 6000],
        }),
        density: Some(Density { x: 3780, y: 3780, unit: DensityUnit::Meter }),
        modified: Some(Timestamp { year: 2026, month: 11, day: 12, hour: 9, minute: 30, second: 5 }),
        // EXIF with only an image description tag
        exif: Some(b"II*\0\x08\0\0\0\x01\0\x0e\x01\x02\0\x04\0\0\0abc\0\0\0\0\0".to_vec()),
        significant_bits: Some([5, 6, 5, 0]),
        background: Some(Background::Rgb([10, 20, 30])),
        ..ImageMeta::default()
    };
    if srgb {
        m.srgb_intent = Some(RenderingIntent::Saturation);
    } else {
        m.icc = Some(IccProfile { name: "Kiln profile".into(), data: (0..300u32).map(|i| (i * 7) as u8).collect() });
    }
    m.text = vec![
        TextEntry::new("Title", "Kiln at dusk"),
        text("Comment", "caf\u{e9} \u{bd}", TextKind::Latin1, true, "", ""),
        text("Author", "\u{15c}ne \u{2190}", TextKind::Utf8, false, "", ""),
        text("Title", "Ofen", TextKind::Utf8, true, "de-DE", "Titel"),
    ];
    m.png_chunks = vec![
        RawChunk { name: *b"prIv", data: b"one".to_vec(), place: ChunkPlace::BeforePlte },
        RawChunk { name: *b"zzZz", data: vec![0, 1, 2], place: ChunkPlace::AfterIdat },
    ];
    m
}

fn decode_strict(file: &[u8]) -> png::Decoded {
    let d = png::decode(file, &DecodeOptions { strict: true, ..DecodeOptions::default() }).unwrap();
    assert!(d.warnings.is_empty());
    d
}

#[test]
fn inch_densities_are_written_as_pixels_per_metre() {
    // pHYs has no inch unit: 300 dpi is 11 811 pixels per metre (300 / 0.0254, rounded), as BMP writes it;
    // before 0.33 the inch figures were written as an aspect ratio only, and the size was lost
    let r = gen(8, 8, Mode::Rgb, Depth::U8, 0, 1);
    let density = |x, y, unit| ImageMeta { density: Some(Density { x, y, unit }), ..ImageMeta::default() };
    for (given, read) in [
        (
            Density { x: 300, y: 150, unit: DensityUnit::Inch },
            Density { x: 11_811, y: 5_906, unit: DensityUnit::Meter },
        ),
        (Density { x: 72, y: 72, unit: DensityUnit::Inch }, Density { x: 2_835, y: 2_835, unit: DensityUnit::Meter }),
        (Density { x: 3, y: 2, unit: DensityUnit::Unknown }, Density { x: 3, y: 2, unit: DensityUnit::Unknown }),
        (
            Density { x: 3780, y: 3780, unit: DensityUnit::Meter },
            Density { x: 3780, y: 3780, unit: DensityUnit::Meter },
        ),
    ] {
        let file = png::encode_with(&r, &density(given.x, given.y, given.unit), &EncodeOptions::default()).unwrap();
        let d = decode_strict(&file);
        assert_eq!(d.meta.density, Some(read), "{given:?}");
        let i = file.windows(4).position(|w| w == b"pHYs").unwrap() + 4;
        assert_eq!(file[i + 8], if read.unit == DensityUnit::Meter { 1 } else { 0 });
    }
    let dpi =
        decode_strict(&png::encode_with(&r, &density(300, 300, DensityUnit::Inch), &EncodeOptions::default()).unwrap())
            .meta
            .density
            .unwrap()
            .dpi()
            .unwrap();
    assert_eq!((dpi.0.round(), dpi.1.round()), (300.0, 300.0));
}

#[test]
fn metadata_round_trips() {
    let r = gen(20, 20, Mode::Rgb, Depth::U8, 0, 4);
    for srgb in [true, false] {
        let m = full_meta(srgb);
        let file = png::encode_with(&r, &m, &EncodeOptions::default()).unwrap();
        let d = decode_strict(&file);
        assert_eq!(d.meta, m);
        // decode, encode again with what was read: the same file
        assert_eq!(png::encode_with(&d.raster, &d.meta, &EncodeOptions::default()).unwrap(), file);
    }
    // an indexed raster keeps chunks placed between the palette and the image data, and its background entry
    let mut ix = Raster::from_bytes(16, 4, PixelFormat::new(Mode::Indexed, Depth::U8), &[0; 64]).unwrap();
    ix.set_palette(vec![[1, 2, 3, 255], [4, 5, 6, 255], [7, 8, 9, 255], [9, 9, 9, 255]]).unwrap();
    let m = ImageMeta {
        significant_bits: Some([4, 4, 4, 0]),
        background: Some(Background::Index(2)),
        png_chunks: vec![RawChunk { name: *b"miDd", data: vec![], place: ChunkPlace::BeforeIdat }],
        ..ImageMeta::default()
    };
    let o = EncodeOptions { write_color_tag: false, ..EncodeOptions::default() };
    let d = decode_strict(&png::encode_with(&ix, &m, &o).unwrap());
    assert_eq!(d.meta, m);
    assert_eq!(d.raster.palette(), &ix.palette()[..3]);
    // with no metadata and no colour tag, nothing is added
    let d = decode_strict(&png::encode_with(&r, &ImageMeta::default(), &o).unwrap());
    assert!(d.meta.is_empty());
}

#[test]
fn unsafe_chunks_are_kept_only_when_asked() {
    let r = gen(4, 4, Mode::Rgb, Depth::U8, 0, 1);
    let unsafe_chunk = RawChunk { name: *b"prIV", data: b"palette-bound".to_vec(), place: ChunkPlace::BeforePlte };
    let m = ImageMeta { png_chunks: vec![unsafe_chunk.clone()], ..ImageMeta::default() };
    let d = decode_strict(&png::encode_with(&r, &m, &EncodeOptions::default()).unwrap());
    assert!(d.meta.png_chunks.is_empty());
    let o = EncodeOptions { keep_unsafe_chunks: true, ..EncodeOptions::default() };
    let d = decode_strict(&png::encode_with(&r, &m, &o).unwrap());
    assert_eq!(d.meta.png_chunks, vec![unsafe_chunk]);
}

fn meta_back(r: &Raster, m: &ImageMeta, o: &EncodeOptions) -> ImageMeta {
    decode_strict(&png::encode_with(r, m, o).unwrap()).meta
}

#[test]
fn significant_bits_and_background_follow_the_colour_type() {
    let d = EncodeOptions::default();
    let white = [65535, 65535, 65535, 65535];
    let black = [0, 0, 0, 65535];
    let bw = solid(9, 5, PixelFormat::RGBA8, &[white, black]);
    let mut m = ImageMeta {
        significant_bits: Some([8, 8, 8, 8]),
        background: Some(Background::Rgb([255, 255, 255])),
        ..ImageMeta::default()
    };
    // written as 1-bit grey
    let b = meta_back(&bw, &m, &d);
    assert_eq!((b.significant_bits, b.background), (Some([1, 1, 1, 0]), Some(Background::Grey(255))));
    m.background = Some(Background::Rgb([255, 0, 0]));
    assert_eq!(meta_back(&bw, &m, &d).background, None);
    m.background = Some(Background::Grey(128));
    assert_eq!(meta_back(&bw, &m, &d).background, None);
    // 16-bit samples written at 8 bits
    let many: Vec<[u16; 4]> = (0..400u32).map(|i| [(i % 256) as u16 * 257, (i / 256) as u16 * 257, 0, 65535]).collect();
    let r16 = solid(40, 10, PixelFormat::RGBA16, &many);
    let mut m = ImageMeta {
        significant_bits: Some([16, 12, 10, 16]),
        background: Some(Background::Rgb([3 * 257, 4 * 257, 0])),
        ..ImageMeta::default()
    };
    let b = meta_back(&r16, &m, &d);
    assert_eq!((b.significant_bits, b.background), (Some([8, 8, 8, 0]), Some(Background::Rgb([3, 4, 0]))));
    m.background = Some(Background::Rgb([1000, 0, 0]));
    assert_eq!(meta_back(&r16, &m, &d).background, None);
    let eight = EncodeOptions { depth: OutputDepth::Eight, ..EncodeOptions::default() };
    assert_eq!(meta_back(&r16, &m, &eight).background, Some(Background::Rgb([4, 0, 0])));
    let sixteen = EncodeOptions { depth: OutputDepth::Sixteen, ..EncodeOptions::default() };
    let b = meta_back(&r16, &m, &sixteen);
    assert_eq!((b.significant_bits, b.background), (Some([16, 12, 10, 0]), Some(Background::Rgb([1000, 0, 0]))));
    // a palette made from colours: the background must be one of its opaque entries
    let three = [[65535, 0, 0, 65535], [0, 65535, 0, 65535], [0, 0, 65535, 32896]];
    let p = solid(64, 64, PixelFormat::RGBA8, &three);
    let m = ImageMeta { background: Some(Background::Rgb([0, 255, 0])), ..ImageMeta::default() };
    let d2 = decode_strict(&png::encode_with(&p, &m, &d).unwrap());
    let Some(Background::Index(i)) = d2.meta.background else { panic!("no index") };
    assert_eq!(d2.raster.palette()[i as usize], [0, 255, 0, 255]);
    let m = ImageMeta { background: Some(Background::Rgb([0, 0, 255])), ..ImageMeta::default() };
    assert_eq!(meta_back(&p, &m, &d).background, None);
    // grey with general alpha: a missing alpha value becomes the full depth
    let greys: Vec<[u16; 4]> =
        (0..300u16).map(|i| [(i % 256) * 257, (i % 256) * 257, (i % 256) * 257, i * 200]).collect();
    let ga = solid(20, 15, PixelFormat::RGBA8, &greys);
    let m = ImageMeta { significant_bits: Some([6, 6, 6, 0]), ..ImageMeta::default() };
    assert_eq!(meta_back(&ga, &m, &d).significant_bits, Some([6, 6, 6, 8]));
    // an indexed raster's background colour, written without its palette
    let mut ix = Raster::from_bytes(64, 1, PixelFormat::new(Mode::Indexed, Depth::U8), &[0; 64]).unwrap();
    ix.set_palette(vec![[0, 0, 0, 255], [255, 255, 255, 255]]).unwrap();
    let m = ImageMeta { background: Some(Background::Index(1)), ..ImageMeta::default() };
    let d3 = decode_strict(&png::encode_with(&ix, &m, &d).unwrap());
    assert_eq!((d3.header.color_type, d3.meta.background), (ColorType::Grey, Some(Background::Grey(255))));
}

#[test]
fn orientation_is_written_into_exif() {
    let r = gen(3, 2, Mode::Rgb, Depth::U8, 0, 2);
    let m = ImageMeta { orientation: Orientation::Rotate90, ..ImageMeta::default() };
    let file = png::encode_with(&r, &m, &EncodeOptions::default()).unwrap();
    let d = decode_strict(&file);
    assert_eq!((d.raster.width(), d.raster.height(), d.meta.orientation), (2, 3, Orientation::Normal));
    assert!(d.meta.exif.is_some());
    let kept = png::decode(&file, &DecodeOptions { apply_orientation: false, ..DecodeOptions::default() }).unwrap();
    assert_eq!((kept.raster, kept.meta.orientation), (r.clone(), Orientation::Rotate90));
    // existing EXIF data gets its tag changed
    let m2 = ImageMeta { orientation: Orientation::Rotate180, ..kept.meta };
    let file = png::encode_with(&r, &m2, &EncodeOptions::default()).unwrap();
    let no = DecodeOptions { apply_orientation: false, ..DecodeOptions::default() };
    assert_eq!(png::decode(&file, &no).unwrap().meta.orientation, Orientation::Rotate180);
}

#[test]
fn colour_information_follows_the_space_written() {
    let d = EncodeOptions::default();
    let r = gen(4, 4, Mode::Rgb, Depth::U16, 0, 1);
    let lin = Raster::from_bytes(4, 4, r.format().with_space(ColorSpace::Linear), &r.to_bytes()).unwrap();
    let m = ImageMeta { srgb_intent: Some(RenderingIntent::Perceptual), gamma: Some(45455), ..ImageMeta::default() };
    let back = decode_strict(&png::encode_with(&lin, &m, &d).unwrap());
    assert_eq!(back.raster.format().space, ColorSpace::Linear);
    assert_eq!((back.meta.gamma, back.meta.srgb_intent), (Some(100_000), None));
    // a gamma of 1.0 alone on an sRGB raster would read as linear: left out
    let m = ImageMeta { gamma: Some(100_000), ..ImageMeta::default() };
    let back = decode_strict(&png::encode_with(&r, &m, &d).unwrap());
    assert_eq!(back.raster.format().space, ColorSpace::Srgb);
    assert_eq!((back.meta.gamma, back.meta.srgb_intent), (None, Some(RenderingIntent::Perceptual)));
    // an sRGB intent wins over a profile
    let mut m = full_meta(true);
    m.icc = full_meta(false).icc;
    let back = meta_back(&r, &m, &d);
    assert_eq!((back.icc, back.srgb_intent), (None, Some(RenderingIntent::Saturation)));
    // the metadata's own gamma: no sRGB chunk added
    let m = ImageMeta { gamma: Some(45455), ..ImageMeta::default() };
    assert_eq!(meta_back(&r, &m, &d).srgb_intent, None);
}

#[test]
fn invalid_metadata_is_an_error() {
    let r = Raster::new(2, 2, PixelFormat::RGB8).unwrap();
    let msg = |m: ImageMeta| png::encode_with(&r, &m, &EncodeOptions::default()).unwrap_err().to_string();
    let with_text = |t: TextEntry| ImageMeta { text: vec![t], ..ImageMeta::default() };
    let key_msg = |k: &str| {
        format!("the text key '{k}' must be 1 to 79 printable Latin-1 characters with no leading, trailing or double spaces")
    };
    for k in ["", " a", "a ", "a  b", "tab\there", "\u{2190}", &"k".repeat(80)] {
        assert_eq!(msg(with_text(TextEntry::new(k, "v"))), key_msg(k));
    }
    let icc = IccProfile { name: "".into(), data: vec![1] };
    assert_eq!(
        msg(ImageMeta { icc: Some(icc), ..ImageMeta::default() }),
        "the ICC profile name '' must be 1 to 79 printable Latin-1 characters with no leading, trailing or double spaces"
    );
    assert_eq!(msg(with_text(TextEntry::new("K", "a\0b"))), "the text of key 'K' cannot hold a zero character");
    let t = text("K", "\u{2190}", TextKind::Latin1, false, "", "");
    assert_eq!(msg(with_text(t)), "Latin-1 text of key 'K' cannot hold '\u{2190}'");
    let t = text("K", "v", TextKind::Utf8, false, "en_GB", "");
    assert_eq!(msg(with_text(t)), "the language tag 'en_GB' must be ASCII letters, digits and hyphens");
    let t = text("K", "v", TextKind::Utf8, false, "", "a\0");
    assert_eq!(msg(with_text(t)), "the translated key of key 'K' cannot hold a zero character");
    let chunk = |n: &[u8; 4]| ImageMeta {
        png_chunks: vec![RawChunk { name: *n, data: vec![], place: ChunkPlace::AfterIdat }],
        ..ImageMeta::default()
    };
    assert_eq!(msg(chunk(b"ab1d")), "the chunk name 'ab1d' must be four ASCII letters");
    assert_eq!(msg(chunk(b"tEXt")), "png_chunks cannot hold the known chunk 'tEXt'");
    assert_eq!(msg(chunk(b"fdAT")), "png_chunks cannot hold the known chunk 'fdAT'");
    assert_eq!(msg(chunk(b"ABCD")), "png_chunks cannot hold the critical chunk 'ABCD'");
    assert_eq!(msg(ImageMeta { gamma: Some(0), ..ImageMeta::default() }), "the gamma must be above zero");
    let t = Timestamp { year: 2026, month: 13, day: 1, hour: 0, minute: 0, second: 0 };
    assert_eq!(msg(ImageMeta { modified: Some(t), ..ImageMeta::default() }), "the modified time is out of range");
}

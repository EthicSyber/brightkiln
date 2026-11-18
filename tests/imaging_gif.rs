//! GIF reading and writing: hand-made files for every block and kind of damage, round trips through the encoder,
//! and the one way in and out.

use brightkiln::imaging::{
    self, gif, AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, Density, DensityUnit, Depth, Dispose,
    EncodeOptions, ErrorKind, Format, IccProfile, ImageMeta, Limits, Mode, OpenOptions, PixelFormat, Raster, TextEntry,
};

const INDEXED: PixelFormat = PixelFormat::new(Mode::Indexed, Depth::U8);

// ---- a GIF writer of its own (no compression: every pixel a root code), for files of every shape ----

/// LZW data of root codes only, as a GIF decoder reads them: the code width grows as the decoder's table does,
/// and with `clear_every` a clear code is sent every so many pixels (none: the table fills and stays full).
fn plain_lzw(mcs: u8, idx: &[u8], clear_every: Option<usize>) -> Vec<u8> {
    let clear = 1u32 << mcs;
    let (mut acc, mut n, mut out) = (0u64, 0u32, Vec::new());
    let mut put = |code: u32, w: u32, out: &mut Vec<u8>| {
        acc |= (code as u64) << n;
        n += w;
        while n >= 8 {
            out.push(acc as u8);
            acc >>= 8;
            n -= 8;
        }
    };
    let (mut next, mut width, mut first) = (clear + 2, mcs as u32 + 1, true);
    put(clear, width, &mut out);
    for (i, &v) in idx.iter().enumerate() {
        if let Some(k) = clear_every {
            if i > 0 && i.is_multiple_of(k) {
                put(clear, width, &mut out);
                (next, width, first) = (clear + 2, mcs as u32 + 1, true);
            }
        }
        put(v as u32, width, &mut out);
        if !first && next < 4096 {
            next += 1;
            if next >= 1 << width && width < 12 {
                width += 1;
            }
        }
        first = false;
    }
    put(clear + 1, width, &mut out);
    if n > 0 {
        out.push(acc as u8);
    }
    out
}

fn blocks(data: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    for c in data.chunks(255) {
        v.push(c.len() as u8);
        v.extend_from_slice(c);
    }
    v.push(0);
    v
}

fn table(colours: &[[u8; 3]]) -> (u8, Vec<u8>) {
    let mut bits = 1;
    while (1 << bits) < colours.len() {
        bits += 1;
    }
    let mut t = Vec::new();
    for k in 0..1usize << bits {
        t.extend_from_slice(&colours.get(k).copied().unwrap_or([0; 3]));
    }
    ((bits - 1) as u8, t)
}

fn screen(w: u16, h: u16, global: Option<&[[u8; 3]]>, bg: u8, aspect: u8) -> Vec<u8> {
    let mut v = b"GIF89a".to_vec();
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&h.to_le_bytes());
    match global {
        Some(c) => {
            let (n, t) = table(c);
            v.extend_from_slice(&[0xF0 | n, bg, aspect]);
            v.extend_from_slice(&t);
        }
        None => v.extend_from_slice(&[0x70, bg, aspect]),
    }
    v
}

fn gce(dispose: u8, delay: u16, transparent: Option<u8>) -> Vec<u8> {
    let mut v = vec![0x21, 0xF9, 4, (dispose << 2) | transparent.is_some() as u8];
    v.extend_from_slice(&delay.to_le_bytes());
    v.extend_from_slice(&[transparent.unwrap_or(0), 0]);
    v
}

struct Img<'a> {
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    local: Option<&'a [[u8; 3]]>,
    interlace: bool,
    mcs: u8,
}

fn image(m: &Img, lzw: &[u8]) -> Vec<u8> {
    let mut v = vec![0x2C];
    for n in [m.x, m.y, m.w, m.h] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    let mut packed = if m.interlace { 0x40 } else { 0 };
    let mut t = Vec::new();
    if let Some(c) = m.local {
        let (n, tt) = table(c);
        packed |= 0x80 | n;
        t = tt;
    }
    v.push(packed);
    v.extend_from_slice(&t);
    v.push(m.mcs);
    v.extend_from_slice(&blocks(lzw));
    v
}

fn img(x: u16, y: u16, w: u16, h: u16) -> Img<'static> {
    Img { x, y, w, h, local: None, interlace: false, mcs: 2 }
}

fn netscape(loops: u16) -> Vec<u8> {
    let mut v = vec![0x21, 0xFF, 11];
    v.extend_from_slice(b"NETSCAPE2.0");
    v.extend_from_slice(&[3, 1]);
    v.extend_from_slice(&loops.to_le_bytes());
    v.push(0);
    v
}

const RGBW: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];

fn d(bytes: &[u8]) -> gif::DecodedAnimation {
    gif::decode_animated(bytes, &gif::DecodeOptions::default()).unwrap()
}

fn idx_of(r: &Raster) -> Vec<u8> {
    r.to_bytes()
}

/// A two-frame file: a full 4 x 3 frame, then a 2 x 2 frame at (1, 1) with a transparent index.
fn two_frames() -> Vec<u8> {
    let mut f = screen(4, 3, Some(&RGBW), 2, 0);
    f.extend(netscape(2));
    f.extend([0x21, 0xFE, 5]);
    f.extend(b"hello");
    f.push(0);
    f.extend(gce(2, 7, None));
    let a: Vec<u8> = (0..12).map(|i| (i % 4) as u8).collect();
    f.extend(image(&img(0, 0, 4, 3), &plain_lzw(2, &a, None)));
    f.extend(gce(3, 250, Some(1)));
    f.extend(image(&img(1, 1, 2, 2), &plain_lzw(2, &[1, 3, 3, 1], None)));
    f.push(0x3B);
    f
}

#[test]
fn reads_frames_timing_disposal_and_loops() {
    let f = two_frames();
    let a = d(&f);
    assert!(a.warnings.is_empty(), "{:?}", a.warnings);
    let h = a.header;
    assert_eq!((h.width, h.height, h.gif89a, h.global_colors, h.background_index, h.frames), (4, 3, true, 4, 2, 2));
    let an = &a.animation;
    assert_eq!((an.width, an.height, an.plays), (4, 3, 3));
    assert_eq!(an.background, Some([0, 0, 255, 255]));
    assert_eq!(an.meta.text, vec![TextEntry::new("Comment", "hello")]);
    let (f0, f1) = (&an.frames[0], &an.frames[1]);
    assert_eq!((f0.delay, f0.dispose, f0.blend), (Delay::from_centis(7), Dispose::Background, Blend::Over));
    assert_eq!((f1.x, f1.y, f1.delay, f1.dispose), (1, 1, Delay::from_centis(250), Dispose::Previous));
    assert_eq!(f0.raster.format(), INDEXED);
    assert_eq!(idx_of(&f0.raster), (0..12).map(|i| (i % 4) as u8).collect::<Vec<_>>());
    assert_eq!(f0.raster.palette(), &[[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]]);
    assert_eq!(f1.raster.palette()[1], [0, 255, 0, 0]); // the transparent index
                                                        // composed: frame 0 is cleared after it is shown, so frame 1 is alone on a clear canvas
    let c: Vec<Raster> = an.canvases(&ComposeOptions::default()).unwrap().map(Result::unwrap).collect();
    assert_eq!(c[1].get_pixel(0, 0), Some([0.0; 4]));
    assert_eq!(c[1].get_pixel(2, 1), Some([1.0; 4]));
    assert_eq!(c[1].get_pixel(1, 1), Some([0.0; 4]));
    // the first image alone, and the header alone
    let s = gif::decode(&f, &Default::default()).unwrap();
    assert_eq!(s.raster, f0.raster);
    assert_eq!(s.header.frames, 2);
    assert_eq!(gif::header(&f).unwrap(), h);
}

#[test]
fn loop_counts_map_onto_plays() {
    let frame = |f: &mut Vec<u8>| f.extend(image(&img(0, 0, 1, 1), &plain_lzw(2, &[0], None)));
    for (ext, plays) in [(None, 1u32), (Some(0u16), 0), (Some(1), 2), (Some(65535), 65536)] {
        let mut f = screen(1, 1, Some(&RGBW), 0, 0);
        if let Some(n) = ext {
            f.extend(netscape(n));
        }
        frame(&mut f);
        frame(&mut f);
        f.push(0x3B);
        assert_eq!(d(&f).animation.plays, plays);
    }
    // ANIMEXTS1.0 says the same
    let mut f = screen(1, 1, Some(&RGBW), 0, 0);
    let mut ext = netscape(4);
    ext[3..14].copy_from_slice(b"ANIMEXTS1.0");
    f.extend(ext);
    frame(&mut f);
    f.push(0x3B);
    assert_eq!(d(&f).animation.plays, 5);
}

#[test]
fn local_tables_interlacing_and_greys() {
    // 3 x 11, interlaced, with a local table
    let rows: Vec<u8> = (0..11).collect();
    let order: Vec<u8> = [(0, 8), (4, 8), (2, 4), (1, 2)]
        .iter()
        .flat_map(|&(s, st)| (s..11).step_by(st).map(|y| y as u8))
        .flat_map(|y| [y, y, y])
        .collect();
    let pal: Vec<[u8; 3]> = (0..16).map(|k| [k * 16, 0, 0]).collect();
    let mut f = screen(3, 11, Some(&RGBW), 0, 0);
    let m = Img { local: Some(&pal), interlace: true, mcs: 4, ..img(0, 0, 3, 11) };
    f.extend(image(&m, &plain_lzw(4, &order, None)));
    f.push(0x3B);
    let a = d(&f);
    let r = &a.animation.frames[0].raster;
    assert_eq!(idx_of(r), rows.iter().flat_map(|&y| [y, y, y]).collect::<Vec<_>>());
    assert_eq!(r.palette()[5], [80, 0, 0, 255]);
    // no table at all: greys, with a warning (an error when strict)
    let mut f = screen(2, 1, None, 0, 0);
    let m = Img { mcs: 8, ..img(0, 0, 2, 1) };
    f.extend(image(&m, &plain_lzw(8, &[9, 200], None)));
    f.push(0x3B);
    let a = d(&f);
    assert_eq!(a.warnings[0].message, "GIF frame has no colour table; read as greys");
    let rgba = a.animation.compose_frame(0, &Default::default()).unwrap().to_bytes();
    assert_eq!(rgba, vec![9, 9, 9, 255, 200, 200, 200, 255]);
    let strict = gif::DecodeOptions { strict: true, ..Default::default() };
    assert!(gif::decode_animated(&f, &strict).is_err());
}

#[test]
fn full_tables_without_clear_codes_and_long_strings() {
    // 8-bit roots and 6000 pixels with no clear code: the table fills and stays full (a "deferred clear")
    let idx: Vec<u8> = (0..6000u32).map(|i| (i * 7 % 256) as u8).collect();
    let pal: Vec<[u8; 3]> = (0..256).map(|k| [k as u8, 0, 0]).collect();
    for clear in [None, Some(1000), Some(4093)] {
        let mut f = screen(100, 60, Some(&pal), 0, 0);
        f.extend(image(&Img { mcs: 8, ..img(0, 0, 100, 60) }, &plain_lzw(8, &idx, clear)));
        f.push(0x3B);
        assert_eq!(idx_of(&d(&f).animation.frames[0].raster), idx, "{clear:?}");
    }
    // our encoder's long strings (one colour) and table resets, at the smallest code size
    let mut r = Raster::new(300, 300, INDEXED).unwrap();
    r.set_palette(vec![[1, 1, 1, 255], [2, 2, 2, 255]]).unwrap();
    let file = gif::encode(&r, &ImageMeta::default(), &Default::default()).unwrap();
    assert!(file.len() < 2000);
    assert_eq!(gif::decode(&file, &Default::default()).unwrap().raster.to_bytes(), r.to_bytes());
}

#[test]
fn frames_past_the_screen_are_cut_and_empty_screens_take_the_first_frame() {
    let mut f = screen(3, 2, Some(&RGBW), 0, 0);
    f.extend(image(&img(0, 0, 3, 2), &plain_lzw(2, &[0; 6], None)));
    f.extend(image(&img(2, 1, 2, 2), &plain_lzw(2, &[1, 2, 3, 0], None)));
    f.extend(image(&img(5, 5, 1, 1), &plain_lzw(2, &[1], None))); // nothing of it on the screen
    f.push(0x3B);
    let a = d(&f);
    assert_eq!(a.warnings[0].message, "GIF frame reaches past the logical screen; cut to fit");
    let an = &a.animation;
    assert_eq!(an.frames.len(), 2);
    assert_eq!((an.frames[1].raster.width(), an.frames[1].raster.height()), (1, 1));
    assert_eq!(idx_of(&an.frames[1].raster), vec![1]);
    an.validate().unwrap();
    // a screen of 0 x 0
    let mut f = screen(0, 0, Some(&RGBW), 0, 0);
    f.extend(image(&img(1, 0, 2, 2), &plain_lzw(2, &[3; 4], None)));
    f.push(0x3B);
    let a = d(&f);
    assert_eq!((a.animation.width, a.animation.height), (3, 2));
    assert_eq!((gif::header(&f).unwrap().width, gif::header(&f).unwrap().height), (3, 2));
}

#[test]
fn the_first_image_is_placed_on_its_screen() {
    let first = |trans: Option<u8>, colours: &[[u8; 3]]| {
        let mut f = screen(3, 3, Some(colours), 0, 0);
        f.extend(gce(0, 0, trans));
        let m = Img { mcs: 8, ..img(1, 1, 2, 1) };
        f.extend(image(&m, &plain_lzw(8, &[1, 2], None)));
        f.push(0x3B);
        gif::decode(&f, &Default::default()).unwrap().raster
    };
    // a transparent index fills the rest of the screen
    let r = first(Some(0), &RGBW);
    assert_eq!(r.format(), INDEXED);
    assert_eq!(r.to_bytes(), vec![0, 0, 0, 0, 1, 2, 0, 0, 0]);
    assert_eq!(r.palette()[0], [255, 0, 0, 0]);
    // without one, a clear entry is added to a short palette
    let r = first(None, &RGBW);
    assert_eq!(r.palette().len(), 5);
    assert_eq!(r.palette()[4], [0; 4]);
    assert_eq!(r.to_bytes(), vec![4, 4, 4, 4, 1, 2, 4, 4, 4]);
    // a full palette without a transparent index: 8-bit RGBA on a clear screen
    let full: Vec<[u8; 3]> = (0..256).map(|k| [k as u8, 1, 2]).collect();
    let r = first(None, &full);
    assert_eq!(r.format(), PixelFormat::RGBA8);
    assert_eq!(r.get_pixel(0, 0), Some([0.0; 4]));
    assert_eq!(r.to_bytes()[16..20], [1, 1, 2, 255]);
    // expanded on request
    let mut f = screen(1, 1, Some(&RGBW), 0, 0);
    f.extend(image(&img(0, 0, 1, 1), &plain_lzw(2, &[2], None)));
    f.push(0x3B);
    let o = gif::DecodeOptions { expand_palette: true, ..Default::default() };
    assert_eq!(gif::decode(&f, &o).unwrap().raster.to_bytes(), vec![0, 0, 255, 255]);
    assert_eq!(gif::decode_animated(&f, &o).unwrap().animation.frames[0].raster.format(), PixelFormat::RGBA8);
}

#[test]
fn damage_is_read_as_far_as_it_goes() {
    let good = two_frames();
    let partial = gif::DecodeOptions { allow_partial: true, ..Default::default() };
    let strict = gif::DecodeOptions { strict: true, ..Default::default() };
    // cut inside the second frame's data: the first frame is kept, with a warning
    let at = good.len() - 4;
    let cut = &good[..at];
    let a = d(cut);
    assert_eq!(a.animation.frames.len(), 1);
    assert_eq!(a.warnings[0].message, "GIF image data ends early");
    assert!(gif::decode_animated(cut, &strict).is_err());
    let a = gif::decode_animated(cut, &partial).unwrap();
    assert_eq!(a.animation.frames.len(), 2);
    // the missing pixels are the transparent index
    assert_eq!(idx_of(&a.animation.frames[1].raster)[3], 1);
    // cut inside the first frame: an error, unless partial images are allowed
    let mut f = screen(4, 4, Some(&RGBW), 0, 0);
    let lz = plain_lzw(2, &[3; 16], None);
    f.extend(image(&img(0, 0, 4, 4), &lz));
    let cut = &f[..f.len() - 4];
    let e = gif::decode(cut, &Default::default()).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Format, "GIF image data ends early"));
    let p = gif::decode(cut, &partial).unwrap();
    assert_eq!(p.raster.to_bytes()[0], 3);
    assert_eq!(p.raster.to_bytes()[15], 0);
    // a frame whose data ends (with its terminator) before its last pixel
    let mut f = screen(2, 2, Some(&RGBW), 0, 0);
    f.extend(image(&img(0, 0, 2, 2), &plain_lzw(2, &[1, 1], None)));
    f.push(0x3B);
    assert_eq!(gif::decode(&f, &Default::default()).unwrap_err().message, "GIF image has fewer pixels than its size");
    let p = gif::decode(&f, &partial).unwrap();
    assert_eq!((p.raster.to_bytes(), p.warnings.len()), (vec![1, 1, 0, 0], 1));
    // a code not in the table yet
    let mut bad = screen(2, 2, Some(&RGBW), 0, 0);
    bad.extend(image(&img(0, 0, 2, 2), &[0xCC, 0x01])); // clear, 1, then code 7 (not made yet)
    bad.push(0x3B);
    assert_eq!(gif::decode(&bad, &Default::default()).unwrap_err().message, "LZW code is not in the table yet");
    // a missing trailer, data after it, and an unknown block: warnings (errors when strict)
    let no_trailer = &good[..good.len() - 1];
    assert_eq!(d(no_trailer).warnings[0].message, "GIF file ends before its trailer");
    let mut extra = good.clone();
    extra.extend(b"junk");
    assert_eq!(d(&extra).warnings[0].message, "data after the GIF trailer");
    let mut unknown = good[..good.len() - 1].to_vec();
    unknown.push(0x99);
    assert_eq!(d(&unknown).warnings[0].message, "unknown GIF block 0x99; the rest of the file is skipped");
    for f in [no_trailer, &extra[..], &unknown[..]] {
        assert_eq!(gif::decode_animated(f, &strict).unwrap_err().kind, ErrorKind::Format);
    }
    // colours past a frame's table
    let mut f = screen(2, 1, Some(&RGBW[..2]), 0, 0);
    f.extend(image(&Img { mcs: 3, ..img(0, 0, 2, 1) }, &plain_lzw(3, &[1, 6], None)));
    f.push(0x3B);
    let a = d(&f);
    assert_eq!(a.warnings[0].message, "GIF frame uses colours past its colour table");
    assert_eq!(a.animation.frames[0].raster.palette()[6], [0, 0, 0, 255]);
    // a code size too large for indices, and files with no image
    let mut f = screen(1, 1, Some(&RGBW), 0, 0);
    f.extend(image(&Img { mcs: 9, ..img(0, 0, 1, 1) }, &[0]));
    assert_eq!(gif::decode(&f, &Default::default()).unwrap_err().message, "GIF LZW code size 9 is above 8");
    for f in [&b"GIF89a\x01\0\x01\0\0\0\0"[..], b"GIF89a\x01\0\x01\0\0\0\0\x3B", b"GIF87a\x01\0\x01\0\0\0\0\x07"] {
        assert_eq!(gif::decode(f, &Default::default()).unwrap_err().kind, ErrorKind::Format);
    }
    assert_eq!(gif::decode(b"GIF8", &Default::default()).unwrap_err().message, "not a GIF file");
}

#[test]
fn metadata_is_read_and_written() {
    let mut meta = ImageMeta {
        icc: Some(IccProfile { name: String::new(), data: (0..700u32).map(|i| (i % 251) as u8).collect() }),
        density: Some(Density { x: 64, y: 80, unit: DensityUnit::Unknown }),
        ..ImageMeta::default()
    };
    meta.text.push(TextEntry::new("Comment", "made in the kiln"));
    meta.text.push(TextEntry::new("Comment", "naïve ← UTF-8"));
    meta.text.push(TextEntry::new("XML:com.adobe.xmp", "<x:xmpmeta>kiln</x:xmpmeta>"));
    meta.text.push(TextEntry::new("Title", "not kept"));
    let r = Raster::new(2, 2, PixelFormat::RGB8).unwrap();
    let file = gif::encode(&r, &meta, &Default::default()).unwrap();
    let back = gif::decode(&file, &Default::default()).unwrap();
    assert_eq!(back.meta.icc, meta.icc);
    assert_eq!(back.meta.density, meta.density);
    assert_eq!(back.header.aspect, 65);
    assert_eq!(back.meta.text, meta.text[..3].to_vec());
    assert!(back.warnings.is_empty());
    // gifsicle and others walk the raw XMP as sub-blocks: the magic trailer brings them to its end
    let lean = gif::DecodeOptions { keep_metadata: false, ..Default::default() };
    let back = gif::decode(&file, &lean).unwrap();
    assert!(back.meta.icc.is_none() && back.meta.text.is_empty());
    assert_eq!(back.meta.density, meta.density); // the aspect ratio is not metadata to drop
    let small = gif::DecodeOptions { limits: Limits { max_metadata: 100, ..Limits::default() }, ..Default::default() };
    assert_eq!(gif::decode(&file, &small).unwrap_err().kind, ErrorKind::Limit);
}

fn gradient(w: u32, h: u32) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    for y in 0..h {
        for x in 0..w {
            r.set_pixel(x, y, [x as f32 / w as f32, y as f32 / h as f32, 0.3, 1.0]);
        }
    }
    r
}

#[test]
fn indexed_rasters_are_written_exactly() {
    let idx: Vec<u8> = (0..40 * 30).map(|i| (i * 13 % 37) as u8).collect();
    let mut r = Raster::from_bytes(40, 30, INDEXED, &idx).unwrap();
    let pal: Vec<[u8; 4]> = (0..37u32).map(|k| [k as u8 * 7, 255 - k as u8, 3, 255]).collect();
    r.set_palette(pal.clone()).unwrap();
    for o in [
        gif::EncodeOptions::default(),
        gif::EncodeOptions { tables: gif::Tables::Global, ..Default::default() },
        gif::EncodeOptions { tables: gif::Tables::Local, ..Default::default() },
        gif::EncodeOptions { interlace: true, ..Default::default() },
    ] {
        let file = gif::encode(&r, &ImageMeta::default(), &o).unwrap();
        let back = gif::decode(&file, &Default::default()).unwrap();
        assert_eq!(back.raster.to_bytes(), idx, "{o:?}");
        assert_eq!(&back.raster.palette()[..37], &pal[..]);
        assert_eq!(back.raster.palette().len(), 64);
        let h = back.header;
        assert_eq!(h.global_colors, if o.tables == gif::Tables::Local { 0 } else { 64 });
    }
    // partial alpha is cut at 128, and every clear entry becomes one
    let mut r = Raster::from_bytes(4, 1, INDEXED, &[0, 1, 2, 3]).unwrap();
    r.set_palette(vec![[9, 9, 9, 127], [1, 2, 3, 128], [7, 7, 7, 0], [4, 4, 4, 255]]).unwrap();
    let back = gif::decode(&gif::encode(&r, &ImageMeta::default(), &Default::default()).unwrap(), &Default::default());
    let back = back.unwrap().raster;
    assert_eq!(back.to_bytes(), vec![0, 1, 0, 3]);
    assert_eq!(&back.palette()[..2], &[[0, 0, 0, 0], [1, 2, 3, 255]]);
}

#[test]
fn other_rasters_are_quantized() {
    // up to 256 colours: exact
    let mut r = Raster::new(16, 16, PixelFormat::RGB8).unwrap();
    for y in 0..16 {
        for x in 0..16 {
            r.set_pixel(x, y, [x as f32 / 15.0, y as f32 / 15.0, 0.5, 1.0]);
        }
    }
    let file = gif::encode(&r, &ImageMeta::default(), &Default::default()).unwrap();
    let back = gif::decode(&file, &Default::default()).unwrap().raster;
    let want = r.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
    assert_eq!(back.convert(PixelFormat::RGBA8, &Default::default()).unwrap(), want);
    // more: close, on average, with or without dithering
    let g = gradient(120, 90);
    for dither in [brightkiln::imaging::Dither::None, gif::EncodeOptions::default().quantize.dither] {
        let mut o = gif::EncodeOptions::default();
        o.quantize.dither = dither;
        o.quantize.colors = 32;
        let back = gif::decode(&gif::encode(&g, &ImageMeta::default(), &o).unwrap(), &Default::default()).unwrap();
        assert!(back.raster.palette().len() <= 32);
        let a = back.raster.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes();
        let b = g.to_bytes();
        let err: u64 = a.iter().zip(&b).map(|(&p, &q)| (p as i64 - q as i64).unsigned_abs()).sum();
        assert!(err / (a.len() as u64) < 8, "{dither:?}: mean error {}", err / a.len() as u64);
    }
    // 16-bit and float rasters, and alpha cut at 128
    let mut f = Raster::new(3, 1, PixelFormat::RGBA16).unwrap();
    f.set_pixel(0, 0, [1.0, 0.0, 0.0, 0.49]);
    f.set_pixel(1, 0, [0.0, 1.0, 0.0, 0.51]);
    let back = gif::decode(&gif::encode(&f, &ImageMeta::default(), &Default::default()).unwrap(), &Default::default());
    let px = back.unwrap().raster.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes();
    assert_eq!(px[3], 0);
    assert_eq!(&px[4..8], &[0, 255, 0, 255]);
    assert_eq!(px[11], 0);
    let lin = gradient(9, 9).convert(PixelFormat::RGBA_F32, &Default::default()).unwrap();
    assert!(gif::encode(&lin, &ImageMeta::default(), &Default::default()).is_ok());
}

fn solid(w: u32, h: u32, c: [f32; 4]) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    r.fill(c);
    r
}

fn canvases(a: &AnimatedRaster) -> Vec<Vec<u8>> {
    a.canvases(&ComposeOptions::default()).unwrap().map(|c| c.unwrap().to_bytes()).collect()
}

#[test]
fn animations_round_trip_with_their_timing() {
    let mut a = AnimatedRaster::new(20, 10);
    a.plays = 3;
    a.background = Some([0, 0, 255, 255]);
    a.frames.push(AnimFrame::new(solid(20, 10, [1.0, 0.0, 0.0, 1.0]), Delay::from_ms(100)));
    a.frames.push(AnimFrame {
        x: 3,
        y: 2,
        dispose: Dispose::Previous,
        blend: Blend::Over,
        ..AnimFrame::new(solid(4, 4, [0.0, 1.0, 0.0, 1.0]), Delay { num: 1, den: 30 })
    });
    a.frames.push(AnimFrame {
        x: 10,
        y: 5,
        dispose: Dispose::Background,
        ..AnimFrame::new(solid(10, 5, [1.0, 1.0, 1.0, 1.0]), Delay::from_ms(700_000))
    });
    let file = gif::encode_animated(&a, &Default::default()).unwrap();
    let b = d(&file).animation;
    assert_eq!((b.plays, b.background), (3, Some([0, 0, 255, 255])));
    let delays: Vec<Delay> = b.frames.iter().map(|f| f.delay).collect();
    assert_eq!(delays, vec![Delay::from_centis(10), Delay::from_centis(3), Delay::from_centis(65535)]);
    let disp: Vec<Dispose> = b.frames.iter().map(|f| f.dispose).collect();
    assert_eq!(disp, vec![Dispose::None, Dispose::Previous, Dispose::Background]);
    assert_eq!(canvases(&b), canvases(&a));
    // plays: once (no loop extension), forever, and cut at 65 536
    for (p, want) in [(1, 1), (0, 0), (70_000, 65_536)] {
        a.plays = p;
        let b = d(&gif::encode_animated(&a, &Default::default()).unwrap()).animation;
        assert_eq!(b.plays, want);
    }
    // through the one way in and out
    let o = EncodeOptions::for_format(Format::Gif).unwrap();
    let file2 = imaging::encode_animated(&a, &o).unwrap();
    let back = imaging::decode_animated(&file2, &OpenOptions::default()).unwrap();
    assert_eq!((back.format, back.animation.frames.len()), (Format::Gif, 3));
    let first = imaging::decode(&file2, &OpenOptions::default()).unwrap();
    assert_eq!(first.format, Format::Gif);
}

#[test]
fn source_frames_that_clear_are_written_as_canvases() {
    // a red canvas, then a frame that replaces a square with clear pixels: GIF frames only draw over
    let mut a = AnimatedRaster::new(6, 6);
    a.frames.push(AnimFrame::new(solid(6, 6, [1.0, 0.0, 0.0, 1.0]), Delay::from_ms(50)));
    a.frames.push(AnimFrame { x: 1, y: 1, ..AnimFrame::new(solid(3, 3, [0.0; 4]), Delay::from_ms(50)) });
    a.frames.push(AnimFrame {
        x: 2,
        y: 2,
        blend: Blend::Over,
        ..AnimFrame::new(solid(2, 2, [0.0, 0.0, 1.0, 1.0]), Delay::from_ms(50))
    });
    let b = d(&gif::encode_animated(&a, &Default::default()).unwrap()).animation;
    assert_eq!(canvases(&b), canvases(&a));
    assert!(b.frames.iter().all(|f| f.raster.width() == 6 && f.dispose == Dispose::Background));
    // replacing with opaque pixels, or clear pixels over clear ones, needs no canvases
    a.frames[1].raster = solid(3, 3, [0.0, 1.0, 0.0, 1.0]);
    let b = d(&gif::encode_animated(&a, &Default::default()).unwrap()).animation;
    assert_eq!(canvases(&b), canvases(&a));
    assert_eq!(b.frames[1].raster.width(), 3);
}

#[test]
fn tables_follow_the_options() {
    // two frames with colours of their own: Auto gives each a small local table (exact), Global one table
    let mut a = AnimatedRaster::new(40, 40);
    let mut tiles = Raster::new(40, 40, PixelFormat::RGB8).unwrap();
    for y in 0..40 {
        for x in 0..40 {
            tiles.set_pixel(x, y, [(x / 4) as f32 / 10.0, (y / 4) as f32 / 10.0, 0.5, 1.0]);
        }
    }
    a.frames.push(AnimFrame::new(tiles, Delay::from_ms(10)));
    a.frames.push(AnimFrame::new(solid(40, 40, [0.1, 0.2, 0.3, 1.0]), Delay::from_ms(10)));
    let auto = gif::encode_animated(&a, &Default::default()).unwrap();
    let b = d(&auto).animation;
    assert_eq!(canvases(&b), canvases(&a));
    assert_eq!(b.frames[1].raster.palette().len(), 2); // its own table of one colour
    let glob = gif::encode_animated(&a, &gif::EncodeOptions { tables: gif::Tables::Global, ..Default::default() });
    let g = d(&glob.unwrap()).animation;
    assert_eq!(g.frames[1].raster.palette(), g.frames[0].raster.palette());
    let local = gif::encode_animated(&a, &gif::EncodeOptions { tables: gif::Tables::Local, ..Default::default() });
    assert_eq!(gif::header(&local.unwrap()).unwrap().global_colors, 0);
}

#[test]
fn limits_bound_frames_and_their_memory() {
    let mut a = AnimatedRaster::new(10, 10);
    for k in 0..5 {
        a.frames.push(AnimFrame::new(solid(10, 10, [k as f32 / 5.0, 0.0, 0.0, 1.0]), Delay::from_ms(10)));
    }
    let file = gif::encode_animated(&a, &Default::default()).unwrap();
    let lim = |l: Limits| gif::DecodeOptions { limits: l, ..Default::default() };
    let e = gif::decode_animated(&file, &lim(Limits { max_frames: 4, ..Limits::default() })).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Limit, "animation has more frames than the limits allow"));
    assert!(gif::decode_animated(&file, &lim(Limits { max_frames: 5, ..Limits::default() })).is_ok());
    let e = gif::decode_animated(&file, &lim(Limits { max_animation_bytes: 499, ..Limits::default() })).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    assert!(gif::decode_animated(&file, &lim(Limits { max_animation_bytes: 500, ..Limits::default() })).is_ok());
    // expanded frames count four bytes a pixel
    let o =
        gif::DecodeOptions { expand_palette: true, ..lim(Limits { max_animation_bytes: 1999, ..Limits::default() }) };
    assert!(gif::decode_animated(&file, &o).is_err());
    // the first image alone is not an animation
    assert!(gif::decode(&file, &lim(Limits { max_frames: 1, ..Limits::default() })).is_ok());
    // a huge screen is refused before anything is allocated
    let mut f = screen(65535, 65535, Some(&RGBW), 0, 0);
    f.extend(image(&img(0, 0, 65535, 65535), &[0x04]));
    assert_eq!(gif::decode(&f, &Default::default()).unwrap_err().kind, ErrorKind::Limit);
    // writing refuses what GIF cannot hold
    let big = AnimatedRaster::still_image(Raster::new(70_000, 1, PixelFormat::GREY8).unwrap(), ImageMeta::default());
    assert_eq!(gif::encode_animated(&big, &Default::default()).unwrap_err().kind, ErrorKind::Invalid);
}

#[test]
fn the_one_way_in_and_out() {
    assert!(Format::Gif.can_decode() && Format::Gif.can_encode() && Format::Gif.can_animate());
    assert!(Format::Png.can_animate() && Format::WebP.can_animate());
    for f in [Format::Bmp, Format::Qoi, Format::Tiff, Format::Pnm, Format::Jpeg] {
        assert!(!f.can_animate());
    }
    assert_eq!(EncodeOptions::for_path("x.GIF").unwrap(), EncodeOptions::Gif(gif::EncodeOptions::default()));
    assert_eq!(EncodeOptions::for_path("x.jpg").unwrap_err().message, "JPEG writing is not supported yet");
    let r = gradient(5, 4);
    let file = imaging::encode(&r, &ImageMeta::default(), &EncodeOptions::Gif(Default::default())).unwrap();
    assert_eq!(Format::detect(&file), Some(Format::Gif));
    let o = imaging::decode(&file, &OpenOptions::default()).unwrap();
    assert_eq!((o.raster.width(), o.raster.height()), (5, 4));
    assert!(imaging::decode(&file, &OpenOptions { page: 1, ..OpenOptions::default() }).is_err());
    // animations in formats that cannot hold them
    let mut a = AnimatedRaster::new(4, 4);
    a.frames.push(AnimFrame::new(solid(4, 4, [1.0; 4]), Delay::from_ms(10)));
    a.frames.push(AnimFrame { x: 1, ..AnimFrame::new(solid(2, 2, [0.0, 0.0, 0.0, 1.0]), Delay::from_ms(10)) });
    let png = EncodeOptions::for_format(Format::Png).unwrap();
    let apng = imaging::encode_animated(&a, &png).unwrap();
    assert_eq!(imaging::decode_animated(&apng, &OpenOptions::default()).unwrap().animation.frames.len(), 2);
    assert_eq!(
        imaging::encode_animated(&a, &EncodeOptions::Bmp(Default::default())).unwrap_err().kind,
        ErrorKind::Invalid
    );
    // one frame is written as its canvas
    a.frames.truncate(1);
    a.frames[0] = AnimFrame { x: 1, y: 1, ..AnimFrame::new(solid(2, 2, [0.0, 1.0, 0.0, 1.0]), Delay::from_ms(10)) };
    let q = imaging::encode_animated(&a, &EncodeOptions::Qoi).unwrap();
    let back = imaging::decode_animated(&q, &OpenOptions::default()).unwrap().animation;
    assert_eq!(back.frames[0].raster.to_bytes(), a.compose_frame(0, &Default::default()).unwrap().to_bytes());
    // files on disk
    let dir = std::env::temp_dir().join(format!("bk_gif_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("anim.gif");
    let mut b = AnimatedRaster::new(3, 3);
    b.frames.push(AnimFrame::new(solid(3, 3, [1.0, 0.0, 0.0, 1.0]), Delay::from_ms(20)));
    b.frames.push(AnimFrame::new(solid(3, 3, [0.0, 0.0, 1.0, 1.0]), Delay::from_ms(20)));
    imaging::save_animated(&path, &b, &EncodeOptions::for_path(&path).unwrap()).unwrap();
    let back = imaging::open_animated(&path, &OpenOptions::default()).unwrap();
    assert_eq!(canvases(&back.animation), canvases(&b));
    std::fs::remove_dir_all(&dir).unwrap();
}

#![no_main]
use brightkiln::imaging::webp::{self, DecodeOptions, EncodeOptions};
use brightkiln::imaging::{ColorSpace, ConvertOptions, Depth, ImageMeta, Limits, Mode, PixelFormat, Raster};
use libfuzzer_sys::fuzz_target;

/// RGBA bytes; an indexed raster's palette colours as stored (they are written as they are, as sRGB).
fn rgba(r: &Raster) -> Vec<u8> {
    if r.format().mode == Mode::Indexed {
        let pal = r.palette();
        return r.to_bytes().iter().flat_map(|&i| pal.get(i as usize).copied().unwrap_or([0, 0, 0, 255])).collect();
    }
    r.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap().to_bytes()
}

/// Writes, reads back and compares: the same pixels (RGB under alpha 0 aside without `exact`); an indexed raster
/// with an exact palette comes back the same.
fn check(r: &Raster, o: &EncodeOptions) {
    let file = webp::encode(r, &ImageMeta::default(), o).unwrap();
    let back = webp::decode(&file, &DecodeOptions { strict: true, ..DecodeOptions::default() }).unwrap();
    assert!(back.warnings.is_empty());
    // what the encoder works from: 8-bit sRGB
    let indexed = r.format().mode == Mode::Indexed && r.to_bytes().iter().all(|&i| (i as usize) < r.palette().len());
    let want = if indexed {
        rgba(r)
    } else {
        let m = r.format().mode;
        let to = PixelFormat::new(if m.has_alpha() || m == Mode::Indexed { Mode::Rgba } else { Mode::Rgb }, Depth::U8);
        rgba(&r.convert(to, &ConvertOptions::default()).unwrap())
    };
    let got = rgba(&back.raster);
    assert_eq!(want.len(), got.len());
    for (a, b) in want.chunks(4).zip(got.chunks(4)) {
        if o.exact || a[3] != 0 {
            assert_eq!(a, b);
        } else {
            assert_eq!(b[3], 0);
        }
    }
    if indexed && o.exact && back.raster.format().mode == Mode::Indexed {
        assert_eq!(back.raster.to_bytes(), r.to_bytes());
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 8 {
        return;
    }
    let (head, rest) = data.split_at(8);
    let o = EncodeOptions {
        effort: head[4] % 10,
        exact: head[5] & 1 == 1,
        reduce: head[5] & 2 == 0,
        threads: 1 + (head[5] >> 2) as usize % 3,
        ..EncodeOptions::default()
    };
    if head[0] & 1 == 1 {
        // a WebP file: whatever decodes writes back
        let limits = Limits { max_pixels: 1 << 18, ..Limits::default() };
        let Ok(d) = webp::decode(rest, &DecodeOptions { limits, ..DecodeOptions::default() }) else { return };
        check(&d.raster, &o);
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
    let (w, h) = (1 + head[3] as u32 % 90, 1 + (head[0] >> 1) as u32 % 60);
    let f = PixelFormat { mode, depth, space };
    let n = (w * h) as usize * f.bytes_per_pixel();
    let src = if rest.is_empty() { &[0u8][..] } else { rest };
    let colours = 1 + src[0] as usize;
    // the source bytes repeated (runs and matches), or reduced to few values
    let few = head[6] % 4;
    let mut px: Vec<u8> = (0..n).map(|i| src[(i / (1 + head[7] as usize % 5)) % src.len()]).collect();
    if mode == Mode::Indexed {
        px.iter_mut().for_each(|v| *v = (*v as usize % colours) as u8);
    } else if few > 0 && depth == Depth::U8 {
        px.iter_mut().for_each(|v| *v &= [0xFF, 0xC0, 0x80, 0x00][few as usize] | 0x01);
    }
    if depth == Depth::F32 {
        for c in px.as_chunks_mut::<4>().0 {
            *c = (c[0] as f32 / 255.0).to_le_bytes();
        }
    }
    let Ok(mut r) = Raster::from_bytes(w, h, f, &px) else { return };
    if mode == Mode::Indexed {
        let pal = (0..colours)
            .map(|i| [src[i % src.len()], i as u8, (i * 5) as u8, if i % 3 == 1 { (i * 7) as u8 } else { 255 }])
            .collect();
        r.set_palette(pal).unwrap();
    }
    check(&r, &o);
});

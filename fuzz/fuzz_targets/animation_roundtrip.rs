#![no_main]
use brightkiln::imaging::{
    gif, png, webp, AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, Depth, Dispose, FrameLayout, Mode,
    OverMath, PixelFormat, Raster,
};
use libfuzzer_sys::fuzz_target;

/// Bytes taken one at a time (zeros once they run out).
struct Bytes<'a>(&'a [u8], usize);
impl Bytes<'_> {
    fn byte(&mut self) -> u8 {
        let v = self.0.get(self.1).copied().unwrap_or(0);
        self.1 += 1;
        v
    }
}

/// The composed canvases, with clear pixels all zero (GIF and WebP keep no colour under alpha 0).
fn canvases(a: &AnimatedRaster, over: OverMath) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for c in a.canvases(&ComposeOptions { over, ..Default::default() }).unwrap() {
        let mut b = c.unwrap().to_bytes();
        for p in b.chunks_mut(4) {
            if p[3] == 0 {
                p.fill(0);
            }
        }
        out.push(b);
    }
    out
}

// An animation from the bytes (or its whole canvases), written as GIF, APNG or WebP and read back. GIF: the
// same transparency everywhere, and the same colours when they are few (frames of at most 64 colours on a grid of
// four levels a channel). APNG and WebP (lossless, with partly clear pixels too): the same canvases, with both
// frame layouts, the optimized file never larger.
fuzz_target!(|data: &[u8]| {
    let mut b = Bytes(data, 0);
    let flags = b.byte();
    let format = b.byte() % 3;
    let few = flags & 1 == 0;
    let (cw, ch) = (1 + b.byte() as u32 % 32, 1 + b.byte() as u32 % 32);
    let mut a = AnimatedRaster::new(cw, ch);
    a.plays = b.byte() as u32 % 4;
    let n = 1 + b.byte() as usize % 6;
    for _ in 0..n {
        let (w, h) = (1 + b.byte() as u32 % cw, 1 + b.byte() as u32 % ch);
        let (x, y) = (b.byte() as u32 % (cw - w + 1), b.byte() as u32 % (ch - h + 1));
        let kind = b.byte();
        let colour = |b: &mut Bytes| -> [u8; 4] {
            let v = b.byte();
            let a = match (format, v & 0xC0) {
                (0, 0) => 0,
                (0, _) => 255,
                (_, 0x40) => v.wrapping_mul(91),
                (_, 0) => 0,
                _ => 255,
            };
            if few {
                [(v & 3) * 85, ((v >> 2) & 3) * 85, ((v >> 4) & 3) * 85, a]
            } else {
                [v.wrapping_mul(37), b.byte(), b.byte(), a]
            }
        };
        let raster = if kind & 1 == 0 {
            let px: Vec<u8> = (0..w * h).flat_map(|_| colour(&mut b)).collect();
            Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
        } else {
            let np = 1 + b.byte() as usize % 16;
            let pal: Vec<[u8; 4]> = (0..np).map(|_| colour(&mut b)).collect();
            let idx: Vec<u8> = (0..w * h).map(|_| b.byte() % np as u8).collect();
            let mut r = Raster::from_bytes(w, h, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
            r.set_palette(pal).unwrap();
            r
        };
        let dispose = [Dispose::None, Dispose::Background, Dispose::Previous][(kind as usize >> 1) % 3];
        let blend = if kind & 8 == 0 { Blend::Over } else { Blend::Source };
        let delay = Delay { num: b.byte() as u32, den: 1 + b.byte() as u32 % 200 };
        a.frames.push(AnimFrame { raster, x, y, delay, dispose, blend });
    }
    if b.byte() & 1 == 1 {
        // the same animation given as whole canvases
        let pics: Vec<(Raster, Delay)> = a
            .canvases(&ComposeOptions::default())
            .unwrap()
            .zip(&a.frames)
            .map(|(c, f)| (c.unwrap(), f.delay))
            .collect();
        let plays = a.plays;
        a = AnimatedRaster::from_canvases(pics, false).unwrap();
        a.plays = plays;
    }
    if format == 1 {
        // both frame layouts: the same canvases, frame count and delays; the optimized file never larger
        let mut sizes = Vec::new();
        for frame_layout in [FrameLayout::AsGiven, FrameLayout::Optimized] {
            let o = png::EncodeOptions {
                reduce: flags & 2 == 0,
                interlace: flags & 4 == 4,
                compression: if flags & 8 == 8 { png::Compression::Fast } else { png::Compression::Default },
                idat_size: 1 + (flags as u32 >> 4) * 13,
                frame_layout,
                ..png::EncodeOptions::default()
            };
            let file = png::encode_animated(&a, &o).unwrap();
            let back = png::decode_animated(&file, &png::DecodeOptions { strict: true, ..Default::default() }).unwrap();
            assert!(back.warnings.is_empty());
            let got = &back.animation;
            assert_eq!((got.width, got.height, got.frames.len(), got.plays), (cw, ch, n, a.plays));
            assert_eq!(canvases(&a, OverMath::Exact), canvases(got, OverMath::Exact));
            for (f, g) in got.frames.iter().zip(&a.frames) {
                assert_eq!(f.delay.ms_rounded(), g.delay.ms_rounded());
            }
            sizes.push(file.len());
        }
        assert!(sizes[1] <= sizes[0], "{sizes:?}");
        return;
    }
    if format == 2 {
        // both frame layouts: the same canvases, frame count and delays; the optimized file never larger
        let mut sizes = Vec::new();
        for frame_layout in [FrameLayout::AsGiven, FrameLayout::Optimized] {
            let o = webp::EncodeOptions {
                effort: flags % 10,
                exact: flags & 16 == 16,
                frame_layout,
                ..webp::EncodeOptions::default()
            };
            let file = webp::encode_animated(&a, &o).unwrap();
            let back =
                webp::decode_animated(&file, &webp::DecodeOptions { strict: true, ..Default::default() }).unwrap();
            assert!(back.warnings.is_empty());
            let got = &back.animation;
            assert_eq!((got.width, got.height, got.frames.len(), got.plays), (cw, ch, n, a.plays));
            // the writer composes as libwebp does (4j1)
            assert_eq!(canvases(&a, OverMath::Libwebp), canvases(got, OverMath::Libwebp));
            for (f, g) in got.frames.iter().zip(&a.frames) {
                assert_eq!(f.delay.ms_rounded(), g.delay.ms_rounded().min(0xFF_FFFF));
            }
            sizes.push(file.len());
        }
        assert!(sizes[1] <= sizes[0], "{sizes:?}");
        return;
    }
    let opts = gif::EncodeOptions {
        tables: [gif::Tables::Auto, gif::Tables::Global, gif::Tables::Local][(flags as usize >> 1) % 3],
        interlace: flags & 8 == 8,
        ..gif::EncodeOptions::default()
    };
    let file = gif::encode_animated(&a, &opts).unwrap();
    let back = gif::decode_animated(&file, &gif::DecodeOptions { strict: true, ..Default::default() }).unwrap();
    assert!(back.warnings.is_empty());
    let got = &back.animation;
    assert_eq!((got.width, got.height, got.frames.len()), (cw, ch, n));
    let (want, have) = (canvases(&a, OverMath::Exact), canvases(got, OverMath::Exact));
    if few {
        // at most 64 colours and clear: every table holds them exactly
        assert_eq!(want, have);
    }
    for (p, q) in want.iter().zip(&have) {
        for (c, d) in p.chunks(4).zip(q.chunks(4)) {
            assert_eq!(c[3], d[3]);
        }
    }
});

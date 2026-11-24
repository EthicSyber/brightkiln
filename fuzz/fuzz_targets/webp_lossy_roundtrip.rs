#![no_main]
//! The lossy WebP encoder: random rasters (every mode and depth, odd sizes) and options; encoding never panics,
//! and whatever encodes decodes with our decoder (strict) at the same size, with the alpha plane exact at alpha
//! quality 100 and the same bytes on one thread and on two; with a size or PSNR target sometimes; and as a
//! two-frame animation (every frame coding) that decodes to two frames.
use brightkiln::imaging::webp::{
    self, AlphaFilter, AlphaOptions, DecodeOptions, EncodeOptions, FrameCoding, FrameKind, LossyOptions, Target,
};
use brightkiln::imaging::{
    AnimFrame, AnimatedRaster, Blend, ColorSpace, ConvertOptions, Delay, Depth, FrameLayout, ImageMeta, Mode,
    PixelFormat, Raster,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let (head, rest) = data.split_at(12);
    let l = LossyOptions {
        quality: head[0] as f32 * 100.0 / 255.0,
        effort: head[1] % 7,
        filter_strength: head[2] % 101,
        strong_filter: head[3] & 1 == 0,
        sharpness: (head[3] >> 1) % 8,
        auto_filter: head[3] & 0x10 != 0,
        segments: 1 + (head[4] & 3),
        sns: (head[4] >> 2) % 101,
        partitions: head[5] & 3,
        alpha: AlphaOptions {
            quality: if head[5] & 4 == 0 { 100 } else { head[6] % 101 },
            filter: [AlphaFilter::None, AlphaFilter::Fast, AlphaFilter::Best][(head[5] >> 3) as usize % 3],
            effort: (head[5] >> 5) & 1,
        },
        target: match head[6] >> 6 {
            1 => Target::Size(1 + head[2] as u64 * 8),
            2 => Target::Psnr(20.0 + (head[2] % 40) as f32),
            _ => Target::None,
        },
        passes: 1 + head[1] % 4,
    };
    let o =
        EncodeOptions { exact: head[5] & 0x40 != 0, threads: 1, lossy: Some(l.clone()), ..EncodeOptions::default() };
    let modes = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Cmyk, Mode::Indexed];
    let mode = modes[head[7] as usize % 6];
    let depth = if mode == Mode::Indexed {
        Depth::U8
    } else {
        [Depth::U8, Depth::U8, Depth::U16, Depth::F32][head[8] as usize % 4]
    };
    let space = if head[8] & 0x80 == 0x80 { ColorSpace::Linear } else { ColorSpace::Srgb };
    let (w, h) = (1 + head[9] as u32 % 70, 1 + head[10] as u32 % 50);
    let f = PixelFormat { mode, depth, space };
    let n = (w * h) as usize * f.bytes_per_pixel();
    let src = if rest.is_empty() { &[0u8][..] } else { rest };
    let mut px: Vec<u8> = (0..n).map(|i| src[(i / (1 + head[11] as usize % 7)) % src.len()]).collect();
    let colours = 1 + src[0] as usize;
    if mode == Mode::Indexed {
        px.iter_mut().for_each(|v| *v = (*v as usize % colours) as u8);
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
    let file = webp::encode(&r, &ImageMeta::default(), &o).unwrap();
    let back = webp::decode(&file, &DecodeOptions { strict: true, ..DecodeOptions::default() }).unwrap();
    assert!(back.warnings.is_empty());
    assert_eq!((back.raster.width(), back.raster.height()), (w, h));
    let want = r.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap().to_bytes();
    let has_alpha = want.chunks(4).any(|p| p[3] != 255);
    assert_eq!(back.raster.format().mode, if has_alpha { Mode::Rgba } else { Mode::Rgb });
    if has_alpha && l.alpha.quality == 100 {
        let got = back.raster.to_bytes();
        assert!(want.chunks(4).zip(got.chunks(4)).all(|(a, b)| a[3] == b[3]));
    }
    let two = webp::encode(&r, &ImageMeta::default(), &EncodeOptions { threads: 2, ..o.clone() }).unwrap();
    assert_eq!(two, file);
    if head[11] & 0x80 != 0 {
        // two frames: the raster, then itself again at an offset drawn over it
        let mut anim = AnimatedRaster::new(w + 3, h + 1);
        anim.frames.push(AnimFrame::new(r.clone(), Delay::from_ms(50)));
        anim.frames.push(AnimFrame { x: 3, y: 1, blend: Blend::Over, ..AnimFrame::new(r, Delay::from_ms(50)) });
        let frames = match head[11] & 3 {
            0 => FrameCoding::AsStill,
            1 => FrameCoding::Smaller,
            2 => FrameCoding::Each(vec![FrameKind::Lossy, FrameKind::Lossless]),
            _ => FrameCoding::Each(vec![FrameKind::Lossless, FrameKind::Lossy]),
        };
        // both frame layouts: the optimized file never larger
        let mut sizes = Vec::new();
        for frame_layout in [FrameLayout::AsGiven, FrameLayout::Optimized] {
            let file =
                webp::encode_animated(&anim, &EncodeOptions { frames: frames.clone(), frame_layout, ..o.clone() })
                    .unwrap();
            let back =
                webp::decode_animated(&file, &DecodeOptions { strict: true, ..DecodeOptions::default() }).unwrap();
            assert_eq!(back.animation.frames.len(), 2);
            assert_eq!((back.animation.width, back.animation.height), (w + 3, h + 1));
            sizes.push(file.len());
        }
        assert!(sizes[1] <= sizes[0], "{sizes:?}");
    }
});

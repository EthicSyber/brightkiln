#![no_main]
//! Option sets on their own in the text form (the C and Python APIs' option text): reading never panics, and
//! whatever reads writes back and reads back to the same text. The first byte picks the kind (0 decoding, 1
//! encoding, 2 conversion, 3 canvases, 4 one pipeline step, whose pictures are `p` and data `b` from sources, 5 the C
//! option kinds of the operations (`BK_IMG_OPTIONS_BLEND` to `_QUANTIZE`, by the second byte) through
//! `bk_img_options_normalize`, whose normal form must read back to itself, 6 run options, 7 apply options); the rest
//! is the text. Options that read are also used on a tiny image (a step is applied to it), which must never panic
//! either.
use brightkiln::imaging::batch::{LoadOptions, Pipeline, Sources, Step};
use brightkiln::imaging::{
    self, AnimFrame, AnimatedRaster, ComposeOptions, ConvertOptions, Delay, EncodeOptions, ImageMeta, OpenOptions,
    PixelFormat, Raster,
};
use libfuzzer_sys::fuzz_target;
use std::path::Path;
use std::sync::{Arc, OnceLock};

fn picture() -> &'static Raster {
    static P: OnceLock<Raster> = OnceLock::new();
    P.get_or_init(|| {
        let mut r = Raster::new(5, 3, PixelFormat::RGBA8).unwrap();
        r.fill([0.25, 0.5, 0.75, 0.5]);
        r.set_pixel(1, 1, [1.0, 0.0, 0.0, 1.0]);
        r
    })
}

fn file() -> &'static [u8] {
    static F: OnceLock<Vec<u8>> = OnceLock::new();
    F.get_or_init(|| imaging::encode(picture(), &ImageMeta::default(), &EncodeOptions::Qoi).unwrap())
}

fuzz_target!(|input: &[u8]| {
    let Some((&first, data)) = input.split_first() else { return };
    let Ok(text) = std::str::from_utf8(data) else { return };
    match first % 8 {
        0 => {
            let Ok(o) = OpenOptions::from_text(text) else { return };
            let t = o.to_text().expect("read options write");
            let back = OpenOptions::from_text(&t).expect("written options read");
            assert_eq!(back.to_text().unwrap(), t);
            let _ = imaging::decode(file(), &OpenOptions { threads: 1, ..o });
        }
        1 => {
            let Ok(o) = EncodeOptions::from_text(text) else { return };
            let t = o.to_text().expect("read options write");
            let back = EncodeOptions::from_text(&t).expect("written options read");
            assert_eq!(back.to_text().unwrap(), t);
            if let Ok(b) = imaging::encode(picture(), &ImageMeta::default(), &o) {
                let _ = imaging::decode(&b, &OpenOptions::default());
            }
        }
        3 => {
            let Ok(o) = ComposeOptions::from_text(text) else { return };
            let t = o.to_text().expect("read options write");
            let back = ComposeOptions::from_text(&t).expect("written options read");
            assert_eq!(back, o);
            let mut a = AnimatedRaster::new(5, 3);
            a.background = Some([1, 2, 3, 4]);
            a.frames.push(AnimFrame::new(picture().clone(), Delay::from_ms(10)));
            let mut small = Raster::new(3, 2, PixelFormat::RGBA8).unwrap();
            small.fill([0.0, 1.0, 0.0, 0.5]);
            a.frames.push(AnimFrame {
                x: 1,
                y: 1,
                blend: imaging::Blend::Over,
                dispose: imaging::Dispose::Previous,
                ..AnimFrame::new(small, Delay::from_ms(10))
            });
            if let Ok(cs) = a.canvases(&o) {
                cs.for_each(drop);
            }
        }
        4 => {
            let mut src = Sources::default();
            src.image("p", picture());
            src.bytes("b", &[1, 2, 3, 4]);
            let none = |_: &Path| -> std::io::Result<Vec<u8>> { Err(std::io::ErrorKind::NotFound.into()) };
            let lo = LoadOptions { files: Some(Arc::new(none)), ..LoadOptions::default() };
            let Ok(st) = Step::from_text(text, &lo, &mut src) else { return };
            let t = st.to_text(Path::new(""), &src).expect("a step that reads writes");
            let back = Step::from_text(&t, &lo, &mut src.clone()).expect("a written step reads");
            assert_eq!(back, st);
            assert_eq!(back.to_text(Path::new(""), &src).unwrap(), t);
            // applied to the tiny picture (steps that would make a huge image are refused by the limits or skipped)
            let big = |w: u32, h: u32| w as u64 * h as u64 > 1 << 16;
            let skip = match &st {
                Step::Pad { left, top, right, bottom, .. } => {
                    big(left.saturating_add(*right).saturating_add(5), top.saturating_add(*bottom).saturating_add(3))
                }
                Step::PadTo { width, height, .. } => big(*width, *height),
                Step::CropSubpixel { width, height, .. } => big(*width, *height),
                Step::ResizeBy { sx, sy, options } => {
                    options.src.is_some() || sx * sy > 1000.0 || *sx > 1e4 || *sy > 1e4
                }
                Step::Resize { .. } | Step::Transform { .. } | Step::Rotate { .. } => true,
                Step::Median(m) => m.radius > 16,
                Step::Morphology(m) => m.radius > 16,
                // blur windows far wider than the picture only cost time (a sigma of 1000 takes minutes)
                Step::GaussianBlur(g) => g.sigma_x > 32.0 || g.sigma_y > 32.0,
                Step::UnsharpMask(u) => u.sigma > 32.0,
                Step::BoxBlur(b) => b.radius_x > 64 || b.radius_y > 64,
                _ => false,
            };
            if !skip {
                let o = brightkiln::imaging::batch::ApplyOptions { threads: 1, ..Default::default() };
                let _ = Pipeline::new().then(st).apply(picture(), &ImageMeta::default(), &o);
            }
        }
        5 => {
            let Some((&k, rest)) = data.split_first() else { return };
            let Ok(text) = std::str::from_utf8(rest) else { return };
            let kind = brightkiln::BK_IMG_OPTIONS_BLEND + k as u32 % 6;
            let norm = |t: &str| -> Option<String> {
                let mut n = 0usize;
                let p = t.as_ptr() as *const std::os::raw::c_char;
                // SAFETY: the text is valid for its length; a null buffer with capacity 0 asks for the length.
                if unsafe { brightkiln::bk_img_options_normalize(kind, p, t.len(), std::ptr::null_mut(), 0, &mut n) }
                    < 0
                {
                    return None;
                }
                let mut buf = vec![0u8; n];
                let mut m = 0usize;
                // SAFETY: as above, `buf` holds `n` bytes.
                let code =
                    unsafe { brightkiln::bk_img_options_normalize(kind, p, t.len(), buf.as_mut_ptr(), n, &mut m) };
                assert!(code >= 0 && m == n);
                Some(String::from_utf8(buf).expect("normal forms are UTF-8"))
            };
            let Some(once) = norm(text) else { return };
            assert_eq!(norm(&once).as_deref(), Some(once.as_str()), "{text}");
        }
        6 => {
            let Ok(o) = brightkiln::imaging::batch::RunOptions::from_text(text) else { return };
            let t = o.to_text().expect("read options write");
            let back = brightkiln::imaging::batch::RunOptions::from_text(&t).expect("written options read");
            assert_eq!(back.to_text().unwrap(), t);
        }
        7 => {
            let Ok(o) = brightkiln::imaging::batch::ApplyOptions::from_text(text) else { return };
            let t = o.to_text().expect("read options write");
            let back = brightkiln::imaging::batch::ApplyOptions::from_text(&t).expect("written options read");
            assert_eq!(back.to_text().unwrap(), t);
        }
        _ => {
            let Ok(o) = ConvertOptions::from_text(text) else { return };
            let t = o.to_text().expect("read options write");
            let back = ConvertOptions::from_text(&t).expect("written options read");
            assert_eq!(back, o);
            assert_eq!(back.to_text().unwrap(), t);
            for f in
                [PixelFormat::GREY8, PixelFormat::RGB8, PixelFormat::new(imaging::Mode::Indexed, imaging::Depth::U8)]
            {
                let _ = picture().convert(f, &ConvertOptions { threads: 1, ..o.clone() });
            }
        }
    }
});

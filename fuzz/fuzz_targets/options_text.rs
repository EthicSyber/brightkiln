#![no_main]
//! Option sets on their own in the text form (the C and Python APIs' option text): reading never panics, and
//! whatever reads writes back and reads back to the same text. The first byte picks the kind (0 decoding, 1
//! encoding, 2 conversion); the rest is the text. Options that read are also used on a tiny image, which must
//! never panic either.
use brightkiln::imaging::{self, ConvertOptions, EncodeOptions, ImageMeta, OpenOptions, PixelFormat, Raster};
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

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
    match first % 3 {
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

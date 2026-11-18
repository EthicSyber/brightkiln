#![no_main]
use brightkiln::imaging::{gif, ComposeOptions, Limits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits =
        Limits { max_pixels: 1 << 22, max_metadata: 1 << 22, max_animation_bytes: 1 << 24, ..Limits::default() };
    let flags = data.last().copied().unwrap_or(0);
    let opts = gif::DecodeOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        expand_palette: flags & 4 == 4,
        keep_metadata: flags & 8 == 0,
    };
    let header = gif::header(data);
    if let Ok(d) = gif::decode(data, &opts) {
        // the image fills the screen the header gives
        let h = header.expect("header fails where decode works");
        assert_eq!((d.raster.width(), d.raster.height()), (h.width, h.height));
    }
    if let Ok(d) = gif::decode_animated(data, &opts) {
        let a = &d.animation;
        a.validate().unwrap();
        // compose while the work stays small
        if a.width as u64 * a.height as u64 * a.frames.len() as u64 <= 1 << 22 {
            for c in a.canvases(&ComposeOptions::default()).unwrap() {
                c.unwrap();
            }
        }
    }
});

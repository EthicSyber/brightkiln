#![no_main]
use brightkiln::imaging::{self, ComposeBackground, ComposeOptions, Limits, OpenOptions, OverMath, PixelFormat};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits =
        Limits { max_pixels: 1 << 22, max_metadata: 1 << 22, max_animation_bytes: 1 << 24, ..Limits::default() };
    let flags = data.last().copied().unwrap_or(0);
    let opts = OpenOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        expand_palette: flags & 4 == 4,
        apply_orientation: false,
        ..OpenOptions::default()
    };
    let Ok(d) = imaging::decode_animated(data, &opts) else { return };
    let a = &d.animation;
    a.validate().unwrap();
    if a.width as u64 * a.height as u64 * a.frames.len() as u64 > 1 << 22 {
        return;
    }
    let co = ComposeOptions {
        format: if flags & 8 == 8 { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 },
        background: if flags & 16 == 16 { ComposeBackground::FileColour } else { ComposeBackground::Transparent },
        over: if flags & 32 == 32 { OverMath::Libwebp } else { OverMath::Exact },
    };
    let mut n = 0;
    for c in a.canvases(&co).unwrap() {
        c.unwrap();
        n += 1;
    }
    assert_eq!(n, a.frames.len());
});

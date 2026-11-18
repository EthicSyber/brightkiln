#![no_main]
use brightkiln::imaging::{webp, ComposeOptions, Limits, OverMath};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = Limits { max_pixels: 1 << 22, max_metadata: 1 << 22, ..Limits::default() };
    let flags = data.last().copied().unwrap_or(0);
    let opts = webp::DecodeOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        expand_palette: flags & 4 == 4,
        fancy_upsampling: flags & 8 == 0,
        apply_orientation: false,
        threads: 1,
        ..webp::DecodeOptions::default()
    };
    let probed = webp::probe(data);
    if let Ok(d) = webp::decode(data, &opts) {
        // what was read agrees with the header, and with another thread count
        let h = probed.expect("probe fails where decode works");
        assert_eq!(d.header, h);
        assert_eq!((d.raster.width(), d.raster.height()), (h.width, h.height));
        let more = webp::decode(data, &webp::DecodeOptions { threads: 3, ..opts }).unwrap();
        assert_eq!(more.raster, d.raster);
    }
    // every frame: a valid animation (a still file: its image as one frame)
    let ao = webp::DecodeOptions { limits: Limits { max_animation_bytes: 1 << 24, ..limits }, ..opts };
    if let Ok(d) = webp::decode_animated(data, &ao) {
        let a = &d.animation;
        a.validate().unwrap();
        if !d.header.animated {
            assert_eq!(&a.frames[0].raster, &webp::decode(data, &opts).unwrap().raster);
        }
        if a.width as u64 * a.height as u64 * a.frames.len() as u64 <= 1 << 22 {
            for over in [OverMath::Exact, OverMath::Libwebp] {
                for c in a.canvases(&ComposeOptions { over, ..Default::default() }).unwrap() {
                    c.unwrap();
                }
            }
        }
    }
});

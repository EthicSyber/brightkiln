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
    let got = webp::decode(data, &opts);
    // another thread count (the lossy pipeline for large frames) gives the same pixels, warnings or error
    let more = webp::decode(data, &webp::DecodeOptions { threads: 3, ..opts });
    match (&got, &more) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a.raster, b.raster);
            assert_eq!(format!("{:?}", a.warnings), format!("{:?}", b.warnings));
        }
        (Err(a), Err(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}")),
        _ => panic!("one and three threads disagree"),
    }
    if let Ok(d) = got {
        // what was read agrees with the header
        let h = probed.expect("probe fails where decode works");
        assert_eq!(d.header, h);
        assert_eq!((d.raster.width(), d.raster.height()), (h.width, h.height));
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

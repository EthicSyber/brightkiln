#![no_main]
use brightkiln::imaging::{webp, Limits};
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
});

#![no_main]
use brightkiln::imaging::{qoi, Limits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = Limits { max_pixels: 1 << 22, ..Limits::default() };
    let flags = data.last().copied().unwrap_or(0);
    let opts = qoi::DecodeOptions { limits, allow_partial: flags & 1 == 1, strict: flags & 2 == 2 };
    if let Ok(d) = qoi::decode(data, &opts) {
        // QOI is lossless: writing and reading back gives the same pixels
        let file = qoi::encode(&d.raster).unwrap();
        assert_eq!(qoi::decode(&file, &qoi::DecodeOptions::default()).unwrap().raster, d.raster);
    }
});

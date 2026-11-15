#![no_main]
use brightkiln::imaging::{bmp, Limits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = Limits { max_pixels: 1 << 22, max_metadata: 1 << 22, ..Limits::default() };
    let flags = data.get(2).copied().unwrap_or(0);
    let opts = bmp::DecodeOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        expand_palette: flags & 4 == 4,
        ..bmp::DecodeOptions::default()
    };
    if let Ok(d) = bmp::decode(data, &opts) {
        // what was read can be written and read back
        let file = bmp::encode(&d.raster, &bmp::EncodeOptions::default()).unwrap();
        bmp::decode(&file, &bmp::DecodeOptions::default()).unwrap();
    }
});

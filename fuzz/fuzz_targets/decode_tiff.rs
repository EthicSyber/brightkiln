#![no_main]
use brightkiln::imaging::{tiff, Limits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = Limits { max_pixels: 1 << 22, max_metadata: 1 << 22, ..Limits::default() };
    let flags = data.get(3).copied().unwrap_or(0);
    let opts = tiff::DecodeOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        expand_palette: flags & 4 == 4,
        apply_orientation: false,
        threads: 1,
        ..tiff::DecodeOptions::default()
    };
    let pages = tiff::pages(data);
    if let Ok(d) = tiff::decode(data, &opts) {
        // what was read agrees with the page list, and with another thread count
        let p = &pages.expect("pages fails where decode works")[0];
        assert_eq!((d.raster.width(), d.raster.height()), (p.width, p.height));
        assert_eq!(&d.header, p);
        let more = tiff::decode(data, &tiff::DecodeOptions { threads: 3, ..opts }).unwrap();
        assert_eq!(more.raster, d.raster);
    }
    let _ = tiff::decode_page(data, 1, &opts);
});

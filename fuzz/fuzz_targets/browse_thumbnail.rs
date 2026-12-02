#![no_main]
//! A thumbnail from any bytes never panics, and a thumbnail made is 8-bit RGBA within its bucket. The last byte
//! picks the size asked and the embedded-preview rule.
use brightkiln::imaging::browse::{bucket, thumbnail_of_bytes, Embedded, ThumbOptions};
use brightkiln::imaging::PixelFormat;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let flags = data.last().copied().unwrap_or(0);
    let side = [16, 100, 200, 400][(flags & 3) as usize];
    let embedded = [Embedded::IfLargeEnough, Embedded::Always, Embedded::Never][(flags >> 2) as usize % 3];
    let o = ThumbOptions { embedded, max_file_bytes: 1 << 22, max_pixels: 1 << 20, flatten_documents: flags & 32 == 0 };
    if let Ok(t) = thumbnail_of_bytes(data, side, &o) {
        let b = bucket(side);
        assert!(t.raster.width() <= b && t.raster.height() <= b);
        assert_eq!(t.raster.format(), PixelFormat::RGBA8);
    }
});

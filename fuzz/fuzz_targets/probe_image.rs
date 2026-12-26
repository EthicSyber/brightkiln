#![no_main]
use brightkiln::imaging::{self, Limits, OpenOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(p) = imaging::probe(data) else { return };
    let _ = p.decoded_bytes();
    // a file that decodes has the probed format and stored size (unless its header leaves the size to later
    // data: a JPEG height given by a DNL marker, a GIF screen of size 0)
    // (pictures of at most 4 million pixels, as in the decode targets: the default limits allow 268 million, which may take
    // 2 GB, all that libFuzzer gives a run)
    let limits = Limits { max_pixels: 1 << 22, ..Limits::default() };
    let o = OpenOptions { limits, apply_orientation: false, ..OpenOptions::default() };
    if let Ok(d) = imaging::decode(data, &o) {
        assert_eq!(d.format, p.format);
        if p.width > 0 && p.height > 0 {
            assert_eq!((d.raster.width(), d.raster.height()), (p.width, p.height), "{:?}", p.format);
        }
    }
});

#![no_main]
use brightkiln::imaging::{self, OpenOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(p) = imaging::probe(data) else { return };
    let _ = p.decoded_bytes();
    // a file that decodes has the probed format and stored size (unless its header leaves the size to later
    // data: a JPEG height given by a DNL marker, a GIF screen of size 0)
    let o = OpenOptions { apply_orientation: false, ..OpenOptions::default() };
    if let Ok(d) = imaging::decode(data, &o) {
        assert_eq!(d.format, p.format);
        if p.width > 0 && p.height > 0 {
            assert_eq!((d.raster.width(), d.raster.height()), (p.width, p.height), "{:?}", p.format);
        }
    }
});

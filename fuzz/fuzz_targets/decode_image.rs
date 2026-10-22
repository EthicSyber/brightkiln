#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = brightkiln::imageio::decode(data) {
        // anything that decodes must re-encode and decode to the same pixels
        let png = brightkiln::imageio::encode_png(&s).expect("encode");
        assert_eq!(brightkiln::imageio::decode(&png).expect("redecode"), s);
    }
});

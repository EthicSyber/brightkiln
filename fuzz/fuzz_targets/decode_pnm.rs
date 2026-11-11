#![no_main]
use brightkiln::imaging::{pnm, Limits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = Limits { max_pixels: 1 << 22, ..Limits::default() };
    if let Ok(r) = pnm::decode(data, &limits) {
        // anything that decodes must re-encode and decode to the same pixels (floats go through PFM)
        let again = if r.format().depth == brightkiln::imaging::Depth::F32 {
            pnm::decode(&pnm::encode_pfm(&r).expect("encode"), &limits).expect("redecode")
        } else {
            pnm::decode(&pnm::encode(&r).expect("encode"), &limits).expect("redecode")
        };
        assert_eq!(again.to_bytes(), r.to_bytes());
    }
});

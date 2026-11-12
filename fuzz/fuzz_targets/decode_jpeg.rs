#![no_main]
use brightkiln::imaging::{jpeg, Limits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = Limits { max_pixels: 1 << 22, max_metadata: 1 << 22, ..Limits::default() };
    // the options come from the length, so a file's own bytes stay free to be valid
    let flags = data.len() % 64;
    let opts = jpeg::DecodeOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        cmyk: if flags & 4 == 4 { jpeg::CmykOutput::Keep } else { jpeg::CmykOutput::Rgb },
        upsampling: if flags & 8 == 8 { jpeg::Upsampling::Nearest } else { jpeg::Upsampling::Linear },
        max_scans: 64,
        scale: [jpeg::Scale::Full, jpeg::Scale::Half, jpeg::Scale::Quarter, jpeg::Scale::Eighth][flags >> 4],
        ..jpeg::DecodeOptions::default()
    };
    let whole = jpeg::decode(data, &opts);
    // the same file in pieces of any size gives the same result
    let size = 1 + data.last().copied().unwrap_or(0) as usize % 97;
    let mut d = jpeg::JpegDecoder::new(&opts);
    let mut fed = Ok(());
    for (i, p) in data.chunks(size).enumerate() {
        fed = d.feed(p);
        // previews along the way (also after an error) must not panic or change the result
        if i % 8 == 7 || fed.is_err() {
            let _ = d.snapshot();
        }
        if fed.is_err() {
            break;
        }
    }
    let pieces = fed.and_then(|_| d.finish());
    match (whole, pieces) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a.raster, b.raster);
            assert_eq!(a.meta, b.meta);
            assert_eq!(a.warnings, b.warnings);
            assert_eq!(a.header, b.header);
        }
        (Err(a), Err(b)) => assert_eq!(a, b),
        _ => panic!("whole and pieces disagree"),
    }
});

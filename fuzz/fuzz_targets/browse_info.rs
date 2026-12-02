#![no_main]
//! A file's details from any bytes never panic, and when the bytes decode (or load as a document) the details give
//! the size decoding gives. Text input is read as the app's places too, which write back and read back equal.
use brightkiln::imaging::browse::{info_of_bytes, InfoOptions, UserPlaces};
use brightkiln::imaging::doc::{self, DocFormat, LoadOptions};
use brightkiln::imaging::{self, Limits, OpenOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        if let Ok(u) = UserPlaces::from_text(text) {
            if let Ok(t) = u.to_text() {
                assert_eq!(UserPlaces::from_text(&t).expect("written places read"), u);
            }
        }
    }
    let Ok(i) = info_of_bytes(data, None, &InfoOptions::default()) else { return };
    let limits = Limits { max_pixels: 1 << 20, max_metadata: 1 << 20, max_chunk: 1 << 22, ..Limits::default() };
    let open = OpenOptions { limits, threads: 1, ..OpenOptions::default() };
    let shown = match i.format {
        DocFormat::Image(_) | DocFormat::Psd => match imaging::decode(data, &open) {
            Ok(d) => (d.raster.width(), d.raster.height()),
            Err(_) => return,
        },
        _ => {
            let o = LoadOptions { open, max_layers: 64, max_document_bytes: 1 << 24, ..LoadOptions::default() };
            match doc::load(data, &o) {
                Ok(l) => (l.document.width(), l.document.height()),
                Err(_) => return,
            }
        }
    };
    assert_eq!(i.size(), shown, "{i:?}");
});

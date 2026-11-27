#![no_main]
//! Any input either fails cleanly or gives a document that saves as OpenRaster and reads back drawing the same
//! pixels; read and saved once more, it is unchanged (when that save needed no warning).
use brightkiln::imaging::doc::{self, Document, LoadOptions, OraOptions};
use brightkiln::imaging::{Depth, Limits, OpenOptions};
use libfuzzer_sys::fuzz_target;

/// The flattened documents' samples, transparent pixels' colours left out.
fn flat(d: &Document) -> Vec<u16> {
    let r = d.flatten(&Default::default()).expect("a document read from a file draws");
    let b = r.to_bytes();
    let s: Vec<u16> = if d.depth() == Depth::U16 {
        b.as_chunks::<2>().0.iter().map(|p| u16::from_ne_bytes(*p)).collect()
    } else {
        b.iter().map(|&v| v as u16).collect()
    };
    s.as_chunks::<4>().0.iter().flat_map(|p| if p[3] == 0 { [0; 4] } else { *p }).collect()
}

fuzz_target!(|data: &[u8]| {
    if !data.starts_with(b"PK") {
        return;
    }
    let flags = data.last().copied().unwrap_or(0);
    let limits =
        Limits { max_pixels: 1 << 18, max_width: 4096, max_height: 4096, max_metadata: 1 << 20, ..Limits::default() };
    let open = OpenOptions { limits, allow_partial: flags & 1 == 1, threads: 1, ..OpenOptions::default() };
    let o = LoadOptions { open, max_layers: 64, max_document_bytes: 1 << 22, ..LoadOptions::default() };
    let Ok(l) = doc::load(data, &o) else { return };
    let oo = OraOptions { level: 1, threads: 1, cancel: None };
    let f = l.document.to_ora(&oo).expect("a document read from a file saves");
    let back = doc::load(&f.data, &LoadOptions::default()).expect("a saved document reads back");
    assert_eq!(flat(&back.document), flat(&l.document));
    let again = back.document.to_ora(&oo).expect("saves again");
    if again.warnings.is_empty() {
        let third = doc::load(&again.data, &LoadOptions::default()).expect("reads back again");
        assert!(third.document == back.document);
    }
});

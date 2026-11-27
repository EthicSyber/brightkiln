#![no_main]
//! Any input either fails cleanly or gives a document that saves and reads back equal (with the same warnings
//! gone: a saved file is whole).
use brightkiln::imaging::doc::{self, LoadOptions, Preview, SaveOptions};
use brightkiln::imaging::{Limits, OpenOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let flags = data.last().copied().unwrap_or(0);
    let limits = Limits { max_pixels: 1 << 20, max_metadata: 1 << 20, max_chunk: 1 << 22, ..Limits::default() };
    let open = OpenOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        threads: 1 + (flags as usize >> 6),
        ..OpenOptions::default()
    };
    let o = LoadOptions { open, max_layers: 256, max_document_bytes: 1 << 24, ..LoadOptions::default() };
    // only .bkimage files: importing is the codecs' own targets' work
    if !data.starts_with(&[0x89, b'B', b'K', b'I']) {
        return;
    }
    let _ = doc::read_preview(data, &open);
    let Ok(l) = doc::load(data, &o) else { return };
    let so = SaveOptions { preview: Preview::None, level: 1, threads: 1, cancel: None };
    let file = l.document.to_bkimage(&so).expect("a document read from a file saves");
    let back = doc::load(&file, &LoadOptions::default()).expect("a saved document reads back");
    assert!(back.warnings.is_empty());
    assert!(back.document == l.document);
});

#![no_main]
//! Any input either fails cleanly or reads: as a document that draws (its layers' pixels in the document's format),
//! and as a flattened image through `imaging::decode` (with and without `allow_partial` and `strict`); a document
//! read writes as PSD again, and that file reads.
use brightkiln::imaging::doc::{self, LoadOptions};
use brightkiln::imaging::{self, Limits, OpenOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if !data.starts_with(b"8BPS") {
        return;
    }
    let flags = data.last().copied().unwrap_or(0);
    let limits =
        Limits { max_pixels: 1 << 18, max_width: 4096, max_height: 4096, max_metadata: 1 << 20, ..Limits::default() };
    let open = OpenOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        threads: 1 + (flags >> 7) as usize,
        ..OpenOptions::default()
    };
    if let Ok(d) = imaging::decode(data, &open) {
        assert_eq!(d.format, imaging::Format::Psd);
        assert_eq!(d.raster.to_bytes().len() as u64, d.raster.byte_size());
    }
    let o = LoadOptions { open, max_layers: 64, max_document_bytes: 1 << 22, ..LoadOptions::default() };
    if let Ok(l) = doc::load(data, &o) {
        assert_eq!(l.format, doc::DocFormat::Psd);
        let r = l.document.flatten(&Default::default()).expect("a document read from a file draws");
        assert_eq!((r.width(), r.height()), (l.document.width(), l.document.height()));
        // and it writes as PSD, which reads back
        if let Ok(f) = l.document.to_psd(&Default::default()) {
            doc::load(&f.data, &LoadOptions::default()).expect("a PSD file brightkiln wrote reads");
        }
    }
});

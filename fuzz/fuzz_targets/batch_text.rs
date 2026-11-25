#![no_main]
//! The pipeline and batch text forms: reading never panics, and whatever reads writes back, reads back equal and
//! writes the same text again (also through the binary form); every step, the 5c ones (transform, resize_by,
//! crop_subpixel, alpha_to_grey, alpha_from_grey) included. The first byte picks the document kind (bit 0)
//! and the data form (bit 1: the rest is the binary form, else JSON). Files the documents name are served from
//! memory: a tiny QOI image for any path, except paths holding `missing`, which are not found.
use brightkiln::data::{Document, ReadOptions, WriteOptions};
use brightkiln::imaging::batch::{Batch, LoadOptions, Pipeline};
use brightkiln::imaging::{self, EncodeOptions, ImageMeta, PixelFormat, Raster};
use libfuzzer_sys::fuzz_target;
use std::path::Path;
use std::sync::{Arc, OnceLock};

fn picture() -> &'static [u8] {
    static P: OnceLock<Vec<u8>> = OnceLock::new();
    P.get_or_init(|| {
        let mut r = Raster::new(3, 2, PixelFormat::RGBA8).unwrap();
        r.fill([0.25, 0.5, 0.75, 1.0]);
        imaging::encode(&r, &ImageMeta::default(), &EncodeOptions::Qoi).unwrap()
    })
}

fn options() -> LoadOptions {
    let files = |p: &Path| {
        if p.to_string_lossy().contains("missing") {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        } else {
            Ok(picture().to_vec())
        }
    };
    LoadOptions { files: Some(Arc::new(files)), ..LoadOptions::default() }
}

fn read(data: &[u8], binary: bool) -> Option<Document> {
    let o = ReadOptions::default();
    if binary {
        Document::read_binary(data, &o).ok()
    } else {
        Document::read_json(data, &o).ok()
    }
}

fn binary(doc: &Document) -> Document {
    let b = doc.to_binary(doc.root(), &WriteOptions::default()).expect("a written document has a binary form");
    Document::read_binary(&b, &ReadOptions::default()).expect("the binary form reads back")
}

fuzz_target!(|input: &[u8]| {
    let Some((&first, data)) = input.split_first() else { return };
    let Some(doc) = read(data, first & 2 != 0) else { return };
    let o = options();
    let base = Path::new("");
    if first & 1 == 0 {
        let Ok(p) = Pipeline::from_data(&doc, doc.root(), &o) else { return };
        let t = p.to_text(base).expect("a pipeline that reads writes");
        let q = Pipeline::from_text(&t, &o).expect("written text reads back");
        assert_eq!(q, p);
        assert_eq!(q.to_text(base).unwrap(), t);
        let d = binary(&p.to_data(base).unwrap());
        assert_eq!(Pipeline::from_data(&d, d.root(), &o).unwrap(), p);
    } else {
        let Ok(b) = Batch::from_data(&doc, doc.root(), &o) else { return };
        let t = b.to_text(base).expect("a batch that reads writes");
        let c = Batch::from_text(&t, &o).expect("written text reads back");
        assert_eq!(c, b);
        assert_eq!(c.to_text(base).unwrap(), t);
        let d = binary(&b.to_data(base).unwrap());
        assert_eq!(Batch::from_data(&d, d.root(), &o).unwrap(), b);
    }
});

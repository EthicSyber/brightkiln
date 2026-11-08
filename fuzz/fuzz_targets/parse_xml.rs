#![no_main]
//! XML reading: never panics; whatever reads writes back (compact, and pretty when whitespace-only text is
//! dropped) to the same tree; and feeding the input in small pieces gives exactly the events (or the error) of
//! feeding it whole. The first byte picks the piece size and which XML options are off.
use brightkiln::data::{Document, ReadOptions, Step, WriteOptions, XmlEvent, XmlOptions, XmlReader};
use libfuzzer_sys::fuzz_target;

type Events = Result<Vec<(XmlEvent, u32, u32)>, String>;

fn events(data: &[u8], size: usize, opts: &ReadOptions) -> Events {
    let mut r = XmlReader::new(opts);
    let mut pieces = data.chunks(size);
    let mut out = Vec::new();
    loop {
        match r.next().map_err(|e| e.to_string())? {
            Step::Event(e, p) => out.push((e, p.line, p.column)),
            Step::NeedMore => match pieces.next() {
                Some(p) => r.feed(p).map_err(|e| e.to_string())?,
                None => r.finish(),
            },
            Step::End => return Ok(out),
        }
    }
}

fuzz_target!(|input: &[u8]| {
    let Some((&first, data)) = input.split_first() else { return };
    let size = (first & 7) as usize + 1;
    let xml = XmlOptions {
        comments: first & 0x08 == 0,
        cdata: first & 0x10 == 0,
        instructions: first & 0x20 == 0,
        whitespace: first & 0x40 == 0,
        trim: false,
        namespaces: first & 0x80 == 0,
    };
    let opts = ReadOptions { xml, ..ReadOptions::default() };
    if let Ok(doc) = Document::read_xml(data, &opts) {
        let text = doc.to_xml(doc.root(), &WriteOptions::compact()).expect("a document read from XML can be written");
        let back = Document::read_xml(text.as_bytes(), &opts).expect("written XML reads back");
        assert!(back.same(back.root(), &doc, doc.root()));
        if !xml.whitespace {
            let text = doc.to_xml(doc.root(), &WriteOptions::pretty()).expect("pretty XML can be written");
            let back = Document::read_xml(text.as_bytes(), &opts).expect("pretty XML reads back");
            assert!(back.same(back.root(), &doc, doc.root()));
        }
    }
    assert_eq!(events(data, usize::MAX, &opts), events(data, size, &opts));
});

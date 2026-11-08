#![no_main]
//! JSON reading: never panics; whatever reads writes back (compact and pretty) to the same tree; and feeding the
//! input in small pieces gives exactly the events (or the error) of feeding it whole. The first byte picks the
//! piece size and whether several values may follow one another.
use brightkiln::data::{Document, Duplicates, Event, JsonReader, ReadOptions, Step, WriteOptions};
use libfuzzer_sys::fuzz_target;

type Events = Result<Vec<(Event, u32, u32)>, String>;

fn events(data: &[u8], size: usize, opts: &ReadOptions) -> Events {
    let mut r = JsonReader::new(opts);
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
    let size = (first & 15) as usize + 1;
    let opts = ReadOptions { duplicates: Duplicates::Keep, multiple: first & 0x80 != 0, ..ReadOptions::default() };
    if let Ok(doc) = Document::read_json(data, &opts) {
        for w in [WriteOptions::compact(), WriteOptions::pretty()] {
            let text = doc.to_json(doc.root(), &w).expect("a document read from JSON can be written");
            let single = ReadOptions { multiple: false, ..opts };
            let back = Document::read_json(text.as_bytes(), &single).expect("written JSON reads back");
            assert!(back.same(back.root(), &doc, doc.root()));
        }
    }
    assert_eq!(events(data, usize::MAX, &opts), events(data, size, &opts));
});

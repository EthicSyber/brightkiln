#![no_main]
//! CSV reading: never panics; whatever reads (without ragged rows) writes back to the same tree; and feeding the
//! input in small pieces gives exactly the events (or the error) of feeding it whole. The first byte picks the
//! piece size and the options.
use brightkiln::data::{CsvOptions, CsvReader, Document, Duplicates, ReadOptions, Step, WriteOptions};
use libfuzzer_sys::fuzz_target;

type Events = Result<Vec<(String, u32, u32, u64)>, String>;

fn events(data: &[u8], size: usize, opts: &ReadOptions) -> Events {
    let mut r = CsvReader::new(opts);
    let mut pieces = data.chunks(size);
    let mut out = Vec::new();
    loop {
        match r.next().map_err(|e| e.to_string())? {
            Step::Event(e, p) => out.push((format!("{e:?}"), p.line, p.column, p.offset)),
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
    let size = (first & 3) as usize + 1;
    let csv = CsvOptions {
        separator: if first & 0x04 == 0 { ',' } else { ';' },
        header: first & 0x08 != 0,
        infer: first & 0x10 != 0,
        ragged: first & 0x20 != 0,
        skip_blank: first & 0x40 == 0,
        comment: (first & 0x80 != 0).then_some('#'),
        ..CsvOptions::default()
    };
    let opts = ReadOptions { csv, duplicates: Duplicates::Keep, ..ReadOptions::default() };
    if let Ok(doc) = Document::read_csv(data, &opts) {
        if !csv.ragged {
            let w = WriteOptions { csv, ..WriteOptions::default() };
            let text = doc.to_csv(doc.root(), &w).expect("a table read from CSV can be written");
            let back = Document::read_csv(text.as_bytes(), &opts).expect("written CSV reads back");
            assert!(back.same(back.root(), &doc, doc.root()));
        }
    }
    assert_eq!(events(data, usize::MAX, &opts), events(data, size, &opts));
});

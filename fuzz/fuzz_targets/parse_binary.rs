#![no_main]
//! Binary reading: never panics; whatever reads writes back to the same tree (and the same bytes when it came from
//! the writer); and feeding the input in small pieces gives exactly the events (or the error) of feeding it whole.
//! The first byte picks the piece size; the rest follows a valid header so the fuzzer reaches the values.
use brightkiln::data::{BinaryReader, Document, Duplicates, ReadOptions, Step, WriteOptions};
use libfuzzer_sys::fuzz_target;

type Events = Result<Vec<(String, u32, u32, u64)>, String>;

fn events(data: &[u8], size: usize, opts: &ReadOptions) -> Events {
    let mut r = BinaryReader::new(opts);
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
    let Some((&first, rest)) = input.split_first() else { return };
    let size = (first & 7) as usize + 1;
    let mut data = b"BKDT\x01".to_vec();
    data.extend_from_slice(rest);
    let opts = ReadOptions { duplicates: Duplicates::Keep, ..ReadOptions::default() };
    if let Ok(doc) = Document::read_binary(&data, &opts) {
        let w = WriteOptions { checksum: first & 8 != 0, binary_positions: first & 16 != 0, ..WriteOptions::default() };
        let bytes = doc.to_binary(doc.root(), &w).expect("a tree read from binary can be written");
        let back = Document::read_binary(&bytes, &opts).expect("written binary reads back");
        assert!(back.same(back.root(), &doc, doc.root()));
        assert_eq!(back.to_binary(back.root(), &w).unwrap(), bytes);
    }
    assert_eq!(events(&data, usize::MAX, &opts), events(&data, size, &opts));
});

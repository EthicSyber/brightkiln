#![no_main]
//! Any input either fails cleanly or gives an archive whose entries read the same whole and in pieces, and copy
//! raw into a new archive that lists the same entries and reads the same data.
use brightkiln::compress::zip::{ZipLimits, ZipReader, ZipWriter};
use libfuzzer_sys::fuzz_target;
use std::io::Read;

fuzz_target!(|data: &[u8]| {
    let limits = ZipLimits { max_entries: 256, max_entry_size: 1 << 22, max_total: 1 << 24 };
    let Ok(mut r) = ZipReader::from_bytes(data, &limits) else { return };
    let piece = 1 + data.len() % 97;
    let mut good = Vec::new();
    for i in 0..r.len() {
        let whole = r.read(i);
        let mut pieces = Vec::new();
        let streamed = r.reader(i).and_then(|mut s| {
            let mut buf = vec![0u8; piece];
            loop {
                match s.read(&mut buf) {
                    Ok(0) => return Ok(()),
                    Ok(n) => pieces.extend_from_slice(&buf[..n]),
                    Err(e) => {
                        return Err(*e.into_inner().unwrap().downcast::<brightkiln::compress::CompressError>().unwrap())
                    }
                }
            }
        });
        match (&whole, &streamed) {
            (Ok(w), Ok(())) => assert!(*w == pieces),
            (Err(a), Err(b)) => assert_eq!(a.kind, b.kind),
            // the total limit can stop one and not the other
            _ => assert!(
                whole.as_ref().err().or(streamed.as_ref().err()).unwrap().kind
                    == brightkiln::compress::ErrorKind::Limit
            ),
        }
        if let Ok(w) = whole {
            good.push((i, w));
        }
    }
    // copy every entry raw
    let entries = r.entries().to_vec();
    let mut w = ZipWriter::new(Vec::new());
    let mut copied = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let Ok(raw) = r.raw_data(i) else { continue };
        if w.add_raw(e, &raw, None).is_ok() {
            copied.push(i);
        }
    }
    let file = w.finish().expect("a copy finishes");
    let mut c = ZipReader::from_bytes(&file, &ZipLimits::none()).expect("a copy reads back");
    assert_eq!(c.len(), copied.len());
    for (k, &i) in copied.iter().enumerate() {
        let (a, b) = (&entries[i], &c.entries()[k]);
        assert!(a.raw_name == b.raw_name && a.crc32 == b.crc32 && a.size == b.size && a.method == b.method);
        if let Some((_, want)) = good.iter().find(|(j, _)| *j == i) {
            assert!(c.read(k).expect("a good entry reads from the copy") == *want);
        }
    }
});

#![no_main]
//! Entries made from the input are written whole and streamed (the same bytes), read back equal, and copied raw
//! into the same bytes again.
use brightkiln::compress::zip::{DosTime, EntryOptions, Method, Zip64, ZipLimits, ZipReader, ZipWriter};
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    let Some((&count, mut rest)) = data.split_first() else { return };
    let mut entries = Vec::new();
    for k in 0..(count % 8) as usize {
        let Some((&flags, r)) = rest.split_first() else { break };
        let Some((&len, r)) = r.split_first() else { break };
        let n = (len as usize * 37).min(r.len());
        let (body, r) = r.split_at(n);
        rest = r;
        let name_len = (flags as usize >> 5).min(body.len());
        let name = format!("{k}/{}", String::from_utf8_lossy(&body[..name_len]));
        let o = EntryOptions {
            method: if flags & 1 == 0 { Method::Deflated } else { Method::Stored },
            level: (flags >> 1) % 10,
            zip64: if flags & 0x10 != 0 { Zip64::Always } else { Zip64::Auto },
            time: DosTime::new(1980 + (len as u16 % 128), 1 + flags % 12, 1 + len % 28, 0, 0, 0).unwrap(),
            modified: (flags & 0x20 != 0).then_some(len as i64 * 1000),
            comment: String::from_utf8_lossy(
                &body[name_len..name_len + (flags as usize & 7).min(body.len() - name_len)],
            )
            .into_owned(),
            ..EntryOptions::default()
        };
        entries.push((name, body[name_len..].to_vec(), o));
    }
    let mut w = ZipWriter::new(Vec::new());
    let mut s = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body, o) in &entries {
        w.add(name, body, o).unwrap();
        s.add_from(name, &mut Cursor::new(body), o).unwrap();
    }
    let file = w.finish().unwrap();
    assert!(s.finish().unwrap().into_inner() == file);
    let mut r = ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap();
    assert_eq!(r.len(), entries.len());
    let es = r.entries().to_vec();
    let mut c = ZipWriter::new(Vec::new());
    for (i, (name, body, o)) in entries.iter().enumerate() {
        assert!(es[i].name == *name && es[i].comment == o.comment && es[i].modified == o.modified);
        assert!(r.read(i).unwrap() == *body);
        c.add_raw(&es[i], &r.raw_data(i).unwrap(), None).unwrap();
    }
    assert!(c.finish().unwrap() == file);
});

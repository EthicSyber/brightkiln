#![no_main]
use brightkiln::compress::{
    deflate_with, inflate_with, DeflateOptions, Deflater, Flush, Format, InflateOptions, Status, Strategy,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&sel, rest)) = data.split_first() else { return };
    let Some((&sel2, input)) = rest.split_first() else { return };
    let format = [Format::Raw, Format::Zlib, Format::Gzip][(sel % 3) as usize];
    let dictionary = (sel & 0x80 != 0 && format != Format::Gzip).then(|| b"a preset dictionary".to_vec());
    let opts = DeflateOptions {
        level: (sel >> 2) % 10,
        strategy: [Strategy::Default, Strategy::HuffmanOnly, Strategy::Rle, Strategy::Default][(sel2 & 3) as usize],
        dictionary: dictionary.clone(),
        ..DeflateOptions::new(format)
    };
    let whole = deflate_with(input, &opts).unwrap();
    let iopts = InflateOptions { dictionary, ..InflateOptions::new(format) };
    assert!(inflate_with(&whole, &iopts).unwrap() == input);
    // the same input in pieces, with a sync flush in the middle when asked for
    let (inp, outp) = (1 + (sel2 as usize >> 2) * 41, 1 + (sel2 as usize >> 4) * 7);
    let mid = if sel2 & 4 != 0 { input.len() / 2 } else { input.len() };
    let mut d = Deflater::new(&opts).unwrap();
    let (mut out, mut buf) = (Vec::new(), vec![0u8; outp]);
    for c in input[..mid].chunks(inp) {
        run(&mut d, c, Flush::None, &mut buf, &mut out);
    }
    if mid < input.len() {
        run(&mut d, &[], Flush::Sync, &mut buf, &mut out);
        for c in input[mid..].chunks(inp) {
            run(&mut d, c, Flush::None, &mut buf, &mut out);
        }
    } else {
        assert!(out.len() <= whole.len());
    }
    assert_eq!(run(&mut d, &[], Flush::Finish, &mut buf, &mut out), Status::Done);
    if mid == input.len() {
        assert!(out == whole);
    }
    assert!(inflate_with(&out, &iopts).unwrap() == input);
});

fn run(d: &mut Deflater, mut chunk: &[u8], flush: Flush, buf: &mut [u8], out: &mut Vec<u8>) -> Status {
    loop {
        let p = d.compress(chunk, buf, flush).unwrap();
        chunk = &chunk[p.consumed..];
        out.extend_from_slice(&buf[..p.written]);
        if p.status != Status::OutputFull {
            assert!(chunk.is_empty());
            return p.status;
        }
    }
}

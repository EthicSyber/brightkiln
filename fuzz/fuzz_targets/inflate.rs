#![no_main]
use brightkiln::compress::{inflate_with, Format, InflateOptions, Inflater, Limits, Status};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&sel, input)) = data.split_first() else { return };
    let format = [Format::Raw, Format::Zlib, Format::Gzip, Format::Auto][(sel & 3) as usize];
    let opts = InflateOptions {
        limits: Limits { max_output: 1 << 24, max_header: 1 << 12 },
        dictionary: if sel & 4 != 0 { Some(b"a preset dictionary".to_vec()) } else { None },
        ..InflateOptions::new(format)
    };
    let whole = inflate_with(input, &opts);
    // the same stream in small pieces must give the same result
    let (inp, outp) = (1 + ((sel as usize >> 3) & 7), 1 + (sel as usize >> 6) * 37);
    let mut inf = Inflater::new(&opts);
    let (mut out, mut buf, mut at) = (Vec::new(), vec![0u8; outp], 0);
    let streamed = loop {
        let end = (at + inp).min(input.len());
        match inf.decompress(&input[at..end], &mut buf) {
            Err(e) => break Err(e.offset as usize),
            Ok(p) => {
                at += p.consumed;
                out.extend_from_slice(&buf[..p.written]);
                let stuck = p.consumed == 0 && p.written == 0;
                match p.status {
                    Status::Done if at == input.len() => {
                        break inf.finish().map(|_| std::mem::take(&mut out)).map_err(|e| e.offset as usize)
                    }
                    // data after the end
                    Status::Done if stuck => break Err(at),
                    Status::NeedInput if at == input.len() => {
                        break inf.finish().map(|_| Vec::new()).map_err(|e| e.offset as usize)
                    }
                    _ => {}
                }
            }
        }
    };
    if let (Ok(a), Ok(b)) = (&whole, &streamed) {
        assert_eq!(a, b);
    }
    assert_eq!(whole.is_ok(), streamed.is_ok());
});

#![no_main]
//! The web's encodings against the standard's own steps (`tests/support/encoding_ref.rs`): the first byte picks one of the
//! 40, the second how the rest is cut. Decoding gives the same text and errors, whole or in pieces; the text it gives
//! encodes to the same bytes; and what encodes without an error decodes and encodes again to itself.
use brightkiln::web::encoding::Encoding;
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

#[path = "../../tests/support/encoding_ref.rs"]
mod reference;

static INDEXES: OnceLock<reference::Indexes> = OnceLock::new();

fuzz_target!(|input: &[u8]| {
    let &[which, size, ref data @ ..] = input else { return };
    let ix = INDEXES.get_or_init(reference::Indexes::load);
    let encoding = Encoding::all().nth(usize::from(which) % 40).unwrap();

    let (text, errors) = encoding.decode_without_bom(data);
    assert_eq!((text.to_string(), errors), reference::decode(ix, encoding.name(), data));
    let (mut decoder, mut pieces) = (encoding.decoder(), String::new());
    for piece in data.chunks(usize::from(size % 7) + 1) {
        decoder.decode(piece, &mut pieces);
    }
    decoder.finish(&mut pieces);
    assert_eq!((&*pieces, decoder.errors()), (&*text, errors));
    match encoding.decode_strict(data) {
        Ok(strict) => assert_eq!((strict, errors), (text.clone(), 0)),
        Err(e) => assert!(errors > 0 && encoding.decode_strict(&data[..e.offset]).is_ok()),
    }
    let marked = encoding.decode(data);
    assert_eq!(marked.encoding, Encoding::from_bom(data).map_or(encoding, |b| b.0));

    // the text it gave, and the input read as UTF-8, which has characters the encoding lacks
    for text in [text, String::from_utf8_lossy(data)] {
        let out = encoding.encode(&text);
        let (want, errors) = reference::encode(ix, encoding.output().name(), &text);
        assert_eq!((&*out.bytes, out.errors), (&*want, errors));
        assert_eq!(encoding.encode_strict(&text).is_ok(), errors == 0);
        if errors == 0 {
            let back = out.encoding.decode_strict(&out.bytes).expect("what is encoded decodes");
            assert_eq!(out.encoding.encode_strict(&back).unwrap(), out.bytes);
        }
    }
});

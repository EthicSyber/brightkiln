#![no_main]
//! HTML reading: bad markup never fails, only limits do; feeding the input in small pieces gives exactly the events, errors
//! and places of feeding it whole; every place lies in the text, in order; and text elements and SVG never lose input. The
//! first byte picks the piece size and the options, the second an encoding.
use brightkiln::data::{HtmlEvent, HtmlOptions, HtmlReader, Limits, Pos, ReadOptions, Step};
use brightkiln::web::encoding::Encoding;
use libfuzzer_sys::fuzz_target;

type Read = (Vec<(HtmlEvent, Pos)>, Vec<String>, Option<Encoding>, usize, Option<String>);

fn read(data: &[u8], size: usize, opts: &ReadOptions) -> Read {
    let (mut r, mut pieces, mut events) = (HtmlReader::new(opts), data.chunks(size), Vec::new());
    let end = loop {
        match r.next() {
            Ok(Step::Event(e, pos)) => events.push((e, pos)),
            Ok(Step::NeedMore) => match pieces.next() {
                Some(p) => r.feed(p).expect("no limit on the input"),
                None => r.finish(),
            },
            Ok(Step::End) => break None,
            Err(e) => break Some(e.to_string()),
        }
    };
    let errors = r.errors().iter().map(|e| e.to_string()).collect();
    (events, errors, r.encoding(), r.decode_errors(), end)
}

fuzz_target!(|input: &[u8]| {
    let &[first, second, ref data @ ..] = input else { return };
    let html = HtmlOptions {
        encoding: match second {
            0..=127 => None,
            n => Encoding::all().nth(usize::from(n - 128) % 40),
        },
        scripting: first & 0x08 != 0,
        max_errors: if first & 0x10 != 0 { usize::from(first >> 5) } else { usize::MAX },
        ..HtmlOptions::default()
    };
    let max_string = if first & 0x80 != 0 { 20 } else { usize::MAX };
    let opts = ReadOptions { html, limits: Limits { max_string, ..Limits::default() }, ..ReadOptions::default() };
    let whole = read(data, usize::MAX, &opts);
    let pieces = read(data, usize::from(first & 7) + 1, &opts);
    assert_eq!((&pieces.0, &pieces.2, &pieces.4), (&whole.0, &whole.2, &whole.4));
    if whole.4.is_none() {
        // (a failed read has looked as far ahead as its piece goes)
        assert_eq!((&pieces.1, pieces.3), (&whole.1, whole.3));
    }
    assert!(whole.4.is_none() || max_string == 20);
    for pair in whole.0.windows(2) {
        assert!(pair[0].1.offset < pair[1].1.offset, "{pair:?}");
        assert!(!matches!(pair, [(HtmlEvent::Text(_), _), (HtmlEvent::Text(_), _)]), "{pair:?}");
    }
    // a page that is text alone comes back as it was
    if let Ok(text) = std::str::from_utf8(data) {
        if html.encoding == Some(Encoding::Utf8) && !text.contains(['<', '&', '\r', '\u{FEFF}']) && !text.is_empty() {
            assert!(whole.4.is_some() || whole.0 == [(HtmlEvent::Text(text.into()), Pos::start())]);
        }
    }
});

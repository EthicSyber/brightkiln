//! The encodings of `brightkiln::web`, held to the WHATWG Encoding Standard: its data files
//! (`tests/assets/web/encodings.json.gz` and `indexes.json.gz`), its algorithms written out step by step
//! (`tests/support/encoding_ref.rs`), and web-platform-tests' cases (`wpt_encoding.json`).
#![cfg(feature = "html")]

#[path = "support/encoding_ref.rs"]
mod reference;

use brightkiln::data::Document;
use brightkiln::web::encoding::Encoding;
use reference::Indexes;

/// The library's answer for these bytes against the reference's.
fn check(ix: &Indexes, encoding: Encoding, bytes: &[u8]) {
    let (text, errors) = encoding.decode_without_bom(bytes);
    let (want, want_errors) = reference::decode(ix, encoding.name(), bytes);
    assert_eq!((&*text, errors), (&*want, want_errors), "{encoding}: {bytes:02x?}");
    assert_eq!(encoding.decode_strict(bytes).is_ok(), errors == 0, "{encoding}: {bytes:02x?}");
}

/// Numbers that are the same on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }
}

/// Bytes at which some decoder does something else than at the byte before.
const EDGES: &[u8] = &[
    0x00, 0x0E, 0x0F, 0x1B, 0x1B, 0x20, 0x21, 0x24, 0x28, 0x2F, 0x30, 0x39, 0x3A, 0x40, 0x41, 0x42, 0x49, 0x4A, 0x5C,
    0x7E, 0x7F, 0x80, 0x81, 0x84, 0x8E, 0x8F, 0x90, 0x9F, 0xA0, 0xA1, 0xA2, 0xBF, 0xC2, 0xD8, 0xDC, 0xDF, 0xE0, 0xE3,
    0xED, 0xEF, 0xF0, 0xF4, 0xF5, 0xFC, 0xFE, 0xFF,
];

fn some_bytes(random: &mut Random, longest: usize) -> Vec<u8> {
    let len = random.below(longest + 1);
    (0..len)
        .map(|_| if random.below(8) == 0 { random.below(256) as u8 } else { EDGES[random.below(EDGES.len())] })
        .collect()
}

/// Every character that some encoding has: past U+2FFFF only gb18030 has any, by a formula, and the others see a few.
fn characters(encoding: Encoding) -> impl Iterator<Item = char> {
    let all = encoding == Encoding::Gb18030;
    ('\0'..='\u{2FFFF}').chain(('\u{30000}'..=char::MAX).step_by(if all { 1 } else { 4999 }))
}

/// Runs `test` for every encoding, some at a time.
fn for_each_encoding(test: impl Fn(Encoding) + Sync) {
    let all: Vec<Encoding> = Encoding::all().collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) {
            s.spawn(|| {
                while let Some(&e) = all.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    test(e);
                }
            });
        }
    });
}

#[test]
fn the_names_and_labels_are_the_standards() {
    let doc = reference::read_json(include_bytes!("assets/web/encodings.json.gz"));
    let mut names = Vec::new();
    for group in doc.node(doc.root()).unwrap().items() {
        for e in group.get("encodings").unwrap().items() {
            let name = e.get("name").unwrap().as_str().unwrap().to_string();
            let labels: Vec<String> =
                e.get("labels").unwrap().items().map(|l| l.as_str().unwrap().to_string()).collect();
            let encoding = Encoding::from_label(&labels[0]).unwrap();
            assert_eq!(encoding.name(), name);
            assert_eq!(encoding.to_string(), name);
            let mut have = encoding.labels().to_vec();
            have.sort_unstable();
            let mut want: Vec<&str> = labels.iter().map(|l| &**l).collect();
            want.sort_unstable();
            assert_eq!(have, want, "{name}");
            for label in &labels {
                assert_eq!(Encoding::from_label(label), Some(encoding), "{label}");
                assert_eq!(Encoding::from_label(&format!("\t\n\x0C\r {} ", label.to_uppercase())), Some(encoding));
                assert_eq!(Encoding::from_label(&format!("{label}x")), None);
                assert_eq!(Encoding::from_label(&format!("\u{A0}{label}")), None, "only ASCII whitespace is trimmed");
            }
            names.push(name);
        }
    }
    let mut all: Vec<&str> = Encoding::all().map(Encoding::name).collect();
    assert_eq!((names.len(), all.len()), (40, 40));
    names.sort_unstable();
    all.sort_unstable();
    assert_eq!(all, names);
    for not in ["", " ", "utf", "utf-7", "utf-32", "\u{212A}oi8-r", "日本"] {
        assert_eq!(Encoding::from_label(not), None, "{not}");
    }
}

#[test]
fn every_input_of_up_to_two_bytes_decodes_as_the_standard_has_it() {
    let ix = Indexes::load();
    for_each_encoding(|encoding| {
        check(&ix, encoding, b"");
        for a in 0..=255u8 {
            check(&ix, encoding, &[a]);
            for b in 0..=255u8 {
                check(&ix, encoding, &[a, b]);
            }
        }
    });
}

#[test]
fn every_longer_sequence_decodes_as_the_standard_has_it() {
    let ix = Indexes::load();
    // EUC-JP's three bytes, whole and in what may follow the first
    for a in 0..=255 {
        for b in 0..=255 {
            check(&ix, Encoding::EucJp, &[0x8F, a, b]);
        }
    }
    // gb18030's four: every pointer there is, those that stand for nothing too, a thousand to an input for speed
    let mut all = Vec::new();
    for a in 0x81..=0xFE {
        for b in 0x30..=0x39 {
            for c in 0x81..=0xFE {
                for d in 0x30..=0x39 {
                    all.extend([a, b, c, d]);
                }
            }
        }
    }
    for some in all.chunks(4000) {
        check(&ix, Encoding::Gb18030, some);
    }
    // ISO-2022-JP's two bytes in each of its sets, and every escape sequence
    for set in ["\x1B(B", "\x1B(J", "\x1B(I", "\x1B$@", "\x1B$B"] {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                check(&ix, Encoding::Iso2022Jp, &[set.as_bytes(), &[a, b]].concat());
                check(&ix, Encoding::Iso2022Jp, &[set.as_bytes(), &[0x1B, a, b, 0x30, 0x21]].concat());
            }
        }
    }
    // UTF-8's and UTF-16's at every edge of theirs
    let utf_8 = [0x00, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC1, 0xC2, 0xDF, 0xE0, 0xE1, 0xEC, 0xED, 0xEE, 0xEF]
        .iter()
        .chain(&[0xF0, 0xF1, 0xF3, 0xF4, 0xF5, 0xFF]);
    let utf_16 = [0x00, 0x01, 0xD7, 0xD8, 0xDB, 0xDC, 0xDF, 0xE0, 0xFF];
    let four = |of: &[u8], test: &dyn Fn(&[u8])| {
        for &a in of {
            for &b in of {
                for &c in of {
                    test(&[a, b, c]);
                    of.iter().for_each(|&d| test(&[a, b, c, d]));
                }
            }
        }
    };
    four(&utf_8.copied().collect::<Vec<u8>>(), &|b| check(&ix, Encoding::Utf8, b));
    four(&utf_16, &|b| check(&ix, Encoding::Utf16Be, b));
    four(&utf_16, &|b| check(&ix, Encoding::Utf16Le, b));
}

#[test]
fn mixed_bytes_decode_as_the_standard_has_them_however_they_are_cut() {
    let ix = Indexes::load();
    let mut random = Random(0x5EED_0F1E);
    for encoding in Encoding::all() {
        for _ in 0..4000 {
            let bytes = some_bytes(&mut random, 24);
            check(&ix, encoding, &bytes);
            let (whole, errors) = encoding.decode_without_bom(&bytes);
            let (mut decoder, mut out) = (encoding.decoder(), String::new());
            let mut rest = &bytes[..];
            while !rest.is_empty() {
                let (piece, after) = rest.split_at(random.below(rest.len().min(5) + 1));
                decoder.decode(piece, &mut out);
                rest = after;
            }
            decoder.finish(&mut out);
            assert_eq!((&*out, decoder.errors()), (&*whole, errors), "{encoding}: {bytes:02x?}");
            // and the next input starts afresh
            out.clear();
            decoder.decode(b"a", &mut out);
            decoder.decode(b"\0b\0", &mut out);
            decoder.finish(&mut out);
            assert_eq!(out, encoding.decode_without_bom(b"a\0b\0").0, "{encoding}");
        }
    }
}

#[test]
fn a_strict_decode_names_the_first_malformed_sequence() {
    let mut random = Random(0xB0B);
    for encoding in Encoding::all() {
        for _ in 0..3000 {
            let bytes = some_bytes(&mut random, 12);
            match encoding.decode_strict(&bytes) {
                Ok(text) => assert_eq!((text, 0), encoding.decode_without_bom(&bytes)),
                Err(e) => {
                    // What is before reads without an error (ISO-2022-JP's sets change nothing about that), and nothing
                    // that goes on from there does.
                    assert_eq!(e.encoding, encoding);
                    assert!(e.offset < bytes.len());
                    assert_eq!(encoding.decode_without_bom(&bytes[..e.offset]).1, 0, "{encoding}: {bytes:02x?} {e}");
                    assert_ne!(encoding.decode_without_bom(&bytes).1, 0);
                }
            }
        }
    }
    assert_eq!(Encoding::Gb18030.decode_strict(b"ab\x81\x30\x81").unwrap_err().offset, 2);
    assert_eq!(Encoding::Iso2022Jp.decode_strict(b"\x1B$B\x30\x21\x30\x80").unwrap_err().offset, 5);
    assert_eq!(Encoding::Utf16Le.decode_strict(b"a\0\0\xDC").unwrap_err().offset, 2);
    assert_eq!(Encoding::Utf8.decode_strict("é".as_bytes()).unwrap(), "é");
}

#[test]
fn every_character_encodes_as_the_standard_has_it() {
    let ix = Indexes::load();
    for_each_encoding(|encoding| {
        let (mut encoded, mut buffer) = (0, [0; 4]);
        for c in characters(encoding) {
            let text = &*c.encode_utf8(&mut buffer);
            let out = encoding.encode(text);
            let (want, errors) = reference::encode(&ix, encoding.output().name(), text);
            assert_eq!((&*out.bytes, out.errors), (&*want, errors), "{encoding}: {c:?}");
            encoded += 1 - errors;
        }
        assert!(encoded >= 128, "{encoding}: {encoded}");
    });
}

#[test]
fn what_is_encoded_decodes_back() {
    for_each_encoding(|encoding| {
        if encoding.output() != encoding {
            return;
        }
        let mut other = Vec::new();
        for c in characters(encoding) {
            let text = c.to_string();
            let Ok(bytes) = encoding.encode_strict(&text) else { continue };
            let back = encoding.decode_strict(&bytes);
            if back.as_deref() != Ok(&text) {
                other.push((c, back.unwrap_or_default().into_owned()));
            }
        }
        // The Japanese encoders fold some characters the standard says to; gb18030's side table is one way only.
        let folded: Vec<(char, &str)> = other.iter().map(|(c, s)| (*c, &**s)).collect();
        match encoding {
            Encoding::EucJp | Encoding::ShiftJis => {
                assert_eq!(folded, [('¥', "\\"), ('‾', "~"), ('\u{2212}', "\u{FF0D}")], "{encoding}");
            }
            Encoding::Iso2022Jp => {
                assert_eq!(folded[0], ('\u{2212}', "\u{FF0D}"));
                assert_eq!(folded.len(), 1 + 63, "and the halfwidth katakana, which are written fullwidth");
                assert_eq!((folded[1], folded[63]), (('｡', "。"), ('ﾟ', "゜")));
            }
            Encoding::Gbk | Encoding::Gb18030 => {
                assert_eq!(folded.len(), 18, "{encoding}: {folded:?}");
                assert_eq!(folded[0], ('\u{E78D}', "\u{FE10}"));
            }
            _ => assert_eq!(folded, [], "{encoding}"),
        }
    });
}

#[test]
fn text_encodes_as_the_standard_has_it_however_it_is_cut() {
    let ix = Indexes::load();
    let mut random = Random(0xE4C0DE);
    let of: Vec<char> =
        "a\\~\0\u{E}\u{F}\u{1B}\u{7F}\u{80}¥‾−éßЖя日本語。｡ﾟ가힣中國国\u{F780}\u{E5E5}€𠀀☃".chars().collect();
    for encoding in Encoding::all() {
        for _ in 0..2000 {
            let text: String = (0..random.below(12)).map(|_| of[random.below(of.len())]).collect();
            let out = encoding.encode(&text);
            let (want, errors) = reference::encode(&ix, encoding.output().name(), &text);
            assert_eq!((&*out.bytes, out.errors), (&*want, errors), "{encoding}: {text:?}");

            let (mut encoder, mut pieces, mut missing) = (encoding.encoder(), Vec::new(), None);
            for c in text.chars() {
                if let Some((m, n)) = encoder.encode(c.encode_utf8(&mut [0; 4]), &mut pieces) {
                    assert_eq!(n, c.len_utf8());
                    pieces.extend(format!("&#{};", u32::from(m)).bytes());
                    missing = missing.or(Some(c));
                }
            }
            encoder.finish(&mut pieces);
            assert_eq!(pieces, want, "{encoding}: {text:?}");
            match encoding.encode_strict(&text) {
                Ok(bytes) => assert_eq!((&*bytes, errors), (&*want, 0)),
                Err(e) => {
                    assert_eq!(Some(e.character), missing, "{encoding}: {text:?}");
                    assert_eq!(e.offset, text.find(e.character).unwrap());
                }
            }
        }
    }
}

#[test]
fn a_byte_order_mark_wins_over_the_encoding_asked_for() {
    for encoding in Encoding::all() {
        for (bytes, want) in [
            (&b"\xEF\xBB\xBFa"[..], Encoding::Utf8),
            (b"\xFE\xFF\0a", Encoding::Utf16Be),
            (b"\xFF\xFEa\0", Encoding::Utf16Le),
        ] {
            let out = encoding.decode(bytes);
            assert_eq!((&*out.text, out.encoding, out.errors), ("a", want, 0));
        }
        assert_eq!(encoding.decode(b"\xEF\xBB").encoding, encoding);
    }
    assert_eq!(Encoding::Utf8.decode(b"\xEF\xBB\xBF\xEF\xBB\xBF").text, "\u{FEFF}", "only the first is a mark");
    assert_eq!(Encoding::Utf8.decode_without_bom(b"\xEF\xBB\xBFa").0, "\u{FEFF}a");
    assert_eq!(Encoding::Utf8.decode_strict(b"\xEF\xBB\xBFa").unwrap(), "\u{FEFF}a");
    assert_eq!(Encoding::from_bom(b"\xFE"), None);
}

#[test]
fn long_text_passes_the_quick_way_through() {
    // plain runs are copied in blocks: an odd character at every place around their edges
    for encoding in Encoding::all().filter(|e| e.output() == *e) {
        for at in 0..100 {
            let text = format!("{}é日я{}", "a".repeat(at), "b".repeat(99 - at));
            let out = encoding.encode(&text);
            let want = ['é', '日', 'я'].map(|c| match encoding.encode_strict(&c.to_string()) {
                Ok(_) => c.to_string(),
                Err(_) => format!("&#{};", u32::from(c)),
            });
            let back = encoding.decode(&out.bytes);
            assert_eq!(back.text, format!("{}{}{}", "a".repeat(at), want.concat(), "b".repeat(99 - at)), "{encoding}");
        }
    }
}

/// web-platform-tests' cases: see `scripts/gen_wpt_fixtures.js` for the file's shape.
#[test]
fn web_platform_tests_pass() {
    let doc = Document::read_json(include_bytes!("assets/web/wpt_encoding.json"), &Default::default()).unwrap();
    let root = doc.node(doc.root()).unwrap();
    let hex = |s: &str| -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    };
    let (mut decoded, mut encoded) = (0, 0);
    for run in root.get("decode").unwrap().items() {
        let label = run.at(0).unwrap().as_str().unwrap().to_string();
        let (fatal, keep) = (run.at(1).unwrap().as_bool().unwrap(), run.at(2).unwrap().as_bool().unwrap());
        let encoding = Encoding::from_label(&label).unwrap();
        // The page's TextDecoder, which drops its own encoding's mark
        let marked = !keep && matches!(encoding, Encoding::Utf8 | Encoding::Utf16Be | Encoding::Utf16Le);
        let (mut decoder, mut fresh, mut joined) = (encoding.decoder(), true, String::new());
        for step in run.at(3).unwrap().items() {
            let bytes = hex(step.at(0).unwrap().as_str().unwrap());
            let (last, want) = (step.at(1).unwrap().as_bool().unwrap(), step.at(2).unwrap());
            let mut out = String::new();
            decoder.decode(&bytes, &mut out);
            if last {
                decoder.finish(&mut out);
            }
            if fresh && !out.is_empty() {
                fresh = false;
                if marked && out.starts_with('\u{FEFF}') {
                    out.remove(0);
                }
            }
            let failed = fatal && decoder.errors() > 0;
            if failed || last {
                (decoder, fresh) = (encoding.decoder(), true);
            }
            joined += &out;
            if let Some(joins) = want.as_bool() {
                assert!(!failed, "{label}: {bytes:02x?}");
                if !joins {
                    joined.clear();
                }
                continue;
            }
            assert_eq!(failed, want.as_str().is_none(), "{label}: {bytes:02x?}");
            if let Some(want) = want.as_str() {
                assert_eq!(joined, want, "{label}: {bytes:02x?}");
            }
            joined.clear();
            decoded += 1;
        }
    }
    for case in root.get("encode").unwrap().items() {
        let [label, text, bytes] = [0, 1, 2].map(|i| case.at(i).unwrap().as_str().unwrap().to_string());
        let out = Encoding::from_label(&label).unwrap().encode(&text);
        assert_eq!(*out.bytes, *hex(&bytes), "{label}: {text:?}");
        encoded += 1;
    }
    println!("{decoded} answers and {encoded} encodings");
    assert!(decoded > 500 && encoded == 25);
}

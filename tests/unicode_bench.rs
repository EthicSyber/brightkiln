//! Speed of `brightkiln::unicode` (grapheme clusters, cell widths, line breaks, word segments, normal forms) on about 1 MB of mixed text (Latin with accents, Greek, Cyrillic, CJK, Hangul,
//! Devanagari conjuncts, Arabic, emoji with skin tones, ZWJ sequences and flags, CR LF line ends):
//! `cargo test --release --no-default-features --test unicode_bench -- --ignored --nocapture`.
//! Each row gives the best of 5 runs (ms and MB/s) and an FNV-1a of what it computed (each boundary's offset, or
//! each width), which must stay the same while the tables and the rules do.
use brightkiln::unicode::{
    cluster_width, find, grapheme_indices, is_nfc, is_word_like, line_breaks, nfc, nfd, prev_grapheme_boundary,
    prev_word_boundary, str_width, word_segment_indices, AmbiguousWidth, BreakKind, FindOptions,
};
use std::borrow::Cow;
use std::time::Instant;

const PIECES: &[&str] = &[
    "The quick brown fox jumps over the lazy dog. ",
    "Ça déjà été réglé, naïve façade, cœur. ",
    "Ελληνικά γράμματα και λέξεις. ",
    "Русский текст для проверки. ",
    "日本語の文章を、ここに書きます。",
    "漢字と中文的混合文本。",
    "한국어 문장을 씁니다. ",
    "\u{1100}\u{1161}\u{11A8}\u{1100}\u{1161} ",
    "क्षत्रिय और हिन्दी भाषा। ",
    "العربية نص قصير. ",
    "👋🏽 👨‍👩‍👧‍👦 🇫🇷🇯🇵 ❤️‍🔥 1️⃣ ",
    "e\u{301}\u{302}\u{303} ",
    "\r\n",
];

fn mixed_text(bytes: usize) -> String {
    let mut s = String::with_capacity(bytes + 64);
    let mut x = 0x2545_F491u32;
    while s.len() < bytes {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        s.push_str(PIECES[(x >> 16) as usize % PIECES.len()]);
    }
    s
}

struct Fnv(u64);

impl Fnv {
    fn add(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

fn row(name: &str, bytes: usize, mut f: impl FnMut() -> u64) {
    let mut best = f64::MAX;
    let mut hash = 0;
    for _ in 0..5 {
        let t = Instant::now();
        hash = f();
        best = best.min(t.elapsed().as_secs_f64());
    }
    let mb = bytes as f64 / 1e6;
    println!("{name:<24} {:>8.2} ms {:>8.1} MB/s  fnv {hash:016x}", best * 1e3, mb / best);
}

#[test]
#[ignore]
fn unicode_bench() {
    let text = mixed_text(1 << 20);
    let n = text.len();
    row("graphemes_mixed", n, || {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        for (i, _) in grapheme_indices(&text) {
            h.add(i as u64);
        }
        h.0
    });
    row("cluster_widths_mixed", n, || {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        for (_, g) in grapheme_indices(&text) {
            h.add(u64::from(cluster_width(g, AmbiguousWidth::Narrow)));
        }
        h.add(str_width(&text, AmbiguousWidth::Wide) as u64);
        h.0
    });
    row("line_breaks_mixed", n, || {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        for b in line_breaks(&text) {
            h.add(((b.offset as u64) << 1) | u64::from(b.kind == BreakKind::Mandatory));
        }
        h.0
    });
    row("word_segments_mixed", n, || {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        for (i, w) in word_segment_indices(&text) {
            h.add(((i as u64) << 1) | u64::from(is_word_like(w)));
        }
        h.0
    });
    for (name, f) in [("nfc_mixed", nfc as fn(&str) -> Cow<str>), ("nfd_mixed", nfd)] {
        row(name, n, || {
            let mut h = Fnv(0xcbf2_9ce4_8422_2325);
            f(&text).bytes().for_each(|b| h.add(u64::from(b)));
            h.0
        });
    }
    let (ignore, exact) = (FindOptions::default(), FindOptions { match_case: true, whole_word: true });
    for (name, q, o) in
        [("find_mixed", "ΛΈΞΕΙΣ", ignore), ("find_word_mixed", "dog", exact), ("find_e_mixed", "e", ignore)]
    {
        row(name, n, || {
            let mut h = Fnv(0xcbf2_9ce4_8422_2325);
            find(&text, q, o).for_each(|r| h.add(r.end as u64));
            h.0
        });
    }
    row("is_nfc_ascii", n, || u64::from(is_nfc(&"plain text ".repeat(n / 11))));
    // Walking backwards, as a cursor moving left does (the first 64 KB: each step restarts from a safe point).
    let part = &text[..text.floor_char_boundary(64 << 10)];
    row("prev_boundary_64k", part.len(), || {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        let mut i = part.len();
        while i > 0 {
            i = prev_grapheme_boundary(part, i);
            h.add(i as u64);
        }
        h.0
    });
    row("prev_word_boundary_64k", part.len(), || {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        let mut i = part.len();
        while i > 0 {
            i = prev_word_boundary(part, i);
            h.add(i as u64);
        }
        h.0
    });
}

//! Speed of `brightkiln::text` layout on a long mixed paragraph (Latin with accents, Greek, Cyrillic, CJK, emoji
//! with skin tones and ZWJ sequences, about 256 KB, no line breaks) with bk_sans and DejaVu Sans (Greek and
//! Cyrillic fall back to DejaVu Sans until bk_sans has them; CJK and emoji show `.notdef`):
//! `cargo test --release --no-default-features --test text_bench -- --ignored --nocapture`.
//! Each row gives the best of 5 runs (ms and MB/s) and an FNV-1a of what it computed (line ranges and glyph
//! positions' bits), which must stay the same while the layout's rules do.
use brightkiln::text::{Align, FontSet, Layout, LayoutOptions, RichText, Style};
use std::time::Instant;

const PIECES: &[&str] = &[
    "The quick brown fox jumps over the lazy dog. ",
    "Ça déjà été réglé, naïve façade, cœur. ",
    "Ελληνικά γράμματα και λέξεις. ",
    "Русский текст для проверки. ",
    "日本語の文章を、ここに書きます。",
    "漢字と中文的混合文本。",
    "👋🏽 👨‍👩‍👧‍👦 ❤️‍🔥 ",
];

fn paragraph(bytes: usize) -> String {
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

fn hash(l: &Layout) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    for line in l.lines() {
        h.add(line.range.end as u64);
        h.add(u64::from(line.baseline.to_bits()));
    }
    for g in l.glyphs() {
        h.add(u64::from(g.x.to_bits()) << 16 | u64::from(g.glyph.0));
    }
    h.0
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
fn text_bench() {
    let mut set = FontSet::new();
    set.add_bytes(include_bytes!("assets/DejaVuSans.ttf")).expect("DejaVu Sans");
    assert!(set.push_fallback("DejaVu Sans"));
    let text = RichText::new(&paragraph(256 << 10), Style::new().size_px(16.0));
    let n = text.text().len();
    row("shape_mixed", n, || {
        let s = set.shape(&text);
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        for r in &s.runs {
            h.add(r.range.end as u64);
            for g in &r.glyphs {
                h.add(u64::from(g.advance.to_bits()) << 16 | u64::from(g.glyph.0));
            }
        }
        h.0
    });
    row("layout_600px_mixed", n, || hash(&set.layout(&text, &LayoutOptions::new().width(600.0))));
    row("layout_justify_mixed", n, || {
        hash(&set.layout(&text, &LayoutOptions::new().width(600.0).align(Align::Justify)))
    });
    row("layout_no_width_mixed", n, || hash(&set.layout(&text, &LayoutOptions::new())));
    let mut l = set.layout(&text, &LayoutOptions::new());
    row("relayout_300px_mixed", n, || {
        l.relayout(&set, &LayoutOptions::new().width(300.0));
        hash(&l)
    });
}

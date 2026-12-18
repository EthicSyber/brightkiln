//! Speed of `brightkiln::text` layout on a long mixed paragraph (Latin with accents, Greek, Cyrillic, CJK, emoji
//! with skin tones and ZWJ sequences, about 256 KB, no line breaks) with bk_sans and DejaVu Sans (bk_sans draws the
//! Latin, Greek and Cyrillic since 0.35; CJK and emoji show `.notdef`):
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

/// Text fields on layouts (0.35): typing into a 1 MB single line (each keystroke reshapes the line), and a
/// wrapped text area of 10 MB (lines of about 100 bytes) taking a new width (every line laid out again, most not
/// cached). Rows hash the caret, the row count and what is drawn. 4c2b2: a caret blink (a step showing or hiding
/// the caret, then the frame drawn) in both, and typing into the 10 MB area; the 10 MB area estimates the rows of
/// lines far from the view, so a new width lays out only the cached lines and those near the view. 0.36 2b3: the
/// 1 MB line is laid out in chunks, so a keystroke shapes about 4 KiB of it (where it reshaped the whole line); rows
/// for a composition in the wrapped line, the line taking a new width, and typing into a 1 MB line holding tabs.
/// `cargo test --release --no-default-features --test text_bench -- --ignored --nocapture editor_bench`.
#[test]
#[ignore]
fn editor_bench() {
    use brightkiln::ui::{DrawCmd, Size, Ui};
    let draw_hash = |ui: &mut Ui| {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        for c in ui.draw_list() {
            if let DrawCmd::Layout { x, y, layout, lines, .. } = c {
                h.add((*x as u64) << 32 | (*y as u32) as u64);
                h.add(lines.end as u64);
                h.add(layout.text().len() as u64);
            }
        }
        h.0
    };
    // With the rectangles too (the caret).
    let rects = |ui: &mut Ui| ui.draw_list().iter().filter(|c| matches!(c, DrawCmd::Rect { .. })).count() as u64;
    // One line of 1 MB: a keystroke in its middle, then the frame drawn.
    let line = paragraph(1 << 20).replace('\n', " ");
    let mut ui = Ui::new(800, 400);
    let t = ui.add_text_area(ui.root(), &line).unwrap();
    ui.set_size(t, Size::Fixed(780.0), Size::Fixed(380.0)).unwrap();
    ui.focus(t).unwrap();
    // (A byte offset on a character boundary: offsets inside one are refused since 0.36 2a.)
    let mid = ui.text(t).unwrap().floor_char_boundary(ui.text_len(t).unwrap() / 2);
    ui.set_text_selection(t, mid, mid).unwrap();
    ui.draw_list();
    row("editor_type_1mb_line", line.len(), || {
        ui.type_text("x");
        let h = draw_hash(&mut ui);
        h ^ ui.caret(t).unwrap() as u64
    });
    // The same line wrapped: a keystroke reshapes and rows the line again.
    ui.set_wrap(t, true).unwrap();
    ui.draw_list();
    row("editor_type_1mb_wrapped", line.len(), || {
        ui.type_text("x");
        draw_hash(&mut ui) ^ ui.caret(t).unwrap() as u64
    });
    // A blink: each step of half a second shows or hides the caret.
    row("editor_blink_1mb_wrapped", line.len(), || {
        ui.step(0.5).unwrap();
        draw_hash(&mut ui) ^ rects(&mut ui)
    });
    // 0.36 2b3: an IME composition in the 1 MB wrapped line (the composed line keeps the other chunks), and the line
    // taking a new width (its chunks cut again where the new rows start).
    row("editor_compose_1mb_wrapped", line.len(), || {
        ui.ime_preedit("日本", None);
        let h = draw_hash(&mut ui);
        ui.ime_cancel();
        h ^ draw_hash(&mut ui)
    });
    let mut w = 780.0;
    row("editor_resize_1mb_line", line.len(), || {
        w = if w == 780.0 { 600.0 } else { 780.0 };
        ui.set_size(t, Size::Fixed(w), Size::Fixed(380.0)).unwrap();
        draw_hash(&mut ui)
    });
    // One line of 1 MB with a tab every 100 bytes or so, not wrapped: a keystroke moves the chunks after it and lays
    // out again (without shaping) the first one holding a tab.
    let tabbed: String = line.char_indices().map(|(i, c)| if c == ' ' && i % 97 < 6 { '\t' } else { c }).collect();
    let mut ui = Ui::new(800, 400);
    let t = ui.add_text_area(ui.root(), &tabbed).unwrap();
    ui.set_size(t, Size::Fixed(780.0), Size::Fixed(380.0)).unwrap();
    ui.focus(t).unwrap();
    let mid = ui.text_len(t).unwrap() / 2;
    let mid = tabbed.floor_char_boundary(mid);
    ui.set_text_selection(t, mid, mid).unwrap();
    ui.draw_list();
    row("editor_type_1mb_tabs", tabbed.len(), || {
        ui.type_text("x");
        draw_hash(&mut ui) ^ ui.caret(t).unwrap() as u64
    });
    // 10 MB in lines, wrapped: a new width.
    let para = paragraph(10 << 20);
    let mut text = String::with_capacity(para.len() + para.len() / 90);
    for (i, ch) in para.chars().enumerate() {
        text.push(ch);
        if i % 90 == 89 {
            text.push('\n');
        }
    }
    let mut ui = Ui::new(800, 400);
    let t = ui.add_text_area(ui.root(), &text).unwrap();
    ui.set_size(t, Size::Fixed(780.0), Size::Fixed(380.0)).unwrap();
    ui.set_wrap(t, true).unwrap();
    ui.draw_list();
    let mut w = 780.0;
    row("editor_resize_10mb", text.len(), || {
        w = if w == 780.0 { 600.0 } else { 780.0 };
        ui.set_size(t, Size::Fixed(w), Size::Fixed(380.0)).unwrap();
        draw_hash(&mut ui) ^ ui.scroll_content_size(t).unwrap().1 as u64
    });
    ui.focus(t).unwrap();
    // (A byte offset on a character boundary: offsets inside one are refused since 0.36 2a.)
    let mid = ui.text(t).unwrap().floor_char_boundary(ui.text_len(t).unwrap() / 2);
    ui.set_text_selection(t, mid, mid).unwrap();
    ui.draw_list();
    row("editor_type_10mb_wrapped", text.len(), || {
        ui.type_text("x");
        draw_hash(&mut ui) ^ ui.caret(t).unwrap() as u64
    });
    row("editor_blink_10mb_wrapped", text.len(), || {
        ui.step(0.5).unwrap();
        draw_hash(&mut ui) ^ rects(&mut ui)
    });
}

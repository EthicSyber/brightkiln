#![no_main]
//! Long lines in chunks against whole ones (0.36), differential: two text areas get the same fuzzed text and
//! the same fuzzed steps, one laying lines of more than a fuzzed few dozen bytes out in chunks of a fuzzed size
//! (`ui::set_text_chunks`), the other laying every line out whole. Steps: typing (words, tabs, long words, line
//! breaks, long pastes), deleting, keys moving through rows, clicks at the same place in the text, selections,
//! styling a range (rich areas), wrapping on and off, widths and alignments, IME compositions committed or not,
//! undo and redo, and searches (0.36: their matches underlaid, one selected). After every step both are laid out and drawn, and they must agree: the text, the selection and
//! the caret's affinity, the scrolling (lines that do not wrap: within a pixel, their widths being summed in another
//! order), the glyphs drawn well inside the view found in the other's (within a 32nd of a pixel along x, a pixel
//! without wrapping, and half a pixel down), and the rectangles drawn there (selection, caret, composition; those touching along a row joined, within a
//! pixel). The chunked area also passes its own checks (`Ui::check_text_field`, which compares each chunked line's
//! rows, tops, height and width with the line laid out whole).

use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::text::{Align, RichText, Style};
use brightkiln::ui::{set_text_chunks, DrawCmd, Edges, FindOptions, Size, Ui, WidgetId};
use brightkiln::{Color, Rect};
use libfuzzer_sys::fuzz_target;

const WORDS: [&str; 12] = [
    "alpha ",
    "be",
    "e\u{301}",
    "\t",
    "zeta-eta ",
    "\n",
    "θθθθθθθθθθθθθθθθθθθθθθθθ",
    "  ",
    "(quoted) ",
    "42.5 ",
    "日本語",
    "👍🏽 ",
];

/// A fuzzed line of about `n` bytes from the words.
fn line(b: &[u8], n: usize) -> String {
    let mut out = String::new();
    let mut i = 0;
    while out.len() < n {
        let w = WORDS[b.get(i % b.len().max(1)).copied().unwrap_or(0) as usize % WORDS.len()];
        // (A line holds no line break: a space in its place.)
        out.push_str(if w == "\n" { " " } else { w });
        i += 1;
    }
    out
}

/// The glyphs drawn in the view (x and baseline in 64ths of a pixel, glyph) and the rectangles there (but those
/// of colour `skip`).
fn drawn(ui: &mut Ui, v: Rect, skip: Option<Color>) -> (Vec<(i64, i64, u16)>, Vec<Rect>) {
    let (mut glyphs, mut rects): (Vec<(i64, i64, u16)>, Vec<Rect>) = (Vec::new(), Vec::new());
    for c in ui.draw_list() {
        match c {
            DrawCmd::Layout { x, y, layout, lines, .. } => {
                for g in layout.glyphs().iter().filter(|g| lines.contains(&g.line)) {
                    let gx = ((*x as f32 + g.x) * 64.0).round() as i64;
                    let gy = ((*y as f32 + g.baseline) * 64.0).round() as i64;
                    if gx >= i64::from(v.x - 2) * 64 && gx < i64::from(v.x + v.w + 2) * 64 {
                        glyphs.push((gy, gx, g.glyph.0));
                    }
                }
            }
            DrawCmd::Rect { rect, color } if Some(*color) != skip => {
                // Well inside the view (lines that do not wrap may sit a pixel apart at its edges).
                let (x0, x1) = (rect.x.max(v.x + 2), (rect.x + rect.w).min(v.x + v.w - 2));
                // (Inside the view: not the scroll bars, whose thumbs follow widths a pixel apart.)
                let (y0, y1) = (rect.y.max(v.y), (rect.y + rect.h).min(v.y + v.h));
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                match rects.last_mut() {
                    Some(o) if o.y == rect.y && o.h == rect.h && (o.x + o.w - x0).abs() <= 1 => o.w = x1 - o.x,
                    _ => rects.push(Rect { x: x0, y: rect.y, w: x1 - x0, h: rect.h }),
                }
            }
            _ => {}
        }
    }
    (glyphs, rects)
}

/// Each glyph of `a` well inside the view (`inner`, x in 64ths of a pixel) found in `b` (each once), within `tol`
/// 64ths along x and half a pixel down.
fn glyphs_found(a: &[(i64, i64, u16)], b: &[(i64, i64, u16)], inner: (i64, i64), tol: i64) -> bool {
    let mut used = vec![false; b.len()];
    a.iter().filter(|p| p.1 >= inner.0 && p.1 < inner.1).all(|p| {
        let found = b
            .iter()
            .enumerate()
            .position(|(i, q)| !used[i] && (p.0 - q.0).abs() <= 32 && p.2 == q.2 && (p.1 - q.1).abs() <= tol);
        found.map(|i| used[i] = true).is_some()
    })
}

fn make(text: &str, rich: bool, wrap: bool, chunks: Option<(usize, usize)>) -> (Ui, WidgetId) {
    set_text_chunks(chunks.map_or(usize::MAX, |c| c.0), chunks.map_or(0, |c| c.1));
    let mut ui = Ui::new(400, 300);
    let a = if rich {
        let mut r = RichText::plain(text);
        let n = text.len();
        if n > 40 {
            let s = text.floor_char_boundary(n / 3);
            let e = text.floor_char_boundary(n / 3 + 20);
            r.push_span(s..e, Style::new().size_px(30.0)).unwrap();
        }
        ui.add_rich_text_area(ui.root(), &r).unwrap()
    } else {
        ui.add_text_area(ui.root(), text).unwrap()
    };
    set_text_chunks(0, 0);
    ui.set_size(a, Size::Fixed(170.0), Size::Fixed(120.0)).unwrap();
    ui.set_padding(a, Some(Edges::ZERO)).unwrap();
    ui.set_wrap(a, wrap).unwrap();
    ui.focus(a).unwrap();
    ui.set_text_selection(a, 0, 0).unwrap();
    ui.layout();
    ui.draw_list();
    (ui, a)
}

fn key(ui: &mut Ui, code: i32, mods: Mods) {
    ui.key(code, true, mods);
    ui.key(code, false, mods);
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 6 {
        return;
    }
    let (wrap, rich) = (data[0] & 1 != 0, data[0] & 2 != 0);
    let above = 24 + usize::from(data[1] % 100);
    let size = 4 + usize::from(data[2] % 60);
    let n = usize::from(data[3]) * 4 + 40;
    let split = 6.min(data.len());
    let text = format!("{}\nshort\n{}", line(&data[4..split], n), line(&data[split..], n / 3));
    let (mut c, a) = make(&text, rich, wrap, Some((above, size)));
    let (mut w, b) = make(&text, rich, wrap, None);
    for (i, step) in data[split..].chunks(4).take(200).enumerate() {
        let g = |k: usize| step.get(k).copied().unwrap_or(0);
        let v = usize::from(g(1)) | usize::from(g(2)) << 8 | usize::from(g(3)) << 16;
        let mods = Mods::from_bits(u32::from(g(2) & 15)).unwrap_or(Mods::NONE);
        let text_x = w.scroll_offset(b).unwrap().0;
        for (ui, id) in [(&mut c, a), (&mut w, b)] {
            match g(0) % 12 {
                0..=3 => {
                    let keys =
                        [BK_K_LEFT, BK_K_RIGHT, BK_K_UP, BK_K_DOWN, BK_K_HOME, BK_K_END, BK_K_PAGEUP, BK_K_PAGEDOWN];
                    key(ui, keys[v % keys.len()], mods);
                }
                4 | 5 => {
                    ui.type_text(WORDS[v % WORDS.len()]);
                }
                6 => key(ui, if v & 1 == 0 { BK_K_BACKSPACE } else { BK_K_DELETE }, mods),
                7 => {
                    // At the same place in the text (lines that do not wrap may scroll a pixel apart).
                    let r = ui.rect(id).unwrap();
                    let tx = (v % 170) as f32 + text_x;
                    let x = r.x + (tx - ui.scroll_offset(id).unwrap().0).round() as i32;
                    let y = r.y + ((v >> 8) % 120) as i32;
                    ui.pointer_button(1, true, x, y);
                    ui.pointer_button(1, false, x, y);
                    ui.focus(id).unwrap();
                }
                8 => {
                    let t = ui.text(id).unwrap().to_string();
                    let (p, q) =
                        (t.floor_char_boundary(v % (t.len() + 1)), t.floor_char_boundary((v >> 9) % (t.len() + 1)));
                    ui.set_text_selection(id, p, q).unwrap();
                    if rich && v & 0x100 != 0 {
                        let st = Style::new().size_px(10.0 + (v % 30) as f32);
                        ui.apply_text_style(id, p.min(q), p.max(q), &st).unwrap();
                    }
                }
                9 => {
                    let wd = 40.0 + (v % 250) as f32;
                    ui.set_size(id, Size::Fixed(wd), Size::Fixed(120.0)).unwrap();
                    ui.set_text_align(id, [Align::Start, Align::End, Align::Center, Align::Justify][(v >> 10) % 4])
                        .unwrap();
                    if v & 0x10000 != 0 {
                        let q = ["a", "E", "eta z", "θθ", " ", "é", "\n"][(v >> 17) % 7];
                        let o = FindOptions { match_case: v & 0x100000 != 0, whole_word: v & 0x200000 != 0 };
                        ui.set_find(id, q, o).unwrap();
                        ui.find_next(id, v & 0x400000 == 0).unwrap();
                    }
                    if v & 0x8000 != 0 {
                        ui.set_wrap(id, ui.wrap(id) != Some(true)).unwrap();
                    }
                }
                10 => match v % 4 {
                    0 => {
                        ui.ime_preedit(["ab", "日本", "x y z", "\t"][(v >> 2) % 4], None);
                    }
                    1 => {
                        ui.ime_commit("ok");
                    }
                    2 => {
                        ui.ime_cancel();
                    }
                    _ => key(ui, BK_K_Z, Mods::CTRL | if v & 4 == 0 { Mods::NONE } else { Mods::SHIFT }),
                },
                _ => {
                    if v & 1 == 0 {
                        ui.type_text(&line(step, 50 + (v >> 1) % 300));
                    } else {
                        key(ui, BK_K_HOME, Mods::SHIFT);
                        key(ui, BK_K_BACKSPACE, Mods::NONE);
                    }
                }
            }
            ui.layout();
            ui.draw_list();
        }
        let what = format!("step {i} ({})", g(0) % 12);
        assert_eq!(c.text(a), w.text(b), "{what}");
        assert_eq!(c.text_selection(a), w.text_selection(b), "{what}");
        let (sc, sw) = (c.scroll_offset(a).unwrap(), w.scroll_offset(b).unwrap());
        let wrapping = c.wrap(a) == Some(true);
        let tol = if wrapping { 0.6 } else { 1.01 };
        assert!((sc.0 - sw.0).abs() < tol && (sc.1 - sw.1).abs() < 0.6, "{what}: scrolled {sc:?} and {sw:?}");
        // The area less room for its scroll bars.
        let r = c.rect(a).unwrap();
        let view = Rect { x: r.x, y: r.y, w: r.w - 20, h: r.h - 20 };
        // (Lines that do not wrap may sit a pixel apart: the many small rectangles of a search at the view's edges
        // would fall in on one side only.)
        let skip = (!wrapping).then(|| c.theme().find_match);
        let (gc, rc) = drawn(&mut c, view, skip);
        let (gw, rw) = drawn(&mut w, view, skip);
        assert_eq!(c.find_status(a), w.find_status(b), "{what}");
        let (inner, tol) =
            ((i64::from(view.x + 2) * 64, i64::from(view.x + view.w - 2) * 64), if wrapping { 2 } else { 66 });
        let same = glyphs_found(&gc, &gw, inner, tol) && glyphs_found(&gw, &gc, inner, tol);
        assert!(same, "{what}: glyphs differ\n{gc:?}\n{gw:?}");
        assert_eq!(rc.len(), rw.len(), "{what}: rectangles {rc:?} {rw:?}");
        for (p, q) in rc.iter().zip(&rw) {
            assert!(
                (p.x - q.x).abs() <= 1 && p.y == q.y && (p.w - q.w).abs() <= 1 && p.h == q.h,
                "{what}: {p:?} {q:?}"
            );
        }
        if let Err(m) = c.check_text_field(a) {
            panic!("{what}: {m}");
        }
    }
});

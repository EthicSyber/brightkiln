//! Text inputs and areas on layouts (0.35 4c2b1).

use super::super::super::{Edges, Size, Ui, WidgetId};
use super::*;
use crate::actions::Mods;
use crate::keys::*;

const TEXT: &str = "The quick brown fox jumps over the lazy dog and keeps on running";

/// A focused text area `w` x `h` logical pixels (no padding), with `text`, wrapping or not.
fn area(text: &str, w: f32, h: f32, wrap: bool) -> (Ui, WidgetId) {
    let mut ui = Ui::new(600, 400);
    let a = ui.add_text_area(ui.root(), text).unwrap();
    ui.set_size(a, Size::Fixed(w), Size::Fixed(h)).unwrap();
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

fn ed(ui: &Ui, id: WidgetId) -> &TextEditor {
    ui.editor(id).unwrap()
}

/// The caret's rectangle at the last draw.
fn caret(ui: &mut Ui, id: WidgetId) -> Rect {
    ui.draw_list();
    ed(ui, id).caret_rect.unwrap()
}

/// The layout commands drawn: (y, lines, text of those lines).
fn layouts(ui: &mut Ui) -> Vec<(i32, std::ops::Range<usize>, String)> {
    ui.draw_list()
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Layout { y, layout, lines, .. } => {
                let ls = &layout.lines()[lines.clone()];
                let t = &layout.text()[ls[0].range.start..ls[ls.len() - 1].range.end];
                Some((*y, lines.clone(), t.to_string()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn rows_are_the_layouts_lines() {
    let (mut ui, a) = area(&format!("{TEXT}\nsecond line\n\n{TEXT}"), 160.0, 300.0, true);
    let lh = ed(&ui, a).geo.lh;
    let l = layouts(&mut ui);
    assert_eq!(l.len(), 3, "the empty line draws nothing: {l:?}");
    let e = ed(&ui, a);
    assert!(e.line_rows(0).len() >= 3);
    assert_eq!(e.total_rows(), 2 * e.line_rows(0).len() + 2);
    // Each line's command starts at its first row.
    assert_eq!(l[1].0 - l[0].0, lh * e.line_rows(0).len() as i32);
    assert_eq!(l[0].2, TEXT);
    // Every row fits the wrap width.
    let lay = e.rows.lays[0].as_ref().unwrap().0.clone();
    assert!(lay.lines().iter().all(|r| r.x + r.width <= e.geo.wrap_w as f32 + 1e-3));
}

#[test]
fn end_and_home_on_wrapped_rows() {
    let (mut ui, a) = area(TEXT, 160.0, 200.0, true);
    let lh = ed(&ui, a).geo.lh;
    let first = caret(&mut ui, a);
    key(&mut ui, BK_K_END, Mods::NONE);
    let e = ed(&ui, a);
    let row1 = e.line_rows(0)[1] as usize;
    assert_eq!((e.caret, e.affinity), (row1, Affinity::Upstream), "after the hanging space, on the first row");
    let end = caret(&mut ui, a);
    assert_eq!(end.y, first.y, "still on the first row");
    assert!(end.x + end.w <= ed(&ui, a).geo.view.x + ed(&ui, a).geo.view.w, "kept inside the box");
    // Right from there: the same offset downstream would be the next row's start; the caret moves on a cluster.
    key(&mut ui, BK_K_RIGHT, Mods::NONE);
    assert_eq!(ed(&ui, a).caret, row1 + 1);
    assert_eq!(caret(&mut ui, a).y, first.y + lh);
    key(&mut ui, BK_K_HOME, Mods::NONE);
    let e = ed(&ui, a);
    assert_eq!((e.caret, e.affinity), (row1, Affinity::Downstream));
    let home = caret(&mut ui, a);
    assert_eq!((home.x, home.y), (first.x, first.y + lh));
    // Cmd+Right goes to the visual row's end too.
    key(&mut ui, BK_K_RIGHT, Mods::SUPER);
    let e = ed(&ui, a);
    assert_eq!(e.caret, e.line_rows(0)[2] as usize);
    assert_eq!(caret(&mut ui, a).y, first.y + lh);
}

#[test]
fn vertical_moves_keep_their_x_across_rows() {
    let (mut ui, a) = area(&format!("{TEXT}\nshort\n{TEXT}"), 160.0, 300.0, true);
    key(&mut ui, BK_K_RIGHT, Mods::NONE);
    key(&mut ui, BK_K_RIGHT, Mods::NONE);
    key(&mut ui, BK_K_RIGHT, Mods::NONE);
    let x0 = caret(&mut ui, a).x;
    let rows = ed(&ui, a).total_rows();
    let mut ys = vec![caret(&mut ui, a).y];
    for _ in 1..rows {
        key(&mut ui, BK_K_DOWN, Mods::NONE);
        let c = caret(&mut ui, a);
        ys.push(c.y);
        let line = ed(&ui, a).lc(ed(&ui, a).caret).0;
        if line != 1 {
            assert!((c.x - x0).abs() <= 6, "{} vs {x0}", c.x);
        }
    }
    assert!(ys.windows(2).all(|w| w[1] > w[0]), "one row at a time: {ys:?}");
    for _ in 1..rows {
        key(&mut ui, BK_K_UP, Mods::NONE);
    }
    assert_eq!(ed(&ui, a).caret, 3, "back where it started");
    // Past the first row: the start.
    key(&mut ui, BK_K_UP, Mods::NONE);
    assert_eq!(ed(&ui, a).caret, 0);
}

#[test]
fn clicks_past_a_wrapped_rows_end_land_upstream() {
    let (mut ui, a) = area(TEXT, 160.0, 200.0, true);
    let c = caret(&mut ui, a);
    let _ = ui.step(1.0);
    ui.pointer_button(1, true, c.x + 155, c.y + 2);
    ui.pointer_button(1, false, c.x + 155, c.y + 2);
    let e = ed(&ui, a);
    assert_eq!((e.caret, e.affinity), (e.line_rows(0)[1] as usize, Affinity::Upstream));
    assert_eq!(caret(&mut ui, a).y, c.y);
    // A triple click selects the whole hard line, every row of it.
    let e = ed(&ui, a);
    let _ = e;
    for _ in 0..3 {
        let _ = ui.step(0.01);
        ui.pointer_button(1, true, c.x + 5, c.y + 2 + 19);
        ui.pointer_button(1, false, c.x + 5, c.y + 2 + 19);
    }
    assert_eq!(ui.selected_text(a).as_deref(), Some(TEXT));
}

#[test]
fn the_composition_is_laid_out_inline() {
    let mut ui = Ui::new(400, 100);
    let t = ui.add_text_input(ui.root(), "abcdef").unwrap();
    ui.set_size(t, Size::Fixed(300.0), Size::Fit).unwrap();
    ui.focus(t).unwrap();
    ui.set_text_selection(t, 3, 3).unwrap();
    let before = caret(&mut ui, t);
    assert!(ui.ime_preedit("xyz", Some((0, 2))));
    let l = layouts(&mut ui);
    assert_eq!(l[0].2, "abcxyzdef");
    let cmds = ui.draw_list().to_vec();
    let after = caret(&mut ui, t);
    assert!(after.x > before.x, "the caret at the cursor's end, inside the composition");
    // Underlines: a thin one under the whole composition, a heavy one under its cursor part.
    let lines: Vec<Rect> = cmds
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Rect { rect, .. } if rect.y + rect.h == after.y + after.h && rect.w > 1 => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].x == lines[1].x && lines[1].w < lines[0].w && lines[1].h == 2 * lines[0].h);
    assert_eq!(ui.text(t), Some("abcdef"), "not in the text");
    ui.ime_commit("xy");
    assert_eq!(ui.text(t), Some("abcxydef"));
    assert_eq!(layouts(&mut ui)[0].2, "abcxydef");
}

#[test]
fn the_composition_in_a_wrapped_area_moves_its_rows() {
    let (mut ui, a) = area("abcdefgh", 120.0, 200.0, true);
    ui.set_text_selection(a, 4, 4).unwrap();
    assert_eq!(ed(&ui, a).total_rows(), 1);
    ui.ime_preedit("composition here", None);
    ui.layout();
    ui.draw_list();
    assert!(ed(&ui, a).total_rows() > 1, "the composition wraps");
    ui.ime_cancel();
    ui.layout();
    ui.draw_list();
    assert_eq!(ed(&ui, a).total_rows(), 1);
}

#[test]
fn alignment_and_justification() {
    let (mut ui, a) = area("short\nlonger line", 200.0, 100.0, false);
    let x = |ui: &mut Ui| layouts(ui).iter().map(|l| l.0).collect::<Vec<_>>();
    let _ = x;
    let xs = |ui: &mut Ui| -> Vec<i32> {
        ui.draw_list()
            .iter()
            .filter_map(|c| match c {
                DrawCmd::Layout { x, .. } => Some(*x),
                _ => None,
            })
            .collect()
    };
    let start = xs(&mut ui);
    assert_eq!(start[0], start[1]);
    ui.set_text_align(a, Align::End).unwrap();
    assert_eq!(ui.text_align(a), Some(Align::End));
    ui.layout();
    let end = xs(&mut ui);
    assert!(end[0] > end[1] && end[1] > start[1], "{end:?}");
    let e = ed(&ui, a);
    let right = e.geo.view.x + e.geo.view.w - e.caret_w;
    assert_eq!(end[0] + e.rows.widths[0].unwrap(), right);
    ui.set_text_align(a, Align::Center).unwrap();
    ui.layout();
    let mid = xs(&mut ui);
    assert!(mid[0] > start[0] && mid[0] < end[0]);
    // Clicks and the caret follow the shift.
    ui.set_text_selection(a, 0, 0).unwrap();
    assert_eq!(caret(&mut ui, a).x, mid[0]);
    // Justify stretches wrapped lines (not the last).
    let (mut ui, a) = area(TEXT, 160.0, 200.0, true);
    ui.set_text_align(a, Align::Justify).unwrap();
    ui.layout();
    ui.draw_list();
    let lay = ed(&ui, a).rows.lays[0].as_ref().unwrap().0.clone();
    let n = lay.lines().len();
    for l in &lay.lines()[..n - 1] {
        assert!((l.width - ed(&ui, a).geo.wrap_w as f32).abs() < 0.5, "{}", l.width);
    }
}

#[test]
fn tabs_go_to_tab_stops() {
    let (mut ui, a) = area("a\tb\nab\tc", 300.0, 100.0, false);
    assert_eq!(ui.text(a), Some("a\tb\nab\tc"), "text areas keep tabs");
    let l = layouts(&mut ui);
    assert_eq!(l.len(), 2);
    let e = ed(&ui, a);
    let (l0, l1) = (e.rows.lays[0].as_ref().unwrap().0.clone(), e.rows.lays[1].as_ref().unwrap().0.clone());
    let bx = l0.glyphs().iter().find(|g| g.cluster == 2).unwrap().x;
    let cx = l1.glyphs().iter().find(|g| g.cluster == 3).unwrap().x;
    assert!((bx - cx).abs() < 1e-3 && bx > 20.0, "both at the first tab stop: {bx} {cx}");
    let mut ui2 = Ui::new(200, 50);
    let t = ui2.add_text_input(ui2.root(), "a\tb").unwrap();
    assert_eq!(ui2.text(t), Some("ab"), "text inputs still drop them");
}

#[test]
fn bytes_and_characters_convert_from_the_nearest_point() {
    let line: String = "aé😀b".repeat(500);
    let mut e = TextEditor::new(true, &line);
    let n = e.line_len(0);
    let naive_b = |c: usize| line.char_indices().nth(c).map_or(line.len(), |(b, _)| b);
    let mut seed = 7u64;
    for _ in 0..400 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let c = (seed >> 33) as usize % (n + 1);
        assert_eq!(e.byte_of(0, c), naive_b(c));
        assert_eq!(e.col_of(0, naive_b(c)), c);
        if seed.is_multiple_of(3) {
            e.move_to(c, seed.is_multiple_of(2));
        }
    }
}

#[test]
fn rows_stay_right_through_edits() {
    // Random edits in a wrapped area: after each, the rows kept match rows found from scratch.
    let mut ui = Ui::new(600, 400);
    let a = ui.add_text_area(ui.root(), &format!("{TEXT}\n{TEXT}\nx")).unwrap();
    ui.set_size(a, Size::Fixed(140.0), Size::Fixed(300.0)).unwrap();
    ui.set_wrap(a, true).unwrap();
    ui.focus(a).unwrap();
    ui.layout();
    let mut seed = 3u64;
    let pieces = ["word ", "\n", "longerword ", "é", "\n\n", ""];
    for i in 0..120 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let len = ui.text_len(a).unwrap();
        let p = (seed >> 33) as usize % (len + 1);
        let q = (p + (seed >> 20) as usize % 6).min(len);
        ui.replace_range(a, p, q, pieces[(seed >> 40) as usize % pieces.len()]).unwrap();
        if i % 7 == 0 {
            ui.set_size(a, Size::Fixed(100.0 + (seed % 80) as f32), Size::Fixed(300.0)).unwrap();
        }
        ui.layout();
        ui.draw_list();
        let Ui { nodes, set, fonts, scale, theme, .. } = &mut ui;
        let px = theme.text_input.text_px * *scale;
        let f = &mut fonts[0];
        let ctx = Ctx { set, font: FontId(1), px, lh: f.measure("", px).1, ascent: f.ascent(px) };
        let Some(Some(n)) = nodes.get_mut(a.0 as usize - 1) else { panic!() };
        let crate::ui::Content::Text(e) = &mut n.content else { panic!() };
        e.ensure_rows(&ctx);
        let kept: Vec<Vec<u32>> = (0..e.lines.len()).map(|l| e.line_rows(l).to_vec()).collect();
        let mut fresh = e.clone();
        fresh.rows = Lines::new(fresh.lines.len());
        fresh.geo.font = 0;
        fresh.set_geo(&ctx, e.geo.wrap_w);
        fresh.ensure_rows(&ctx);
        let want: Vec<Vec<u32>> = (0..fresh.lines.len()).map(|l| fresh.line_rows(l).to_vec()).collect();
        assert_eq!(kept, want, "after edit {i}");
    }
}

#[test]
fn the_cache_keeps_to_its_budget() {
    // 1.5 MB of lines: scrolling through keeps at most the budget (and this frame's lines) laid out.
    let line = "x".repeat(990);
    let text = vec![line.as_str(); 1500].join("\n");
    let (mut ui, a) = area(&text, 300.0, 200.0, true);
    for step in 0..5 {
        ui.set_text_selection(a, step * 300 * 991, step * 300 * 991).unwrap();
        ui.layout();
        ui.draw_list();
        let e = ed(&ui, a);
        assert!(e.rows.cached <= CACHE_TEXT + 64 * 1024, "{}", e.rows.cached);
        let real: usize = e.rows.lays.iter().flatten().map(|(l, _)| l.text().len()).sum();
        assert_eq!(real, e.rows.cached);
    }
    // Lines dropped from the cache are laid out again when they show.
    ui.set_text_selection(a, 0, 0).unwrap();
    ui.layout();
    assert!(!layouts(&mut ui).is_empty());
}

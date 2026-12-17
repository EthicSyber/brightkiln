//! Text inputs and areas on layouts (0.35).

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
fn bytes_and_characters_convert_through_line_starts() {
    // 0.36: positions are bytes; the character counts kept per line convert them (for Python) as counting does.
    let text = format!("{}\nx\n{}", "aé😀b".repeat(300), "ñ\t".repeat(50));
    let mut ui = Ui::new(300, 200);
    let a = ui.add_text_area(ui.root(), &text).unwrap();
    assert_eq!((ui.text_len(a), ui.text_chars(a)), (Some(text.len()), Some(text.chars().count())));
    let starts: Vec<usize> = text.char_indices().map(|(b, _)| b).chain([text.len()]).collect();
    let mut seed = 7u64;
    for _ in 0..400 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let c = (seed >> 33) as usize % starts.len();
        assert_eq!(ui.text_chars_to_bytes(a, c), Some(starts[c]));
        assert_eq!(ui.text_bytes_to_chars(a, starts[c]), Some(c));
        let b = (seed >> 13) as usize % (text.len() + 2);
        let on = text.is_char_boundary(b) && b <= text.len();
        assert_eq!(ui.text_bytes_to_chars(a, b).is_some(), on, "byte {b}");
        assert_eq!(ui.set_text_selection(a, 0, b).is_ok(), on, "byte {b}");
    }
    assert_eq!(ui.text_chars_to_bytes(a, starts.len()), None, "past the end");
    // Edits keep both tables: an insertion of two-byte letters in the first line moves the later lines' starts.
    ui.replace_range(a, 3, 3, "éé").unwrap();
    let t2 = ui.text(a).unwrap().to_string();
    let x = t2.find("\nx").unwrap() + 1;
    assert_eq!(ui.text_bytes_to_chars(a, x), Some(t2[..x].chars().count()));
    assert!(ui.replace_range(a, 2, 4, "").is_err(), "inside \"é\"");
    ui.check_text_field(a).unwrap();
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
        let t = ui.text(a).unwrap();
        let floor = |mut b: usize| {
            while !t.is_char_boundary(b) {
                b -= 1;
            }
            b
        };
        let p = floor((seed >> 33) as usize % (len + 1));
        let q = floor((p + (seed >> 20) as usize % 6).min(len));
        ui.replace_range(a, p, q, pieces[(seed >> 40) as usize % pieces.len()]).unwrap();
        if i % 7 == 0 {
            ui.set_size(a, Size::Fixed(100.0 + (seed % 80) as f32), Size::Fixed(300.0)).unwrap();
        }
        ui.layout();
        ui.draw_list();
        let Ui { nodes, set, fonts, scale, theme, .. } = &mut ui;
        let px = theme.text_input.text_px * *scale;
        let f = &mut fonts[0];
        let ctx = Ctx { set, font: FontId(1), px, lh: f.measure("", px).1, ascent: f.ascent(px), scale: 1.0 };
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

/// Whether the caret is in the draw list (a rectangle where the last draw put it).
fn caret_drawn(ui: &mut Ui, id: WidgetId) -> bool {
    let r = caret(ui, id);
    ui.draw_list().iter().any(|c| matches!(c, DrawCmd::Rect { rect, .. } if *rect == r))
}

#[test]
fn the_caret_blinks_on_steps() {
    let (mut ui, a) = area(TEXT, 300.0, 200.0, true);
    assert!(caret_drawn(&mut ui, a), "time 0 shows it");
    let steps = [(0.4, true, false), (0.2, false, true), (0.4, true, true), (0.2, true, false), (0.5, false, true)];
    for (i, (dt, shown, flipped)) in steps.into_iter().enumerate() {
        ui.step(dt).unwrap();
        assert_eq!(ui.draw_dirty, flipped, "step {i}: a redraw only when the phase flips");
        assert_eq!(caret_drawn(&mut ui, a), shown, "step {i}");
    }
    // Hidden at 1.7 s; typing shows it for half a second.
    assert!(!caret_drawn(&mut ui, a));
    ui.type_text("x");
    assert!(caret_drawn(&mut ui, a));
    ui.step(0.45).unwrap();
    assert!(caret_drawn(&mut ui, a));
    ui.step(0.1).unwrap();
    assert!(!caret_drawn(&mut ui, a));
    // A move shows it too, and so does a click.
    key(&mut ui, BK_K_LEFT, Mods::NONE);
    assert!(caret_drawn(&mut ui, a));
    ui.step(0.6).unwrap();
    assert!(!caret_drawn(&mut ui, a));
    let r = caret(&mut ui, a);
    ui.pointer_button(1, true, r.x, r.y + 2);
    ui.pointer_button(1, false, r.x, r.y + 2);
    assert!(caret_drawn(&mut ui, a));
    // The rectangle for the IME is kept while hidden.
    ui.step(0.6).unwrap();
    assert!(!caret_drawn(&mut ui, a));
    assert!(ui.ime_rect().is_some());
    // Steady with caret_blink 0; a long hold is still a hold.
    let mut t = *ui.theme();
    t.caret_blink = 0.0;
    ui.set_theme(t).unwrap();
    assert!(caret_drawn(&mut ui, a));
    for _ in 0..10 {
        ui.step(0.37).unwrap();
        assert!(!ui.draw_dirty);
        assert!(caret_drawn(&mut ui, a));
    }
}

#[test]
fn a_newly_focused_field_shows_its_caret_first() {
    let (mut ui, a) = area(TEXT, 300.0, 200.0, true);
    let b = ui.add_text_input(ui.root(), "abc").unwrap();
    ui.step(0.7).unwrap();
    assert!(!caret_drawn(&mut ui, a));
    ui.focus(b).unwrap();
    assert!(caret_drawn(&mut ui, b));
    ui.step(0.4).unwrap();
    assert!(caret_drawn(&mut ui, b), "its hold started when it took the focus");
    ui.step(0.2).unwrap();
    assert!(!caret_drawn(&mut ui, b));
}

#[test]
fn an_unfocused_window_hides_the_caret() {
    let (mut ui, a) = area(TEXT, 300.0, 200.0, true);
    assert!(ui.window_focus());
    ui.set_window_focus(false);
    assert!(ui.draw_dirty);
    assert!(!caret_drawn(&mut ui, a), "hidden, even at time 0");
    for _ in 0..8 {
        ui.step(0.3).unwrap();
        assert!(!ui.draw_dirty, "no blinking");
        assert!(!caret_drawn(&mut ui, a));
    }
    ui.set_window_focus(true);
    assert!(caret_drawn(&mut ui, a));
    ui.step(0.45).unwrap();
    assert!(caret_drawn(&mut ui, a), "the hold starts again");
    ui.step(0.1).unwrap();
    assert!(!caret_drawn(&mut ui, a));
}

#[test]
fn the_caret_width_comes_from_the_theme() {
    let (mut ui, a) = area("abc", 300.0, 200.0, false);
    assert_eq!(caret(&mut ui, a).w, 1);
    let mut t = *ui.theme();
    t.caret_width = 3.0;
    ui.set_theme(t).unwrap();
    assert_eq!(caret(&mut ui, a).w, 3);
    ui.set_scale(1.5).unwrap();
    ui.layout();
    assert_eq!(caret(&mut ui, a).w, 5, "3 x 1.5 rounded");
    t.caret_width = 0.25;
    ui.set_theme(t).unwrap();
    assert_eq!(caret(&mut ui, a).w, 1, "at least a pixel");
    for bad in [0.0, 0.2, 65.0, f32::NAN] {
        t.caret_width = bad;
        assert!(ui.set_theme(t).is_err(), "{bad}");
    }
    t.caret_width = 1.0;
    for bad in [-1.0, 2e6, f32::INFINITY] {
        t.caret_blink = bad;
        assert!(ui.set_theme(t).is_err(), "{bad}");
    }
    // Theme text carries both.
    t.caret_blink = 0.25;
    t.caret_width = 2.5;
    let text = t.to_text();
    assert!(text.contains("caret_blink = 0.25\ncaret_width = 2.5\n"), "{text}");
    assert_eq!(super::super::super::Theme::from_text(&text).unwrap(), t);
}

/// The placeholder's layout command, if drawn: (x, y, colour, text).
fn hint(ui: &mut Ui, id: WidgetId) -> Option<(i32, i32, Color, String)> {
    let p = ui.placeholder(id).unwrap().to_string();
    let cmds = ui.draw_list();
    cmds.iter().find_map(|c| match c {
        DrawCmd::Layout { x, y, layout, color, .. } if !p.is_empty() && layout.text() == p => {
            Some((*x, *y, *color, layout.text().to_string()))
        }
        _ => None,
    })
}

#[test]
fn placeholders_show_while_empty() {
    let mut ui = Ui::new(400, 300);
    let col = ui.add_column(ui.root()).unwrap();
    let t = ui.add_text_input(col, "").unwrap();
    let other = ui.add_text_input(col, "").unwrap();
    ui.set_size(t, Size::Fixed(200.0), Size::Fit).unwrap();
    assert_eq!(ui.placeholder(t), Some(""));
    assert!(hint(&mut ui, t).is_none());
    ui.set_placeholder(t, "Search\tthe\nfiles\u{7}").unwrap();
    assert_eq!(ui.placeholder(t), Some("Search the files"), "one line, no control characters");
    let disabled = ui.theme().text_input.disabled.text;
    let (x, y, color, _) = hint(&mut ui, t).expect("shown unfocused");
    assert_eq!(color, disabled);
    // Where the text would be: the same position as typed text of the same words.
    ui.focus(t).unwrap();
    let focused = hint(&mut ui, t).expect("shown focused");
    assert_eq!((focused.0, focused.1), (x, y));
    assert!(caret_drawn(&mut ui, t));
    assert_eq!(caret(&mut ui, t).x, x, "the caret at its start");
    // A composition hides it; cancelling brings it back.
    ui.ime_preedit("ka", None);
    assert!(hint(&mut ui, t).is_none());
    ui.ime_cancel();
    assert!(hint(&mut ui, t).is_some());
    ui.type_text("Search");
    assert!(hint(&mut ui, t).is_none());
    let typed = ui.draw_list().iter().find_map(|c| match c {
        DrawCmd::Layout { x, y, layout, .. } if layout.text() == "Search" => Some((*x, *y)),
        _ => None,
    });
    assert_eq!(typed, Some((x, y)), "typed text sits where the placeholder did");
    for _ in 0..6 {
        key(&mut ui, BK_K_BACKSPACE, Mods::NONE);
    }
    assert!(hint(&mut ui, t).is_some(), "empty again");
    // Its own style's disabled colour; removed with an empty text.
    let mut st = ui.theme().text_input;
    st.disabled.text = Color::new(1, 2, 3, 255);
    ui.set_style(t, Some(st)).unwrap();
    assert_eq!(hint(&mut ui, t).unwrap().2, Color::new(1, 2, 3, 255));
    ui.set_placeholder(t, "").unwrap();
    assert!(hint(&mut ui, t).is_none());
    assert!(ui.set_placeholder(col, "x").is_err());
    assert_eq!(ui.placeholder(col), None);
    let _ = other;
}

#[test]
fn placeholders_align_and_wrap() {
    // A text input aligned to the end: the placeholder ends where an empty field's caret is.
    let mut ui = Ui::new(400, 300);
    let t = ui.add_text_input(ui.root(), "").unwrap();
    ui.set_size(t, Size::Fixed(200.0), Size::Fit).unwrap();
    ui.set_padding(t, Some(Edges::ZERO)).unwrap();
    ui.set_text_align(t, Align::End).unwrap();
    ui.set_placeholder(t, "Name").unwrap();
    ui.focus(t).unwrap();
    let (x, _, _, _) = hint(&mut ui, t).unwrap();
    let c = caret(&mut ui, t);
    let w = ui.draw_list().iter().find_map(|cmd| match cmd {
        DrawCmd::Layout { layout, .. } if layout.text() == "Name" => Some(layout.size().0.ceil() as i32),
        _ => None,
    });
    assert_eq!(x + w.unwrap(), c.x, "ends at the caret");
    // A wrapping text area wraps it, and the lines keep their line breaks.
    let (mut ui, a) = area("", 120.0, 200.0, true);
    let content = ui.scroll_content_size(a).unwrap();
    ui.set_placeholder(a, &format!("{TEXT}\nmore")).unwrap();
    let cmds = ui.draw_list().to_vec();
    let lay = cmds
        .iter()
        .find_map(|c| match c {
            DrawCmd::Layout { layout, lines, .. } if layout.text().ends_with("more") => {
                Some((layout.clone(), lines.clone()))
            }
            _ => None,
        })
        .unwrap();
    assert!(lay.0.lines().len() > 3 && lay.1 == (0..lay.0.lines().len()), "wrapped, all lines drawn");
    assert!(lay.0.size().0 <= 120.0);
    ui.layout();
    assert_eq!(ui.scroll_content_size(a).unwrap(), content, "adds nothing to scrolling");
}

#[test]
fn paragraph_keys() {
    let text = format!("{TEXT}\n\nsecond paragraph\n{TEXT}");
    let (mut ui, a) = area(&text, 160.0, 400.0, true);
    let starts = [0, TEXT.len() + 1, TEXT.len() + 2, TEXT.len() + 19];
    let ends = [TEXT.len(), TEXT.len() + 1, TEXT.len() + 18, text.len()];
    for alt in [Mods::ALT, Mods::CTRL] {
        ui.set_text_selection(a, 5, 5).unwrap();
        key(&mut ui, BK_K_DOWN, alt);
        assert_eq!(ed(&ui, a).caret, ends[0], "the paragraph's end, past its wrapped rows");
        assert_eq!(ed(&ui, a).affinity, Affinity::Downstream);
        key(&mut ui, BK_K_DOWN, alt);
        assert_eq!(ed(&ui, a).caret, ends[1], "already there: the next one's end");
        key(&mut ui, BK_K_DOWN, alt);
        key(&mut ui, BK_K_DOWN, alt);
        assert_eq!(ed(&ui, a).caret, ends[3]);
        key(&mut ui, BK_K_DOWN, alt);
        assert_eq!(ed(&ui, a).caret, ends[3], "stays at the text's end");
        key(&mut ui, BK_K_UP, alt);
        assert_eq!(ed(&ui, a).caret, starts[3]);
        key(&mut ui, BK_K_UP, alt);
        assert_eq!(ed(&ui, a).caret, starts[2], "already there: the one before's start");
        // Shift extends.
        key(&mut ui, BK_K_UP, alt | Mods::SHIFT);
        assert_eq!(ui.text_selection(a), Some((starts[2], starts[1])), "(anchor, caret)");
        key(&mut ui, BK_K_UP, alt | Mods::SHIFT);
        key(&mut ui, BK_K_UP, alt | Mods::SHIFT);
        assert_eq!(ui.text_selection(a), Some((starts[2], 0)));
        key(&mut ui, BK_K_DOWN, alt | Mods::SHIFT);
        assert_eq!(ui.text_selection(a), Some((starts[2], ends[0])));
    }
    // A text input: its start and end.
    let mut ui = Ui::new(400, 300);
    let t = ui.add_text_input(ui.root(), "one two three").unwrap();
    ui.focus(t).unwrap();
    ui.set_text_selection(t, 4, 4).unwrap();
    key(&mut ui, BK_K_UP, Mods::ALT);
    assert_eq!(ui.caret(t), Some(0));
    key(&mut ui, BK_K_DOWN, Mods::ALT | Mods::SHIFT);
    assert_eq!(ui.text_selection(t), Some((0, 13)));
    assert_eq!(ui.focused(), Some(t), "taken, not a focus move");
}

#[test]
fn cmd_left_and_right_go_by_visual_row() {
    let (mut ui, a) = area(TEXT, 160.0, 200.0, true);
    let lh = ed(&ui, a).geo.lh;
    let rows = ed(&ui, a).line_rows(0).to_vec();
    assert!(rows.len() >= 3);
    let top = caret(&mut ui, a).y;
    // From the middle of the second row.
    let mid = (rows[1] + rows[2]) as usize / 2;
    ui.set_text_selection(a, mid, mid).unwrap();
    key(&mut ui, BK_K_RIGHT, Mods::SUPER);
    let e = ed(&ui, a);
    assert_eq!((e.caret, e.affinity), (rows[2] as usize, Affinity::Upstream), "the row's end, upstream");
    assert_eq!(caret(&mut ui, a).y, top + lh, "drawn on its row");
    key(&mut ui, BK_K_RIGHT, Mods::SUPER);
    assert_eq!(ed(&ui, a).caret, rows[2] as usize, "already at the row's end: stays");
    key(&mut ui, BK_K_LEFT, Mods::SUPER);
    let e = ed(&ui, a);
    assert_eq!((e.caret, e.affinity), (rows[1] as usize, Affinity::Downstream), "back to the row's start");
    assert_eq!(caret(&mut ui, a).y, top + lh);
    key(&mut ui, BK_K_LEFT, Mods::SUPER);
    assert_eq!(ed(&ui, a).caret, rows[1] as usize, "stays");
    // Shift extends, keeping the anchor.
    ui.set_text_selection(a, mid, mid).unwrap();
    key(&mut ui, BK_K_RIGHT, Mods::SUPER | Mods::SHIFT);
    assert_eq!(ui.text_selection(a), Some((mid, rows[2] as usize)));
    key(&mut ui, BK_K_LEFT, Mods::SUPER | Mods::SHIFT);
    assert_eq!(ui.text_selection(a), Some((mid, rows[1] as usize)), "(anchor, caret)");
    // The last row's end is the line's end.
    let last = *rows.last().unwrap() as usize;
    ui.set_text_selection(a, last, last).unwrap();
    key(&mut ui, BK_K_RIGHT, Mods::SUPER);
    let e = ed(&ui, a);
    assert_eq!((e.caret, e.affinity), (TEXT.len(), Affinity::Downstream));
}

/// Lines of varying lengths (some wrapping to many rows, some empty).
fn many_lines(n: usize, seed: u64) -> String {
    let mut r = seed;
    let mut out = String::new();
    for i in 0..n {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let words = (r >> 33) % 40;
        for w in 0..words {
            out += ["alpha ", "be ", "gamma ", "delta ", "épsilon ", "zeta-eta ", "θ "][((r >> (w % 50)) % 7) as usize];
        }
        if i + 1 < n {
            out.push('\n');
        }
    }
    out
}

/// A wrapping text area of `text` estimating rows past `above` characters (`usize::MAX`: exact).
fn est_area(text: &str, above: usize) -> (Ui, WidgetId) {
    ESTIMATE_ABOVE.with(|c| c.set(above));
    let (mut ui, a) = area(text, 180.0, 120.0, true);
    ui.layout();
    ui.draw_list();
    (ui, a)
}

/// The texts drawn, with their y relative to the caret's.
fn drawn_near_caret(ui: &mut Ui, id: WidgetId) -> Vec<(i32, String)> {
    let cy = caret(ui, id).y;
    layouts(ui).into_iter().map(|(y, _, t)| (y - cy, t)).collect()
}

#[test]
fn big_wrapped_areas_estimate_far_rows() {
    let text = many_lines(400, 7);
    let (mut est, a) = est_area(&text, 1000);
    let (mut exact, b) = est_area(&text, usize::MAX);
    let e = ed(&est, a);
    assert!(e.estimating());
    let guessed = e.rows.known.iter().filter(|k| **k == Rowed::Guess).count();
    assert!(guessed > 300, "most lines estimated: {guessed}");
    // What shows at the top is the same, and the near lines' rows are exact.
    assert_eq!(layouts(&mut est), layouts(&mut exact));
    for l in 0..20 {
        if let Some(r) = ed(&est, a).known_rows(l) {
            assert_eq!(r, ed(&exact, b).line_rows(l), "line {l}");
        }
    }
    assert!(ed(&est, a).known_rows(2).is_some(), "the lines shown are exact");
    // A new width: no more lines shaped than the cache and the view need.
    ROWED.with(|c| c.set(0));
    est.set_size(a, Size::Fixed(150.0), Size::Fixed(120.0)).unwrap();
    est.layout();
    est.draw_list();
    assert!(ROWED.with(|c| c.get()) < 120, "rowed {}", ROWED.with(|c| c.get()));
    exact.set_size(b, Size::Fixed(150.0), Size::Fixed(120.0)).unwrap();
    exact.layout();
    assert_eq!(layouts(&mut est), layouts(&mut exact));
    // Moves give the same positions; what shows around the caret is the same.
    let moves = [
        (BK_K_PAGEDOWN, Mods::NONE),
        (BK_K_PAGEDOWN, Mods::NONE),
        (BK_K_DOWN, Mods::NONE),
        (BK_K_END, Mods::NONE),
        (BK_K_DOWN, Mods::ALT),
        (BK_K_DOWN, Mods::SUPER),
        (BK_K_PAGEUP, Mods::NONE),
        (BK_K_UP, Mods::NONE),
        (BK_K_RIGHT, Mods::SUPER),
        (BK_K_PAGEUP, Mods::SHIFT),
        (BK_K_UP, Mods::ALT),
        (BK_K_HOME, Mods::CTRL),
        (BK_K_END, Mods::CTRL),
        (BK_K_UP, Mods::NONE),
    ];
    for (i, &(k, m)) in moves.iter().enumerate() {
        key(&mut est, k, m);
        key(&mut exact, k, m);
        assert_eq!(est.text_selection(a), exact.text_selection(b), "move {i}");
        assert_eq!(ed(&est, a).affinity, ed(&exact, b).affinity, "move {i}");
        est.layout();
        exact.layout();
        let c = caret(&mut est, a);
        let v = ed(&est, a).geo.view;
        assert!(c.y >= v.y && c.y + c.h <= v.y + v.h, "move {i}: the caret shows");
        assert_eq!(drawn_near_caret(&mut est, a), drawn_near_caret(&mut exact, b), "move {i}");
    }
    // Typing and deleting lines.
    for t in ["new words here ", "\n\n", "x"] {
        est.type_text(t);
        exact.type_text(t);
        est.layout();
        exact.layout();
        assert_eq!(drawn_near_caret(&mut est, a), drawn_near_caret(&mut exact, b), "{t:?}");
    }
    ESTIMATE_ABOVE.with(|c| c.set(CACHE_TEXT));
}

#[test]
fn rows_becoming_exact_above_the_view_keep_it_still() {
    let text = many_lines(400, 11);
    let (mut ui, a) = est_area(&text, 1000);
    let lh = ed(&ui, a).geo.lh as f32;
    // Scroll to the first row of an estimated line in the middle: it stays the first line shown while the lines
    // above it become exact.
    let l = 200;
    assert_eq!(ed(&ui, a).rows.known[l], Rowed::Guess);
    let row = ed(&ui, a).first_row(l);
    ui.set_scroll_offset(a, (0.0, row as f32 * lh)).unwrap();
    ui.layout();
    let first = layouts(&mut ui)[0].clone();
    let view_y = ed(&ui, a).geo.view.y;
    assert_eq!(first.2, ed(&ui, a).lines[l].get(..first.2.len()).unwrap_or(""), "line {l} on top");
    assert!(first.0 <= view_y, "at the top");
    assert!((195..200).all(|k| ed(&ui, a).rows.known[k] == Rowed::Exact), "the margin above is exact");
    // Clicks land where they show.
    ui.pointer_button(1, true, ed(&ui, a).geo.view.x + 2, view_y + 2);
    ui.pointer_button(1, false, ed(&ui, a).geo.view.x + 2, view_y + 2);
    let starts = ed(&ui, a).starts[l];
    assert_eq!(ui.caret(a), Some(starts));
    // Shrinking below the threshold rows everything exactly again.
    ui.set_text(a, "short\ntext").unwrap();
    ui.layout();
    assert!(!ed(&ui, a).estimating());
    assert!(ed(&ui, a).rows.known.iter().all(|k| *k == Rowed::Exact));
    ESTIMATE_ABOVE.with(|c| c.set(CACHE_TEXT));
}

#[test]
fn fields_stay_consistent_through_random_events() {
    let keys = [BK_K_LEFT, BK_K_RIGHT, BK_K_UP, BK_K_DOWN, BK_K_HOME, BK_K_END, BK_K_PAGEUP, BK_K_PAGEDOWN];
    let words = ["alpha ", "be\n", "e\u{301}", "👍🏽 ", "\t", "zeta-eta ", "\n\n", "θθθθθθθθθθθθθθθθθθθθθθθθ "];
    for (seed, above) in [(1u64, usize::MAX), (2, 300), (3, usize::MAX), (4, 200)] {
        ESTIMATE_ABOVE.with(|c| c.set(above));
        let (mut ui, a) = area(&many_lines(60, seed), 150.0, 90.0, seed % 2 == 0 || above < usize::MAX);
        let mut r = seed;
        for i in 0..400 {
            r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let v = (r >> 33) as usize;
            let mods = Mods::from_bits((v >> 8) as u8 & 15).unwrap();
            match v % 9 {
                0..=3 => key(&mut ui, keys[(v >> 4) % keys.len()], mods),
                4 => {
                    ui.type_text(words[(v >> 4) % words.len()]);
                }
                5 => key(&mut ui, if v & 16 == 0 { BK_K_BACKSPACE } else { BK_K_DELETE }, mods),
                6 => {
                    let v2 = ed(&ui, a).geo.view;
                    let (x, y) = (v2.x + ((v >> 4) % 160) as i32, v2.y + ((v >> 12) % 100) as i32);
                    ui.pointer_button(1, true, x, y);
                    ui.pointer_button(1, false, x, y);
                }
                7 => {
                    let w = 60.0 + ((v >> 4) % 120) as f32;
                    ui.set_size(a, Size::Fixed(w), Size::Fixed(90.0)).unwrap();
                }
                _ => {
                    let _ = ui.step(((v >> 4) % 40) as f32 / 100.0);
                    let off = ((v >> 6) % 3000) as f32;
                    ui.set_scroll_offset(a, (0.0, off)).unwrap();
                }
            }
            ui.layout();
            ui.draw_list();
            if let Err(e) = ui.check_text_field(a) {
                panic!("seed {seed} step {i}: {e}");
            }
        }
    }
    assert!(ROUND_TRIPS.with(|c| c.get()) > 1000, "{}", ROUND_TRIPS.with(|c| c.get()));
    ESTIMATE_ABOVE.with(|c| c.set(CACHE_TEXT));
}

// ---------------------------------------------------------------- rows of their own heights (0.36 2b2a2)

use crate::text::{RichText, Style};

/// A focused rich text area `w` x `h` (no padding) with `text`, `big` byte ranges (start, end) in a 40-pixel font.
fn rich_area(text: &str, big: &[(usize, usize)], w: f32, h: f32, wrap: bool) -> (Ui, WidgetId) {
    let mut ui = Ui::new(600, 400);
    let mut rich = RichText::plain(text);
    for &(a, b) in big {
        rich.push_span(a..b, Style::new().size_px(40.0)).unwrap();
    }
    let a = ui.add_rich_text_area(ui.root(), &rich).unwrap();
    ui.set_size(a, Size::Fixed(w), Size::Fixed(h)).unwrap();
    ui.set_padding(a, Some(Edges::ZERO)).unwrap();
    ui.set_wrap(a, wrap).unwrap();
    ui.focus(a).unwrap();
    ui.set_text_selection(a, 0, 0).unwrap();
    ui.layout();
    ui.draw_list();
    (ui, a)
}

/// Every row's (top, height) and the text's height, through the editor.
fn row_geos(ui: &mut Ui, id: WidgetId) -> (Vec<(i64, i32)>, i64) {
    let (e, ctx) = ui.editor_ctx(id).unwrap();
    let rows = e.total_rows();
    ((0..rows).map(|r| e.row_geo(&ctx, r)).collect(), e.text_height(&ctx))
}

#[test]
fn rich_rows_take_their_heights_from_their_layouts() {
    let (mut ui, a) = rich_area("small\nBIG\nsmall", &[(6, 9)], 300.0, 300.0, false);
    let lh = ed(&ui, a).geo.lh;
    let (g, total) = row_geos(&mut ui, a);
    assert_eq!(g[0], (0, lh), "a row of the area's own size is the line height");
    assert!(g[1].0 == i64::from(lh) && g[1].1 > 2 * lh, "the big row is taller: {g:?}");
    assert_eq!(g[2], (g[1].0 + i64::from(g[1].1), lh));
    assert_eq!(total, g[2].0 + i64::from(lh));
    // Drawn where the rows are, one command per line, the big text inside its row.
    let l = layouts(&mut ui);
    assert_eq!(l.len(), 3);
    assert!(l[1].0 > l[0].0 && i64::from(l[2].0 - l[0].0) == g[2].0, "{l:?} {g:?}");
    // A click in the last row finds the last line; the caret there is a row tall.
    let view = ed(&ui, a).geo.view;
    let y = view.y + g[2].0 as i32 + lh / 2;
    ui.pointer_button(1, true, view.x + 2, y);
    ui.pointer_button(1, false, view.x + 2, y);
    assert_eq!(ui.caret(a), Some(10));
    assert_eq!(caret(&mut ui, a).h, lh);
    ui.set_text_selection(a, 7, 7).unwrap();
    assert_eq!(caret(&mut ui, a).h, g[1].1, "the caret in the big row is as tall as it");
    ui.check_text_field(a).unwrap();
    // Plain areas keep every row at the line height.
    let (mut p, b) = area("small\nBIG\nsmall", 300.0, 300.0, false);
    assert!(!ed(&p, b).uneven());
    let (g, _) = row_geos(&mut p, b);
    assert_eq!(g, vec![(0, lh), (i64::from(lh), lh), (2 * i64::from(lh), lh)]);
}

#[test]
fn wrapped_rich_rows_round_trip() {
    let text = format!("{TEXT} {TEXT}\nnext");
    let (mut ui, a) = rich_area(&text, &[(20, 30), (70, 75)], 120.0, 300.0, true);
    let (g, total) = row_geos(&mut ui, a);
    assert!(g.len() > 6 && g.windows(2).all(|w| w[1].0 == w[0].0 + i64::from(w[0].1)), "{g:?}");
    assert_eq!(total, g.last().map(|x| x.0 + i64::from(x.1)).unwrap());
    let (e, ctx) = ui.editor_ctx(a).unwrap();
    for (r, &(top, h)) in g.iter().enumerate() {
        assert_eq!(e.row_at(&ctx, top), r);
        assert_eq!(e.row_at(&ctx, top + i64::from(h) - 1), r);
    }
    assert!(g.iter().any(|x| x.1 > 2 * ed(&ui, a).geo.lh));
    // Down through every row, then up: the caret stays in view and the field consistent.
    for code in [BK_K_DOWN, BK_K_UP] {
        for _ in 0..g.len() {
            key(&mut ui, code, Mods::NONE);
            ui.layout();
            ui.check_text_field(a).unwrap();
        }
    }
    assert_eq!(ui.caret(a), Some(0));
}

#[test]
fn rich_rows_scroll_to_the_caret_and_keep_the_view() {
    let mut text = String::new();
    let mut big = Vec::new();
    for i in 0..300 {
        if i % 10 == 3 {
            big.push((text.len(), text.len() + 4));
        }
        text.push_str(&format!("line {i}\n"));
    }
    for wrap in [false, true] {
        let (mut ui, a) = rich_area(&text, &big, 200.0, 120.0, wrap);
        key(&mut ui, BK_K_END, Mods::CTRL);
        ui.layout();
        let view = ed(&ui, a).geo.view;
        let c = caret(&mut ui, a);
        assert!(c.y >= view.y && c.y + c.h <= view.y + view.h, "wrap {wrap}: caret {c:?} in {view:?}");
        // Page up by page: what showed at the view's top moves down as the rows above became known, never out.
        for _ in 0..80 {
            key(&mut ui, BK_K_PAGEUP, Mods::NONE);
            ui.layout();
            let c = caret(&mut ui, a);
            assert!(c.y >= view.y && c.y + c.h <= view.y + view.h, "wrap {wrap}: caret {c:?} in {view:?}");
            ui.check_text_field(a).unwrap();
        }
        assert_eq!(ui.caret(a), Some(0));
        let (_, total) = row_geos(&mut ui, a);
        assert!(total > 300 * i64::from(ed(&ui, a).geo.lh));
    }
}

#[test]
fn estimated_rich_rows_stay_consistent() {
    ESTIMATE_ABOVE.with(|c| c.set(200));
    let mut text = String::new();
    let mut big = Vec::new();
    for i in 0..120 {
        if i % 7 == 2 {
            big.push((text.len() + 2, text.len() + 9));
        }
        text.push_str(&format!("{i} {TEXT}\n"));
    }
    let (mut ui, a) = rich_area(&text, &big, 150.0, 100.0, true);
    assert!(ed(&ui, a).estimating());
    let mut seed = 5u64;
    for _ in 0..80 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let code = [BK_K_DOWN, BK_K_UP, BK_K_PAGEDOWN, BK_K_PAGEUP][(seed % 4) as usize];
        key(&mut ui, code, Mods::NONE);
        ui.layout();
        let view = ed(&ui, a).geo.view;
        let c = caret(&mut ui, a);
        assert!(c.y >= view.y && c.y + c.h <= view.y + view.h, "caret {c:?} in {view:?}");
        ui.check_text_field(a).unwrap();
    }
    ESTIMATE_ABOVE.with(|c| c.set(CACHE_TEXT));
}

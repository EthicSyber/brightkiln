#![no_main]
//! Event sequences on all of the UI's 0.34 additions: menus (3b1), modal dialogs (3b2a), colour pickers (3b2b) and
//! thumbnail grids (3b3): a menu bar with submenus, a context menu, commands and shortcuts, a dialog with a text
//! input, a checkbox, a context menu and a colour picker of its own, built-in questions and colour dialogs stacked
//! over it, a picker in the main tree, and a thumbnail grid of up to 10 000 items with the context menu too, driven
//! by fuzzed pointer moves, buttons, the wheel, keys with modifiers, typed text, and changes from code (opening menus
//! and dialogs, closing dialogs, removing, hiding and disabling widgets and commands, the scale, the viewport, the
//! platform; thumbnails of any size given for any key, forgotten, the budget, the box size, the selection mode and
//! the item count). Nothing may panic, and after every step the open menus are live menus inside the viewport, the
//! highlight is a row of the innermost one, the open dialogs are live dialogs inside the viewport, the focus is a
//! live widget inside the top dialog (when one is open), the grid's cursor is one of its items, its copies fit its
//! box and are owned by it, and they pass the budget only by copies that show; the UI is drawn every few steps.
//! 0.34 adds type-ahead text and steps of the clock (rubber bands scroll on them), movable items (a moved
//! item's new index is within the grid) and the grid's display map. 0.35 adds text by grapheme clusters and words:
//! typed emoji sequences, combining marks and flags, Backspace and Delete, a text area that wraps or not, and
//! after every step each text widget's selection lies within its text. 4c2b2 adds wrapping labels (at a fixed width
//! with an ellipsis and a line limit, and at the width the layout gives them), a rich label, their texts, widths
//! and alignments changed from code, the text fields' alignment, placeholders, IME compositions, the window's focus
//! and the caret's theme keys; after every step each text field checks itself (`Ui::check_text_field`: positions
//! that convert as counting does, the selection in order, rows in order and matching the caret line's layout, the
//! caret found again by hit testing). 0.36 2a: positions are bytes; selections and replacements set from code at
//! fuzzed offsets (inside characters too, which must be refused, and only those), the converters to characters and
//! back checked against counting. 0.36 2b1: the rich label holds links (tagged spans, set again from code over
//! fuzzed ranges), hovered, clicked and walked by Tab; the hovered link and every link event name a link the label
//! has. 0.36 2b2a1: the text area takes styles, cleared properties and links on fuzzed ranges, styles for its
//! selection or the next typed text, rich text, undo and redo between the typing; its runs check themselves.
//! 0.36 2b2b: the text area's links are hovered, Ctrl+clicked and opened by Ctrl+Enter, and copying and pasting
//! (plain too, with Shift) carries styles between it and the text input; a link event names a link its widget has.
//! 0.36 2b3: with the first byte's top bit the text fields lay their lines out in chunks of a few bytes, and each
//! chunked line is checked against the line laid out whole.
use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::text::{Align, RichText, Style};
use brightkiln::ui::TextOverflow;
use brightkiln::ui::{
    Buttons, Chord, ColorMap, CommandCheck, CommandId, FindBarPart, FindOptions, PickerPart, Platform, RowSource, Scope, SelectionMode, Size, Ui,
    UiEventKind, ViewRow, WidgetId, WidgetKind,
};
use brightkiln::Surface;
use libfuzzer_sys::fuzz_target;

const KEYS: [i32; 24] = [
    BK_K_BACKSPACE,
    BK_K_DELETE,
    BK_K_PAGEUP,
    BK_K_PAGEDOWN,
    BK_K_F10,
    BK_K_DOWN,
    BK_K_UP,
    BK_K_LEFT,
    BK_K_RIGHT,
    BK_K_RETURN,
    BK_K_ESCAPE,
    BK_K_HOME,
    BK_K_END,
    BK_K_F,
    BK_K_E,
    BK_K_V,
    BK_K_Z,
    BK_K_A,
    BK_K_S,
    BK_K_MENU,
    BK_K_LALT,
    BK_K_TAB,
    BK_K_SPACE,
    BK_K_F2,
];

/// A display map: inverts the colours, named by `key`.
struct Invert(u8);

impl ColorMap for Invert {
    fn map_rgba8(&self, px: &mut [u8]) {
        for p in px.as_chunks_mut::<4>().0 {
            for c in &mut p[..3] {
                *c = !*c;
            }
        }
    }
    fn key(&self) -> u64 {
        u64::from(self.0 & 1)
    }
}

/// The grid's items: `n` of them, keys `3 * index`, every third with a long label.
struct Items(usize);

impl RowSource for Items {
    fn count(&mut self, _: Option<u64>) -> usize {
        self.0
    }
    fn row(&mut self, _: Option<u64>, index: usize, row: &mut ViewRow) {
        row.key = 3 * index as u64;
        row.cell(if index.is_multiple_of(3) { "A label much too long for any thumbnail box" } else { "x" });
        row.movable = index % 4 == 1;
    }
    fn key(&mut self, _: Option<u64>, index: usize) -> u64 {
        3 * index as u64
    }
    fn find(&mut self, _: Option<u64>, key: u64) -> Option<usize> {
        (key.is_multiple_of(3) && ((key / 3) as usize) < self.0).then_some((key / 3) as usize)
    }
}

const TEXTS: [&str; 6] = [
    "",
    "A label of several words that wraps in narrow boxes",
    "e\u{301}👍🏽🇫🇷 don't 3.14\nsecond line\n",
    "Averyveryverylongwordwithoutanyspacesthatcannotbreak",
    "\t tab\u{AD}soft hy-phen",
    "क्षि 中文字 테스트",
];

fn build() -> (Ui, Vec<WidgetId>, Vec<CommandId>, WidgetId, WidgetId) {
    let mut ui = Ui::new(320, 240);
    ui.set_platform(Platform::Other);
    let col = ui.add_column(ui.root()).unwrap();
    ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let bar = ui.add_menu_bar(col).unwrap();
    let input = ui.add_text_input(col, "").unwrap();
    let area = ui.add_text_area(col, "don't 3.14\ne\u{301}👍🏽🇫🇷").unwrap();
    ui.set_size(area, Size::Fixed(90.0), Size::Fixed(40.0)).unwrap();
    let img = ui.register_image(&Surface::new(4, 4)).unwrap();
    let port = ui.add_viewport(col, img).unwrap();
    ui.set_size(port, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let cmds: Vec<CommandId> = (0..6).map(|i| ui.add_command(Some(&format!("c{i}"))).unwrap()).collect();
    ui.set_command_check(cmds[1], CommandCheck::Check).unwrap();
    ui.set_command_check(cmds[2], CommandCheck::Radio(1)).unwrap();
    ui.set_command_check(cmds[3], CommandCheck::Radio(1)).unwrap();
    for (c, k) in [(0, "primary+s"), (1, "g"), (4, "primary+z"), (5, "f2")] {
        ui.bind_shortcut(cmds[c], Chord::parse(k).unwrap(), Scope::Global).unwrap();
    }
    ui.bind_shortcut(cmds[2], Chord::parse("a").unwrap(), Scope::Widget(port)).unwrap();
    let wrap = ui.add_label(col, TEXTS[1]).unwrap();
    ui.set_wrap(wrap, true).unwrap();
    let fixed = ui.add_label(col, TEXTS[2]).unwrap();
    ui.set_wrap_width(fixed, Some(70.0)).unwrap();
    ui.set_text_overflow(fixed, TextOverflow::Ellipsis).unwrap();
    ui.set_max_lines(fixed, Some(2)).unwrap();
    let mut rich = RichText::new(TEXTS[1], Style::new());
    rich.push_tagged_span(2..9, Style::new().size_px(24.0), 7).unwrap();
    rich.push_tagged_span(4..6, Style::new(), 8).unwrap();
    rich.push_tagged_span(30..40, Style::new().color([0.5, 0.5, 0.5, 1.0]), 9).unwrap();
    let rich_label = ui.add_rich_label(col, &rich).unwrap();
    ui.set_wrap(rich_label, true).unwrap();
    ui.set_placeholder(input, "Type here").unwrap();
    // ws[0..5] as before; ws[5..8] the labels.
    let mut ws = vec![col, bar, input, port, area, wrap, fixed, rich_label];
    let mut menu = |ui: &mut Ui, parent, title: &str, items: &[(&str, Option<usize>)]| {
        let m = ui.add_menu(parent, title).unwrap();
        ws.push(m);
        for &(t, c) in items {
            let w = if t == "-" { ui.add_menu_separator(m) } else { ui.add_menu_item(m, t, c.map(|i| cmds[i])) };
            ws.push(w.unwrap());
        }
        m
    };
    let file = menu(&mut ui, bar, "&File", &[("&Save", Some(0)), ("-", None), ("&Quit", None)]);
    let sub = menu(&mut ui, file, "&Sub", &[("&A one", Some(2)), ("&B two", Some(3))]);
    menu(&mut ui, sub, "&Deeper", &[("&Z", Some(5))]);
    menu(&mut ui, bar, "&Edit", &[("&Undo", Some(4)), ("&Grid", Some(1)), ("-", None), ("-", None)]);
    menu(&mut ui, bar, "&Empty", &[]);
    let long: Vec<(&str, Option<usize>)> = (0..60).map(|_| ("Row", None)).collect();
    menu(&mut ui, bar, "&Long", &long);
    let ctx = menu(&mut ui, col, "Context", &[("&Undo", Some(4)), ("&Grid", Some(1))]);
    ui.set_context_menu(port, Some(ctx)).unwrap();
    let grid = ui.add_thumbnail_grid(col).unwrap();
    ui.set_size(grid, Size::Fill(1.0), Size::Fixed(120.0)).unwrap();
    ui.set_view_source(grid, Box::new(Items(10_000))).unwrap();
    ui.set_context_menu(grid, Some(ctx)).unwrap();
    let dialog = ui.add_dialog("Dialog").unwrap();
    let body = ui.dialog_body(dialog).unwrap();
    let field = ui.add_text_input(body, "name").unwrap();
    let tick = ui.add_checkbox(body, "Tick", false).unwrap();
    let ok = ui.add_dialog_button(dialog, "OK", 1).unwrap();
    let cancel = ui.add_dialog_button(dialog, "Cancel", 2).unwrap();
    ui.set_dialog_default(dialog, Some(ok)).unwrap();
    ui.set_dialog_cancel(dialog, Some(2)).unwrap();
    ui.bind_shortcut(cmds[4], Chord::parse("primary+d").unwrap(), Scope::Widget(dialog)).unwrap();
    let dctx = menu(&mut ui, body, "Field", &[("&Grid", Some(1))]);
    ui.set_context_menu(field, Some(dctx)).unwrap();
    let dpick = ui.add_color_picker(body, [10, 20, 30, 40], 16).unwrap();
    let main_pick = ui.add_color_picker(col, [255, 128, 0, 255], 8).unwrap();
    ui.set_color_picker_swatches(main_pick, &[brightkiln::Color::new(1, 2, 3, 255); 3]).unwrap();
    ws.extend([dialog, body, field, tick, ok, cancel, dpick, main_pick, grid]);
    for p in [dpick, main_pick] {
        for part in [PickerPart::Square, PickerPart::Hue, PickerPart::Alpha, PickerPart::Hex, PickerPart::Saturation] {
            ws.push(ui.color_picker_part(p, part).unwrap());
        }
    }
    // Find bars (0.36 3a3) of the text area and the dialog's text input.
    for (parent, field) in [(col, ws[4]), (body, field)] {
        let bar = ui.add_find_bar(parent, field).unwrap();
        ws.push(bar);
        for part in [FindBarPart::Query, FindBarPart::Replacement, FindBarPart::ReplaceAll, FindBarPart::InSelection] {
            ws.push(ui.find_bar_part(bar, part).unwrap());
        }
    }
    (ui, ws, cmds, dialog, grid)
}

fn check(ui: &mut Ui, grid: WidgetId, given: &[u64], ws: &[WidgetId]) {
    for &w in ws {
        if let Err(e) = ui.check_text_field(w) {
            panic!("text field {w:?}: {e}");
        }
        let _ = ui.is_truncated(w);
        if let (Some((a, c)), Some(len)) = (ui.text_selection(w), ui.text_len(w)) {
            let text = ui.text(w).unwrap().to_string();
            assert!(a <= len && c <= len, "selection {a}, {c} of {len}");
            assert!(text.is_char_boundary(a) && text.is_char_boundary(c), "selection {a}, {c} in {text:?}");
            let (lo, hi) = (a.min(c), a.max(c));
            assert_eq!(ui.selected_text(w).as_deref(), Some(&text[lo..hi]), "the selection is the text between its ends");
            assert_eq!(len, text.len());
            assert_eq!(ui.text_chars(w), Some(text.chars().count()));
            for at in [a, c] {
                let chars = text[..at].chars().count();
                assert_eq!(ui.text_bytes_to_chars(w, at), Some(chars));
                assert_eq!(ui.text_chars_to_bytes(w, chars), Some(at));
            }
        }
    }
    let (vw, vh) = ui.viewport();
    let open = ui.open_menus();
    for &m in &open {
        assert_eq!(ui.kind(m), Some(WidgetKind::Menu));
        let r = ui.menu_popup_rect(m).expect("an open menu has a place");
        if vw > 0 && vh > 0 {
            assert!(r.x >= 0 && r.y >= 0, "{r:?}");
            assert!(
                r.x as i64 + r.w as i64 <= vw as i64 + 1 && r.y as i64 + r.h as i64 <= vh as i64 + 1,
                "{r:?} in {vw}x{vh}"
            );
        }
    }
    if let Some(h) = ui.menu_highlight() {
        assert_eq!(ui.parent(h), open.last().copied());
    }
    if let Some(f) = ui.focused() {
        assert!(ui.contains(f));
    }
    if let Some((w, tag)) = ui.hovered_link() {
        let has = ui.rich_text(w).is_some_and(|r| r.spans().iter().any(|s| s.tag == tag && !s.range.is_empty()));
        assert!(has, "hovered link {tag} of {w:?}");
    }
    let dialogs = ui.dialogs();
    for &d in &dialogs {
        assert_eq!(ui.kind(d), Some(WidgetKind::Dialog));
        if let (Some(r), true) = (ui.rect(d), vw > 0 && vh > 0) {
            assert!(r.x >= 0 && r.y >= 0, "{r:?}");
            assert!(r.x as i64 + r.w as i64 <= vw as i64 && r.y as i64 + r.h as i64 <= vh as i64, "{r:?} in {vw}x{vh}");
        }
    }
    if ui.contains(grid) {
        if let Some(c) = ui.view_cursor(grid) {
            assert!(ui.view_row_index(grid, c).is_some(), "the cursor is an item");
        }
        let side = ui.thumbnail_size(grid).map(|s| ((s * ui.scale()).round() as u32).max(1)).unwrap();
        let (bytes, budget) = (ui.thumbnail_bytes(grid).unwrap(), ui.thumbnail_budget(grid).unwrap());
        let mut sum = 0;
        for &k in given {
            if let Some(img) = ui.thumbnail_image(grid, k) {
                assert_eq!(ui.image_owner(img), Some(grid));
                let p = ui.image_pixels(img).expect("a live copy");
                assert!(p.width() <= side && p.height() <= side, "{}x{} in {side}", p.width(), p.height());
                sum += p.as_bytes().len();
                if bytes > budget {
                    assert!(ui.thumbnail_rect(grid, k).is_some(), "past the budget only by copies that show");
                }
            }
        }
        assert_eq!(sum, bytes);
    }
    if let (Some(&top), Some(f)) = (dialogs.last(), ui.focused()) {
        let mut w = Some(f);
        while w.is_some_and(|x| x != top) {
            w = ui.parent(w.unwrap());
        }
        assert_eq!(w, Some(top), "the focus is inside the top dialog");
    }
}

fuzz_target!(|data: &[u8]| {
    // 0.36 2b3: with the first byte's top bit, text fields lay lines of more than a few bytes out in chunks (each
    // checked against the line laid out whole by `check_text_field`).
    if data.first().is_some_and(|b| b & 0x80 != 0) {
        brightkiln::ui::set_text_chunks(16 + usize::from(data[0] & 15), 4 + usize::from(data[0] >> 4 & 7));
    }
    let (mut ui, ws, cmds, dialog, grid) = build();
    brightkiln::ui::set_text_chunks(0, 0);
    let mut surface = Surface::new(64, 48);
    let mut given: Vec<u64> = Vec::new();
    for (n, op) in data.chunks(4).enumerate() {
        let b = |i: usize| op.get(i).copied().unwrap_or(0);
        let (x, y) = (b(1) as i32 * 2 - 40, b(2) as i32 * 2 - 40);
        match b(0) % 22 {
            0..=2 => {
                ui.pointer_moved(x, y);
            }
            3 | 4 => {
                ui.pointer_button(if b(3) & 1 == 0 { 1 } else { 3 }, b(0) & 16 == 0, x, y);
            }
            5..=8 => {
                let k = KEYS[b(1) as usize % KEYS.len()];
                ui.key(k, b(3) & 1 == 0, Mods::from_bits(b(2) & 15).unwrap());
            }
            9 => {
                ui.pointer_wheel(0.0, b(1) as f32 - 128.0, x, y);
            }
            10 => {
                let tokens = [
                    "x",
                    "a",
                    "A",
                    " ",
                    "é",
                    "xa",
                    "e\u{301}",
                    "👨\u{200D}👩",
                    "🇫🇷",
                    "1\u{FE0F}\u{20E3}",
                    "\u{1100}\u{1161}",
                    "क्षि",
                ];
                ui.type_text(tokens[b(1) as usize % tokens.len()]);
                if b(2) & 1 == 0 {
                    let _ = ui.step(f32::from(b(3)) / 100.0);
                }
            }
            11 => {
                let w = ws[b(1) as usize % ws.len()];
                let _ = match b(2) % 4 {
                    0 => ui.set_visible(w, b(3) & 1 == 0),
                    1 => ui.set_enabled(w, b(3) & 1 == 0),
                    2 if b(3) == 255 => ui.remove(w),
                    _ => ui.open_menu(w, x, y),
                };
            }
            12 if b(3) & 3 == 3 => {
                let map = (b(2) & 1 == 0).then(|| std::sync::Arc::new(Invert(b(2))) as std::sync::Arc<dyn ColorMap>);
                let _ = ui.set_thumbnail_display(grid, map);
            }
            12 => {
                let c = cmds[b(1) as usize % cmds.len()];
                let _ = ui.set_command_enabled(c, b(2) & 1 == 0);
            }
            13 => {
                let _ = ui.set_scale([1.0, 1.5, 2.0, 0.25, 16.0][b(1) as usize % 5]);
            }
            14 => {
                ui.set_viewport(b(1) as u32 * 3, b(2) as u32 * 2);
            }
            // rows dragged out (0.36 4c2): on and off
            15 if b(1) & 0xf0 == 0xf0 => {
                let _ = ui.set_rows_drag_out(grid, b(2) & 1 == 0);
            }
            15 => match b(1) % 6 {
                0 => {
                    let (w, h) = (1 + u32::from(b(3)) * 3 % 300, 1 + u32::from(b(2)) * 7 % 500);
                    let mut s = Surface::new(w, h);
                    s.fill(brightkiln::Color::new(b(2), b(3), 9, b(3) | 1));
                    let key = u64::from(b(2)) * 3 + u64::from(b(3) & 1);
                    if ui.set_thumbnail(grid, key, &s).is_ok() && !given.contains(&key) {
                        given.push(key);
                    }
                }
                1 => {
                    let _ = ui.forget_thumbnail(grid, (b(2) & 1 == 0).then(|| u64::from(b(3)) * 3));
                }
                2 => {
                    let _ = ui.set_thumbnail_budget(grid, usize::from(b(2)) * usize::from(b(3)) * 64);
                }
                3 => {
                    let _ = ui.set_thumbnail_size(grid, 8.0 + f32::from(b(2)) * 4.5);
                }
                4 => {
                    let modes = [SelectionMode::None, SelectionMode::Single, SelectionMode::Multi];
                    let _ = ui.set_selection_mode(grid, modes[b(2) as usize % 3]);
                }
                _ => {
                    let n = [0, 1, 7, 10_000][b(2) as usize % 4];
                    let _ = ui.set_view_source(grid, Box::new(Items(n)));
                }
            },
            16 => {
                let _ = ui.open_dialog(dialog);
            }
            17 if ui.dialogs().len() < 8 => {
                let buttons = [Buttons::Ok, Buttons::OkCancel, Buttons::YesNo, Buttons::YesNoCancel];
                let _ = ui.question_dialog("Q", "line\nline", buttons[b(1) as usize % 4]);
            }
            18 => {
                if let Some(&top) = ui.dialogs().last() {
                    let _ = ui.close_dialog(top, b(1) as u32);
                }
            }
            19 => match b(1) % 4 {
                0 => {
                    let _ = ui.set_dialog_hold(dialog, b(2) & 1 == 0);
                }
                1 if ui.dialogs().len() < 8 => {
                    let _ = ui.color_dialog("C", [b(2) as u16, 0, 0, 255], 8);
                }
                2 => ui.add_recent_color([b(2) as u16 * 257, b(3) as u16, 0, 65535]),
                _ => {
                    let w = ws[b(2) as usize % ws.len()];
                    let _ = ui.set_color_picker_depth(w, if b(3) & 1 == 0 { 8 } else { 16 });
                }
            },
            _ if b(3) & 1 == 1 => match b(2) % 13 {
                0 => {
                    let _ = ui.set_wrap(ws[4], b(1) & 1 == 0);
                }
                1 => {
                    let w = ws[5 + b(1) as usize % 3];
                    let _ = ui.set_text(w, TEXTS[(b(1) >> 2) as usize % TEXTS.len()]);
                }
                2 => {
                    let w = ws[[2, 4, 5, 6, 7][b(1) as usize % 5]];
                    let aligns = [Align::Start, Align::End, Align::Center, Align::Justify];
                    let _ = ui.set_text_align(w, aligns[(b(1) >> 3) as usize % 4]);
                }
                3 => {
                    let w = ws[[2, 4][b(1) as usize & 1]];
                    let _ = ui.set_placeholder(w, TEXTS[(b(1) >> 1) as usize % TEXTS.len()]);
                }
                4 => {
                    let w = ws[[4, 6][b(1) as usize & 1]];
                    let _ = ui.set_size(w, Size::Fixed(f32::from(b(1) >> 1) * 3.0), Size::Fixed(f32::from(b(1)) / 2.0));
                    let _ = ui.set_wrap_width(ws[6], Some(f32::from(b(1)) * 2.0));
                    let _ = ui.set_max_lines(ws[6], (b(1) & 4 == 0).then_some(usize::from(b(1) >> 5)));
                }
                5 => {
                    let _ = match b(1) % 3 {
                        0 => ui.ime_preedit(["か", "kana", "e\u{301}x"][(b(1) >> 2) as usize % 3], Some((0, 1))),
                        1 => ui.ime_commit("漢"),
                        _ => ui.ime_cancel(),
                    };
                }
                6 if b(1) & 0x40 != 0 => {
                    // A find bar opened or closed from code (0.36 3a3), or keys of its own.
                    let bar = ws[ws.len() - [10, 5][b(1) as usize & 1]];
                    match b(1) >> 1 & 3 {
                        0 | 1 => {
                            let _ = ui.open_find_bar(bar, b(1) & 2 != 0);
                        }
                        2 => {
                            let _ = ui.close_find_bar(bar);
                        }
                        _ => {
                            let keys = [BK_K_F, BK_K_H, BK_K_G, BK_K_RETURN, BK_K_ESCAPE];
                            let mods = Mods::from_bits(b(0) >> 4).unwrap_or(Mods::NONE);
                            ui.key(keys[b(0) as usize % 5], true, mods);
                            ui.key(keys[b(0) as usize % 5], false, mods);
                        }
                    }
                    if ui.is_find_bar_open(bar) && ui.kind(bar).is_some() {
                        ui.layout();
                        let count = ui.find_bar_part(bar, FindBarPart::Count).unwrap();
                        let query = ui.find_bar_part(bar, FindBarPart::Query).unwrap();
                        assert_eq!(ui.text(count) == Some(""), ui.text(query) == Some(""));
                    }
                }
                6 if b(1) & 0x80 != 0 => 'find: {
                    // Finding and replacing (0.36 3a2) in the text input and the text area: a query, matches stepped
                    // through, one or all replaced; what is selected and counted is what a search of the text finds.
                    let w = ws[[2, 4][b(1) as usize & 1]];
                    let Some(text) = ui.text(w).map(str::to_string) else { break 'find };
                    let Some((p, q)) = ui.text_selection(w) else { break 'find };
                    let options = FindOptions { match_case: b(0) & 1 != 0, whole_word: b(0) & 2 != 0 };
                    let words = ["e", "a b", "É", "\n", "", "か", "THE", "e\u{301}"];
                    let with = words[(b(0) >> 5) as usize];
                    match b(1) >> 1 & 3 {
                        0 => ui.set_find(w, words[(b(0) >> 2) as usize % 8], options).unwrap(),
                        1 => {
                            let found = ui.find_next(w, b(0) & 4 == 0).unwrap();
                            assert_eq!(found, ui.find_status(w).unwrap().current > 0);
                        }
                        2 => {
                            let all = ui.find_status(w).unwrap();
                            let replaced = ui.replace_match(w, with).unwrap();
                            assert!(!replaced || all.current > 0);
                        }
                        _ => {
                            let inside = b(0) & 4 != 0;
                            let want: Vec<_> = ui.find_query(w).map_or(Vec::new(), |(x, o)| {
                                let within = |r: &std::ops::Range<usize>| r.start >= p.min(q) && r.end <= p.max(q);
                                brightkiln::unicode::find(&text, x, o).filter(|r| !inside || within(r)).collect()
                            });
                            let n = ui.replace_all(w, with, inside).unwrap();
                            assert!(n == want.len() || (n < want.len() && ui.max_chars(w).is_some()));
                        }
                    }
                }
                6 => ui.set_window_focus(b(1) & 1 == 0),
                10 => {
                    // The rich label's links again, over fuzzed ranges of one of the texts.
                    let t = TEXTS[b(1) as usize % TEXTS.len()];
                    let mut rich = RichText::new(t, Style::new());
                    let cut = |v: u8| (0..=usize::from(v) % (t.len() + 1)).rev().find(|&i| t.is_char_boundary(i));
                    let (p, q) = (cut(b(0)).unwrap_or(0), cut(b(1) >> 1).unwrap_or(0));
                    let _ = rich.push_tagged_span(p.min(q)..p.max(q), Style::new(), u64::from(b(1)) + 1);
                    let _ = rich.push_tagged_span(0..p.min(q), Style::new().size_px(18.0), 1000);
                    let _ = ui.set_rich_text(ws[7], &rich);
                }
                8 | 9 => {
                    // Byte offsets from code: accepted exactly on character boundaries within the text.
                    let w = ws[[2, 4][b(1) as usize & 1]];
                    let text = ui.text(w).unwrap_or("").to_string();
                    let (p, q) = (usize::from(b(1) >> 1) % (text.len() + 3), usize::from(b(0)) % (text.len() + 3));
                    let on = |i: usize| i <= text.len() && text.is_char_boundary(i);
                    if b(2) % 10 == 8 {
                        assert_eq!(ui.set_text_selection(w, p, q).is_ok(), on(p) && on(q), "{text:?} {p} {q}");
                    } else {
                        let ok = ui.replace_range(w, p.min(q), p.max(q), "é").is_ok();
                        assert_eq!(ok, on(p) && on(q), "{text:?} {p} {q}");
                    }
                }
                11 | 12 => 'area: {
                    // The text area's styling (0.36 2b2a1): styles, clearing and links on fuzzed ranges, the
                    // selection styled (or the next typed text), rich text given, the style of a range, undo and redo.
                    let w = ws[4];
                    if ui.kind(w) != Some(WidgetKind::TextArea) {
                        break 'area; // removed by an earlier step
                    }
                    let text = ui.text(w).unwrap_or("").to_string();
                    let cut = |v: u8| (0..=usize::from(v) % (text.len() + 1)).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
                    let (p, q) = (cut(b(0)), cut(b(1)));
                    let (s0, e0) = (p.min(q), p.max(q));
                    let styles = [
                        Style::new().weight(brightkiln::text::FontWeight::bold()),
                        Style::new().size_px(30.0),
                        Style::new().size_em(0.5).color([1.0, 0.0, 0.0, 1.0]),
                        Style::new().decoration(brightkiln::text::DecorationLine::underline()),
                    ];
                    let st = &styles[(b(1) >> 4) as usize % styles.len()];
                    match (b(2) / 13 + b(1)) % 8 {
                        0 => ui.apply_text_style(w, s0, e0, st).unwrap(),
                        1 => ui.style_selection(w, st).unwrap(),
                        2 => ui.clear_text_style(w, s0, e0, &[["font", "color", "text-decoration"][b(0) as usize % 3]]).unwrap(),
                        3 => ui.set_text_link(w, s0, e0, u64::from(b(0) % 3)).unwrap(),
                        4 => {
                            let at = ui.text_style_at(w, s0, e0);
                            assert!(at.is_some(), "the style of {s0}..{e0} of {text:?}");
                        }
                        5 => {
                            let mut rich = RichText::new(TEXTS[b(0) as usize % TEXTS.len()], Style::new());
                            let t = rich.text().to_string();
                            let c2 = |v: u8| (0..=usize::from(v) % (t.len() + 1)).rev().find(|&i| t.is_char_boundary(i)).unwrap_or(0);
                            let (x, z) = (c2(b(1)), c2(b(1).wrapping_mul(7)));
                            let _ = rich.push_tagged_span(x.min(z)..x.max(z), st.clone(), u64::from(b(1) & 1));
                            ui.set_rich_text(w, &rich).unwrap();
                        }
                        6 => {
                            let _ = ui.undo(w);
                        }
                        _ => {
                            let _ = ui.redo(w);
                        }
                    }
                    // Read back flat: no span crosses or nests in another but in a link.
                    if let Some(r) = ui.rich_text(w) {
                        assert_eq!(r.text(), ui.text(w).unwrap_or(""));
                    }
                }
                _ => {
                    let mut t = *ui.theme();
                    t.caret_blink = [0.0, 0.5, 0.01, 2.0][b(1) as usize % 4];
                    t.caret_width = [1.0, 0.25, 3.5, 64.0][(b(1) >> 2) as usize % 4];
                    let _ = ui.set_theme(t);
                }
            },
            _ => {
                ui.set_platform(if b(1) & 1 == 0 { Platform::Mac } else { Platform::Other });
                if b(2) & 1 == 0 {
                    ui.close_menus();
                }
            }
        }
        ui.layout();
        check(&mut ui, grid, &given, &ws);
        let items = ui.view_row_count(grid).unwrap_or(0);
        while let Some(e) = ui.poll() {
            if let UiEventKind::RowMoved { index, .. } = e.kind {
                assert!((index as usize) < items.max(1), "a moved item's index {index} of {items}");
            }
            if let UiEventKind::LinkActivated { tag } = e.kind {
                assert!(matches!(ui.kind(e.widget), Some(WidgetKind::Label | WidgetKind::TextArea)));
                let has = ui.rich_text(e.widget).is_some_and(|r| r.spans().iter().any(|s| s.tag == tag));
                assert!(has, "link {tag} of {:?}", e.widget);
            }
        }
        if n % 8 == 7 {
            ui.draw(&mut surface);
        }
    }
    ui.draw(&mut surface);
});

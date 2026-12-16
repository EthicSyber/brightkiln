//! Text editing: text inputs and text areas (selection, keys, the pointer, undo, the clipboard, IME, wrapping) and
//! the software golden image. Regenerate the image with
//! BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui_text -- golden

use brightkiln::actions::Mods;
use brightkiln::keys::{
    BK_K_A, BK_K_BACKSPACE, BK_K_C, BK_K_DELETE, BK_K_DOWN, BK_K_END, BK_K_HOME, BK_K_LEFT, BK_K_PAGEDOWN, BK_K_RETURN,
    BK_K_RIGHT, BK_K_TAB, BK_K_UP, BK_K_V, BK_K_X, BK_K_Y, BK_K_Z,
};
use brightkiln::ui::{Clipboard, DrawCmd, Edges, Size, Ui, UiError, UiEventKind, WidgetId, WidgetKind};
use brightkiln::Font;
use brightkiln::{imageio, Color, Surface};
use proptest::prelude::*;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const CTRL: Mods = Mods::CTRL;
const SHIFT: Mods = Mods::SHIFT;
const LH: i32 = 19; // the builtin font's line height at 16 px

fn key(ui: &mut Ui, code: i32, mods: Mods) -> bool {
    let used = ui.key(code, true, mods);
    ui.key(code, false, mods);
    used
}

fn kinds(ui: &mut Ui) -> Vec<UiEventKind> {
    std::iter::from_fn(|| ui.poll()).map(|e| e.kind).collect()
}

/// A text area at (0, 0) with no padding, `w` by `h` logical pixels, focused.
fn area(ui: &mut Ui, text: &str, w: f32, h: f32) -> WidgetId {
    let root = ui.root();
    let t = ui.add_text_area(root, text).unwrap();
    ui.set_size(t, Size::Fixed(w), Size::Fixed(h)).unwrap();
    ui.set_padding(t, Some(Edges::ZERO)).unwrap();
    ui.focus(t).unwrap();
    ui.layout();
    t
}

fn width(s: &str) -> i32 {
    Font::builtin().measure(s, 16.0).0
}

fn click(ui: &mut Ui, x: i32, y: i32) {
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

/// The text drawn: each plain text command, and each line drawn of laid-out text (text fields since 0.35).
fn texts(cmds: &[DrawCmd]) -> Vec<String> {
    cmds.iter()
        .flat_map(|c| match c {
            DrawCmd::Text { text, .. } => vec![text.clone()],
            DrawCmd::Layout { layout, lines, .. } => {
                layout.lines()[lines.clone()].iter().map(|l| layout.text()[l.range.clone()].to_string()).collect()
            }
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn text_inputs_select_copy_and_paste() {
    let mut ui = Ui::new(300, 100);
    let t = ui.add_text_input(ui.root(), "hello world").unwrap();
    assert_eq!(ui.kind(t), Some(WidgetKind::TextInput));
    ui.focus(t).unwrap();
    assert_eq!((ui.caret(t), ui.text_selection(t)), (Some(11), Some((11, 11))));
    key(&mut ui, BK_K_LEFT, CTRL | SHIFT);
    assert_eq!(ui.selected_text(t).as_deref(), Some("world"));
    key(&mut ui, BK_K_C, CTRL);
    key(&mut ui, BK_K_HOME, Mods::NONE);
    assert_eq!(ui.text_selection(t), Some((0, 0)), "a move without Shift drops the selection");
    key(&mut ui, BK_K_V, Mods::SUPER);
    assert_eq!(ui.text(t), Some("worldhello world"));
    key(&mut ui, BK_K_A, CTRL);
    key(&mut ui, BK_K_X, CTRL);
    assert_eq!(ui.text(t), Some(""));
    ui.set_clipboard(Box::new(Fixed("a\nb\tc".into(), Arc::default())));
    key(&mut ui, BK_K_V, CTRL);
    assert_eq!(ui.text(t), Some("abc"), "a text input refuses line breaks and other control characters");
    key(&mut ui, BK_K_RIGHT, Mods::ALT);
    assert_eq!(ui.caret(t), Some(3));
    key(&mut ui, BK_K_LEFT, Mods::SUPER);
    assert_eq!(ui.caret(t), Some(0), "Super+Left goes to the line's start");
    key(&mut ui, BK_K_RIGHT, SHIFT);
    key(&mut ui, BK_K_RIGHT, Mods::NONE);
    assert_eq!(ui.text_selection(t), Some((1, 1)), "Right collapses a selection to its end");
    key(&mut ui, BK_K_RETURN, Mods::NONE);
    let ev = kinds(&mut ui);
    assert_eq!(ev.iter().filter(|k| **k == UiEventKind::Changed).count(), 3, "paste, cut, paste");
    assert_eq!(ev.last(), Some(&UiEventKind::Submitted));
    assert_eq!(ui.set_wrap(t, true), Err(UiError::WrongKind));
    assert_eq!(
        ui.set_text_selection(t, 0, 9),
        Err(UiError::InvalidValue("a text position is at most the text's length in bytes"))
    );
}

struct Fixed(String, Arc<Mutex<Vec<String>>>);

impl Clipboard for Fixed {
    fn get(&mut self) -> Option<String> {
        Some(self.0.clone())
    }
    fn set(&mut self, text: &str) {
        self.1.lock().unwrap().push(text.to_string());
    }
}

#[test]
fn copying_nothing_leaves_the_clipboard_alone() {
    let mut ui = Ui::new(300, 100);
    let log = Arc::new(Mutex::new(Vec::new()));
    ui.set_clipboard(Box::new(Fixed("x".into(), log.clone())));
    let t = ui.add_text_input(ui.root(), "abc").unwrap();
    ui.focus(t).unwrap();
    key(&mut ui, BK_K_C, CTRL);
    assert!(log.lock().unwrap().is_empty());
    ui.set_text_selection(t, 1, 3).unwrap();
    key(&mut ui, BK_K_X, CTRL);
    assert_eq!(*log.lock().unwrap(), ["bc"]);
    assert_eq!(ui.text(t), Some("a"));
}

#[test]
fn text_areas_edit_lines_and_move_by_rows() {
    let mut ui = Ui::new(400, 300);
    let t = area(&mut ui, "first line\nsecond\nfirst line again", 300.0, 200.0);
    assert_eq!((ui.kind(t), ui.text_line_count(t), ui.text_len(t)), (Some(WidgetKind::TextArea), Some(3), Some(34)));
    key(&mut ui, BK_K_HOME, CTRL);
    assert_eq!(ui.caret(t), Some(0));
    key(&mut ui, BK_K_END, Mods::NONE);
    assert_eq!(ui.caret(t), Some(10));
    key(&mut ui, BK_K_DOWN, Mods::NONE);
    assert_eq!(ui.caret(t), Some(17), "the end of the shorter line");
    key(&mut ui, BK_K_DOWN, Mods::NONE);
    assert_eq!(ui.caret(t), Some(28), "back to the column aimed at (Down keeps it)");
    key(&mut ui, BK_K_DOWN, Mods::NONE);
    assert_eq!(ui.caret(t), Some(34), "past the last row: the very end");
    key(&mut ui, BK_K_UP, Mods::SUPER | SHIFT);
    assert_eq!(ui.text_selection(t), Some((34, 0)));
    key(&mut ui, BK_K_UP, Mods::NONE);
    assert_eq!(ui.caret(t), Some(0));
    key(&mut ui, BK_K_PAGEDOWN, Mods::NONE);
    assert_eq!(ui.caret(t), Some(34));
    key(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(ui.type_text("4\r\n5"));
    assert_eq!(ui.text(t), Some("first line\nsecond\nfirst line again\n4\n5"));
    key(&mut ui, BK_K_BACKSPACE, Mods::SUPER);
    key(&mut ui, BK_K_BACKSPACE, Mods::NONE);
    assert_eq!(ui.text_line_count(t), Some(4));
    key(&mut ui, BK_K_RETURN, CTRL);
    let ev = kinds(&mut ui);
    assert_eq!(ev.last(), Some(&UiEventKind::Submitted));
    assert!(ui.submitted(t));
    // Tab still moves the focus; Escape still goes back.
    assert!(key(&mut ui, BK_K_TAB, Mods::NONE));
    assert_eq!(ui.focused(), Some(t), "the only focusable widget");
    assert!(ui.ime_wanted());
    ui.clear_focus();
    assert!(!ui.ime_wanted() && !ui.type_text("x"));
}

#[test]
fn words_delete_and_select() {
    let mut ui = Ui::new(400, 300);
    let t = area(&mut ui, "alpha  beta.gamma\ndelta", 300.0, 100.0);
    ui.set_text_selection(t, 0, 0).unwrap();
    let mut stops = Vec::new();
    for _ in 0..4 {
        key(&mut ui, BK_K_RIGHT, CTRL);
        stops.push(ui.caret(t).unwrap());
    }
    // UAX #29: "beta.gamma" is one word (a full stop between letters joins them, as in "e.g").
    assert_eq!(stops, [5, 17, 23, 23]);
    key(&mut ui, BK_K_BACKSPACE, Mods::ALT);
    assert_eq!(ui.text(t), Some("alpha  beta.gamma\n"));
    key(&mut ui, BK_K_BACKSPACE, CTRL);
    assert_eq!(ui.text(t), Some("alpha  "), "the line break and the word before it");
    ui.set_text_selection(t, 0, 0).unwrap();
    key(&mut ui, BK_K_DELETE, CTRL);
    assert_eq!(ui.text(t), Some("  "));
}

#[test]
fn word_moves_on_a_plain_sentence() {
    // The stops of 0.34's word moves (spaces, word characters, runs of other characters) on plain ASCII.
    let mut ui = Ui::new(400, 300);
    let t = area(&mut ui, "The quick, brown fox... jumps!", 380.0, 100.0);
    ui.set_text_selection(t, 0, 0).unwrap();
    let mut stops = Vec::new();
    for _ in 0..9 {
        key(&mut ui, BK_K_RIGHT, CTRL);
        stops.push(ui.caret(t).unwrap());
    }
    assert_eq!(stops, [3, 9, 10, 16, 20, 23, 29, 30, 30]);
    stops.clear();
    for _ in 0..9 {
        key(&mut ui, BK_K_LEFT, Mods::ALT);
        stops.push(ui.caret(t).unwrap());
    }
    assert_eq!(stops, [29, 24, 20, 17, 11, 9, 4, 0, 0]);
}

#[test]
fn words_by_uax29() {
    let mut ui = Ui::new(400, 300);
    let t = area(&mut ui, "Don't pay $3.14 for foo_bar 日本 👍🏽!", 380.0, 100.0);
    ui.set_text_selection(t, 0, 0).unwrap();
    let mut stops = Vec::new();
    for _ in 0..9 {
        key(&mut ui, BK_K_RIGHT, CTRL);
        stops.push(ui.caret(t).unwrap());
    }
    // Ideographs are a word each (no dictionary); an emoji and the punctuation after it are one run. Bytes: each
    // ideograph is 3, the thumb and its skin tone 8.
    assert_eq!(stops, [5, 9, 11, 15, 19, 27, 31, 34, 44]);
}

/// A focused text input holding `text`.
fn input(ui: &mut Ui, text: &str) -> WidgetId {
    let t = ui.add_text_input(ui.root(), text).unwrap();
    ui.set_size(t, Size::Fixed(380.0), Size::Fixed(30.0)).unwrap();
    ui.focus(t).unwrap();
    ui.layout();
    t
}

#[test]
fn moves_and_deletes_go_by_grapheme_cluster() {
    let mut ui = Ui::new(400, 100);
    // a, e and a combining acute, a family (three people joined by ZWJ), a flag, x: in bytes 0, 1..4, 4..22,
    // 22..30, 30.
    let text = "ae\u{301}👨\u{200D}👩\u{200D}👧🇫🇷x";
    let t = input(&mut ui, text);
    ui.set_text_selection(t, 0, 0).unwrap();
    let mut stops = Vec::new();
    for _ in 0..6 {
        key(&mut ui, BK_K_RIGHT, Mods::NONE);
        stops.push(ui.caret(t).unwrap());
    }
    assert_eq!(stops, [1, 4, 22, 30, 31, 31]);
    stops.clear();
    for _ in 0..6 {
        key(&mut ui, BK_K_LEFT, SHIFT);
        stops.push(ui.caret(t).unwrap());
    }
    assert_eq!(stops, [30, 22, 4, 1, 0, 0]);
    assert_eq!(ui.text_selection(t), Some((31, 0)), "Shift extends by clusters too");
    // Delete takes the whole cluster after the caret.
    ui.set_text_selection(t, 1, 1).unwrap();
    key(&mut ui, BK_K_DELETE, Mods::NONE);
    assert_eq!(ui.text(t), Some("a👨\u{200D}👩\u{200D}👧🇫🇷x"));
    // Backspace: one code point, but emoji sequences whole.
    ui.set_text_selection(t, 0, 0).unwrap();
    key(&mut ui, BK_K_Z, CTRL);
    key(&mut ui, BK_K_END, Mods::NONE);
    let mut after = Vec::new();
    for _ in 0..5 {
        key(&mut ui, BK_K_BACKSPACE, Mods::NONE);
        after.push(ui.text(t).unwrap().to_string());
    }
    assert_eq!(
        after,
        ["ae\u{301}👨\u{200D}👩\u{200D}👧🇫🇷", "ae\u{301}👨\u{200D}👩\u{200D}👧", "ae\u{301}", "ae", "a",]
    );
}

#[test]
fn backspace_takes_one_code_point_but_emoji_sequences_whole() {
    let mut ui = Ui::new(400, 100);
    let cases = [
        ("\u{1100}\u{1161}\u{11A8}", "\u{1100}\u{1161}"), // Hangul jamo: the last jamo
        ("क्षि", "क्ष"),                                    // Devanagari: the vowel sign
        ("1\u{FE0F}\u{20E3}", ""),                        // a keycap
        ("👍🏽", ""),                                       // a skin tone
        ("❤\u{FE0F}", ""),                                // a variation selector
        ("🏴\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}", ""), // a tag sequence
        ("o\u{308}\u{301}", "o\u{308}"),                  // marks one at a time
    ];
    for (text, want) in cases {
        let t = input(&mut ui, text);
        key(&mut ui, BK_K_BACKSPACE, Mods::NONE);
        assert_eq!(ui.text(t), Some(want), "{text:?}");
        ui.remove(t).unwrap();
    }
}

#[test]
fn clicks_land_on_cluster_boundaries() {
    let mut ui = Ui::new(400, 100);
    let text = "a👨\u{200D}👩\u{200D}👧b";
    let t = input(&mut ui, text);
    let r = ui.rect(t).unwrap();
    for i in 0..80 {
        click(&mut ui, r.x + i, r.y + r.h / 2);
        ui.step(1.0).unwrap();
        let c = ui.caret(t).unwrap();
        assert!([0, 1, 19, 20].contains(&c), "x {i}: caret {c} inside the family");
    }
}

#[test]
fn double_click_drags_by_words_and_triple_by_lines() {
    let mut ui = Ui::new(400, 300);
    let t = area(&mut ui, "one two three\nfour five", 380.0, 200.0);
    let r = ui.rect(t).unwrap();
    let y = r.y + 5;
    let at = (r.x + width("one tw"), y);
    ui.step(0.0).unwrap();
    click(&mut ui, at.0, at.1);
    ui.step(0.1).unwrap();
    ui.pointer_button(1, true, at.0, at.1);
    assert_eq!(ui.selected_text(t).as_deref(), Some("two"));
    ui.pointer_moved(r.x + width("one two th"), y);
    assert_eq!(ui.text_selection(t), Some((4, 13)), "the word under the pointer joins");
    ui.pointer_moved(r.x + width("o"), y);
    assert_eq!(ui.text_selection(t), Some((7, 0)), "going left, the first word's end is the anchor");
    ui.pointer_button(1, false, r.x + width("o"), y);
    // A triple click, then a drag to the next line: whole lines.
    ui.step(1.0).unwrap();
    click(&mut ui, at.0, at.1);
    ui.step(0.1).unwrap();
    click(&mut ui, at.0, at.1);
    ui.step(0.1).unwrap();
    ui.pointer_button(1, true, at.0, at.1);
    assert_eq!(ui.selected_text(t).as_deref(), Some("one two three\n"));
    ui.pointer_moved(r.x + width("fo"), y + LH);
    assert_eq!(ui.selected_text(t).as_deref(), Some("one two three\nfour five"));
    ui.pointer_button(1, false, r.x + width("fo"), y + LH);
}

#[test]
fn undo_groups_typing_and_deleting() {
    let mut ui = Ui::new(300, 200);
    let t = area(&mut ui, "", 200.0, 100.0);
    ui.step(0.0).unwrap();
    for c in ["a", "b", "c", " ", "d", "e"] {
        ui.type_text(c);
        ui.step(0.1).unwrap();
    }
    assert_eq!(ui.text(t), Some("abc de"));
    key(&mut ui, BK_K_Z, CTRL);
    assert_eq!(ui.text(t), Some("abc "), "a new word after a space starts a new step");
    key(&mut ui, BK_K_Z, CTRL);
    assert_eq!(ui.text(t), Some(""));
    assert!(!ui.can_undo(t) && ui.can_redo(t));
    key(&mut ui, BK_K_Z, CTRL | SHIFT);
    key(&mut ui, BK_K_Y, CTRL);
    assert_eq!((ui.text(t), ui.caret(t)), (Some("abc de"), Some(6)));
    // A pause splits typing; so does switching to deleting, and moving the caret.
    ui.type_text("f");
    ui.step(1.5).unwrap();
    ui.type_text("g");
    key(&mut ui, BK_K_BACKSPACE, Mods::NONE);
    key(&mut ui, BK_K_BACKSPACE, Mods::NONE);
    key(&mut ui, BK_K_LEFT, Mods::NONE);
    key(&mut ui, BK_K_BACKSPACE, Mods::NONE);
    assert_eq!(ui.text(t), Some("abc e"));
    let mut seen = Vec::new();
    while ui.undo(t).unwrap() {
        seen.push(ui.text(t).unwrap().to_string());
    }
    assert_eq!(seen, ["abc de", "abc defg", "abc def", "abc de", "abc ", ""]);
    assert!(kinds(&mut ui).iter().all(|k| *k == UiEventKind::Changed), "Ui::undo queues nothing more");
    // Paste and IME commits are steps of their own; replace_range is undoable; set_text clears the history.
    ui.type_text("x");
    key(&mut ui, BK_K_A, CTRL);
    key(&mut ui, BK_K_C, CTRL);
    key(&mut ui, BK_K_END, Mods::NONE);
    key(&mut ui, BK_K_V, CTRL);
    ui.type_text("y");
    assert!(ui.ime_commit("z"));
    ui.type_text("w");
    assert_eq!(ui.text(t), Some("xxyzw"));
    for want in ["xxyz", "xxy", "xx", "x"] {
        ui.undo(t).unwrap();
        assert_eq!(ui.text(t), Some(want));
    }
    ui.replace_range(t, 0, 1, "hello\nworld").unwrap();
    assert_eq!((ui.text(t), ui.caret(t), ui.text_line_count(t)), (Some("hello\nworld"), Some(11), Some(2)));
    ui.undo(t).unwrap();
    assert_eq!(ui.text(t), Some("x"));
    ui.set_text(t, "new").unwrap();
    assert!(!ui.can_undo(t) && !ui.can_redo(t));
    assert_eq!(
        ui.replace_range(t, 2, 9, ""),
        Err(UiError::InvalidValue("a text position is at most the text's length in bytes"))
    );
}

#[test]
fn undo_limit_and_max_chars() {
    let mut ui = Ui::new(300, 200);
    let t = area(&mut ui, "", 200.0, 100.0);
    assert_eq!(ui.undo_limit(t), Some(1000));
    ui.set_undo_limit(t, 2).unwrap();
    for w in ["a ", "b ", "c "] {
        ui.type_text(w);
        key(&mut ui, BK_K_LEFT, Mods::NONE);
        key(&mut ui, BK_K_RIGHT, Mods::NONE);
    }
    while ui.undo(t).unwrap() {}
    assert_eq!(ui.text(t), Some("a "), "only two steps kept");
    ui.set_max_chars(t, Some(4)).unwrap();
    ui.type_text("x\nyz");
    assert_eq!(ui.text(t), Some("a x\n"));
    ui.set_undo_limit(t, 0).unwrap();
    key(&mut ui, BK_K_BACKSPACE, Mods::NONE);
    assert!(!ui.can_undo(t));
    assert_eq!(ui.undo(WidgetId(1)), Err(UiError::WrongKind));
}

#[test]
fn the_pointer_places_selects_and_multi_clicks() {
    let mut ui = Ui::new(400, 300);
    let t = area(&mut ui, "one two three\nsecond line", 300.0, 200.0);
    let r = ui.rect(t).unwrap();
    click(&mut ui, r.x + width("one t") + 1, r.y + 5);
    assert_eq!(ui.text_selection(t), Some((5, 5)));
    // Drag down a row.
    ui.pointer_button(1, true, r.x + width("on") + 1, r.y + 5);
    ui.pointer_moved(r.x + width("seco") + 1, r.y + LH + 5);
    ui.pointer_button(1, false, r.x + width("seco") + 1, r.y + LH + 5);
    assert_eq!(ui.selected_text(t).as_deref(), Some("e two three\nseco"));
    ui.set_modifiers(SHIFT);
    click(&mut ui, r.x + 1, r.y + 5);
    assert_eq!(ui.text_selection(t), Some((2, 0)), "Shift+click moves the caret, keeping the anchor");
    ui.set_modifiers(Mods::NONE);
    // Double and triple clicks count only once the Ui steps.
    let at = (r.x + width("one tw"), r.y + 5);
    click(&mut ui, at.0, at.1);
    click(&mut ui, at.0, at.1);
    assert_eq!(ui.selected_text(t).as_deref(), Some(""));
    ui.step(0.1).unwrap();
    click(&mut ui, at.0, at.1);
    ui.step(0.1).unwrap();
    click(&mut ui, at.0, at.1);
    assert_eq!(ui.selected_text(t).as_deref(), Some("two"));
    ui.step(0.1).unwrap();
    click(&mut ui, at.0, at.1);
    assert_eq!(ui.selected_text(t).as_deref(), Some("one two three\n"));
    ui.step(1.0).unwrap();
    click(&mut ui, at.0, at.1);
    assert_eq!(ui.selected_text(t).as_deref(), Some(""), "too late: a single click");
}

#[test]
fn dragging_past_the_edge_scrolls() {
    let mut ui = Ui::new(400, 300);
    let text: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
    let t = area(&mut ui, &text.join("\n"), 200.0, 5.0 * LH as f32);
    key(&mut ui, BK_K_HOME, CTRL);
    ui.layout();
    assert_eq!(ui.scroll_offset(t), Some((0.0, 0.0)));
    let r = ui.rect(t).unwrap();
    ui.step(0.0).unwrap();
    ui.pointer_button(1, true, r.x + 1, r.y + 2);
    ui.pointer_moved(r.x + 2, r.y + r.h + 30);
    let first = ui.scroll_offset(t).unwrap().1;
    ui.layout();
    let first = first.max(ui.scroll_offset(t).unwrap().1);
    for _ in 0..10 {
        ui.step(1.0 / 60.0).unwrap();
    }
    let later = ui.scroll_offset(t).unwrap().1;
    assert!(later > first && first > 0.0, "{first} then {later}");
    ui.pointer_button(1, false, r.x + 2, r.y + r.h + 30);
    let (a, c) = ui.text_selection(t).unwrap();
    assert!(a == 0 && c > 10, "{a} {c}");
    // The wheel scrolls a text area too.
    assert!(ui.pointer_wheel(0.0, 1.0, r.x + 5, r.y + 5));
    assert!(ui.scroll_offset(t).unwrap().1 < later);
}

#[test]
fn wrapping_breaks_lines_at_spaces() {
    let mut ui = Ui::new(400, 300);
    let t = area(&mut ui, "aaa bbb ccc ddd", 0.0, 200.0);
    let w = width("aaa bbb ") as f32 + 4.0;
    ui.set_size(t, Size::Fixed(w), Size::Fixed(200.0)).unwrap();
    assert_eq!(ui.wrap(t), Some(false));
    ui.layout();
    assert!(ui.scroll_content_size(t).unwrap().0 > w, "unwrapped: wider than the box");
    ui.set_wrap(t, true).unwrap();
    ui.layout();
    let cmds = ui.draw_list().to_vec();
    assert_eq!(texts(&cmds), ["aaa bbb ", "ccc ddd"]);
    assert_eq!(ui.scroll_content_size(t).unwrap().1, 200.0);
    key(&mut ui, BK_K_HOME, CTRL);
    key(&mut ui, BK_K_END, Mods::NONE);
    assert_eq!(ui.caret(t), Some(8), "End goes after the space a wrapped row ends with (upstream, on that row)");
    key(&mut ui, BK_K_DOWN, Mods::NONE);
    assert!(ui.caret(t).unwrap() > 8, "on the second row");
    key(&mut ui, BK_K_HOME, Mods::NONE);
    assert_eq!(ui.caret(t), Some(8), "Home: the start of the row");
    ui.type_text("x");
    ui.layout();
    assert_eq!(texts(ui.draw_list()), ["aaa bbb ", "xccc ddd"]);
}

#[test]
fn only_visible_lines_are_drawn() {
    let mut ui = Ui::new(400, 300);
    let text: Vec<String> = (0..100_000).map(|i| format!("row {i}")).collect();
    let t = area(&mut ui, &text.join("\n"), 300.0, 10.0 * LH as f32);
    assert_eq!(ui.text_line_count(t), Some(100_000));
    let shown = texts(ui.draw_list());
    assert!(shown.len() <= 11 && shown.last().map(String::as_str) == Some("row 99999"), "{shown:?}");
    key(&mut ui, BK_K_HOME, CTRL);
    assert_eq!(texts(ui.draw_list())[0], "row 0");
    ui.type_text("x");
    assert_eq!(texts(ui.draw_list())[0], "xrow 0");
    let (_, h) = ui.scroll_content_size(t).unwrap();
    assert_eq!(h, 100_000.0 * LH as f32);
}

#[test]
fn ime_composition_shows_but_is_not_text() {
    let mut ui = Ui::new(300, 100);
    let t = ui.add_text_input(ui.root(), "ab").unwrap();
    assert!(!ui.ime_preedit("x", None) && ui.ime_rect().is_none());
    ui.focus(t).unwrap();
    key(&mut ui, BK_K_LEFT, Mods::NONE);
    assert!(ui.ime_preedit("にほ", Some((0, 3)))); // bytes of the composition (0.36)
    assert_eq!(ui.text(t), Some("ab"));
    assert_eq!(texts(ui.draw_list()), ["aにほb"]);
    let caret = ui.ime_rect().unwrap();
    let base = ui.draw_list().iter().find_map(|c| match c {
        DrawCmd::Text { x, .. } | DrawCmd::Layout { x, .. } => Some(*x),
        _ => None,
    });
    // Within a pixel of `Font`'s rounded-up widths: layouts place carets at exact advances (0.35).
    let want = base.unwrap() + width("a") + width("に");
    assert!((caret.x - want).abs() <= 1, "the caret at the cursor's end: {} vs {want}", caret.x);
    ui.ime_cancel();
    assert_eq!(texts(ui.draw_list()), ["ab"]);
    ui.ime_preedit("日本", None);
    assert!(ui.ime_commit("日本"));
    assert_eq!((ui.text(t), ui.caret(t)), (Some("a日本b"), Some(7)));
    assert_eq!(texts(ui.draw_list()), ["a日本b"]);
    ui.undo(t).unwrap();
    assert_eq!(ui.text(t), Some("ab"));
}

#[test]
fn selection_draws_in_the_theme_colour() {
    let mut ui = Ui::new(300, 200);
    let t = area(&mut ui, "abc\ndef", 200.0, 100.0);
    ui.set_text_selection(t, 1, 5).unwrap();
    let sel = ui.theme().selection;
    let rects: Vec<_> = ui
        .draw_list()
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Rect { rect, color } if *color == sel => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(rects.len(), 2);
    assert!(rects[0].w > width("bc"), "the line break shows as a little more");
    assert!((rects[1].w - width("d")).abs() <= 1, "{} vs {}", rects[1].w, width("d"));
    // An unfocused window: the same rectangles in the inactive colour (0.36), and back on focus.
    let inactive = ui.theme().selection_inactive;
    assert_ne!(inactive, sel);
    let count = |ui: &mut Ui, c0: Color| {
        ui.draw_list().iter().filter(|c| matches!(c, DrawCmd::Rect { color, .. } if *color == c0)).count()
    };
    ui.set_window_focus(false);
    assert_eq!((count(&mut ui, sel), count(&mut ui, inactive)), (0, 2));
    ui.set_window_focus(true);
    assert_eq!((count(&mut ui, sel), count(&mut ui, inactive)), (2, 0));
    ui.clear_focus();
    assert!(!ui.draw_list().iter().any(|c| matches!(c, DrawCmd::Rect { color, .. } if *color == sel)));
}

#[test]
fn ime_cursor_counts_bytes_of_the_composition() {
    // 0.36: the cursor is bytes of the text given (as winit gives it), mapped past dropped control characters; an
    // offset inside a character counts as the next one's start.
    let mut ui = Ui::new(300, 100);
    let t = input(&mut ui, "ab");
    key(&mut ui, BK_K_LEFT, Mods::NONE);
    let at = |ui: &mut Ui, text: &str, cursor| {
        ui.ime_preedit(text, Some(cursor));
        ui.draw_list();
        ui.ime_rect().unwrap().x
    };
    let whole = at(&mut ui, "にほ", (0, 6));
    let first = at(&mut ui, "にほ", (0, 3));
    assert!(first < whole);
    assert_eq!(at(&mut ui, "に\tほ", (0, 4)), at(&mut ui, "にほ", (0, 3)), "the tab dropped: the cursor after に");
    assert_eq!(at(&mut ui, "にほ", (0, 1)), first, "inside に: its end");
    assert_eq!(at(&mut ui, "にほ", (0, 99)), whole, "past the end: the end");
    assert_eq!(ui.text(t), Some("ab"));
}

fn golden_scene() -> Ui {
    let mut ui = Ui::new(320, 200);
    let root = ui.root();
    let col = ui.add_column(root).unwrap();
    ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let input = ui.add_text_input(col, "Single line input").unwrap();
    ui.set_text_selection(input, 7, 11).unwrap();
    let wrapped = ui.add_text_area(col, "A text area that wraps its long lines at spaces.\nSecond line.").unwrap();
    ui.set_size(wrapped, Size::Fixed(200.0), Size::Fixed(70.0)).unwrap();
    ui.set_wrap(wrapped, true).unwrap();
    let text: Vec<String> = (1..=20).map(|i| format!("{i}: some code here")).collect();
    let code = ui.add_text_area(col, &text.join("\n")).unwrap();
    ui.set_size(code, Size::Fixed(150.0), Size::Fill(1.0)).unwrap();
    ui.set_text_selection(code, 3, 25).unwrap();
    ui.focus(code).unwrap();
    ui.layout();
    ui
}

#[test]
fn golden_image() {
    let mut ui = golden_scene();
    let mut s = Surface::new(320, 200);
    s.fill(Color::new(40, 70, 60, 255));
    ui.draw(&mut s);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui_text.png");
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(&s).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(&std::fs::read(&path).expect("missing tests/golden/ui_text.png")).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join("ui_text.png"), imageio::encode_png(&s).unwrap()).ok();
            panic!("golden mismatch for ui_text: {other:?}; actual saved to target/golden-failures");
        }
    }
}

const KEYS: [i32; 10] =
    [BK_K_LEFT, BK_K_RIGHT, BK_K_UP, BK_K_DOWN, BK_K_HOME, BK_K_END, BK_K_BACKSPACE, BK_K_DELETE, BK_K_RETURN, BK_K_X];
const TOKENS: [&str; 12] =
    ["a", "b ", "é", "\n", "日本", "  ", "word", "\r\nz", "e\u{301}", "👨\u{200D}👩", "🇫🇷", "don't 3.14"];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Random typing, keys, clicks and steps keep the editor consistent, and undoing everything gives back the
    /// starting text while redoing everything gives back the end.
    #[test]
    fn random_editing_stays_consistent(
        start in prop::collection::vec(0usize..TOKENS.len(), 0..10),
        ops in prop::collection::vec((0u8..6, 0usize..64, 0u8..16), 0..60),
        wrap in any::<bool>(),
        multi in any::<bool>(),
    ) {
        let start: String = start.iter().map(|&i| TOKENS[i]).collect();
        let mut ui = Ui::new(300, 200);
        let root = ui.root();
        let t = if multi { ui.add_text_area(root, &start).unwrap() } else { ui.add_text_input(root, &start).unwrap() };
        ui.set_size(t, Size::Fixed(80.0), Size::Fixed(60.0)).unwrap();
        if multi {
            ui.set_wrap(t, wrap).unwrap();
        }
        ui.focus(t).unwrap();
        let first = ui.text(t).unwrap().to_string();
        ui.step(0.0).unwrap();
        for (op, n, m) in ops {
            ui.focus(t).unwrap();
            let mods = [Mods::NONE, Mods::CTRL, Mods::SHIFT, Mods::ALT, Mods::SUPER, Mods::SHIFT | Mods::CTRL][m as usize % 6];
            match op {
                0 => {
                    ui.type_text(TOKENS[n % TOKENS.len()]);
                }
                1 | 2 => {
                    // Undo and redo keys are left out so the history stays one line to walk.
                    let k = KEYS[n % KEYS.len()];
                    key(&mut ui, k, mods);
                }
                3 => {
                    let r = ui.rect(t).unwrap();
                    ui.set_modifiers(mods);
                    click(&mut ui, r.x + n as i32 * 2, r.y + m as i32 * 5);
                    ui.set_modifiers(Mods::NONE);
                }
                4 => ui.step(m as f32 * 0.1).unwrap(),
                _ => {
                    ui.ime_preedit(TOKENS[n % TOKENS.len()], Some((0, m as usize)));
                    if m % 2 == 0 {
                        ui.ime_commit("ok");
                    }
                }
            }
            let text = ui.text(t).unwrap().to_string();
            let len = text.len();
            let (a, c) = ui.text_selection(t).unwrap();
            prop_assert!(a <= len && c <= len && text.is_char_boundary(a) && text.is_char_boundary(c));
            if op == 1 && matches!(KEYS[n % KEYS.len()], BK_K_LEFT | BK_K_RIGHT) {
                // Moves land on cluster boundaries.
                prop_assert!(brightkiln::unicode::is_grapheme_boundary(&text, c), "{text:?} at {c}");
            }
            prop_assert_eq!(ui.text_len(t), Some(len));
            prop_assert_eq!(ui.text_chars(t), Some(text.chars().count()));
            prop_assert_eq!(ui.text_line_count(t), Some(text.matches('\n').count() + 1));
            prop_assert!(!text.chars().any(|ch| ch.is_control() && !(multi && ch == '\n')));
            prop_assert!(!ui.draw_list().is_empty());
        }
        let last = ui.text(t).unwrap().to_string();
        while ui.undo(t).unwrap() {}
        prop_assert_eq!(ui.text(t).unwrap(), first.as_str());
        while ui.redo(t).unwrap() {}
        prop_assert_eq!(ui.text(t).unwrap(), last.as_str());
    }
}

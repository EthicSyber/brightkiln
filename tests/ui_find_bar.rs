//! The find bar (0.36 3a3): opened by key and by call, the query from the selection or typed, stepping, replacing one
//! and all (in the text selected only), what it queues, its keys against shortcuts and dialogs, and what happens to
//! it when its field changes or goes.

use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{
    Chord, FindBarPart, FindOptions, Scope, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind,
};
use brightkiln::Surface;

struct Bar {
    ui: Ui,
    area: WidgetId,
    bar: WidgetId,
}

impl Bar {
    fn new(text: &str) -> Bar {
        let mut ui = Ui::new(500, 400);
        let col = ui.add_column(ui.root()).unwrap();
        let area = ui.add_text_area(col, text).unwrap();
        ui.set_size(area, Size::Fixed(400.0), Size::Fixed(200.0)).unwrap();
        let bar = ui.add_find_bar(col, area).unwrap();
        ui.set_size(bar, Size::Fixed(400.0), Size::Fit).unwrap();
        ui.set_text_selection(area, 0, 0).unwrap();
        ui.focus(area).unwrap();
        Bar { ui, area, bar }
    }

    fn key(&mut self, code: i32, mods: Mods) -> bool {
        let used = self.ui.key(code, true, mods);
        self.ui.key(code, false, mods);
        used
    }

    fn part(&self, p: FindBarPart) -> WidgetId {
        self.ui.find_bar_part(self.bar, p).unwrap()
    }

    fn click(&mut self, p: FindBarPart) {
        self.ui.layout();
        let r = self.ui.rect(self.part(p)).expect("the part shows");
        let (x, y) = (r.x + r.w.min(12) / 2, r.y + r.h / 2);
        self.ui.pointer_button(1, true, x, y);
        self.ui.pointer_button(1, false, x, y);
    }

    fn count(&mut self) -> String {
        self.ui.layout();
        self.ui.text(self.part(FindBarPart::Count)).unwrap().to_string()
    }

    fn events(&mut self) -> Vec<(WidgetId, UiEventKind)> {
        std::iter::from_fn(|| self.ui.poll()).map(|e: UiEvent| (e.widget, e.kind)).collect()
    }

    fn selected(&self) -> (usize, usize) {
        self.ui.text_selection(self.area).unwrap()
    }
}

#[test]
fn opens_steps_and_closes() {
    let mut b = Bar::new("one two One\nthree one");
    let (area, bar) = (b.area, b.bar);
    assert_eq!(b.ui.kind(bar), Some(WidgetKind::FindBar));
    b.ui.layout();
    assert!(!b.ui.is_find_bar_open(bar) && b.ui.rect(bar).is_none(), "hidden at first");
    assert!(b.key(BK_K_G, Mods::CTRL) && b.selected() == (0, 0), "nothing looked for yet");
    assert!(b.key(BK_K_F, Mods::CTRL));
    assert!(b.ui.is_find_bar_open(bar));
    assert_eq!(b.ui.focused(), Some(b.part(FindBarPart::Query)));
    assert_eq!(b.count(), "");
    // Searching as it is typed, from where the caret was, staying on the match while it still is one.
    b.ui.set_text_selection(area, 4, 4).unwrap();
    for (c, sel, count) in [("o", (6, 7), "2 / 4"), ("n", (8, 10), "2 / 3"), ("e", (8, 11), "2 / 3")] {
        b.ui.type_text(c);
        assert_eq!((b.selected(), b.count().as_str()), (sel, count), "{c}");
    }
    assert!(b.key(BK_K_RETURN, Mods::NONE));
    assert_eq!((b.selected(), b.count().as_str()), ((18, 21), "3 / 3"));
    b.key(BK_K_RETURN, Mods::NONE);
    assert_eq!(b.selected(), (0, 3), "round the end");
    b.key(BK_K_RETURN, Mods::SHIFT);
    assert_eq!(b.selected(), (18, 21));
    b.click(FindBarPart::Previous);
    assert_eq!(b.selected(), (8, 11));
    b.click(FindBarPart::Next);
    assert_eq!(b.selected(), (18, 21));
    b.key(BK_K_G, Mods::SUPER | Mods::SHIFT);
    assert_eq!(b.selected(), (8, 11));
    b.click(FindBarPart::MatchCase);
    assert_eq!(b.count(), "0 / 2");
    assert_eq!(b.ui.find_query(area), Some(("one", FindOptions { match_case: true, whole_word: false })));
    b.click(FindBarPart::MatchCase);
    b.click(FindBarPart::WholeWord);
    assert_eq!(b.count(), "2 / 3");
    b.ui.focus(b.part(FindBarPart::Query)).unwrap();
    b.ui.type_text("x");
    assert_eq!((b.count().as_str(), b.selected()), ("0 / 0", (8, 11)), "no match: the selection stays");
    assert!(b.events().is_empty(), "nothing of the bar's own is queued");
    b.ui.focus(b.part(FindBarPart::Next)).unwrap();
    assert!(b.key(BK_K_ESCAPE, Mods::NONE));
    assert!(!b.ui.is_find_bar_open(bar) && b.ui.find_query(area).is_none());
    assert_eq!((b.ui.focused(), b.selected()), (Some(area), (8, 11)));
    assert!(b.events().is_empty(), "no Back either");
    // Closed, Ctrl+G still steps by the last query, underlining nothing.
    b.ui.set_text(b.part(FindBarPart::Query), "one").unwrap();
    b.key(BK_K_G, Mods::CTRL);
    assert_eq!((b.selected(), b.ui.find_query(area)), ((18, 21), None));
    // The close button; opening again takes a selection on one line.
    b.ui.set_text_selection(area, 14, 17).unwrap();
    b.key(BK_K_F, Mods::SUPER);
    assert_eq!(b.ui.text(b.part(FindBarPart::Query)), Some("ree"));
    assert_eq!(b.ui.text_selection(b.part(FindBarPart::Query)), Some((0, 3)));
    b.click(FindBarPart::WholeWord);
    assert_eq!(b.count(), "1 / 1");
    b.click(FindBarPart::Close);
    assert!(!b.ui.is_find_bar_open(bar) && b.ui.focused() == Some(area));
    // Escape in the field is the app's, the bar open or not.
    b.ui.open_find_bar(bar, false).unwrap();
    b.ui.focus(area).unwrap();
    b.key(BK_K_ESCAPE, Mods::NONE);
    assert!(b.ui.is_find_bar_open(bar));
    b.ui.close_find_bar(bar).unwrap();
    assert_eq!(b.ui.focused(), Some(area));
}

#[test]
fn replaces_from_the_bar() {
    let mut b = Bar::new("cat cat\ncat cat");
    let area = b.area;
    b.ui.set_text_selection(area, 0, 3).unwrap();
    assert!(b.key(BK_K_H, Mods::CTRL));
    let with = b.part(FindBarPart::Replacement);
    b.ui.layout();
    assert!(b.ui.rect(with).is_some());
    b.key(BK_K_H, Mods::CTRL);
    assert_eq!(b.ui.focused(), Some(with), "again: to the new text");
    b.ui.type_text("lion");
    assert_eq!(b.count(), "1 / 4");
    b.key(BK_K_RETURN, Mods::NONE);
    assert_eq!((b.ui.text(area), b.selected()), (Some("lion cat\ncat cat"), (5, 8)));
    assert_eq!(b.events(), [(area, UiEventKind::Changed)], "as typing in the field does");
    b.click(FindBarPart::Replace);
    assert_eq!(b.ui.text(area), Some("lion lion\ncat cat"));
    assert_eq!(b.count(), "1 / 2");
    b.click(FindBarPart::ReplaceAll);
    assert_eq!((b.count().as_str(), b.ui.text(area)), ("0 / 0", Some("lion lion\nlion lion")));
    assert_eq!(b.events().len(), 2);
    b.click(FindBarPart::ReplaceAll);
    assert!(b.events().is_empty(), "nothing replaced, nothing queued");
    b.ui.undo(area).unwrap();
    assert_eq!((b.count().as_str(), b.ui.text(area)), ("1 / 2", Some("lion lion\ncat cat")));
    // Opened for finding alone, the replacing parts go; Command+Alt+F brings them.
    b.ui.open_find_bar(b.bar, false).unwrap();
    assert!(b.ui.rect(with).is_none());
    b.ui.focus(area).unwrap();
    b.key(BK_K_F, Mods::SUPER | Mods::ALT);
    assert!(b.ui.rect(with).is_some());
    // Ctrl+Alt is AltGr on some keyboards: not the bar's.
    b.ui.close_find_bar(b.bar).unwrap();
    b.key(BK_K_F, Mods::CTRL | Mods::ALT);
    assert!(!b.ui.is_find_bar_open(b.bar));
}

#[test]
fn replaces_in_the_text_selected() {
    let text = "a1\na2\na3\na4";
    let mut b = Bar::new(text);
    let area = b.area;
    b.ui.set_text_selection(area, 8, 3).unwrap(); // lines 2 and 3
    b.ui.open_find_bar(b.bar, true).unwrap();
    let inside = b.part(FindBarPart::InSelection);
    assert!(b.ui.is_enabled(inside));
    assert_eq!(b.ui.text(b.part(FindBarPart::Query)), Some(""), "several lines are no query");
    b.ui.type_text("a");
    assert_eq!(b.selected(), (3, 4), "the first in what was selected");
    b.ui.set_text(b.part(FindBarPart::Replacement), "bb").unwrap();
    b.click(FindBarPart::Replace);
    assert_eq!((b.ui.text(area), b.selected()), (Some("a1\nbb2\na3\na4"), (7, 8)));
    b.click(FindBarPart::InSelection);
    assert_eq!(b.ui.checked(inside), Some(true));
    b.click(FindBarPart::ReplaceAll);
    assert_eq!(b.ui.text(area), Some("a1\nbb2\nbb3\na4"), "only there, though the matches moved the selection");
    assert_eq!(b.ui.selected_text(area).as_deref(), Some("bb2\nbb3"));
    assert!(b.ui.is_enabled(inside) && b.ui.checked(inside) == Some(true));
    // The text changed by someone else: there is no such text any more.
    b.ui.replace_range(area, 0, 0, "a0\n").unwrap();
    b.ui.layout();
    assert!(!b.ui.is_enabled(inside) && b.ui.checked(inside) == Some(false));
    // Selecting several lines in the field while the bar is open gives one again.
    b.ui.focus(area).unwrap();
    b.ui.set_text_selection(area, 0, 5).unwrap();
    b.ui.layout();
    assert!(b.ui.is_enabled(inside));
    b.click(FindBarPart::InSelection);
    b.click(FindBarPart::ReplaceAll);
    assert_eq!(b.ui.text(area), Some("bb0\nbb1\nbb2\nbb3\na4"));
}

#[test]
fn its_keys_come_first_but_only_there() {
    let mut b = Bar::new("find me");
    let (area, bar) = (b.area, b.bar);
    let col = b.ui.parent(area).unwrap();
    let other = b.ui.add_text_input(col, "elsewhere").unwrap();
    let (find, group) = (b.ui.add_command(None).unwrap(), b.ui.add_command(None).unwrap());
    b.ui.bind_shortcut(find, Chord::parse("primary+f").unwrap(), Scope::Global).unwrap();
    b.ui.bind_shortcut(group, Chord::parse("primary+g").unwrap(), Scope::Global).unwrap();
    for (m, keys) in [(Mods::CTRL, brightkiln::ui::Platform::Other), (Mods::SUPER, brightkiln::ui::Platform::Mac)] {
        b.ui.set_platform(keys);
        b.ui.focus(other).unwrap();
        b.key(BK_K_F, m);
        b.key(BK_K_G, m);
        assert!(!b.ui.is_find_bar_open(bar));
        assert_eq!(b.events().iter().filter(|e| matches!(e.1, UiEventKind::Command { .. })).count(), 2);
        b.ui.focus(area).unwrap();
        b.key(BK_K_F, m);
        b.key(BK_K_G, m);
        assert!(b.ui.is_find_bar_open(bar) && b.events().is_empty());
        b.ui.close_find_bar(bar).unwrap();
    }
    // Shift+Ctrl+F is free.
    b.ui.focus(area).unwrap();
    b.key(BK_K_F, Mods::CTRL | Mods::SHIFT);
    assert!(!b.ui.is_find_bar_open(bar));
    // In a dialog, Escape and Enter are the bar's while the focus is in it.
    let d = b.ui.add_dialog("Edit").unwrap();
    let body = b.ui.dialog_body(d).unwrap();
    let t = b.ui.add_text_area(body, "x y x").unwrap();
    let tb = b.ui.add_find_bar(body, t).unwrap();
    b.ui.add_dialog_button(d, "OK", 1).unwrap();
    b.ui.open_dialog(d).unwrap();
    b.ui.focus(t).unwrap();
    b.key(BK_K_F, Mods::CTRL);
    b.ui.type_text("x");
    b.key(BK_K_RETURN, Mods::NONE);
    assert_eq!(b.ui.text_selection(t), Some((4, 5)), "typing went round to the first");
    b.key(BK_K_ESCAPE, Mods::NONE);
    assert!(!b.ui.is_find_bar_open(tb) && b.ui.is_dialog_open(d));
}

#[test]
fn made_of_parts_that_stay() {
    let mut b = Bar::new("text");
    let (area, bar) = (b.area, b.bar);
    let query = b.part(FindBarPart::Query);
    assert_eq!(b.ui.remove(query), Err(UiError::WrongKind));
    assert_eq!(b.ui.add_label(bar, "x"), Err(UiError::NotAContainer));
    assert_eq!(b.ui.add_label(b.ui.parent(query).unwrap(), "x"), Err(UiError::NotAContainer));
    assert!(matches!(b.ui.add_find_bar(b.ui.root(), area), Err(UiError::InvalidValue(_))), "one a field");
    let label = b.ui.add_label(b.ui.root(), "x").unwrap();
    assert_eq!(b.ui.add_find_bar(b.ui.root(), label), Err(UiError::WrongKind));
    assert_eq!(b.ui.open_find_bar(label, false), Err(UiError::WrongKind));
    assert_eq!(b.ui.close_find_bar(area), Err(UiError::WrongKind));
    assert_eq!((b.ui.find_bar_part(area, FindBarPart::Query), b.ui.is_find_bar_open(area)), (None, false));
    // Texts in another language stay.
    let case = b.part(FindBarPart::MatchCase);
    b.ui.set_text(case, "Respecter la casse").unwrap();
    b.ui.open_find_bar(bar, true).unwrap();
    b.ui.set_text(query, "TEXT").unwrap(); // set by the app: taken too
    assert_eq!((b.count().as_str(), b.ui.text(case)), ("0 / 1", Some("Respecter la casse")));
    b.ui.draw(&mut Surface::new(500, 400));
    // The field removed while the bar is open; then the bar.
    b.ui.remove(area).unwrap();
    b.ui.layout();
    assert!(!b.ui.is_find_bar_open(bar));
    assert_eq!(b.ui.open_find_bar(bar, false), Err(UiError::NoSuchWidget));
    b.ui.remove(bar).unwrap();
    assert_eq!(b.ui.open_find_bar(bar, false), Err(UiError::NoSuchWidget));
    // A text input, and a bar removed with its parent.
    let col = b.ui.add_column(b.ui.root()).unwrap();
    let input = b.ui.add_text_input(b.ui.root(), "abcabc").unwrap();
    let bar = b.ui.add_find_bar(col, input).unwrap();
    b.ui.set_text_selection(input, 1, 2).unwrap();
    b.ui.open_find_bar(bar, false).unwrap();
    assert_eq!(b.ui.find_status(input).map(|s| (s.current, s.count)), Some((1, 2)));
    b.ui.remove(col).unwrap();
    b.ui.focus(input).unwrap();
    b.key(BK_K_F, Mods::CTRL); // the bar is gone: nothing
    assert_eq!((b.ui.focused(), b.ui.text(input)), (Some(input), Some("abcabc")));
    b.ui.add_find_bar(b.ui.root(), input).unwrap();
}

#[test]
fn composing_keeps_its_enter() {
    let mut b = Bar::new("かな かな");
    b.key(BK_K_F, Mods::CTRL);
    assert!(b.ui.ime_preedit("か", None));
    let before = b.selected();
    b.key(BK_K_RETURN, Mods::SHIFT);
    assert_eq!(b.selected(), before);
    b.ui.ime_commit("かな");
    assert_eq!((b.selected(), b.count().as_str()), ((0, 6), "1 / 2"));
}

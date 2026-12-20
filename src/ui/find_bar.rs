//! The find bar (0.36): a ready-made row of widgets over the find and replace calls of one text input or text area
//! ([`Ui::set_find`]), placed where the app wants it and hidden until it is opened.

use super::{Content, FindOptions, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind};
use crate::actions::Mods;
use crate::keys::*;

/// The parts of a find bar ([`Ui::find_bar_part`]): the widgets it is made of, for focusing and styling them, and for
/// giving their texts in another language with [`Ui::set_text`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindBarPart {
    /// The field for the text to find.
    Query,
    /// Which match is selected and how many there are (`3 / 12`; empty without a query).
    Count,
    /// The button going to the match before.
    Previous,
    /// The button going to the next match.
    Next,
    /// The button closing the bar.
    Close,
    /// The "Match case" box.
    MatchCase,
    /// The "Whole word" box.
    WholeWord,
    /// The "In selection" box (shown with the replacing parts): Replace all only inside the text selected.
    InSelection,
    /// The field for the new text.
    Replacement,
    /// The button replacing the match selected.
    Replace,
    /// The button replacing every match.
    ReplaceAll,
}

/// Every part, in the order of `FindBar::parts`.
const PARTS: [FindBarPart; 11] = [
    FindBarPart::Query,
    FindBarPart::Count,
    FindBarPart::Previous,
    FindBarPart::Next,
    FindBarPart::Close,
    FindBarPart::MatchCase,
    FindBarPart::WholeWord,
    FindBarPart::InSelection,
    FindBarPart::Replacement,
    FindBarPart::Replace,
    FindBarPart::ReplaceAll,
];

/// The longest selection taken as the query when a bar opens, in bytes.
const MAX_TAKEN: usize = 1000;

/// What a bar last brought up to date: the field's text (by its count of changes) and selection, the query and how
/// it matches.
type Seen = (u64, (usize, usize), String, FindOptions);

/// A find bar's own state (its node's content).
#[derive(Clone, Debug)]
pub(super) struct FindBar {
    field: WidgetId,
    open: bool,
    replace: bool,
    parts: [WidgetId; 11],
    /// The row of the replacing parts.
    replace_row: WidgetId,
    /// The text selected for "In selection" (stepping through matches moves the field's own selection), while nobody
    /// but the bar changes the text.
    scope: Option<(usize, usize)>,
    seen: Option<Seen>,
}

impl Ui {
    fn bar(&self, id: WidgetId) -> Result<&FindBar, UiError> {
        match &self.node(id)?.content {
            Content::FindBar(b) => Ok(b),
            _ => Err(UiError::WrongKind),
        }
    }

    fn bar_mut(&mut self, id: WidgetId) -> Result<&mut FindBar, UiError> {
        match &mut self.node_mut(id)?.content {
            Content::FindBar(b) => Ok(b),
            _ => Err(UiError::WrongKind),
        }
    }

    /// The find bar `w` is part of, if any.
    fn bar_around(&self, w: WidgetId) -> Option<WidgetId> {
        self.up_from(w).skip(1).find(|&a| matches!(self.node(a).map(|n| &n.content), Ok(Content::FindBar(_))))
    }

    /// Whether a widget is one of a find bar's parts (which users cannot add to or remove).
    pub(super) fn in_find_bar(&self, w: WidgetId) -> bool {
        !self.find_bars.is_empty() && self.bar_around(w).is_some()
    }

    fn bar_of_field(&self, field: WidgetId) -> Option<WidgetId> {
        self.find_bars.iter().copied().find(|&b| self.bar(b).is_ok_and(|b| b.field == field))
    }

    /// Forget a removed widget (called by `remove_raw` for each).
    pub(super) fn find_bars_forget(&mut self, w: WidgetId) {
        self.find_bars.remove(&w);
    }

    /// Add a find bar for the text input or text area `field` as the last child of `parent`: a field for the query,
    /// the number of matches, buttons to the next and the one before, "Match case" and "Whole word", and (when opened
    /// for replacing) a field and buttons to replace one match or all. It is hidden, taking no room, until
    /// [`Ui::open_find_bar`] or a key opens it; give it the width of its place with [`Ui::set_size`].
    ///
    /// Keys in `field` (Ctrl, or Command on a Mac): Ctrl+F opens the bar, Ctrl+H (Command+Alt+F) opens it for
    /// replacing, Ctrl+G and Ctrl+Shift+G go to the next match and the one before, the bar open or closed. In the bar,
    /// Enter and Shift+Enter in the query do, Enter in the new text replaces the match selected, and Escape closes it.
    /// These come before shortcuts ([`Ui::bind_shortcut`]) of the same keys, but only there.
    ///
    /// The bar's own events are not queued; replacing from it queues [`UiEventKind::Changed`] on `field`, as typing
    /// there does. [`UiError::WrongKind`] unless `field` is a text input or text area, [`UiError::InvalidValue`] if it
    /// has a bar already.
    ///
    /// ```
    /// use brightkiln::actions::Mods;
    /// use brightkiln::keys::{BK_K_ESCAPE, BK_K_F, BK_K_RETURN};
    /// use brightkiln::ui::{FindBarPart, Ui};
    ///
    /// let mut ui = Ui::new(400, 300);
    /// let notes = ui.add_text_area(ui.root(), "red, green, red").unwrap();
    /// let bar = ui.add_find_bar(ui.root(), notes).unwrap();
    /// ui.set_text_selection(notes, 0, 3).unwrap(); // "red" selected: what the bar looks for
    /// ui.focus(notes).unwrap();
    /// ui.key(BK_K_F, true, Mods::CTRL);
    /// assert!(ui.is_find_bar_open(bar));
    /// ui.key(BK_K_RETURN, true, Mods::NONE);
    /// assert_eq!(ui.text_selection(notes), Some((12, 15)));
    /// let count = ui.find_bar_part(bar, FindBarPart::Count).unwrap();
    /// ui.layout();
    /// assert_eq!(ui.text(count), Some("2 / 2"));
    /// ui.key(BK_K_ESCAPE, true, Mods::NONE);
    /// assert!(!ui.is_find_bar_open(bar) && ui.focused() == Some(notes));
    /// ```
    pub fn add_find_bar(&mut self, parent: WidgetId, field: WidgetId) -> Result<WidgetId, UiError> {
        if !matches!(self.kind(field).ok_or(UiError::NoSuchWidget)?, WidgetKind::TextInput | WidgetKind::TextArea) {
            return Err(UiError::WrongKind);
        }
        super::check(self.bar_of_field(field).is_none(), "a text field has one find bar at most")?;
        let none = WidgetId(0);
        let bar = self.add(
            parent,
            Content::FindBar(Box::new(FindBar {
                field,
                open: false,
                replace: false,
                parts: [none; 11],
                replace_row: none,
                scope: None,
                seen: None,
            })),
        )?;
        let made = (|| {
            self.node_mut(bar)?.props.gap = 4.0;
            self.node_mut(bar)?.visible = false;
            let row = |ui: &mut Ui| -> Result<WidgetId, UiError> {
                let r = ui.picker_attach(bar, Content::Row)?;
                let p = &mut ui.node_mut(r)?.props;
                (p.gap, p.align) = (4.0, super::Align::Center);
                Ok(r)
            };
            let field = |ui: &mut Ui, r: WidgetId| -> Result<WidgetId, UiError> {
                let f = ui.picker_attach(r, Content::Text(Box::new(super::text_edit::TextEditor::new(false, ""))))?;
                ui.node_mut(f)?.props.size[0] = Size::Fill(1.0);
                Ok(f)
            };
            let button = |t: &str| Content::Button(t.to_string());
            let box_of = |t: &str| Content::Checkbox(t.to_string(), false);
            let find = row(self)?;
            let query = field(self, find)?;
            let count = self.picker_attach(find, Content::Label(String::new()))?;
            let previous = self.picker_attach(find, button("<"))?;
            let next = self.picker_attach(find, button(">"))?;
            let close = self.picker_attach(find, button("×"))?;
            let boxes = row(self)?;
            self.node_mut(boxes)?.props.gap = 12.0;
            let case = self.picker_attach(boxes, box_of("Match case"))?;
            let word = self.picker_attach(boxes, box_of("Whole word"))?;
            let inside = self.picker_attach(boxes, box_of("In selection"))?;
            self.node_mut(inside)?.visible = false;
            let change = row(self)?;
            self.node_mut(change)?.visible = false;
            let with = field(self, change)?;
            let one = self.picker_attach(change, button("Replace"))?;
            let all = self.picker_attach(change, button("Replace all"))?;
            let b = self.bar_mut(bar)?;
            b.parts = [query, count, previous, next, close, case, word, inside, with, one, all];
            b.replace_row = change;
            self.find_bars.insert(bar);
            Ok(())
        })();
        if let Err(e) = made {
            let _ = self.remove_raw(bar);
            return Err(e);
        }
        Ok(bar)
    }

    /// The widget a find bar is made of for `part`.
    pub fn find_bar_part(&self, bar: WidgetId, part: FindBarPart) -> Option<WidgetId> {
        let i = PARTS.iter().position(|&p| p == part)?;
        self.bar(bar).ok().map(|b| b.parts[i])
    }

    fn part(&self, bar: WidgetId, part: FindBarPart) -> WidgetId {
        self.find_bar_part(bar, part).unwrap_or(WidgetId(0))
    }

    /// Whether a find bar is open (false for other widgets).
    pub fn is_find_bar_open(&self, bar: WidgetId) -> bool {
        self.bar(bar).is_ok_and(|b| b.open)
    }

    /// Open a find bar (with `replace`, its replacing parts too) and give its query the focus. Text selected in the
    /// field, if on one line, becomes the query (else the query is the last one); text selected over several lines is
    /// what "In selection" keeps Replace all to.
    pub fn open_find_bar(&mut self, bar: WidgetId, replace: bool) -> Result<(), UiError> {
        let field = self.bar(bar)?.field;
        let sel = self.text_selection(field).ok_or(UiError::NoSuchWidget)?;
        let (a, b) = (sel.0.min(sel.1), sel.0.max(sel.1));
        let query = self.part(bar, FindBarPart::Query);
        let taken = if b - a <= MAX_TAKEN { self.selected_text(field).unwrap_or_default() } else { String::new() };
        let one_line = !taken.is_empty() && !taken.contains('\n');
        if one_line {
            self.set_text(query, &taken)?;
        }
        let row = {
            let s = self.bar_mut(bar)?;
            (s.open, s.replace, s.seen) = (true, replace, None);
            s.scope = (a < b && !one_line).then_some((a, b));
            s.replace_row
        };
        self.node_mut(bar)?.visible = true;
        self.node_mut(row)?.visible = replace;
        let inside = self.part(bar, FindBarPart::InSelection);
        self.node_mut(inside)?.visible = replace;
        self.layout_dirty = true;
        self.bar_seen(bar);
        self.layout();
        self.bar_focus(query);
        Ok(())
    }

    /// Focus one of a bar's fields, all its text selected.
    fn bar_focus(&mut self, part: WidgetId) {
        if self.focus(part).is_ok() {
            let n = self.text_len(part).unwrap_or(0);
            let _ = self.set_text_selection(part, 0, n);
        }
    }

    /// Close a find bar: it hides, the field's matches are no longer underlaid (the selection stays), and the focus,
    /// if it was in the bar, goes back to the field.
    pub fn close_find_bar(&mut self, bar: WidgetId) -> Result<(), UiError> {
        let b = self.bar_mut(bar)?;
        let field = b.field;
        if !std::mem::take(&mut b.open) {
            return Ok(());
        }
        (b.scope, b.seen) = (None, None);
        let inside = self.focus.is_some_and(|f| self.bar_around(f) == Some(bar));
        self.node_mut(bar)?.visible = false;
        self.layout_dirty = true;
        let _ = self.set_find(field, "", FindOptions::default());
        if inside {
            let _ = self.focus(field);
        }
        Ok(())
    }

    /// The query and how it matches, as a bar's widgets have them.
    fn bar_query(&self, bar: WidgetId) -> (String, FindOptions) {
        let on = |p| self.checked(self.part(bar, p)).unwrap_or(false);
        let options = FindOptions { match_case: on(FindBarPart::MatchCase), whole_word: on(FindBarPart::WholeWord) };
        (self.text(self.part(bar, FindBarPart::Query)).unwrap_or("").to_string(), options)
    }

    /// Brings an open bar and its field up to date with one another: the field looks for the bar's query, and the bar
    /// shows its count.
    fn bar_seen(&mut self, bar: WidgetId) {
        let Ok(b) = self.bar(bar) else { return };
        if !b.open {
            return;
        }
        let field = b.field;
        let Some(state) = self.text_state(field) else {
            // The field is gone.
            let _ = self.close_find_bar(bar);
            return;
        };
        let (query, options) = self.bar_query(bar);
        let same = self.find_query(field).map_or(query.is_empty(), |(q, o)| q == query && o == options);
        let now: Seen = (state.0, state.1, query, options);
        if same && self.bar(bar).is_ok_and(|b| b.seen.as_ref() == Some(&now)) {
            return;
        }
        let _ = self.set_find(field, &now.2, options);
        let s = self.find_status(field).unwrap_or_default();
        let many_lines = state.2 && s.current == 0 && self.focus == Some(field);
        let count = if now.2.is_empty() { String::new() } else { format!("{} / {}", s.current, s.count) };
        let Ok(b) = self.bar_mut(bar) else { return };
        if b.seen.as_ref().is_some_and(|old| old.0 != now.0) {
            b.scope = None; // the text changed under it
        }
        if many_lines {
            b.scope = Some(state.1);
        }
        let scoped = b.scope.is_some();
        b.seen = Some(now);
        let (label, inside) = (self.part(bar, FindBarPart::Count), self.part(bar, FindBarPart::InSelection));
        if self.text(label) != Some(count.as_str()) {
            let _ = self.set_text(label, &count);
        }
        if self.is_enabled(inside) != scoped {
            let _ = self.set_enabled(inside, scoped);
            if !scoped {
                let _ = self.set_checked(inside, false);
            }
        }
    }

    /// Before a layout: every open bar up to date.
    pub(super) fn find_bars_sync(&mut self) {
        let bars: Vec<WidgetId> = self.find_bars.iter().copied().collect();
        bars.into_iter().for_each(|b| self.bar_seen(b));
    }

    /// The next match of a bar's query (or the one before), also while the bar is closed.
    fn bar_step(&mut self, bar: WidgetId, forward: bool) {
        let Ok(b) = self.bar(bar) else { return };
        let (field, open) = (b.field, b.open);
        self.bar_seen(bar);
        if !open {
            let (q, o) = self.bar_query(bar);
            let _ = self.set_find(field, &q, o);
        }
        let _ = self.find_next(field, forward);
        if !open {
            let _ = self.set_find(field, "", FindOptions::default());
        }
        self.bar_seen(bar);
    }

    /// The bar's Replace and Replace all.
    fn bar_replace(&mut self, bar: WidgetId, all: bool) {
        self.bar_seen(bar);
        let Ok(b) = self.bar(bar) else { return };
        let (field, scope) = (b.field, b.scope);
        let with = self.text(self.part(bar, FindBarPart::Replacement)).unwrap_or("").to_string();
        let Some((before, sel, _)) = self.text_state(field) else { return };
        let len = self.text_len(field).unwrap_or(0);
        let mut kept = scope;
        if all {
            let inside = scope.filter(|_| self.checked(self.part(bar, FindBarPart::InSelection)) == Some(true));
            if let Some((a, b)) = inside {
                let _ = self.set_text_selection(field, a, b);
            }
            let _ = self.replace_all(field, &with, inside.is_some());
            kept = inside.and(self.text_selection(field));
        } else if let Ok(true) = self.replace_match(field, &with) {
            // The match was `sel`: what comes after it moved.
            let moved = |p: usize| if p >= sel.1 { p + self.text_len(field).unwrap_or(0) - len } else { p };
            kept = scope.map(|(a, b)| (moved(a), moved(b)));
        }
        let Some((after, ..)) = self.text_state(field) else { return };
        if after != before {
            if let Ok(b) = self.bar_mut(bar) {
                b.scope = kept.filter(|s| s.0 < s.1);
                if let Some(s) = &mut b.seen {
                    s.0 = after;
                }
            }
            self.push_event(UiEvent { widget: field, kind: UiEventKind::Changed });
        }
        self.bar_seen(bar);
    }

    /// An event of a widget in a bar: acts on it and keeps it from the queue. Whether it was one.
    pub(super) fn find_bar_event(&mut self, e: UiEvent) -> bool {
        let Some(bar) = self.bar_around(e.widget) else { return false };
        let Some(part) = PARTS.into_iter().find(|&p| self.part(bar, p) == e.widget) else { return true };
        match (part, e.kind) {
            (FindBarPart::Query, UiEventKind::Changed) => {
                // As the query is typed, on to the first match from the one there was.
                self.bar_seen(bar);
                if let Ok(b) = self.bar(bar) {
                    let field = b.field;
                    let _ = self.find_next(field, true);
                }
                self.bar_seen(bar);
            }
            (FindBarPart::Query, UiEventKind::Submitted) | (FindBarPart::Next, UiEventKind::Clicked) => {
                self.bar_step(bar, true)
            }
            (FindBarPart::Previous, UiEventKind::Clicked) => self.bar_step(bar, false),
            (FindBarPart::Close, UiEventKind::Clicked) => {
                let _ = self.close_find_bar(bar);
            }
            (FindBarPart::Replacement, UiEventKind::Submitted) | (FindBarPart::Replace, UiEventKind::Clicked) => {
                self.bar_replace(bar, false)
            }
            (FindBarPart::ReplaceAll, UiEventKind::Clicked) => self.bar_replace(bar, true),
            _ => self.bar_seen(bar),
        }
        true
    }

    /// The find bars' keys, with the focus in a bar or in a field that has one. Whether it was one.
    pub(super) fn find_bar_key(&mut self, code: i32, mods: Mods) -> bool {
        if self.find_bars.is_empty() {
            return false;
        }
        let Some(f) = self.focus else { return false };
        let around = self.bar_around(f);
        let Some(bar) = around.or_else(|| self.bar_of_field(f)) else { return false };
        let Ok(b) = self.bar(bar) else { return false };
        let (open, replacing) = (b.open, b.open && b.replace);
        let (ctrl, sup) = (mods.contains(Mods::CTRL), mods.contains(Mods::SUPER));
        let (shift, alt) = (mods.contains(Mods::SHIFT), mods.contains(Mods::ALT));
        let cmd = ctrl || sup;
        if self.ime_composing(f) {
            return false;
        }
        match code {
            BK_K_F if cmd && !shift && (!alt || (sup && !ctrl)) => {
                if around.is_some() && !alt {
                    self.bar_focus(self.part(bar, FindBarPart::Query));
                } else {
                    let _ = self.open_find_bar(bar, replacing || alt);
                }
            }
            BK_K_H if ctrl && !sup && !shift && !alt => {
                if around.is_some() && replacing {
                    self.bar_focus(self.part(bar, FindBarPart::Replacement));
                } else {
                    let _ = self.open_find_bar(bar, true);
                }
            }
            BK_K_G if cmd && !alt => self.bar_step(bar, !shift),
            BK_K_ESCAPE if open && around.is_some() => {
                let _ = self.close_find_bar(bar);
            }
            BK_K_RETURN | BK_K_KP_ENTER if shift && !cmd && !alt && f == self.part(bar, FindBarPart::Query) => {
                self.bar_step(bar, false)
            }
            BK_K_RETURN | BK_K_KP_ENTER if !shift && !cmd && !alt => {
                if f == self.part(bar, FindBarPart::Query) {
                    self.bar_step(bar, true);
                } else if f == self.part(bar, FindBarPart::Replacement) {
                    self.bar_replace(bar, false);
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }
}

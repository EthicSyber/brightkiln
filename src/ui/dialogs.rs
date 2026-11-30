//! Modal dialogs: windows over the UI that take the keyboard and the pointer until they close.
//!
//! A dialog is a node whose parent is the root but which is not among the root's children: it is laid out, drawn
//! and hit only while open, on a stack above the tree (the top one under the dim). Its two children are made with
//! it: the body (a scroll box the app fills) and the row of buttons.

use super::{Content, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind, ROOT};
use crate::keys::{BK_K_ESCAPE, BK_K_KP_ENTER, BK_K_RETURN};

/// The space (logical pixels) a dialog keeps from each edge of the viewport; taller content scrolls in its body.
pub(super) const DIALOG_MARGIN: f32 = 16.0;
/// The gap (logical pixels) between a dialog's body and its buttons.
const BUTTON_GAP: f32 = 12.0;
/// A dialog's smallest `Fit` width (logical pixels), until `set_min_max` says otherwise.
const MIN_WIDTH: f32 = 240.0;

/// The answer a built-in dialog's button gives ([`Ui::message_dialog`], [`Ui::question_dialog`]): the `result` of
/// [`UiEventKind::DialogClosed`] is one of these codes. Your own dialogs' buttons give whatever codes you choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    /// OK (code 1).
    Ok,
    /// Cancel (code 2).
    Cancel,
    /// Yes (code 3).
    Yes,
    /// No (code 4).
    No,
}

impl Answer {
    /// The code a dialog gives for this answer.
    pub fn code(self) -> u32 {
        match self {
            Answer::Ok => 1,
            Answer::Cancel => 2,
            Answer::Yes => 3,
            Answer::No => 4,
        }
    }

    /// The answer with this code, if it is one.
    pub fn from_code(code: u32) -> Option<Answer> {
        match code {
            1 => Some(Answer::Ok),
            2 => Some(Answer::Cancel),
            3 => Some(Answer::Yes),
            4 => Some(Answer::No),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Answer::Ok => "OK",
            Answer::Cancel => "Cancel",
            Answer::Yes => "Yes",
            Answer::No => "No",
        }
    }
}

/// The buttons of a question dialog ([`Ui::question_dialog`]), in the order shown (left to right). The first is the
/// default (Enter); Escape gives the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Buttons {
    /// OK alone (Escape gives OK too).
    Ok,
    /// OK and Cancel.
    OkCancel,
    /// Yes and No.
    YesNo,
    /// Yes, No and Cancel.
    YesNoCancel,
}

impl Buttons {
    fn answers(self) -> &'static [Answer] {
        match self {
            Buttons::Ok => &[Answer::Ok],
            Buttons::OkCancel => &[Answer::Ok, Answer::Cancel],
            Buttons::YesNo => &[Answer::Yes, Answer::No],
            Buttons::YesNoCancel => &[Answer::Yes, Answer::No, Answer::Cancel],
        }
    }
}

/// A dialog's own state (its node's content).
#[derive(Clone, Debug)]
pub(super) struct DialogState {
    pub title: String,
    pub body: WidgetId,
    pub buttons: WidgetId,
    /// Each button made by `add_dialog_button`, with its result.
    pub results: Vec<(WidgetId, u32)>,
    pub default: Option<WidgetId>,
    pub cancel: Option<u32>,
    pub hold: bool,
    /// Made by `message_dialog` and friends: removed once closed.
    pub built_in: bool,
    /// A colour dialog's picker (`color_dialog`): OK adds its colour to the recent ones.
    pub picker: Option<WidgetId>,
}

/// The open dialogs, bottom first, each with the focus it saved when it opened.
#[derive(Debug, Default)]
pub(super) struct DialogSys {
    pub stack: Vec<(WidgetId, Option<WidgetId>)>,
    /// The focus to give back once a removal has finished (an open dialog was removed).
    pub restore: Option<Option<WidgetId>>,
}

impl Ui {
    fn dialog_state(&self, d: WidgetId) -> Result<&DialogState, UiError> {
        match &self.node(d)?.content {
            Content::Dialog(s) => Ok(s),
            _ => Err(UiError::WrongKind),
        }
    }

    fn dialog_state_mut(&mut self, d: WidgetId) -> Result<&mut DialogState, UiError> {
        match &mut self.node_mut(d)?.content {
            Content::Dialog(s) => Ok(s),
            _ => Err(UiError::WrongKind),
        }
    }

    /// Make a dialog titled `title`, closed (open it with [`Ui::open_dialog`]). Fill its body ([`Ui::dialog_body`],
    /// a scroll box) with any widgets, and give it buttons with [`Ui::add_dialog_button`]. It stays until removed
    /// with [`Ui::remove`], and can be opened again after it closes.
    pub fn add_dialog(&mut self, title: &str) -> Result<WidgetId, UiError> {
        let placeholder = WidgetId(0);
        let d = self.new_node(
            ROOT,
            Content::Dialog(Box::new(DialogState {
                title: title.to_string(),
                body: placeholder,
                buttons: placeholder,
                results: Vec::new(),
                default: None,
                cancel: None,
                hold: false,
                built_in: false,
                picker: None,
            })),
        )?;
        self.node_mut(d)?.props.min = [MIN_WIDTH, 0.0];
        let body = self.new_node(d, Content::Scroll(super::panels::ScrollState::default()))?;
        let buttons = self.new_node(d, Content::Row)?;
        {
            let n = self.node_mut(d)?;
            n.children = vec![body, buttons];
        }
        self.node_mut(buttons)?.props.gap = 8.0;
        self.node_mut(body)?.props.gap = 6.0;
        let s = self.dialog_state_mut(d)?;
        s.body = body;
        s.buttons = buttons;
        Ok(d)
    }

    /// The scroll box that holds a dialog's own widgets (add yours to it). `None` if `dialog` is not a dialog.
    pub fn dialog_body(&self, dialog: WidgetId) -> Option<WidgetId> {
        self.dialog_state(dialog).ok().map(|s| s.body)
    }

    /// The row a dialog's buttons are in (right-aligned under the body). `None` if `dialog` is not a dialog.
    pub fn dialog_button_row(&self, dialog: WidgetId) -> Option<WidgetId> {
        self.dialog_state(dialog).ok().map(|s| s.buttons)
    }

    /// Add a button to a dialog's row (after the others) that answers `result`: clicking it (or Enter while it is
    /// the default) closes the dialog with that result, or queues [`UiEventKind::DialogResponse`] if the dialog
    /// holds ([`Ui::set_dialog_hold`]). It queues `Clicked` first, as any button.
    pub fn add_dialog_button(&mut self, dialog: WidgetId, text: &str, result: u32) -> Result<WidgetId, UiError> {
        let row = self.dialog_state(dialog)?.buttons;
        let b = self.add(row, Content::Button(text.to_string()))?;
        self.dialog_state_mut(dialog)?.results.push((b, result));
        Ok(b)
    }

    /// The result a dialog button answers (`None` for any other widget, or a removed one).
    pub fn dialog_button_result(&self, button: WidgetId) -> Option<u32> {
        let d = self.dialog_of_button(button)?;
        self.dialog_state(d).ok()?.results.iter().find(|r| r.0 == button).map(|r| r.1)
    }

    fn dialog_of_button(&self, button: WidgetId) -> Option<WidgetId> {
        let row = self.parent(button)?;
        let d = self.parent(row)?;
        let s = self.dialog_state(d).ok()?;
        (s.buttons == row && s.results.iter().any(|r| r.0 == button)).then_some(d)
    }

    /// The button Enter presses (when the focus is not on another button, or in a text area or a view): one of the
    /// dialog's buttons, or `None` for no default.
    pub fn set_dialog_default(&mut self, dialog: WidgetId, button: Option<WidgetId>) -> Result<(), UiError> {
        if let Some(b) = button {
            self.node(b)?;
            if self.dialog_of_button(b) != Some(dialog) {
                return Err(UiError::InvalidValue("the default must be one of the dialog's buttons"));
            }
        }
        self.dialog_state_mut(dialog)?.default = button;
        Ok(())
    }

    /// The button Enter presses, if any.
    pub fn dialog_default(&self, dialog: WidgetId) -> Option<WidgetId> {
        let s = self.dialog_state(dialog).ok()?;
        s.default.filter(|b| s.results.iter().any(|r| r.0 == *b))
    }

    /// The result Escape (or the gamepad's back action) answers; `None` (the default for your own dialogs): Escape
    /// does nothing.
    pub fn set_dialog_cancel(&mut self, dialog: WidgetId, result: Option<u32>) -> Result<(), UiError> {
        self.dialog_state_mut(dialog)?.cancel = result;
        Ok(())
    }

    /// The result Escape answers, if any.
    pub fn dialog_cancel(&self, dialog: WidgetId) -> Option<u32> {
        self.dialog_state(dialog).ok()?.cancel
    }

    /// Whether a dialog holds: its buttons, Enter and Escape queue [`UiEventKind::DialogResponse`] and leave it
    /// open, so you can check its fields and close it yourself ([`Ui::close_dialog`]). Off by default.
    pub fn set_dialog_hold(&mut self, dialog: WidgetId, hold: bool) -> Result<(), UiError> {
        self.dialog_state_mut(dialog)?.hold = hold;
        Ok(())
    }

    /// Whether a dialog holds.
    pub fn dialog_hold(&self, dialog: WidgetId) -> bool {
        self.dialog_state(dialog).is_ok_and(|s| s.hold)
    }

    /// Open a dialog over everything (on top of any open dialogs, centred in the viewport): it takes the keyboard
    /// and the pointer until it closes. The focus moves to its first focusable widget (or its default button), and
    /// comes back when it closes. Open menus close. Opening an open dialog does nothing.
    pub fn open_dialog(&mut self, dialog: WidgetId) -> Result<(), UiError> {
        self.dialog_state(dialog)?;
        if self.dialogs.stack.iter().any(|e| e.0 == dialog) {
            return Ok(());
        }
        self.close_menus();
        self.capture = None;
        self.drag = None;
        self.hovered = None;
        self.hover_part = None;
        self.dialogs.stack.push((dialog, self.focus));
        self.layout_dirty = true;
        self.layout();
        let first = self.focus_order().first().copied();
        let target = first.or_else(|| self.dialog_default(dialog).filter(|&b| self.focusable(b)));
        self.set_focus(target);
        if let Some((x, y)) = self.pointer {
            self.update_hover(x, y);
        }
        self.draw_dirty = true;
        Ok(())
    }

    /// Close a dialog with `result`, queuing [`UiEventKind::DialogClosed`] (the widget is the dialog). The focus goes
    /// back where it was before it opened. A built-in dialog is removed (its id is gone after the event). Closing a
    /// dialog that is not open fails ([`UiError::InvalidValue`]).
    pub fn close_dialog(&mut self, dialog: WidgetId, result: u32) -> Result<(), UiError> {
        let built_in = self.dialog_state(dialog)?.built_in;
        let Some(i) = self.dialogs.stack.iter().position(|e| e.0 == dialog) else {
            return Err(UiError::InvalidValue("the dialog is not open"));
        };
        let (_, saved) = self.dialogs.stack.remove(i);
        if i < self.dialogs.stack.len() {
            // A dialog under the top closed: the one above it gives the focus back where this one would have.
            self.dialogs.stack[i].1 = saved;
        } else {
            self.focus_back(saved);
        }
        self.layout_dirty = true;
        self.draw_dirty = true;
        self.push_event(UiEvent { widget: dialog, kind: UiEventKind::DialogClosed { result } });
        if built_in {
            self.remove_raw(dialog)?;
        }
        if let Some((x, y)) = self.pointer {
            self.layout();
            self.update_hover(x, y);
        }
        Ok(())
    }

    fn focus_back(&mut self, saved: Option<WidgetId>) {
        let saved = saved.filter(|&f| self.node(f).is_ok() && self.in_modal_after_close(f));
        self.focus_changing();
        self.focus = saved;
        self.focus_changing();
        self.layout_dirty = true;
        self.draw_dirty = true;
    }

    /// Whether a widget is inside the (new) top dialog, or anywhere when none is open.
    fn in_modal_after_close(&self, w: WidgetId) -> bool {
        match self.dialogs.stack.last() {
            Some(&(m, _)) => self.up_from(w).any(|a| a == m),
            None => true,
        }
    }

    /// The open dialogs, bottom first (the last is the one holding input).
    pub fn dialogs(&self) -> Vec<WidgetId> {
        self.dialogs.stack.iter().map(|e| e.0).collect()
    }

    /// Whether a dialog is open.
    pub fn is_dialog_open(&self, dialog: WidgetId) -> bool {
        self.dialogs.stack.iter().any(|e| e.0 == dialog)
    }

    /// Open a message: `text` (one label per line) and an OK button. Enter and Escape close it with
    /// [`Answer::Ok`]. It is removed once closed.
    pub fn message_dialog(&mut self, title: &str, text: &str) -> Result<WidgetId, UiError> {
        self.question_dialog(title, text, Buttons::Ok)
    }

    /// Open a question: `text` (one label per line) and the `buttons`; the first is the default (Enter), and Escape
    /// answers the last. Each answers its [`Answer`] code. It is removed once closed.
    ///
    /// ```
    /// use brightkiln::actions::Mods;
    /// use brightkiln::keys::BK_K_ESCAPE;
    /// use brightkiln::ui::{Answer, Buttons, Ui, UiEventKind};
    /// let mut ui = Ui::new(640, 400);
    /// let save = ui.add_button(ui.root(), "Save").unwrap();
    /// ui.focus(save).unwrap();
    /// let d = ui.question_dialog("Quit", "Save your changes?", Buttons::YesNoCancel).unwrap();
    /// assert_eq!(ui.dialogs(), vec![d]);
    /// ui.key(BK_K_ESCAPE, true, Mods::NONE);
    /// let e = ui.poll().unwrap();
    /// assert_eq!(e.kind, UiEventKind::DialogClosed { result: Answer::Cancel.code() });
    /// assert!(!ui.contains(d)); // built-in dialogs are removed once closed
    /// assert_eq!(ui.focused(), Some(save)); // the focus came back
    /// ```
    pub fn question_dialog(&mut self, title: &str, text: &str, buttons: Buttons) -> Result<WidgetId, UiError> {
        let d = self.add_dialog(title)?;
        let made = (|| {
            let body = self.dialog_state(d)?.body;
            for line in text.split('\n') {
                self.add(body, Content::Label(line.trim_end_matches('\r').to_string()))?;
            }
            let answers = buttons.answers();
            let mut first = None;
            for &a in answers {
                let b = self.add_dialog_button(d, a.label(), a.code())?;
                first.get_or_insert(b);
            }
            self.set_dialog_default(d, first)?;
            self.set_dialog_cancel(d, answers.last().map(|a| a.code()))?;
            self.dialog_state_mut(d)?.built_in = true;
            self.open_dialog(d)
        })();
        if let Err(e) = made {
            let _ = self.remove_raw(d);
            return Err(e);
        }
        Ok(d)
    }

    // ---- input ----

    /// The innermost open modal dialog, which holds the keyboard and the pointer.
    pub(super) fn modal_top(&self) -> Option<WidgetId> {
        self.dialogs.stack.last().map(|e| e.0)
    }

    /// The part of the drawing order that takes input: the top dialog's widgets while one is open, else all.
    pub(super) fn live_order(&self) -> &[WidgetId] {
        match self.modal_top() {
            Some(m) => match self.order.iter().rposition(|&w| w == m) {
                Some(i) => &self.order[i..],
                None => &[],
            },
            None => &self.order,
        }
    }

    /// Whether a widget may take input now: inside the top dialog, or anywhere when none is open.
    pub(super) fn in_modal(&self, w: WidgetId) -> bool {
        match self.modal_top() {
            Some(m) => self.up_from(w).any(|a| a == m),
            None => true,
        }
    }

    /// Whether a physical point is over the top dialog (false while none is open).
    pub(super) fn over_modal(&self, x: i32, y: i32) -> bool {
        self.modal_top()
            .and_then(|m| self.node(m).ok().filter(|n| n.shown))
            .is_some_and(|n| super::contains(n.rect, x, y))
    }

    /// The colour picker of a colour dialog ([`Ui::color_dialog`]); `None` for other dialogs.
    pub fn dialog_color_picker(&self, dialog: WidgetId) -> Option<WidgetId> {
        self.dialog_state(dialog).ok()?.picker.filter(|&p| self.node(p).is_ok())
    }

    pub(super) fn dialog_set_picker(&mut self, d: WidgetId, picker: WidgetId) -> Result<(), UiError> {
        self.dialog_state_mut(d)?.picker = Some(picker);
        Ok(())
    }

    /// A dialog answers `result`: closes with it, or queues a response while it holds.
    fn dialog_answer(&mut self, d: WidgetId, result: u32) {
        if result == 1 {
            // A colour dialog's OK: the colour joins the recent ones.
            let p = self.dialog_color_picker(d);
            if let Some((c, bits)) = p.and_then(|p| Some((self.color_picker_value(p)?, self.color_picker_depth(p)?))) {
                self.add_recent_color(super::picker::convert(c, bits, 16));
            }
        }
        if self.dialog_hold(d) {
            self.push_event(UiEvent { widget: d, kind: UiEventKind::DialogResponse { result } });
        } else {
            let _ = self.close_dialog(d, result);
        }
    }

    /// After a button was activated: a dialog button answers its result.
    pub(super) fn dialog_button_pressed(&mut self, button: WidgetId) {
        if let Some(d) = self.dialog_of_button(button) {
            if let Some(r) = self.dialog_button_result(button) {
                self.dialog_answer(d, r);
            }
        }
    }

    /// Escape or the back action inside a dialog: answer its cancel result (nothing without one). Whether a dialog
    /// is open (it then takes the key).
    pub(super) fn dialog_back(&mut self) -> bool {
        let Some(m) = self.modal_top() else { return false };
        if let Some(r) = self.dialog_cancel(m) {
            self.dialog_answer(m, r);
        }
        true
    }

    /// Enter inside a dialog presses its default button, unless the focused widget keeps Enter (a button, a text
    /// area, a list, tree or table); a focused text input is submitted first. A disabled default takes Enter and does
    /// nothing; without a default, the focused widget has it. Whether it was taken.
    pub(super) fn dialog_enter(&mut self) -> bool {
        let Some(m) = self.modal_top() else { return false };
        let kind = self.focus.and_then(|f| self.kind(f));
        if matches!(
            kind,
            Some(
                WidgetKind::Button
                    | WidgetKind::TextArea
                    | WidgetKind::List
                    | WidgetKind::Tree
                    | WidgetKind::Table
                    | WidgetKind::Thumbnails
            )
        ) {
            return false;
        }
        let Some(b) = self.dialog_default(m) else { return false };
        if !self.is_enabled(b) || !self.node(b).is_ok_and(|n| n.shown) {
            return true; // a disabled (or hidden) default: Enter is taken and does nothing
        }
        if let Some(f) = self.focus.filter(|_| kind == Some(WidgetKind::TextInput)) {
            self.activate(f);
        }
        self.activate(b);
        true
    }

    /// Keys a dialog takes before the focused widget: Escape, and Enter (see `dialog_enter`). Whether taken.
    pub(super) fn dialog_key(&mut self, code: i32, mods: crate::actions::Mods) -> bool {
        use crate::actions::Mods;
        if self.modal_top().is_none() {
            return false;
        }
        match code {
            BK_K_ESCAPE if mods.is_empty() => self.dialog_back(),
            BK_K_RETURN | BK_K_KP_ENTER if mods.is_empty() || mods == Mods::SHIFT => self.dialog_enter(),
            _ => false,
        }
    }

    /// Forget a removed widget (called by `remove_raw` for each): an open dialog leaves the stack (no event), saved
    /// focus on it is dropped.
    pub(super) fn dialogs_forget(&mut self, w: WidgetId) {
        if let Some(i) = self.dialogs.stack.iter().position(|e| e.0 == w) {
            let (_, saved) = self.dialogs.stack.remove(i);
            if i < self.dialogs.stack.len() {
                self.dialogs.stack[i].1 = saved;
            } else {
                self.dialogs.restore = Some(saved);
            }
        }
        for e in &mut self.dialogs.stack {
            if e.1 == Some(w) {
                e.1 = None;
            }
        }
        if self.dialogs.restore == Some(Some(w)) {
            self.dialogs.restore = Some(None);
        }
    }

    /// At the end of a removal: give back the focus an open dialog that went away had saved.
    pub(super) fn dialogs_removed(&mut self) {
        if let Some(saved) = self.dialogs.restore.take() {
            let saved = saved.filter(|&f| self.node(f).is_ok());
            if self.focus.is_none_or(|f| self.node(f).is_err() || !self.in_modal(f)) {
                self.focus = saved.filter(|&f| self.in_modal(f));
            }
            self.draw_dirty = true;
        }
    }

    /// Whether a widget is a dialog's body or button row (made with it, never removed on their own).
    pub(super) fn dialog_part(&self, w: WidgetId) -> bool {
        self.parent(w).and_then(|p| self.dialog_state(p).ok()).is_some_and(|s| s.body == w || s.buttons == w)
    }

    // ---- layout ----

    /// The height of a dialog's title bar (logical).
    pub(super) fn dialog_title_h(&mut self, d: WidgetId) -> f32 {
        let font = self.node(d).map_or(0, |n| n.font.0 as usize - 1);
        let (st, s) = (self.theme.dialog_title, self.scale);
        let (_, h) = self.fonts[font].measure("", st.text_px * s);
        h as f32 / s + st.padding.top + st.padding.bottom
    }

    /// A dialog's content size (logical, padding left out): its title, body and buttons.
    pub(super) fn dialog_measure(&mut self, d: WidgetId) -> [f32; 2] {
        let th = self.dialog_title_h(d);
        let Ok(n) = self.node(d) else { return [0.0; 2] };
        let (font, pad) = (n.font.0 as usize - 1, super::layout::padding(self, n));
        let Content::Dialog(st) = &n.content else { return [0.0; 2] };
        let (title, body, row) = (st.title.clone(), st.body, st.buttons);
        let tst = self.theme.dialog_title;
        let (tw, _) = self.fonts[font].measure(&title, tst.text_px * self.scale);
        let title_w = tw as f32 / self.scale + tst.padding.left + tst.padding.right - pad.left - pad.right;
        let outer = |w: WidgetId, a: usize| {
            self.node(w).ok().filter(|c| c.visible).map_or(0.0, |c| c.fit[a] + c.props.margin.sum(a))
        };
        let row_h = outer(row, 1);
        let gap = if row_h > 0.0 && outer(body, 1) > 0.0 { BUTTON_GAP } else { 0.0 };
        [title_w.max(outer(body, 0)).max(outer(row, 0)), th + outer(body, 1) + gap + row_h]
    }

    /// Where a dialog goes (logical x0, y0, x1, y1): its fit size, kept inside the viewport less the margin, centred.
    pub(super) fn dialog_place(&self, d: WidgetId) -> [f32; 4] {
        let Ok(n) = self.node(d) else { return [0.0; 4] };
        let (vw, vh) = (self.viewport.0 as f32 / self.scale, self.viewport.1 as f32 / self.scale);
        let room = [(vw - 2.0 * DIALOG_MARGIN).max(0.0), (vh - 2.0 * DIALOG_MARGIN).max(0.0)];
        let size = [n.fit[0].min(room[0]), n.fit[1].min(room[1])];
        let x0 = ((vw - size[0]) * 0.5).floor().max(0.0);
        let y0 = ((vh - size[1]) * 0.5).floor().max(0.0);
        [x0, y0, x0 + size[0], y0 + size[1]]
    }

    /// Place a dialog's body (under the title, as tall as is left) and its buttons (bottom right).
    pub(super) fn dialog_arrange(&mut self, d: WidgetId) {
        let th = self.dialog_title_h(d);
        let Ok(n) = self.node(d) else { return };
        let pad = super::layout::padding(self, n);
        let r = n.lrect;
        let Content::Dialog(st) = &n.content else { return };
        let (body, row) = (st.body, st.buttons);
        let lo = [r[0] + pad.left, r[1] + th + pad.top];
        let hi = [(r[2] - pad.right).max(lo[0]), (r[3] - pad.bottom).max(lo[1])];
        let fit = |w: WidgetId| self.node(w).ok().filter(|c| c.visible).map(|c| (c.fit, c.props.margin));
        let (row_fit, body_fit) = (fit(row), fit(body));
        let mut bottom = hi[1];
        if let Some((f, m)) = row_fit {
            let y1 = hi[1] - m.bottom;
            let y0 = (y1 - f[1]).max(lo[1]);
            let x1 = hi[0] - m.right;
            let x0 = (x1 - f[0]).max(lo[0] + m.left);
            self.set_lrect(row, [x0, y0, x1.max(x0), y1.max(y0)]);
            if f[1] > 0.0 {
                bottom = (y0 - m.top - BUTTON_GAP).max(lo[1]);
            }
        }
        if let Some((_, m)) = body_fit {
            let x0 = lo[0] + m.left;
            let y0 = lo[1] + m.top;
            self.set_lrect(body, [x0, y0, (hi[0] - m.right).max(x0), (bottom - m.bottom).max(y0)]);
        }
    }

    fn set_lrect(&mut self, w: WidgetId, r: [f32; 4]) {
        if let Ok(n) = self.node_mut(w) {
            n.lrect = r;
        }
    }
}

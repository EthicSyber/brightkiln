//! What a view does besides clicks and keys (0.34): type-ahead find, rubber-band selection and rows dragged to
//! another place among their siblings. A press that may become a drag keeps a [`Gesture`] in the view's state
//! while `Drag::View` holds the pointer; it starts once the pointer has moved [`DRAG_START`] logical pixels.

use super::*;
use crate::surface::Color;

/// How long (seconds of [`Ui::step`]) a pause in typing may be before type-ahead find starts again.
pub(super) const TYPE_DELAY: f64 = 1.0;
/// How far (logical pixels) the pointer moves from a press before it drags.
const DRAG_START: f32 = 3.0;
/// Scrolling while a drag is past a view's top or bottom edge: logical pixels per second for each logical pixel
/// past it, and the slowest and fastest.
const SCROLL_RATE: f32 = 10.0;
const SCROLL_MIN: f32 = 40.0;
const SCROLL_MAX: f32 = 2400.0;
/// How thick (logical pixels) the line showing where a moved row goes is.
const LINE: f32 = 2.0;

/// How a rubber band changes the selection, from the modifiers at the press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// The items in the band become the selection.
    Replace,
    /// Shift: the items in the band are added to the selection before the press.
    Add,
    /// Ctrl (Cmd): the items in the band flip from how they were before the press.
    Toggle,
}

#[derive(Clone, Debug)]
enum Kind {
    /// A rubber band; `clear`: a plain press on empty space, which clears the selection if it does not drag.
    Band { how: How, clear: bool },
    /// A movable row: its key, parent, index among its siblings and their count, and the gap it would go into
    /// (0 before the first sibling to `count` after the last).
    Move { key: u64, parent: Option<u64>, index: usize, count: usize, gap: Option<usize> },
    /// A movable row in a tree whose rows move anywhere (0.34): its key, parent and index, and where it would
    /// go.
    MoveTo { key: u64, parent: Option<u64>, index: usize, to: Option<Target> },
    /// Rows to be dragged out of the view (0.36): the row pressed, its key, and whether it is to be selected alone if
    /// the press turns out to be a click.
    Out { key: u64, flat: usize, alone: bool },
}

/// Where a row dragged anywhere would go: a parent and an index among its rows (counted with the row still in its
/// place), and what shows it: a line (content y) or the shown row it would go into.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    parent: Option<u64>,
    index: usize,
    line: Option<f64>,
    into: Option<usize>,
}

/// Where a row dragged anywhere would go with the pointer at a content point: into a row that holds rows (the
/// middle third of it), else above or below the row under the pointer, at its level (below an expanded row:
/// its first child). `None` over nothing, or where it would land inside itself.
fn target_at(v: &ViewState, src: &mut dyn RowSource, key: u64, p: [f64; 2]) -> Option<Target> {
    let total = v.total;
    if total == 0 || v.row_h <= 0.0 {
        return None;
    }
    let row_h = v.row_h as f64;
    let y = p[1].max(0.0) / row_h;
    let (f, frac) = if y >= total as f64 { (total - 1, 1.0) } else { (y.floor() as usize, y.fract()) };
    let (parent, i, depth) = v.pos_of(f)?;
    let here = v.row_at(src, f)?;
    let fkey = here.row.key;
    let t = if here.row.holds_rows && (1.0 / 3.0..2.0 / 3.0).contains(&frac) {
        Target { parent: Some(fkey), index: 0, line: None, into: Some(f) }
    } else if frac < 0.5 {
        Target { parent, index: i, line: Some(f as f64 * row_h), into: None }
    } else if v.pos_of(f + 1).is_some_and(|q| q.2 > depth) {
        Target { parent: Some(fkey), index: 0, line: Some((f + 1) as f64 * row_h), into: None }
    } else {
        Target { parent, index: i + 1, line: Some((f + 1) as f64 * row_h), into: None }
    };
    // never into itself or a row under it
    let mut q = t.parent;
    let mut guard = 0;
    while let Some(k) = q {
        if k == key || guard > 4096 {
            return None;
        }
        q = v.parent_of(src, k);
        guard += 1;
    }
    Some(t)
}

/// A press on a view that may become a drag.
#[derive(Clone, Debug)]
pub(in crate::ui) struct Gesture {
    kind: Kind,
    /// Where it was pressed: on the screen (logical), and in the view's content.
    press: [f32; 2],
    start: [f64; 2],
    /// Where the pointer is now, in the view's content.
    at: [f64; 2],
    started: bool,
    /// The selection before the press (Escape puts it back; Shift and Ctrl bands start from it).
    before: BTreeSet<u64>,
}

/// A logical point on the screen in a view's content (scrolled).
fn content_at(v: &ViewState, p: [f32; 2]) -> [f64; 2] {
    let st = &v.scroll;
    [(p[0] - st.view[0] + st.offset[0]) as f64, (p[1] - st.view[1] + st.offset[1]) as f64]
}

/// The shown positions of the items a band (content coordinates) meets.
fn band_flats(v: &ViewState, a: [f64; 2], b: [f64; 2]) -> Vec<usize> {
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    let total = v.total;
    if total == 0 {
        return Vec::new();
    }
    let span = |lo: f64, hi: f64, pitch: f64, len: f64, n: usize| -> Option<(usize, usize)> {
        // Item i covers [i * pitch, i * pitch + len): the first whose end passes lo, the last whose start is not past hi.
        if hi < 0.0 || pitch <= 0.0 {
            return None;
        }
        let first = (((lo - len) / pitch).floor() + 1.0).max(0.0);
        let last = (hi / pitch).floor();
        if !first.is_finite() || !last.is_finite() || first > last || first >= n as f64 {
            return None;
        }
        Some((first as usize, (last as usize).min(n - 1)))
    };
    match v.grid.as_deref() {
        Some(g) => {
            let (cell, gap) = g.metrics();
            let cols = v.cols.max(1);
            let rows = total.div_ceil(cols);
            let Some((c0, c1)) = span(x0, x1, (cell[0] + gap) as f64, cell[0] as f64, cols) else { return Vec::new() };
            let Some((r0, r1)) = span(y0, y1, v.pitch as f64, cell[1] as f64, rows) else { return Vec::new() };
            let mut out = Vec::new();
            for r in r0..=r1 {
                for c in c0..=c1 {
                    let f = r * cols + c;
                    if f < total {
                        out.push(f);
                    }
                }
            }
            out
        }
        None => match span(y0, y1, v.row_h as f64, v.row_h as f64, total) {
            Some((a, b)) => (a..=b).collect(),
            None => Vec::new(),
        },
    }
}

/// The shown position of the item at a content point, if there is one there.
fn flat_at(v: &ViewState, p: [f64; 2]) -> Option<usize> {
    band_flats(v, p, p).first().copied()
}

/// The shown position of sibling `j` of `parent`, if it shows.
fn sibling_flat(v: &ViewState, parent: Option<u64>, j: usize) -> Option<usize> {
    v.segs.iter().find(|s| s.parent == parent && (s.first..s.first + s.len).contains(&j)).map(|s| s.start + j - s.first)
}

/// Where (content coordinates) the line for gap `gap` among `parent`'s `count` rows goes: a horizontal line's y in
/// lists, trees and tables, or a grid's vertical line (x, top, bottom).
fn gap_line(v: &ViewState, parent: Option<u64>, count: usize, gap: usize) -> Option<[f64; 3]> {
    if let Some(g) = v.grid.as_deref() {
        let (cell, gp) = g.metrics();
        let cols = v.cols.max(1);
        let (mut r, mut c) = (gap / cols, gap % cols);
        if c == 0 && gap > 0 && gap == count {
            (r, c) = ((gap - 1) / cols, cols);
        }
        let x = c as f64 * (cell[0] + gp) as f64 - gp as f64 / 2.0;
        let y = r as f64 * v.pitch as f64;
        return Some([x, y, y + cell[1] as f64]);
    }
    let row_h = v.row_h as f64;
    let f = if gap < count {
        sibling_flat(v, parent, gap)?
    } else {
        // After the last sibling and the rows under it.
        let last = sibling_flat(v, parent, count.checked_sub(1)?)?;
        let depth = v.pos_of(last)?.2;
        let mut e = last + 1;
        while v.pos_of(e).is_some_and(|p| p.2 > depth) {
            e += 1;
        }
        e
    };
    Some([f as f64 * row_h, 0.0, 0.0])
}

/// The gap among `parent`'s `count` rows nearest a content point.
fn gap_at(v: &ViewState, parent: Option<u64>, count: usize, p: [f64; 2]) -> usize {
    if let Some(g) = v.grid.as_deref() {
        let (cell, gp) = g.metrics();
        let cols = v.cols.max(1);
        let r = (p[1] / v.pitch as f64).floor().max(0.0) as usize;
        let c = (p[0] / (cell[0] + gp) as f64).round().clamp(0.0, cols as f64) as usize;
        return r.saturating_mul(cols).saturating_add(c).min(count);
    }
    let row_h = v.row_h as f64;
    // The siblings whose middle is above the point (their positions rise with their index).
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match sibling_flat(v, parent, mid) {
            Some(f) if (f as f64 + 0.5) * row_h < p[1] => lo = mid + 1,
            _ => hi = mid,
        }
    }
    lo
}

impl Ui {
    /// A press on empty space (or on a row past its text) of a view that selects several: a rubber band may start.
    pub(super) fn begin_band(&mut self, id: WidgetId, p: [f32; 2], before: BTreeSet<u64>, clear: bool) -> Option<Drag> {
        let mods = self.mods;
        let how = if mods.contains(Mods::SHIFT) {
            How::Add
        } else if mods.contains(Mods::CTRL) || mods.contains(Mods::SUPER) {
            How::Toggle
        } else {
            How::Replace
        };
        self.with_view(id, |v, _| {
            if v.mode != SelectionMode::Multi {
                return None;
            }
            let start = content_at(v, p);
            let kind = Kind::Band { how, clear: clear && how == How::Replace };
            v.gesture = Some(Box::new(Gesture { kind, press: p, start, at: start, started: false, before }));
            Some(Drag::View { view: id })
        })
        .ok()
        .flatten()
    }

    /// A press on a movable row: it may be dragged among its siblings.
    pub(super) fn begin_move(&mut self, id: WidgetId, flat: usize, p: [f32; 2]) -> Option<Drag> {
        self.with_view(id, |v, src| {
            let (parent, index, _) = v.pos_of(flat)?;
            let key = v.key_at(src, flat)?;
            let count = src.count(parent);
            let start = content_at(v, p);
            let kind = if v.anywhere && v.tree() {
                Kind::MoveTo { key, parent, index, to: None }
            } else {
                Kind::Move { key, parent, index, count, gap: None }
            };
            let before = v.selection.clone();
            v.gesture = Some(Box::new(Gesture { kind, press: p, start, at: start, started: false, before }));
            Some(Drag::View { view: id })
        })
        .ok()
        .flatten()
    }

    /// A press on a row of a view whose rows may be dragged out.
    pub(super) fn begin_out(
        &mut self,
        id: WidgetId,
        flat: usize,
        alone: bool,
        p: [f32; 2],
        before: BTreeSet<u64>,
    ) -> Option<Drag> {
        self.with_view(id, |v, src| {
            let key = v.key_at(src, flat)?;
            // (a Ctrl press may just have taken the row off the selection)
            if !v.selection.contains(&key) {
                return None;
            }
            let start = content_at(v, p);
            let kind = Kind::Out { key, flat, alone };
            v.gesture = Some(Box::new(Gesture { kind, press: p, start, at: start, started: false, before }));
            Some(Drag::View { view: id })
        })
        .ok()
        .flatten()
    }

    /// The pointer moved to `p` (logical) while a press on a view is held.
    pub(in crate::ui) fn view_drag_to(&mut self, id: WidgetId, p: [f32; 2]) {
        let mut out = None;
        let band = self.with_view(id, |v, src| {
            let at = content_at(v, p);
            let g = v.gesture.as_deref_mut()?;
            if !g.started {
                let d = [p[0] - g.press[0], p[1] - g.press[1]];
                if d[0] * d[0] + d[1] * d[1] < DRAG_START * DRAG_START {
                    return None;
                }
                g.started = true;
            }
            g.at = at;
            match g.kind.clone() {
                Kind::Band { how, .. } => {
                    let (start, before) = (g.start, g.before.clone());
                    let inside: BTreeSet<u64> =
                        band_flats(v, start, at).into_iter().filter_map(|f| v.key_at(src, f)).collect();
                    let new = match how {
                        How::Replace => inside,
                        How::Add => before.union(&inside).copied().collect(),
                        How::Toggle => before.symmetric_difference(&inside).copied().collect(),
                    };
                    let changed = new != v.selection;
                    v.selection = new;
                    Some(changed)
                }
                Kind::Move { key, parent, index, count, .. } => {
                    let gap = gap_at(v, parent, count, at);
                    if let Some(g) = v.gesture.as_deref_mut() {
                        g.kind = Kind::Move { key, parent, index, count, gap: Some(gap) };
                    }
                    Some(false)
                }
                Kind::Out { key, .. } => {
                    out = Some(key);
                    v.gesture = None;
                    Some(false)
                }
                Kind::MoveTo { key, parent, index, .. } => {
                    let to = target_at(v, src, key, at);
                    if let Some(g) = v.gesture.as_deref_mut() {
                        g.kind = Kind::MoveTo { key, parent, index, to };
                    }
                    Some(false)
                }
            }
        });
        if let Some(key) = out {
            // the system has the pointer from here on: the press is over
            self.drag = None;
            self.capture = None;
            self.push_event(UiEvent { widget: id, kind: UiEventKind::DragOut { key } });
        }
        if let Ok(Some(changed)) = band {
            if changed {
                self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
            }
            self.draw_dirty = true;
        }
    }

    /// The press on a view was let go: end the band (the cursor to the item under its moving corner), clear the
    /// selection after a plain click on empty space, or report a row moved.
    pub(in crate::ui) fn view_drag_end(&mut self, id: WidgetId) {
        let Ok(Some(g)) = self.with_view(id, |v, _| v.gesture.take()) else { return };
        match g.kind {
            Kind::Band { .. } if g.started => {
                let flat = self.view(id).ok().and_then(|v| flat_at(v, g.at));
                if let Some(f) = flat {
                    self.view_move(id, |_| f, Pick::Only);
                }
            }
            Kind::Out { flat, alone: true, .. } => {
                if self.with_view(id, |v, src| v.move_to(src, flat, Pick::Select)) == Ok(true) {
                    self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
                }
            }
            Kind::Band { clear: true, .. } => {
                let cleared = self.with_view(id, |v, _| !std::mem::take(&mut v.selection).is_empty());
                if cleared == Ok(true) {
                    self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
                }
            }
            Kind::Move { key, index, gap: Some(gap), .. } if g.started => {
                let to = if gap > index { gap - 1 } else { gap };
                if to != index {
                    let index = to.min(u32::MAX as usize) as u32;
                    self.push_event(UiEvent { widget: id, kind: UiEventKind::RowMoved { key, index } });
                }
            }
            Kind::MoveTo { key, parent, index, to: Some(t) } if g.started => {
                if t.parent == parent {
                    let to = if t.index > index { t.index - 1 } else { t.index };
                    if to != index {
                        let index = to.min(u32::MAX as usize) as u32;
                        self.push_event(UiEvent { widget: id, kind: UiEventKind::RowMoved { key, index } });
                    }
                } else {
                    let index = t.index.min(u32::MAX as usize) as u32;
                    let kind = UiEventKind::RowMovedTo { key, parent: t.parent, index };
                    self.push_event(UiEvent { widget: id, kind });
                }
            }
            _ => {}
        }
        self.layout_dirty = true;
    }

    /// Escape while a view's band or row is dragged: put the selection back as it was before the press and end the
    /// drag. Whether there was one.
    pub(in crate::ui) fn cancel_view_drag(&mut self) -> bool {
        let Some(Drag::View { view }) = self.drag else { return false };
        let started = self.view(view).ok().and_then(|v| v.gesture.as_deref()).is_some_and(|g| g.started);
        if !started {
            return false;
        }
        let back = self.with_view(view, |v, _| {
            let g = v.gesture.take()?;
            let changed = g.before != v.selection;
            v.selection = g.before;
            Some(changed)
        });
        if back == Ok(Some(true)) {
            self.push_event(UiEvent { widget: view, kind: UiEventKind::Changed });
        }
        self.drag = None;
        self.capture = None;
        self.draw_dirty = true;
        true
    }

    /// On each step: while a band or a row is dragged past a view's top or bottom edge, scroll toward the pointer
    /// (faster the farther it is), and follow it.
    pub(in crate::ui) fn view_autoscroll(&mut self, dt: f32) {
        let (Some(Drag::View { view }), Some((x, y))) = (self.drag, self.pointer) else { return };
        let s = self.scale;
        let p = [x as f32 / s, y as f32 / s];
        let Ok(v) = self.view(view) else { return };
        if !v.gesture.as_deref().is_some_and(|g| g.started) {
            return;
        }
        let (top, bottom) = (v.scroll.view[1], v.scroll.view[3]);
        let past = if p[1] < top {
            p[1] - top
        } else if p[1] > bottom {
            p[1] - bottom
        } else {
            return;
        };
        let speed = (past.abs() * SCROLL_RATE).clamp(SCROLL_MIN, SCROLL_MAX) * past.signum();
        let to = v.scroll.offset[1] + speed * dt;
        if self.user_scroll(view, 1, to) {
            self.view_drag_to(view, p);
        }
    }

    /// Text typed while a view has focus (and no text input): type-ahead find. Whether it was used.
    pub(in crate::ui) fn view_type(&mut self, id: WidgetId, text: &str) -> bool {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() || !self.is_enabled(id) {
            return false;
        }
        let now = self.time;
        let found = self.with_view(id, |v, src| {
            if now - v.typed_at > TYPE_DELAY {
                v.typed.clear();
            }
            v.typed.push_str(&clean);
            v.typed_at = now;
            let total = v.total;
            if total == 0 {
                return None;
            }
            let lower: String = v.typed.chars().flat_map(char::to_lowercase).collect();
            let first = lower.chars().next()?;
            let cur = v.cursor.map(|c| c.1);
            // The same letter again steps through the rows starting with it; more letters narrow from the cursor.
            let (prefix, from) = if lower.chars().all(|c| c == first) {
                (first.to_string(), cur.map_or(0, |c| c + 1))
            } else {
                (lower, cur.unwrap_or(0))
            };
            let from = if from >= total { 0 } else { from };
            let top_only = v.segs.iter().all(|s| s.parent.is_none() && s.start == s.first);
            if top_only && src.count(None) == total {
                return src.find_prefix(&prefix, from).filter(|&f| f < total);
            }
            (from..total).chain(0..from).find(|&f| {
                v.row_at(src, f).is_some_and(|sh| sh.row.cells.first().is_some_and(|c| starts_with_folded(c, &prefix)))
            })
        });
        if let Ok(Some(f)) = found {
            self.view_move(id, |_| f, Pick::Select);
        }
        true
    }

    /// Whether type-ahead find is under way on a view (typed to within [`TYPE_DELAY`]).
    pub(super) fn view_typing(&self, id: WidgetId) -> bool {
        self.view(id).is_ok_and(|v| !v.typed.is_empty() && self.time - v.typed_at <= TYPE_DELAY)
    }
}

/// Draw a view's rubber band or the line where a dragged row would go (inside the view's clip).
pub(super) fn overlay(ui: &Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId) {
    if ui.drag != Some(Drag::View { view: id }) {
        return;
    }
    let Ok(v) = ui.view(id) else { return };
    let Some(g) = v.gesture.as_deref().filter(|g| g.started) else { return };
    let s = ui.scale;
    let st = &v.scroll;
    let sx = |x: f64| (st.view[0] as f64 + x - st.offset[0] as f64) as f32;
    let sy = |y: f64| (st.view[1] as f64 + y - st.offset[1] as f64) as f32;
    let fill = ui.theme.selection;
    let solid = Color { a: 255, ..fill };
    match &g.kind {
        // (the system shows a drag out)
        Kind::Out { .. } => {}
        Kind::Band { .. } => {
            let (a, b) = (g.start, g.at);
            let r = super::px_rect(s, [sx(a[0].min(b[0])), sy(a[1].min(b[1])), sx(a[0].max(b[0])), sy(a[1].max(b[1]))]);
            if r.w <= 0 || r.h <= 0 {
                return;
            }
            if fill.a > 0 {
                cmds.push(DrawCmd::Rect { rect: r, color: fill });
            }
            let thickness = (s.round() as i32).max(1);
            cmds.push(DrawCmd::RectOutline { rect: r, thickness, color: solid });
        }
        Kind::Move { parent, count, gap: Some(gap), .. } => {
            let Some(l) = gap_line(v, *parent, *count, *gap) else { return };
            let half = LINE as f64 / 2.0;
            let r = if v.grid.is_some() {
                [sx(l[0] - half), sy(l[1]), sx(l[0] + half), sy(l[2])]
            } else {
                [st.view[0], sy(l[0] - half), st.view[2], sy(l[0] + half)]
            };
            cmds.push(DrawCmd::Rect { rect: super::px_rect(s, r), color: solid });
        }
        Kind::MoveTo { to: Some(t), .. } => {
            let half = LINE as f64 / 2.0;
            if let Some(y) = t.line {
                let r = [st.view[0], sy(y - half), st.view[2], sy(y + half)];
                cmds.push(DrawCmd::Rect { rect: super::px_rect(s, r), color: solid });
            } else if let Some(f) = t.into {
                let y = f as f64 * v.row_h as f64;
                let r = super::px_rect(s, [st.view[0], sy(y), st.view[2], sy(y + v.row_h as f64)]);
                let thickness = ((LINE * s).round() as i32).max(1);
                cmds.push(DrawCmd::RectOutline { rect: r, thickness, color: solid });
            }
        }
        Kind::Move { .. } | Kind::MoveTo { .. } => {}
    }
}

//! Text inputs and text areas on the text engine (0.35 4c2b1): one [`Layout`] per hard line (an edit reshapes only
//! its own), rows that are the layouts' lines, carets with an affinity, selections, clicks and vertical moves
//! through the layout's hit testing, the IME composition laid out inline, and only the visible lines drawn.
//!
//! Positions stay character offsets; a line's bytes and characters convert from the nearest known point (the
//! line's ends, the caret or the anchor), so editing in a very long line does not count it from its start. Every
//! line's row starts are kept (one flat array); full layouts are cached up to [`CACHE_TEXT`] bytes of text, the
//! least recently used dropped first and shaped again when they show.

use super::*;
use crate::text::{Affinity, Align, FontSet, Layout, LayoutOptions, RichText};
use std::sync::Arc;

/// How many bytes of a text area's text its cached layouts may hold.
pub(super) const CACHE_TEXT: usize = 1 << 20;

/// More lines than this without known rows are rowed in one pass over the whole text, not spliced one by one.
const REBUILD_AT: usize = 64;

/// What laying an editor's lines out needs.
#[derive(Clone, Copy)]
pub(super) struct Ctx<'a> {
    pub set: &'a FontSet,
    pub font: FontId,
    pub px: f32,
    pub lh: i32,
    /// `Font`'s ascent at `px`, where its baseline sits below a row's top.
    pub ascent: f32,
}

/// A line's place in the text, by bytes and characters (see [`TextEditor::byte_of`]).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Mark {
    pub line: usize,
    pub col: usize,
    pub byte: usize,
}

/// The layouts and rows of an editor.
#[derive(Clone, Debug, Default)]
pub(super) struct Lines {
    /// Each line's layout, if cached, with when it was last used.
    lays: Vec<Option<(Arc<Layout>, u64)>>,
    /// Bytes of text the cached layouts hold.
    cached: usize,
    tick: u64,
    /// Uses from this tick on are this frame's: not dropped.
    frame: u64,
    /// Wrapping: the first row of each line (one more for the end), each row's first byte in its line, and whether
    /// a line's rows are known.
    row_starts: Vec<usize>,
    row_offs: Vec<u32>,
    known: Vec<bool>,
    unknown: usize,
    /// Whether the row arrays describe the lines (they are built at the first wrapping layout).
    built: bool,
    /// Each line's unwrapped width (physical pixels), once laid out.
    pub widths: Vec<Option<i32>>,
    /// The caret's line laid out with the IME composition in it: (line, caret byte, composition, layout).
    composed: Option<(usize, usize, String, Arc<Layout>)>,
}

impl Lines {
    pub(super) fn new(lines: usize) -> Lines {
        Lines { lays: vec![None; lines], widths: vec![None; lines], ..Lines::default() }
    }

    /// Lines `l0..=l1` became `n` lines: their layouts, widths and rows are gone.
    pub(super) fn splice(&mut self, l0: usize, l1: usize, n: usize) {
        for (lay, _) in self.lays[l0..=l1].iter().flatten() {
            self.cached -= lay.text().len();
        }
        self.lays.splice(l0..=l1, std::iter::repeat_n(None, n));
        self.widths.splice(l0..=l1, std::iter::repeat_n(None, n));
        self.composed = None;
        if self.built {
            let (r0, r1) = (self.row_starts[l0], self.row_starts[l1 + 1]);
            self.row_offs.splice(r0..r1, std::iter::repeat_n(0, n));
            let delta = n as isize - (r1 - r0) as isize;
            self.row_starts.splice(l0..=l1, (0..n).map(|i| r0 + i));
            for s in &mut self.row_starts[l0 + n..] {
                *s = (*s as isize + delta) as usize;
            }
            let was = self.known[l0..=l1].iter().filter(|k| !**k).count();
            self.known.splice(l0..=l1, std::iter::repeat_n(false, n));
            self.unknown = self.unknown + n - was;
        }
    }

    /// Forget every layout and width (wrapping was switched).
    pub(super) fn clear_layouts(&mut self) {
        self.clear();
    }

    /// Forget every layout (the font or size changed).
    fn clear(&mut self) {
        let n = self.lays.len();
        *self = Lines { tick: self.tick, ..Lines::new(n) };
    }

    /// Every line's rows must be found again (the width changed); cached layouts are laid out again at once.
    pub(super) fn rows_stale(&mut self) {
        self.built = false;
        self.composed = None;
    }

    /// Line `l`'s rows must be found again (the composition changed in it).
    pub(super) fn line_stale(&mut self, l: usize) {
        self.composed = None;
        if self.built && self.known.get(l).copied() == Some(true) {
            self.known[l] = false;
            self.unknown += 1;
        }
    }

    /// Start a frame: layouts used from now on are kept.
    pub(super) fn begin_frame(&mut self) {
        self.tick += 1;
        self.frame = self.tick;
    }
}

impl TextEditor {
    pub(super) fn wrapping(&self) -> bool {
        self.multi && self.wrap
    }

    /// Byte offset of character `col` of line `l`, counted from the nearest of the line's ends, the caret and the
    /// anchor.
    pub(super) fn byte_of(&self, l: usize, col: usize) -> usize {
        let line = &self.lines[l];
        let len = self.line_len(l);
        let col = col.min(len);
        let mut best = (0usize, 0usize, col); // (col, byte, distance)
        if len - col < best.2 {
            best = (len, line.len(), len - col);
        }
        for m in self.marks.get() {
            if m.line == l && m.col <= len && m.byte <= line.len() && line.is_char_boundary(m.byte) {
                let d = m.col.abs_diff(col);
                if d < best.2 {
                    best = (m.col, m.byte, d);
                }
            }
        }
        let (c0, b0, _) = best;
        if col >= c0 {
            line[b0..].char_indices().nth(col - c0).map_or(line.len(), |(b, _)| b0 + b)
        } else {
            line[..b0].char_indices().rev().nth(c0 - col - 1).map_or(0, |(b, _)| b)
        }
    }

    /// The character offset of byte `b` (a character boundary) of line `l`, counted as [`Self::byte_of`] does.
    pub(super) fn col_of(&self, l: usize, b: usize) -> usize {
        let line = &self.lines[l];
        let b = b.min(line.len());
        let len = self.line_len(l);
        let mut best = (0usize, 0usize, b);
        if line.len() - b < best.2 {
            best = (len, line.len(), line.len() - b);
        }
        for m in self.marks.get() {
            if m.line == l && m.col <= len && m.byte <= line.len() && line.is_char_boundary(m.byte) {
                let d = m.byte.abs_diff(b);
                if d < best.2 {
                    best = (m.col, m.byte, d);
                }
            }
        }
        let (c0, b0, _) = best;
        if b >= b0 {
            c0 + line[b0..b].chars().count()
        } else {
            c0 - line[b..b0].chars().count()
        }
    }

    /// Note where a position is in bytes (slot 0: the caret, 1: the anchor).
    pub(super) fn remember(&self, slot: usize, pos: usize) {
        let (l, c) = self.lc(pos.min(self.total));
        let b = self.byte_of(l, c);
        let mut m = self.marks.get();
        m[slot] = Mark { line: l, col: c, byte: b };
        self.marks.set(m);
    }

    /// The caret's byte in its line, and the composition's length in bytes, while composing.
    fn composing(&self) -> Option<(usize, usize, usize)> {
        let (p, _) = self.preedit.as_ref()?;
        let (l, c) = self.lc(self.caret);
        Some((l, self.byte_of(l, c), p.len()))
    }

    /// A byte of line `l` as a byte of its layout (after the composition, on the caret's line).
    pub(super) fn lay_byte(&self, l: usize, b: usize) -> usize {
        match self.composing() {
            Some((cl, cb, n)) if cl == l && b > cb => b + n,
            _ => b,
        }
    }

    /// A byte of line `l`'s layout as a byte of the line (inside the composition: the caret's).
    pub(super) fn line_byte(&self, l: usize, b: usize) -> usize {
        match self.composing() {
            Some((cl, cb, n)) if cl == l && b > cb => b.saturating_sub(n).max(cb),
            _ => b,
        }
    }

    fn options(&self) -> LayoutOptions {
        if self.wrapping() {
            let align = self.align;
            LayoutOptions::new().width(self.geo.wrap_w.max(0) as f32).align(align)
        } else {
            LayoutOptions::new()
        }
    }

    fn rich(ctx: &Ctx, text: &str) -> RichText {
        RichText::new(text, crate::ui::label::ui_root(ctx.font, ctx.px, ctx.lh))
    }

    /// The layout of line `l`: the composition in it on the caret's line, else cached or made now.
    pub(super) fn lay(&mut self, ctx: &Ctx, l: usize) -> Arc<Layout> {
        self.lay_as(ctx, l, true)
    }

    /// [`Self::lay`], counting as a use (kept this frame) or not (only finding rows: the first to drop).
    fn lay_as(&mut self, ctx: &Ctx, l: usize, used_now: bool) -> Arc<Layout> {
        if let Some((cl, cb, n)) = self.composing().filter(|c| c.0 == l) {
            let pre = &self.preedit.as_ref().expect("composing").0;
            if let Some((ll, lb, lp, lay)) = &self.rows.composed {
                if (*ll, *lb, lp.as_str()) == (cl, cb, pre.as_str()) {
                    return lay.clone();
                }
            }
            let line = &self.lines[l];
            let text = format!("{}{}{}", &line[..cb], pre, &line[cb..]);
            debug_assert_eq!(text.len(), line.len() + n);
            let lay = Arc::new(ctx.set.layout(&Self::rich(ctx, &text), &self.options()));
            self.rows.composed = Some((cl, cb, pre.clone(), lay.clone()));
            return lay;
        }
        self.rows.tick += 1;
        let tick = if used_now { self.rows.tick } else { 0 };
        if let Some((lay, used)) = &mut self.rows.lays[l] {
            *used = (*used).max(tick);
            return lay.clone();
        }
        let lay = Arc::new(ctx.set.layout(&Self::rich(ctx, &self.lines[l]), &self.options()));
        if !self.wrapping() {
            self.rows.widths[l] = Some(lay.size().0.ceil().clamp(0.0, 1e9) as i32);
        }
        self.rows.cached += self.lines[l].len();
        self.rows.lays[l] = Some((lay.clone(), tick));
        if self.rows.cached > CACHE_TEXT {
            self.evict(l);
        }
        lay
    }

    /// Drop the least recently used layouts (not this frame's, nor line `keep`'s) until the cache holds three
    /// quarters of its budget.
    fn evict(&mut self, keep: usize) {
        let frame = self.rows.frame;
        let mut old: Vec<(u64, usize)> = self
            .rows
            .lays
            .iter()
            .enumerate()
            .filter_map(|(l, e)| e.as_ref().filter(|(_, u)| (*u < frame || *u == 0) && l != keep).map(|(_, u)| (*u, l)))
            .collect();
        old.sort_unstable();
        for (_, l) in old {
            if self.rows.cached <= CACHE_TEXT / 4 * 3 {
                break;
            }
            if let Some((lay, _)) = self.rows.lays[l].take() {
                self.rows.cached -= lay.text().len();
            }
        }
    }

    /// Note the font, size, line height, wrap width and alignment layouts are made with: layouts and rows that no
    /// longer match are dropped (cached ones laid out again at a new width without shaping).
    pub(super) fn set_geo(&mut self, ctx: &Ctx, wrap_w: i32) {
        let g = self.geo;
        if ctx.font.0 != g.font || ctx.px.to_bits() != g.px.to_bits() || ctx.lh != g.lh {
            self.rows.clear();
        } else if self.wrapping() && (wrap_w != g.wrap_w || self.align != g.align) {
            let opts = LayoutOptions::new().width(wrap_w.max(0) as f32).align(self.align);
            for (lay, _) in self.rows.lays.iter_mut().flatten() {
                Arc::make_mut(lay).relayout(ctx.set, &opts);
            }
            if wrap_w != g.wrap_w {
                self.rows.rows_stale();
            }
            self.rows.composed = None;
        }
        (self.geo.font, self.geo.px, self.geo.lh, self.geo.wrap_w, self.geo.align) =
            (ctx.font.0, ctx.px, ctx.lh, wrap_w, self.align);
    }

    /// Line `l`'s row starts (bytes of the line) from its layout.
    fn rows_of(&mut self, ctx: &Ctx, l: usize) -> Vec<u32> {
        let lay = self.lay_as(ctx, l, false);
        let mut offs: Vec<u32> = lay.lines().iter().map(|r| self.line_byte(l, r.range.start) as u32).collect();
        if offs.is_empty() {
            offs.push(0);
        }
        offs
    }

    /// With wrapping: find the rows of the lines not rowed yet.
    pub(super) fn ensure_rows(&mut self, ctx: &Ctx) {
        if !self.wrapping() {
            return;
        }
        let n = self.lines.len();
        if !self.rows.built || self.rows.unknown > REBUILD_AT {
            let (mut starts, mut offs) = (Vec::with_capacity(n + 1), Vec::with_capacity(n));
            for l in 0..n {
                starts.push(offs.len());
                if self.rows.built && self.rows.known[l] {
                    let (a, b) = (self.rows.row_starts[l], self.rows.row_starts[l + 1]);
                    offs.extend_from_slice(&self.rows.row_offs[a..b]);
                } else {
                    let r = self.rows_of(ctx, l);
                    offs.extend(r);
                }
            }
            starts.push(offs.len());
            (self.rows.row_starts, self.rows.row_offs) = (starts, offs);
            self.rows.known = vec![true; n];
            (self.rows.unknown, self.rows.built) = (0, true);
            return;
        }
        if self.rows.unknown == 0 {
            return;
        }
        for l in 0..n {
            if self.rows.unknown == 0 {
                break;
            }
            if self.rows.known[l] {
                continue;
            }
            let new = self.rows_of(ctx, l);
            let (r0, r1) = (self.rows.row_starts[l], self.rows.row_starts[l + 1]);
            let delta = new.len() as isize - (r1 - r0) as isize;
            self.rows.row_offs.splice(r0..r1, new);
            for s in &mut self.rows.row_starts[l + 1..] {
                *s = (*s as isize + delta) as usize;
            }
            self.rows.known[l] = true;
            self.rows.unknown -= 1;
        }
    }

    fn rows_ready(&self) -> bool {
        self.wrapping() && self.rows.built && self.rows.row_starts.len() == self.lines.len() + 1
    }

    /// Line `l`'s row starts (bytes); one row at 0 without wrapping.
    pub(super) fn line_rows(&self, l: usize) -> &[u32] {
        if self.rows_ready() {
            &self.rows.row_offs[self.rows.row_starts[l]..self.rows.row_starts[l + 1]]
        } else {
            &[0]
        }
    }

    pub(super) fn total_rows(&self) -> usize {
        if self.rows_ready() {
            self.rows.row_offs.len()
        } else {
            self.lines.len()
        }
    }

    pub(super) fn first_row(&self, l: usize) -> usize {
        if self.rows_ready() {
            self.rows.row_starts[l]
        } else {
            l
        }
    }

    /// (line, row within it) of a row.
    pub(super) fn line_of_row(&self, row: usize) -> (usize, usize) {
        let last = self.lines.len() - 1;
        if self.rows_ready() {
            let l = self.rows.row_starts.partition_point(|&s| s <= row).saturating_sub(1).min(last);
            (l, (row - self.rows.row_starts[l]).min(self.line_rows(l).len() - 1))
        } else {
            (row.min(last), 0)
        }
    }

    /// (row, line, row within the line) of a position with an affinity (at a wrap point, upstream is the row
    /// before).
    pub(super) fn pos_row(&self, pos: usize, aff: Affinity) -> (usize, usize, usize) {
        let (l, c) = self.lc(pos.min(self.total));
        let rows = self.line_rows(l);
        if rows.len() == 1 {
            return (self.first_row(l), l, 0);
        }
        let b = self.byte_of(l, c) as u32;
        let mut k = rows.partition_point(|&o| o <= b).saturating_sub(1);
        if aff == Affinity::Upstream && k > 0 && rows[k] == b {
            k -= 1;
        }
        (self.first_row(l) + k, l, k)
    }

    /// How far right a line that does not wrap sits for the alignment (physical pixels).
    pub(super) fn shift(&self, l: usize) -> i32 {
        if self.wrapping() || !matches!(self.align, Align::End | Align::Center) {
            return 0;
        }
        let room = self.geo.view.w - self.caret_w - self.rows.widths.get(l).copied().flatten().unwrap_or(0);
        if room <= 0 {
            0
        } else if self.align == Align::End {
            room
        } else {
            room / 2
        }
    }

    /// The caret's x (physical pixels from the line's left edge, alignment included) and row, the composition
    /// included (the caret at its cursor's end).
    pub(super) fn caret_at(&mut self, ctx: &Ctx) -> (f32, usize) {
        let (row, l, k) = self.pos_row(self.caret, self.affinity);
        let lay = self.lay(ctx, l);
        let c = self.caret - self.starts[l];
        let mut b = self.lay_byte(l, self.byte_of(l, c));
        let mut aff = self.affinity;
        if let Some((p, cursor)) = &self.preedit {
            let end = cursor.map_or(p.chars().count(), |c| c.1);
            b += p.char_indices().nth(end).map_or(p.len(), |(i, _)| i);
            aff = Affinity::Downstream;
        }
        let r = lay.caret(b, aff);
        // The composition may move the caret to another row of its line.
        let k2 = lay.lines().iter().position(|ln| (ln.top - r.y).abs() < 1e-3).unwrap_or(k);
        (r.x + self.shift(l) as f32, row - k + k2)
    }

    /// The x a click or a vertical move aims at on row `k` of line `l` (physical pixels from the line's left
    /// edge): the position there and its affinity.
    pub(super) fn pos_at(&mut self, ctx: &Ctx, l: usize, k: usize, x: f32) -> (usize, Affinity) {
        let lay = self.lay(ctx, l);
        let Some(line) = lay.lines().get(k.min(lay.lines().len().saturating_sub(1))) else {
            return (self.starts[l], Affinity::Downstream);
        };
        let (b, aff) = lay.offset_at(x - self.shift(l) as f32, line.top + line.height * 0.5);
        let b = self.line_byte(l, b);
        (self.starts[l] + self.col_of(l, b), aff)
    }

    /// Move the caret `delta` rows (keeping the x it aims at); past the first or last row, to the very start or
    /// end.
    pub(super) fn vertical(&mut self, ctx: &Ctx, delta: isize, extend: bool) {
        self.ensure_rows(ctx);
        let (row, _, _) = self.pos_row(self.caret, self.affinity);
        let goal = match self.goal {
            Some(g) => g as f32,
            None => self.caret_at(ctx).0,
        };
        let target = row as isize + delta;
        let (pos, aff) = if target < 0 {
            (0, Affinity::Downstream)
        } else if target >= self.total_rows() as isize {
            (self.total, Affinity::Downstream)
        } else {
            let (tl, tk) = self.line_of_row(target as usize);
            self.pos_at(ctx, tl, tk, goal)
        };
        self.move_to(pos, extend);
        self.affinity = aff;
        self.goal = Some(goal.round() as i32);
    }

    /// The start or end of the caret's row (a wrapped row's end upstream, after the white space hanging there).
    pub(super) fn row_edge(&mut self, ctx: &Ctx, end: bool) -> (usize, Affinity) {
        self.ensure_rows(ctx);
        let (_, l, k) = self.pos_row(self.caret, self.affinity);
        let rows = self.line_rows(l).to_vec();
        let start = rows[k] as usize;
        let last = k + 1 == rows.len();
        let b = if !end {
            start
        } else if last {
            self.lines[l].len()
        } else {
            rows[k + 1] as usize
        };
        let aff = if end && !last { Affinity::Upstream } else { Affinity::Downstream };
        (self.starts[l] + self.col_of(l, b), aff)
    }

    /// The widest line laid out so far, after laying out the lines `first..last` and the caret's line (lines that
    /// do not wrap).
    pub(super) fn measured_width(&mut self, ctx: &Ctx, first: usize, last: usize) -> i32 {
        let caret_line = self.lc(self.caret).0;
        for l in (first..last.min(self.lines.len())).chain([caret_line]) {
            if self.rows.widths[l].is_none() {
                self.lay(ctx, l);
            }
        }
        self.rows.widths.iter().flatten().copied().max().unwrap_or(0)
    }
}

/// How the editor's rows are drawn.
struct Look {
    color: Color,
    sel_color: Color,
    focused: bool,
    cw: i32,
    line_w: i32,
    lh: i32,
    /// The box the text shows through (the caret is kept inside it).
    view: Rect,
    /// The top-left corner of the text (scrolling included) in physical pixels.
    origin: (i32, i32),
    /// The newline mark of a selection going past a line's end.
    nl_w: i32,
}

/// Draw rows `first..last` of an editor (whole lines' worth at a time): selection, text, composition, caret. The
/// caret's rectangle, if drawn.
fn draw_rows(
    cmds: &mut Vec<DrawCmd>,
    e: &mut TextEditor,
    ctx: &Ctx,
    look: &Look,
    first: usize,
    last: usize,
) -> Option<Rect> {
    let (lh, (ox, oy)) = (look.lh, look.origin);
    let row_y = |r: usize| oy.saturating_add((r as i64 * lh as i64).clamp(-(1 << 30), 1 << 30) as i32);
    let (a, b) = e.sel();
    let selecting = look.focused && e.preedit.is_none() && a < b;
    let mut r = first;
    while r < last {
        let (l, k0) = e.line_of_row(r);
        let rows_here = e.line_rows(l).len();
        let k1 = (k0 + (last - r)).min(rows_here);
        let lay = e.lay(ctx, l);
        let x0 = ox + e.shift(l);
        let line_row = r - k0;
        // Selection.
        if selecting {
            let (ls, le) = (e.starts[l], e.line_end(l));
            if a <= le && b >= ls {
                let ba = e.lay_byte(l, e.byte_of(l, a.max(ls) - ls));
                let bb = e.lay_byte(l, e.byte_of(l, b.min(le) - ls));
                let mut rects: Vec<(usize, Rect)> = Vec::new();
                for rect in lay.selection_rects(ba..bb) {
                    let Some(k) = lay.lines().iter().position(|ln| (ln.top - rect.y).abs() < 1e-3) else { continue };
                    if k < k0 || k >= k1 {
                        continue;
                    }
                    let (xa, xb) = ((x0 as f32 + rect.x).round() as i32, (x0 as f32 + rect.x + rect.w).round() as i32);
                    rects.push((k, Rect { x: xa, y: row_y(line_row + k), w: xb - xa, h: lh }));
                }
                // The line break, selected: a little more after the line's last row (a mark of its own on an empty
                // or unselected row).
                let kl = lay.lines().len().saturating_sub(1);
                if b > le && l + 1 < e.lines.len() && (k0..k1).contains(&kl) {
                    let end = lay.caret(lay.text().len(), Affinity::Downstream);
                    let x = (x0 as f32 + end.x).round() as i32;
                    match rects.iter_mut().find(|(k, r)| *k == kl && r.x + r.w == x) {
                        Some((_, r)) => r.w += look.nl_w,
                        None => rects.push((kl, Rect { x, y: row_y(line_row + kl), w: look.nl_w, h: lh })),
                    }
                }
                for (_, rr) in rects {
                    if rr.w > 0 && look.sel_color.a > 0 {
                        cmds.push(DrawCmd::Rect { rect: rr, color: look.sel_color });
                    }
                }
            }
        }
        // Text: one command while rows sit at the line height, else one per row.
        if look.color.a > 0 && !lay.text().is_empty() {
            let lines = lay.lines();
            // Baselines on the pixel rows `Font` would draw them on (see `label::baseline_fix`).
            let fix = lines.first().map_or(0, |l| ctx.ascent.round() as i32 - (l.baseline - l.top).round() as i32);
            let mut k = k0;
            while k < k1.min(lines.len()) {
                let top = |k: usize| row_y(line_row + k) - lines[k].top.round() as i32 + fix;
                let mut end = k + 1;
                while end < k1.min(lines.len()) && top(end) == top(k) {
                    end += 1;
                }
                let layout = lay.clone();
                cmds.push(DrawCmd::Layout { x: x0, y: top(k), layout, lines: k..end, color: look.color });
                k = end;
            }
        }
        // The composition, underlined (its cursor part more heavily).
        if let (Some((p, cursor)), Some((cl, cb, n))) = (e.preedit.clone(), e.composing()) {
            if cl == l && look.focused && look.color.a > 0 {
                let underline = |range: std::ops::Range<usize>, h: i32, cmds: &mut Vec<DrawCmd>| {
                    for rect in lay.selection_rects(range) {
                        let Some(k) = lay.lines().iter().position(|ln| (ln.top - rect.y).abs() < 1e-3) else {
                            continue;
                        };
                        if k < k0 || k >= k1 {
                            continue;
                        }
                        let xa = (x0 as f32 + rect.x).round() as i32;
                        let xb = (x0 as f32 + rect.x + rect.w).round() as i32;
                        let y = row_y(line_row + k) + lh - h;
                        cmds.push(DrawCmd::Rect { rect: Rect { x: xa, y, w: xb - xa, h }, color: look.color });
                    }
                };
                // Rectangles of the composition alone (its own selection's rectangles, without hanging space).
                underline(cb..cb + n, look.line_w, cmds);
                if let Some((ca, cz)) = cursor.filter(|c| c.0 < c.1) {
                    let at = |c: usize| cb + p.char_indices().nth(c).map_or(p.len(), |(i, _)| i);
                    underline(at(ca)..at(cz), 2 * look.line_w, cmds);
                }
            }
        }
        r += k1 - k0;
    }
    if !look.focused {
        return None;
    }
    let (x, row) = e.caret_at(ctx);
    if row < first || row >= last {
        return None;
    }
    let mut cx = (look.origin.0 as f32 + x).round() as i32;
    // A caret after white space hanging at a wrapped row's end stays inside the box.
    if e.wrapping() {
        cx = cx.min(look.view.x + look.view.w - look.cw);
    }
    let rect = Rect { x: cx, y: row_y(row), w: look.cw, h: lh };
    if look.color.a > 0 {
        cmds.push(DrawCmd::Rect { rect, color: look.color });
    }
    Some(rect)
}

/// Draw a text input or text area: selection, text, IME composition and caret (the last three only while it has
/// focus), clipped to its text box.
pub(in crate::ui) fn draw(ui: &mut Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId, color: Color, sel_color: Color) {
    let cb = crate::ui::draw::content_box(ui, id);
    let focused = ui.focus == Some(id);
    let s = ui.scale;
    let cw = (s.round() as i32).max(1);
    let Some((e, ctx)) = ui.editor_ctx(id) else { return };
    e.caret_w = cw;
    e.rows.begin_frame();
    let nl_w = ((ctx.px * 0.3).round() as i32).max(1);
    let caret_rect = if !e.multi {
        e.set_geo(&ctx, 0);
        e.geo.view = cb;
        let lay = e.lay(&ctx, 0);
        let tw = lay.size().0.ceil() as i32;
        let th = ctx.lh;
        // Scroll so the caret (and the composition) shows, and no further than the text needs.
        let caret_x = (e.caret_at(&ctx).0.round() as i32) - e.shift(0);
        let mut scroll = e.hscroll;
        if caret_x - scroll > cb.w - cw {
            scroll = caret_x - (cb.w - cw);
        }
        if caret_x < scroll {
            scroll = caret_x;
        }
        scroll = scroll.min((tw + cw - cb.w).max(0)).max(0);
        e.hscroll = scroll;
        let y = cb.y + (cb.h - th).div_euclid(2);
        let look = Look {
            color,
            sel_color,
            focused,
            cw,
            line_w: cw,
            lh: th,
            view: Rect { x: cb.x, y, w: cb.w, h: th },
            origin: (cb.x - scroll, y),
            nl_w,
        };
        cmds.push(DrawCmd::PushClip(cb));
        let r = draw_rows(cmds, e, &ctx, &look, 0, 1);
        cmds.push(DrawCmd::PopClip);
        r
    } else {
        e.ensure_rows(&ctx);
        let (view, lh) = (e.geo.view, ctx.lh.max(1));
        let (ox, oy) = ((e.scroll.offset[0] * s).round() as i32, (e.scroll.offset[1] * s).round() as i32);
        let rows = e.total_rows();
        let first = (oy.div_euclid(lh).max(0) as usize).min(rows);
        let last = ((oy + view.h + lh - 1).div_euclid(lh).max(0) as usize).min(rows);
        let look =
            Look { color, sel_color, focused, cw, line_w: cw, lh, view, origin: (view.x - ox, view.y - oy), nl_w };
        cmds.push(DrawCmd::PushClip(view));
        let r = draw_rows(cmds, e, &ctx, &look, first, last);
        cmds.push(DrawCmd::PopClip);
        r
    };
    e.caret_rect = caret_rect;
}

#[cfg(test)]
#[path = "text_geo_tests.rs"]
mod tests;

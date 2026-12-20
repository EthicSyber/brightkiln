//! Text inputs and text areas on the text engine (0.35): one [`Layout`] per hard line (an edit reshapes only
//! its own), rows that are the layouts' lines, carets with an affinity, selections, clicks and vertical moves
//! through the layout's hit testing, the IME composition laid out inline, and only the visible lines drawn.
//!
//! Positions are byte offsets (0.36). In a rich text area each line is laid out with its runs (`text_rich.rs`). Every
//! line's row starts are kept (one flat array); full layouts are cached up to [`CACHE_TEXT`] bytes of text, the least
//! recently used dropped first and shaped again when they show.
//!
//! A wrapping text area of more than [`CACHE_TEXT`] characters (4c2b2) rows only the lines near what shows (the
//! view and a margin around it, the caret's line, the lines a vertical move crosses): the others get an estimated
//! number of rows (from the bytes per full row of the lines rowed so far), so a new width costs what the cached
//! layouts and the view need. A line above the view that becomes exact moves the scrolling by the rows it gained or
//! lost, so what shows stays put; the scrollbar is approximate until then.
//!
//! Rows of a plain text area are all the line height (0.36 2b2a2: so a row's top is its number times it). A rich text
//! area's rows take their heights from their layouts: each line's height (all its rows) is kept in a Fenwick tree
//! ([`Heights`]), known once the line is laid out and guessed until then (its rows times the line height), so a
//! row's top, the row at a height and the text's height cost a logarithm of the lines. A line above the view whose
//! height becomes known moves the scrolling by what it gained or lost, as rows do when estimated.

use super::*;
use crate::text::{Affinity, Align, FontSet, Layout, LayoutOptions, RichText};
use std::sync::Arc;

#[path = "text_chunks.rs"]
mod chunks;
pub use chunks::set_text_chunks;
use chunks::{Chunks, Piece};
#[cfg(test)]
pub(super) use chunks::{PARTS_LAID, SHAPED};

/// How many bytes of a text area's text its cached layouts may hold.
pub(super) const CACHE_TEXT: usize = 1 << 20;

/// More lines than this without known rows are rowed in one pass over the whole text, not spliced one by one.
const REBUILD_AT: usize = 64;

/// Rows above and below the view that are rowed exactly when rows are estimated.
const NEAR_ROWS: usize = 16;

#[cfg(test)]
thread_local! {
    /// Tests: estimate rows above this many characters instead of [`CACHE_TEXT`].
    pub(super) static ESTIMATE_ABOVE: std::cell::Cell<usize> = const { std::cell::Cell::new(CACHE_TEXT) };
    /// Tests: how many carets `check` found again through hit testing.
    pub(super) static ROUND_TRIPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Tests: how many lines were rowed exactly (shaped or from a cached layout).
    pub(super) static ROWED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Text areas with more characters than this estimate the rows of lines far from the view (read when a `Lines` is
/// made).
fn estimate_above() -> usize {
    #[cfg(test)]
    return ESTIMATE_ABOVE.with(|c| c.get());
    #[cfg(not(test))]
    CACHE_TEXT
}

/// How a line's rows are known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Rowed {
    /// Not at all: one placeholder row (a new or changed line).
    #[default]
    Fresh,
    /// Estimated (rows far from the view in a big text area); the row starts are placeholders.
    Guess,
    /// From the line's layout.
    Exact,
}

/// What laying an editor's lines out needs.
#[derive(Clone, Copy)]
pub(super) struct Ctx<'a> {
    pub set: &'a FontSet,
    pub font: FontId,
    pub px: f32,
    pub lh: i32,
    /// `Font`'s ascent at `px`, where its baseline sits below a row's top.
    pub ascent: f32,
    /// Physical pixels per logical one (scrolling is in logical pixels).
    pub scale: f32,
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
    /// Wrapping: the first row of each line (one more for the end), each row's first byte in its line, and how a
    /// line's rows are known; how many lines are not `Exact`, and how many are `Fresh`.
    row_starts: Vec<usize>,
    row_offs: Vec<u32>,
    known: Vec<Rowed>,
    unknown: usize,
    fresh: usize,
    /// For estimates: bytes and rows of the full rows (all but each line's last) of lines rowed exactly.
    full: (u64, u64),
    /// Estimate rows past this many characters ([`estimate_above`]).
    est_above: usize,
    /// Whether the row arrays describe the lines (they are built at the first wrapping layout).
    built: bool,
    /// Each line's unwrapped width (physical pixels), once laid out.
    pub widths: Vec<Option<i32>>,
    /// The caret's line laid out with the IME composition in it: (line, caret byte, composition, layout).
    composed: Option<(usize, usize, String, Arc<Layout>)>,
    /// A rich text area's line heights (0.36 2b2a2; `None` until rows are found, and always for plain text).
    hts: Option<Heights>,
    /// Long lines' chunks (0.36 2b3; `text_chunks.rs`), and the composed line's while composing in a long line.
    chunks: Vec<Option<Box<Chunks>>>,
    composed_ch: Option<(usize, usize, String, Box<Chunks>)>,
    /// Lines of more bytes than the first are laid out in chunks of about the second ([`set_text_chunks`]).
    sizes: (usize, usize),
    /// The line whose rows were last found with the IME composition in it (0.36 2b3: found again once the
    /// composition is elsewhere or gone, whatever moved the caret).
    comp_line: Option<usize>,
}

/// Each line's height in physical pixels (all its rows), known from its layout or guessed, with their sums in a
/// Fenwick tree.
#[derive(Clone, Debug, Default)]
pub(super) struct Heights {
    h: Vec<i32>,
    known: Vec<bool>,
    /// The guess for a line not laid out: per row (the line height).
    lh: i32,
    /// 1-based: `tree[i]` sums `h[i - low(i)..i]`, `low(i)` being `i`'s lowest set bit.
    tree: Vec<i64>,
}

impl Heights {
    fn new(h: Vec<i32>, known: Vec<bool>, lh: i32) -> Heights {
        let n = h.len();
        let mut tree = vec![0i64; n + 1];
        for (i, &v) in h.iter().enumerate() {
            tree[i + 1] += i64::from(v);
            let j = (i + 1) + (1 << (i + 1).trailing_zeros()); // the next node covering this one
            if j <= n {
                tree[j] += tree[i + 1];
            }
        }
        Heights { h, known, lh, tree }
    }

    fn set(&mut self, l: usize, v: i32, known: bool) -> i32 {
        let d = v - self.h[l];
        self.h[l] = v;
        self.known[l] = known;
        if d != 0 {
            let mut i = l + 1;
            while i < self.tree.len() {
                self.tree[i] += i64::from(d);
                i += 1 << i.trailing_zeros(); // the next node covering this one
            }
        }
        d
    }

    /// The heights of lines `0..l`.
    fn prefix(&self, l: usize) -> i64 {
        let (mut i, mut sum) = (l.min(self.h.len()), 0i64);
        while i > 0 {
            sum += self.tree[i];
            i &= i - 1;
        }
        sum
    }

    fn total(&self) -> i64 {
        self.prefix(self.h.len())
    }

    /// The line holding height `y` (from the top): the last line starting at or above it (0 above the first).
    fn find(&self, y: i64) -> usize {
        let n = self.h.len();
        let (mut pos, mut rest) = (0usize, y);
        let mut step = n.next_power_of_two();
        while step > 0 {
            let next = pos + step;
            if next <= n && self.tree[next] <= rest {
                pos = next;
                rest -= self.tree[next];
            }
            step >>= 1;
        }
        pos.min(n.saturating_sub(1))
    }

    /// Lines `l0..=l1` became `n` lines, each guessed at one row.
    fn splice(&mut self, l0: usize, l1: usize, n: usize) {
        let mut h = std::mem::take(&mut self.h);
        let mut k = std::mem::take(&mut self.known);
        h.splice(l0..=l1, std::iter::repeat_n(self.lh, n));
        k.splice(l0..=l1, std::iter::repeat_n(false, n));
        *self = Heights::new(h, k, self.lh);
    }
}

impl Lines {
    pub(super) fn new(lines: usize) -> Lines {
        Lines {
            lays: vec![None; lines],
            widths: vec![None; lines],
            chunks: vec![None; lines],
            est_above: estimate_above(),
            sizes: chunks::sizes(),
            ..Lines::default()
        }
    }

    /// Lines `l0..=l1` became `n` lines: their layouts, widths, rows and heights are gone.
    pub(super) fn splice(&mut self, l0: usize, l1: usize, n: usize) {
        if let Some(h) = &mut self.hts {
            h.splice(l0, l1, n);
        }
        for (lay, _) in self.lays[l0..=l1].iter().flatten() {
            self.cached -= lay.text().len();
        }
        self.lays.splice(l0..=l1, std::iter::repeat_n(None, n));
        self.widths.splice(l0..=l1, std::iter::repeat_n(None, n));
        for ch in self.chunks[l0..=l1].iter().flatten() {
            self.cached -= ch.cached();
        }
        self.chunks.splice(l0..=l1, std::iter::repeat_n(None, n));
        self.composed = None;
        self.composed_ch = None;
        self.comp_line = match self.comp_line {
            Some(c) if c < l0 => Some(c),
            Some(c) if c > l1 => Some(c + n - (l1 - l0 + 1)),
            _ => None,
        };
        if self.built {
            let (r0, r1) = (self.row_starts[l0], self.row_starts[l1 + 1]);
            self.row_offs.splice(r0..r1, std::iter::repeat_n(0, n));
            let delta = n as isize - (r1 - r0) as isize;
            self.row_starts.splice(l0..=l1, (0..n).map(|i| r0 + i));
            for s in &mut self.row_starts[l0 + n..] {
                *s = (*s as isize + delta) as usize;
            }
            let was = self.known[l0..=l1].iter().filter(|k| **k != Rowed::Exact).count();
            let was_fresh = self.known[l0..=l1].iter().filter(|k| **k == Rowed::Fresh).count();
            self.known.splice(l0..=l1, std::iter::repeat_n(Rowed::Fresh, n));
            self.unknown = self.unknown + n - was;
            self.fresh = self.fresh + n - was_fresh;
        }
    }

    /// Forget line `l`'s cached layout (its links look different); its rows, width and height stay.
    pub(super) fn drop_layout(&mut self, l: usize) {
        if let Some((lay, _)) = self.lays.get_mut(l).and_then(Option::take) {
            self.cached -= lay.text().len();
        }
        if let Some(ch) = self.chunks.get_mut(l).and_then(|c| c.as_deref_mut()) {
            for p in &mut ch.parts {
                if let Some((lay, _)) = p.lay.take() {
                    self.cached -= lay.text().len();
                }
            }
        }
        self.composed = None;
        self.composed_ch = None;
    }

    /// Forget every layout and width (wrapping was switched).
    pub(super) fn clear_layouts(&mut self) {
        self.clear();
    }

    /// Forget every layout (the font or size changed).
    fn clear(&mut self) {
        let n = self.lays.len();
        *self = Lines { tick: self.tick, est_above: self.est_above, sizes: self.sizes, ..Lines::new(n) };
    }

    /// Every line's rows must be found again (the width changed); cached layouts are laid out again at once.
    pub(super) fn rows_stale(&mut self) {
        self.built = false;
        self.composed = None;
        self.composed_ch = None;
        self.hts = None;
    }

    /// Forget every long line's chunks (the width changed: they are cut where rows start).
    fn drop_chunks(&mut self) {
        for ch in self.chunks.iter_mut().filter_map(Option::take) {
            self.cached -= ch.cached();
        }
        self.composed_ch = None;
    }

    /// Line `l`'s rows must be found again (the composition changed in it).
    pub(super) fn line_stale(&mut self, l: usize) {
        self.composed = None;
        self.composed_ch = None;
        // Its width is measured again (with or without the composition).
        if let Some(w) = self.widths.get_mut(l) {
            *w = None;
        }
        if self.built && self.known.get(l).copied() == Some(Rowed::Exact) {
            self.known[l] = Rowed::Fresh;
            self.unknown += 1;
            self.fresh += 1;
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

    /// The caret's byte in its line, and the composition's length in bytes, while composing.
    fn composing(&self) -> Option<(usize, usize, usize)> {
        let (p, _) = self.preedit.as_ref()?;
        let (l, b) = self.lc(self.caret);
        Some((l, b, p.len()))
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
            let lay = Arc::new(ctx.set.layout(&self.line_rich(ctx, l, &text, Some((cb, n))), &self.options()));
            // The line's width while composing is the composed line's (so the caret can be scrolled to).
            if !self.wrapping() {
                self.rows.widths[l] = Some(lay.size().0.ceil().clamp(0.0, 1e9) as i32);
            }
            self.rows.composed = Some((cl, cb, pre.clone(), lay.clone()));
            return lay;
        }
        self.rows.tick += 1;
        let tick = if used_now { self.rows.tick } else { 0 };
        if let Some((lay, used)) = &mut self.rows.lays[l] {
            *used = (*used).max(tick);
            let lay = lay.clone();
            if !self.wrapping() && self.rows.widths[l].is_none() {
                self.rows.widths[l] = Some(lay.size().0.ceil().clamp(0.0, 1e9) as i32);
            }
            return lay;
        }
        let lay = Arc::new(ctx.set.layout(&self.line_rich(ctx, l, &self.lines[l], None), &self.options()));
        if !self.wrapping() {
            self.rows.widths[l] = Some(lay.size().0.ceil().clamp(0.0, 1e9) as i32);
        }
        if let Some(lh) = self.rows.hts.as_ref().map(|h| h.lh) {
            self.note_height_px(ctx, l, lay_height(&lay, lh));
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
        let old_enough = |u: u64| u < frame || u == 0;
        let mut old: Vec<(u64, usize, usize)> = self
            .rows
            .lays
            .iter()
            .enumerate()
            .filter_map(|(l, e)| {
                e.as_ref().filter(|(_, u)| old_enough(*u) && l != keep).map(|(_, u)| (*u, l, usize::MAX))
            })
            .collect();
        // Long lines' parts too, one by one (their geometry stays).
        for (l, ch) in self.rows.chunks.iter().enumerate().filter(|(l, _)| *l != keep) {
            for (j, p) in ch.iter().flat_map(|c| c.parts.iter()).enumerate() {
                if let Some((_, u)) = p.lay.as_ref().filter(|(_, u)| old_enough(*u)) {
                    old.push((*u, l, j));
                }
            }
        }
        old.sort_unstable();
        for (_, l, j) in old {
            if self.rows.cached <= CACHE_TEXT / 4 * 3 {
                break;
            }
            let taken = match j {
                usize::MAX => self.rows.lays[l].take(),
                _ => self.rows.chunks[l].as_deref_mut().and_then(|c| c.parts[j].lay.take()),
            };
            if let Some((lay, _)) = taken {
                self.rows.cached -= lay.text().len();
            }
        }
    }

    /// Note the font, size, line height, wrap width and alignment layouts are made with: layouts and rows that no
    /// longer match are dropped (cached ones laid out again at a new width without shaping).
    pub(super) fn set_geo(&mut self, ctx: &Ctx, wrap_w: i32) {
        let g = self.geo;
        let mut recut = Vec::new();
        if ctx.font.0 != g.font || ctx.px.to_bits() != g.px.to_bits() || ctx.lh != g.lh {
            self.rows.clear();
        } else if self.wrapping() && (wrap_w != g.wrap_w || self.align != g.align) {
            let opts = LayoutOptions::new().width(wrap_w.max(0) as f32).align(self.align);
            for (lay, _) in self.rows.lays.iter_mut().flatten() {
                Arc::make_mut(lay).relayout(ctx.set, &opts);
            }
            if wrap_w != g.wrap_w {
                self.rows.rows_stale();
                // Long lines with layouts cached are cut again at once (as cached layouts are laid out again), from
                // their shaped text.
                for l in 0..self.lines.len() {
                    let cached = self.rows.chunks[l]
                        .as_ref()
                        .is_some_and(|c| c.chunked() && c.parts.iter().any(|p| p.lay.is_some()));
                    if let Some(ch) = cached.then(|| self.rows.chunks[l].take()).flatten() {
                        self.rows.cached -= ch.cached();
                        recut.push((l, *ch));
                    }
                }
                self.rows.drop_chunks();
            } else {
                // A new alignment moves rows along, not their breaks.
                for ch in self.rows.chunks.iter_mut().flatten() {
                    for (lay, _) in ch.parts.iter_mut().filter_map(|p| p.lay.as_mut()) {
                        Arc::make_mut(lay).relayout(ctx.set, &opts);
                    }
                }
            }
            self.rows.composed = None;
            self.rows.composed_ch = None;
        }
        (self.geo.font, self.geo.px, self.geo.lh, self.geo.wrap_w, self.geo.align) =
            (ctx.font.0, ctx.px, ctx.lh, wrap_w, self.align);
        for (l, old) in recut {
            self.recut(ctx, l, old);
        }
    }

    /// Line `l`'s row starts (bytes of the line) from its layout.
    fn rows_of(&mut self, ctx: &Ctx, l: usize) -> Vec<u32> {
        let mut offs: Vec<u32> = if self.ensure_chunks(ctx, l) {
            let ch = self.line_chunks(l).expect("chunked");
            ch.row_starts().map(|b| self.line_byte(l, b) as u32).collect()
        } else {
            let lay = self.lay_as(ctx, l, false);
            lay.lines().iter().map(|r| self.line_byte(l, r.range.start) as u32).collect()
        };
        if offs.is_empty() {
            offs.push(0);
        }
        if self.composing().is_some_and(|c| c.0 == l) {
            self.rows.comp_line = Some(l);
        }
        if offs.len() > 1 {
            self.rows.full.0 += offs[offs.len() - 1] as u64;
            self.rows.full.1 += offs.len() as u64 - 1;
        }
        #[cfg(test)]
        ROWED.with(|c| c.set(c.get() + 1));
        offs
    }

    /// Whether rows of lines far from the view are estimated.
    pub(super) fn estimating(&self) -> bool {
        self.wrapping() && self.total > self.rows.est_above
    }

    /// Line `l`'s estimated number of rows: its bytes over the bytes per full row seen so far (at first, half an
    /// em per byte).
    fn guess_rows(&self, ctx: &Ctx, l: usize) -> usize {
        let (fb, fr) = self.rows.full;
        let per_row =
            if fr > 0 { fb as f64 / fr as f64 } else { self.geo.wrap_w.max(1) as f64 / (ctx.px as f64 * 0.5).max(1.0) };
        let bytes = self.lines[l].len();
        ((bytes as f64 / per_row.max(1.0)).ceil() as usize).clamp(1, bytes.max(1))
    }

    /// Rows for line `l` without shaping it: exact from its cached layout, else estimated.
    fn cheap_rows(&mut self, ctx: &Ctx, l: usize) -> (Vec<u32>, Rowed) {
        if self.rows.lays[l].is_some() || self.rows.chunks[l].as_ref().is_some_and(|c| c.chunked()) {
            (self.rows_of(ctx, l), Rowed::Exact)
        } else {
            (vec![0; self.guess_rows(ctx, l)], Rowed::Guess)
        }
    }

    /// Give line `l` new rows in the row arrays.
    fn put_rows(&mut self, l: usize, new: Vec<u32>, how: Rowed) {
        let (r0, r1) = (self.rows.row_starts[l], self.rows.row_starts[l + 1]);
        let delta = new.len() as isize - (r1 - r0) as isize;
        self.rows.row_offs.splice(r0..r1, new);
        if delta != 0 {
            for s in &mut self.rows.row_starts[l + 1..] {
                *s = (*s as isize + delta) as usize;
            }
        }
        if let Some(h) = &mut self.rows.hts {
            if !h.known[l] {
                let rows = (self.rows.row_starts[l + 1] - self.rows.row_starts[l]) as i32;
                h.set(l, rows.saturating_mul(h.lh).max(1), false);
            }
        }
        let old = std::mem::replace(&mut self.rows.known[l], how);
        self.rows.unknown = self.rows.unknown + (how != Rowed::Exact) as usize - (old != Rowed::Exact) as usize;
        self.rows.fresh = self.rows.fresh + (how == Rowed::Fresh) as usize - (old == Rowed::Fresh) as usize;
    }

    /// The view's first row (the row at the scrolling's height).
    fn top_row(&mut self, ctx: &Ctx) -> usize {
        let y = (self.scroll.offset[1] * ctx.scale).round() as i64;
        self.row_at(ctx, y)
    }

    /// Row line `l` exactly (estimating): a line wholly above the view's first row moves the scrolling by the rows
    /// it gained or lost. Whether it was not exact.
    pub(super) fn exact_line(&mut self, ctx: &Ctx, l: usize) -> bool {
        if !self.rows_ready() || self.rows.known[l] == Rowed::Exact {
            return false;
        }
        let top = self.top_row(ctx);
        let top_line = self.line_of_row(top).0;
        let before = self.line_rows(l).len();
        let new = self.rows_of(ctx, l);
        let delta = new.len() as f32 - before as f32;
        self.put_rows(l, new, Rowed::Exact);
        // A rich area's scrolling followed the line's height when it was laid out (`note_height`).
        if l < top_line && delta != 0.0 && self.rows.hts.is_none() {
            let o = &mut self.scroll.offset[1];
            *o = (*o + delta * ctx.lh as f32 / ctx.scale).max(0.0);
        }
        true
    }

    /// Row exactly every line holding rows `a..=b` (estimating), as they come out once those before are exact.
    pub(super) fn exact_rows(&mut self, ctx: &Ctx, a: usize, b: usize) {
        if !self.estimating() || !self.rows_ready() {
            return;
        }
        loop {
            let total = self.total_rows();
            let (la, lb) = (self.line_of_row(a.min(total - 1)).0, self.line_of_row(b.min(total - 1)).0);
            let mut changed = false;
            for l in la..=lb {
                changed |= self.exact_line(ctx, l);
            }
            if !changed {
                break;
            }
        }
    }

    /// Estimating: rows for every line (exact from cached layouts, estimated otherwise), then exact rows for the
    /// caret's line and the lines near the view.
    fn ensure_estimated(&mut self, ctx: &Ctx) {
        let n = self.lines.len();
        if !self.rows.built || self.rows.fresh > REBUILD_AT {
            let (mut starts, mut offs, mut known) = (Vec::with_capacity(n + 1), Vec::new(), Vec::with_capacity(n));
            for l in 0..n {
                starts.push(offs.len());
                if self.rows.built && self.rows.known[l] != Rowed::Fresh {
                    let (a, b) = (self.rows.row_starts[l], self.rows.row_starts[l + 1]);
                    offs.extend_from_slice(&self.rows.row_offs[a..b]);
                    known.push(self.rows.known[l]);
                } else {
                    let (r, how) = self.cheap_rows(ctx, l);
                    offs.extend(r);
                    known.push(how);
                }
            }
            starts.push(offs.len());
            let unknown = known.iter().filter(|k| **k != Rowed::Exact).count();
            (self.rows.row_starts, self.rows.row_offs, self.rows.known) = (starts, offs, known);
            (self.rows.unknown, self.rows.fresh, self.rows.built) = (unknown, 0, true);
        } else if self.rows.fresh > 0 {
            for l in 0..n {
                if self.rows.fresh == 0 {
                    break;
                }
                if self.rows.known[l] == Rowed::Fresh {
                    let (r, how) = self.cheap_rows(ctx, l);
                    self.put_rows(l, r, how);
                }
            }
        }
        self.exact_line(ctx, self.lc(self.caret).0);
        let view_rows = (self.geo.view.h.max(0) / ctx.lh.max(1)) as usize + 1;
        loop {
            let top = self.top_row(ctx);
            let (a, b) = (top.saturating_sub(NEAR_ROWS), top + view_rows + NEAR_ROWS);
            let before = self.rows.unknown;
            self.exact_rows(ctx, a, b);
            if self.rows.unknown == before {
                break;
            }
        }
    }

    /// With wrapping: find the rows of the lines not rowed yet. A rich area's line heights too.
    pub(super) fn ensure_rows(&mut self, ctx: &Ctx) {
        // Rows found with the composition in a line it has left (an edit or undo moved the caret) are found again.
        if let Some(cl) = self.rows.comp_line.filter(|&cl| self.composing().map(|c| c.0) != Some(cl)) {
            self.rows.comp_line = None;
            if cl < self.lines.len() {
                self.rows.line_stale(cl);
            }
        }
        self.ensure_heights(ctx);
        if !self.wrapping() {
            return;
        }
        if self.estimating() {
            self.ensure_estimated(ctx);
            return self.sync_guesses();
        }
        let n = self.lines.len();
        if !self.rows.built || self.rows.unknown > REBUILD_AT {
            let (mut starts, mut offs) = (Vec::with_capacity(n + 1), Vec::with_capacity(n));
            for l in 0..n {
                starts.push(offs.len());
                if self.rows.built && self.rows.known[l] == Rowed::Exact {
                    let (a, b) = (self.rows.row_starts[l], self.rows.row_starts[l + 1]);
                    offs.extend_from_slice(&self.rows.row_offs[a..b]);
                } else {
                    let r = self.rows_of(ctx, l);
                    offs.extend(r);
                }
            }
            starts.push(offs.len());
            (self.rows.row_starts, self.rows.row_offs) = (starts, offs);
            self.rows.known = vec![Rowed::Exact; n];
            (self.rows.unknown, self.rows.fresh, self.rows.built) = (0, 0, true);
            return self.sync_guesses();
        }
        if self.rows.unknown == 0 {
            return;
        }
        for l in 0..n {
            if self.rows.unknown == 0 {
                break;
            }
            if self.rows.known[l] == Rowed::Exact {
                continue;
            }
            let new = self.rows_of(ctx, l);
            self.put_rows(l, new, Rowed::Exact);
        }
    }

    /// A rich text area's line heights, made if missing (guesses from the rows, known from cached layouts); none for
    /// plain text.
    fn ensure_heights(&mut self, ctx: &Ctx) {
        if !self.multi || !self.is_rich() {
            self.rows.hts = None;
            return;
        }
        let n = self.lines.len();
        if self.rows.hts.as_ref().is_some_and(|h| h.h.len() == n && h.lh == ctx.lh) {
            return;
        }
        let lh = ctx.lh.max(1);
        let (mut h, mut k) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let wrap = self.wrapping();
        for l in 0..n {
            let ch = self.rows.chunks[l].as_deref().filter(|c| c.chunked());
            match (&self.rows.lays[l], ch) {
                (Some((lay, _)), _) => {
                    h.push(lay_height(lay, lh));
                    k.push(true);
                }
                (None, Some(ch)) => {
                    h.push(ch.height(wrap).round().clamp(1.0, 1e9) as i32);
                    k.push(true);
                }
                (None, None) => {
                    h.push((self.line_rows(l).len() as i32).saturating_mul(lh).max(1));
                    k.push(false);
                }
            }
        }
        self.rows.hts = Some(Heights::new(h, k, lh));
    }

    /// After the rows were found again in one pass: the guessed heights follow the rows.
    fn sync_guesses(&mut self) {
        let Some(mut hts) = self.rows.hts.take() else { return };
        if hts.h.len() == self.lines.len() {
            for l in 0..self.lines.len() {
                if !hts.known[l] {
                    hts.h[l] = (self.line_rows(l).len() as i32).saturating_mul(hts.lh).max(1);
                }
            }
            hts = Heights::new(hts.h, hts.known, hts.lh);
        }
        self.rows.hts = Some(hts);
    }

    /// Line `l` was laid out, `v` high: a rich area keeps its height, and a line above the view's first moves the scrolling by
    /// what it gained or lost (so what shows stays put).
    fn note_height_px(&mut self, ctx: &Ctx, l: usize, v: i32) {
        let Some(hts) = &mut self.rows.hts else { return };
        if l >= hts.h.len() {
            return;
        }
        if hts.known[l] && hts.h[l] == v {
            return;
        }
        let top = hts.find((self.scroll.offset[1] * ctx.scale).round() as i64);
        let d = hts.set(l, v, true);
        if d != 0 && l < top {
            let o = &mut self.scroll.offset[1];
            *o = (*o + d as f32 / ctx.scale).max(0.0);
        }
    }

    /// Whether rows have heights of their own (a rich text area).
    pub(super) fn uneven(&self) -> bool {
        self.rows.hts.is_some()
    }

    /// Row `k` of line `l`: its top below the line's top, and its height (physical pixels).
    fn row_in_line(&mut self, ctx: &Ctx, l: usize, k: usize) -> (i64, i32) {
        let lh = ctx.lh.max(1);
        let guess = (k as i64 * i64::from(lh), lh);
        let Some(hts) = &self.rows.hts else { return guess };
        if !hts.known.get(l).copied().unwrap_or(false) {
            return guess;
        }
        let total = hts.h[l];
        if self.long(l) && self.ensure_chunks(ctx, l) {
            let wrap = self.wrapping();
            let ch = self.line_chunks(l).expect("chunked");
            let n = ch.row_count(wrap);
            if k >= n {
                return guess;
            }
            let top = ch.row_top(k, wrap).round() as i64;
            let bottom = if k + 1 < n { ch.row_top(k + 1, wrap).round() as i64 } else { i64::from(total) };
            return (top, (bottom - top).clamp(1, i64::from(i32::MAX)) as i32);
        }
        let lay = self.lay_as(ctx, l, false);
        let lines = lay.lines();
        match lines.get(k) {
            Some(ln) => {
                let top = ln.top.round() as i64;
                let bottom = lines.get(k + 1).map_or(i64::from(total), |n| n.top.round() as i64);
                (top, (bottom - top).clamp(1, i64::from(i32::MAX)) as i32)
            }
            None => guess,
        }
    }

    /// Row `row`'s top below the text's top, and its height (physical pixels).
    pub(super) fn row_geo(&mut self, ctx: &Ctx, row: usize) -> (i64, i32) {
        let lh = ctx.lh.max(1);
        if self.rows.hts.is_none() {
            return (row as i64 * i64::from(lh), lh);
        }
        let (l, k) = self.line_of_row(row);
        let base = self.rows.hts.as_ref().map_or(0, |h| h.prefix(l));
        let (t, h) = self.row_in_line(ctx, l, k);
        (base + t, h)
    }

    /// The row at height `y` below the text's top (the first above it, the last below it).
    pub(super) fn row_at(&mut self, ctx: &Ctx, y: i64) -> usize {
        let last = self.total_rows().saturating_sub(1);
        let Some(hts) = &self.rows.hts else {
            return (y.div_euclid(i64::from(ctx.lh.max(1))).max(0) as usize).min(last);
        };
        if y <= 0 {
            return 0;
        }
        let l = hts.find(y);
        let within = y - hts.prefix(l);
        let n = self.line_rows(l).len();
        let mut k = 0;
        if self.long(l) && n > 8 {
            // A long line's rows: the last whose top is at or above `within`.
            let (mut lo, mut hi) = (0, n - 1);
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                if self.row_in_line(ctx, l, mid).0 <= within {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            k = lo;
        }
        while k + 1 < n && self.row_in_line(ctx, l, k + 1).0 <= within {
            k += 1;
        }
        (self.first_row(l) + k).min(last)
    }

    /// The link (its tag) at (x, y) of the text (physical pixels from its top-left corner, scrolling included), in a
    /// line whose layout is cached (none in the IME composition's line).
    pub(super) fn link_at(&self, y: i64, x: i32) -> Option<u64> {
        let lh = i64::from(self.geo.lh.max(1));
        let (l, top) = match &self.rows.hts {
            Some(h) => {
                if y < 0 || y >= h.total() {
                    return None;
                }
                let l = h.find(y);
                (l, h.prefix(l))
            }
            None => {
                let row = usize::try_from(y / lh).ok().filter(|_| y >= 0)?;
                if row >= self.total_rows() {
                    return None;
                }
                let (l, k) = self.line_of_row(row);
                (l, (row - k) as i64 * lh)
            }
        };
        if self.composing().is_some_and(|c| c.0 == l) {
            return None;
        }
        if let Some(ch) = self.rows.chunks.get(l).and_then(|c| c.as_deref()).filter(|c| c.chunked()) {
            return self.chunk_link_at(ch, (y - top) as f64 + 0.5, f64::from(x - self.shift(l)) + 0.5);
        }
        let (lay, _) = self.rows.lays.get(l)?.as_ref()?;
        let ly = (y - top) as f32 + 0.5;
        let last = lay.lines().last()?;
        if ly >= last.top + last.height {
            return None;
        }
        lay.span_at((x - self.shift(l)) as f32 + 0.5, ly).map(|t| t.tag)
    }

    /// The text's height (physical pixels).
    pub(super) fn text_height(&self, ctx: &Ctx) -> i64 {
        match &self.rows.hts {
            Some(h) => h.total(),
            None => self.total_rows() as i64 * i64::from(ctx.lh.max(1)),
        }
    }

    fn rows_ready(&self) -> bool {
        self.wrapping() && self.rows.built && self.rows.row_starts.len() == self.lines.len() + 1
    }

    /// Line `l`'s row starts if they are exact.
    #[cfg(test)]
    pub(super) fn known_rows(&self, l: usize) -> Option<Vec<u32>> {
        (self.rows_ready() && self.rows.known[l] == Rowed::Exact).then(|| self.line_rows(l).to_vec())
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
        let (l, b) = self.lc(pos.min(self.total));
        let rows = self.line_rows(l);
        if rows.len() == 1 {
            return (self.first_row(l), l, 0);
        }
        let b = b as u32;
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
        let mut b = self.lay_byte(l, self.caret - self.starts[l]);
        let mut aff = self.affinity;
        if let Some((p, cursor)) = &self.preedit {
            b += cursor.map_or(p.len(), |c| c.1);
            aff = Affinity::Downstream;
        }
        let pc = self.piece_at(ctx, l, b, aff, true);
        let r = pc.lay.caret(b - pc.base, aff);
        // The composition may move the caret to another row of its line.
        let k2 = pc.line_at_y(r.y).and_then(|i| pc.row_of(i)).unwrap_or(k);
        (r.x + pc.dx + self.shift(l) as f32, row - k + k2)
    }

    /// The x a click or a vertical move aims at on row `k` of line `l` (physical pixels from the line's left
    /// edge): the position there and its affinity.
    pub(super) fn pos_at(&mut self, ctx: &Ctx, l: usize, k: usize, x: f32) -> (usize, Affinity) {
        let xl = x - self.shift(l) as f32;
        let pc = self.piece_on_row(ctx, l, k, xl, true);
        let lines = pc.lay.lines();
        let i = k.saturating_sub(pc.row0).min(pc.rows.saturating_sub(1)).min(lines.len().saturating_sub(1));
        let Some(line) = lines.get(i) else {
            return (self.starts[l], Affinity::Downstream);
        };
        let (b, aff) = pc.lay.offset_at(xl - pc.dx, line.top + line.height * 0.5);
        (self.starts[l] + self.line_byte(l, b + pc.base), aff)
    }

    /// Move the caret `delta` rows (keeping the x it aims at); past the first or last row, to the very start or
    /// end.
    pub(super) fn vertical(&mut self, ctx: &Ctx, delta: isize, extend: bool) {
        self.ensure_rows(ctx);
        // Estimating: the rows crossed become exact first (those above move the caret's row).
        loop {
            let unknown = self.rows.unknown;
            let row = self.pos_row(self.caret, self.affinity).0 as isize;
            let t = (row + delta).clamp(0, self.total_rows() as isize - 1);
            self.exact_rows(ctx, row.min(t) as usize, row.max(t) as usize);
            if self.rows.unknown == unknown {
                break;
            }
        }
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
        (self.starts[l] + b, aff)
    }

    /// The widest line laid out so far, after laying out the lines `first..last` and the caret's line (lines that
    /// do not wrap).
    pub(super) fn measured_width(&mut self, ctx: &Ctx, first: usize, last: usize) -> i32 {
        let caret_line = self.lc(self.caret).0;
        for l in (first..last.min(self.lines.len())).chain([caret_line]) {
            if self.rows.widths[l].is_none() && !self.ensure_chunks(ctx, l) {
                self.lay(ctx, l);
            }
        }
        self.rows.widths.iter().flatten().copied().max().unwrap_or(0)
    }
}

impl TextEditor {
    /// Check the editor's own consistency (fuzzing; see [`Ui::check_text_field`]).
    pub(super) fn check(&mut self, ctx: &Ctx) -> Result<(), String> {
        self.check_find()?;
        let n = self.lines.len();
        if n == 0 || self.starts.len() != n || self.rows.lays.len() != n || self.rows.widths.len() != n {
            return Err(format!("{n} lines, {} starts", self.starts.len()));
        }
        let mut at = 0;
        for l in 0..n {
            if self.starts[l] != at {
                return Err(format!("line {l} starts at {} not {at}", self.starts[l]));
            }
            at += self.line_len(l) + 1;
        }
        if at - 1 != self.total || self.caret > self.total || self.anchor > self.total {
            return Err(format!(
                "total {} (counted {}), caret {}, anchor {}",
                self.total,
                at - 1,
                self.caret,
                self.anchor
            ));
        }
        // Positions on character boundaries, and the character counts as counted.
        for pos in [self.caret, self.anchor] {
            let (l, b) = self.lc(pos);
            if !self.lines[l].is_char_boundary(b) {
                return Err(format!("position {pos}: byte {b} of line {l} inside a character"));
            }
        }
        if self.cstarts.len() != n {
            return Err(format!("{} character starts for {n} lines", self.cstarts.len()));
        }
        if self.total <= 1 << 16 {
            let mut cs = 0;
            for (l, line) in self.lines.iter().enumerate() {
                if self.cstarts[l] != cs {
                    return Err(format!("line {l} starts at character {} not {cs}", self.cstarts[l]));
                }
                cs += line.chars().count() + 1;
            }
            if cs - 1 != self.chars {
                return Err(format!("{} characters, counted {}", self.chars, cs - 1));
            }
        }
        let (a, b) = self.sel();
        if a > b || self.slice(a, b).len() != b - a {
            return Err(format!("selection {a}..{b}"));
        }
        self.check_runs()?;
        if self.geo.lh != ctx.lh || self.geo.font != ctx.font.0 || self.geo.px.to_bits() != ctx.px.to_bits() {
            return Ok(()); // not laid out with this font yet
        }
        self.ensure_rows(ctx);
        if self.rows_ready() {
            let (st, offs) = (&self.rows.row_starts, &self.rows.row_offs);
            if st.windows(2).any(|w| w[1] <= w[0]) || st[n] != offs.len() || st[0] != 0 {
                return Err("row starts out of order".into());
            }
        }
        // A rich area's heights: one per line, the known ones its cached layouts', the sums theirs.
        if let Some(h) = &self.rows.hts {
            if h.h.len() != n || h.known.len() != n {
                return Err(format!("{} heights for {n} lines", h.h.len()));
            }
            for l in 0..n {
                if let (true, Some((lay, _))) = (h.known[l], &self.rows.lays[l]) {
                    if lay_height(lay, h.lh) != h.h[l] {
                        return Err(format!("line {l}: height {} known, laid out {}", h.h[l], lay_height(lay, h.lh)));
                    }
                }
                let ch = self.rows.chunks[l].as_deref().filter(|c| c.chunked());
                if let (true, Some(ch)) = (h.known[l], ch) {
                    let v = ch.height(self.wrapping()).round().clamp(1.0, 1e9) as i32;
                    if v != h.h[l] {
                        return Err(format!("line {l}: height {} known, {v} in chunks", h.h[l]));
                    }
                }
                if h.h[l] < 1 {
                    return Err(format!("line {l}: height {}", h.h[l]));
                }
            }
            if n <= 1 << 16 {
                let sum: i64 = h.h.iter().map(|&v| i64::from(v)).sum();
                if sum != h.total() || (0..n).any(|l| h.find(h.prefix(l)) != l && h.h[l] > 0) {
                    return Err(format!("height sums {} vs {sum}", h.total()));
                }
            }
        }
        // Every exact line whose layout is cached has its layout's rows (texts up to 64 KiB, not while composing).
        if self.wrapping() && self.preedit.is_none() && self.total <= 1 << 16 {
            for ll in 0..n {
                let cached = self.rows.lays[ll].is_some() || self.rows.chunks[ll].as_ref().is_some_and(|c| c.chunked());
                if cached && self.rows.known[ll] == Rowed::Exact {
                    let fresh = self.rows_of_unrecorded(ctx, ll);
                    if fresh != self.line_rows(ll) {
                        return Err(format!("line {ll}'s rows {:?}, laid out {fresh:?}", self.line_rows(ll)));
                    }
                }
            }
        }
        // The caret's row is its layout's line, and `offset_at` at the caret finds it again.
        if self.preedit.is_some() {
            return Ok(());
        }
        let (row, l, k) = self.pos_row(self.caret, self.affinity);
        if self.first_row(l) + k != row || k >= self.line_rows(l).len() {
            return Err(format!("row {row} of line {l} ({k})"));
        }
        let exact = !self.wrapping() || self.rows.known[l] == Rowed::Exact;
        let fresh = self.rows_of_unrecorded(ctx, l);
        if self.wrapping() && exact && fresh != self.line_rows(l) {
            return Err(format!("line {l}'s rows {:?}, laid out {:?}", self.line_rows(l), fresh));
        }
        // Long lines laid out in chunks: against the lines laid out whole.
        for cl in 0..n {
            if self.long(cl) {
                self.check_chunks(ctx, cl)?;
            }
        }
        let bt = self.caret - self.starts[l];
        if !crate::unicode::is_grapheme_boundary(&self.lines[l], bt) {
            return Ok(());
        }
        let pc = self.piece_at(ctx, l, bt, self.affinity, true);
        let lay = &pc.lay;
        let c = lay.caret(bt - pc.base, self.affinity);
        let kl = pc.line_at_y(c.y).map(|i| pc.row0 + i);
        if exact && kl.is_some_and(|kl| kl != k) {
            return Err(format!("caret {} on row {k}, laid out on {kl:?}", self.caret));
        }
        let mid = c.y + c.h * 0.5;
        if c.y < mid && mid < c.y + c.h {
            let (o2, a2) = lay.offset_at(c.x, mid);
            if lay.caret(o2, a2) != c {
                return Err(format!("caret byte {bt} ({:?}) found as {} ({a2:?})", self.affinity, o2 + pc.base));
            }
            #[cfg(test)]
            ROUND_TRIPS.with(|c| c.set(c.get() + 1));
        }
        Ok(())
    }

    /// Line `l`'s row starts from its layout, without counting them for estimates.
    fn rows_of_unrecorded(&mut self, ctx: &Ctx, l: usize) -> Vec<u32> {
        let full = self.rows.full;
        #[cfg(test)]
        let rowed = ROWED.with(|c| c.get());
        let r = self.rows_of(ctx, l);
        self.rows.full = full;
        #[cfg(test)]
        ROWED.with(|c| c.set(rowed));
        r
    }
}

/// A line's height from its layout (physical pixels; its rows' sum, at least 1).
fn lay_height(lay: &Layout, lh: i32) -> i32 {
    lay.lines().last().map_or(lh, |ln| (ln.top + ln.height).round().clamp(1.0, 1e9) as i32)
}

/// How the editor's rows are drawn.
struct Look {
    color: Color,
    sel_color: Color,
    /// What a search's matches, and the one selected, are underlaid with.
    find: [Color; 2],
    focused: bool,
    /// Whether the caret shows (it blinks, and hides in an unfocused window); its rectangle is kept either way.
    caret: bool,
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
    let (ox, oy) = look.origin;
    // Each row's top and height (rows of their own heights in a rich area).
    let geo: Vec<(i32, i32)> = (first..last)
        .map(|r| {
            let (t, h) = e.row_geo(ctx, r);
            (oy.saturating_add(t.clamp(-(1 << 30), 1 << 30) as i32), h)
        })
        .collect();
    let row_y = |r: usize| geo.get(r.wrapping_sub(first)).map_or(oy, |g| g.0);
    let row_h = |r: usize| geo.get(r.wrapping_sub(first)).map_or(look.lh, |g| g.1);
    let (a, b) = e.sel();
    let selecting = look.focused && e.preedit.is_none() && a < b;
    let mut r = first;
    while r < last {
        let (l, k0) = e.line_of_row(r);
        let rows_here = e.line_rows(l).len();
        let k1 = (k0 + (last - r)).min(rows_here);
        let x0 = ox + e.shift(l);
        // The pieces showing (a long line's parts in the rows drawn, or across the view; else the line's layout).
        // (A glyph starting a little left of the view may still reach into it.)
        let xs = ((look.view.x - x0) as f32 - 2.0 * ctx.px, (look.view.x + look.view.w - x0) as f32);
        let pieces = e.pieces(ctx, l, k0..k1, xs, true);
        let many = pieces.len() > 1;
        // A piece's part of a range of the line's layout (with the composition), relative to the piece's text.
        let part_of = |pc: &Piece, a: usize, b: usize| {
            let (pa, pb) = (a.max(pc.base), b.min(pc.base + pc.lay.text().len()));
            (pa < pb || (pa == pb && !many)).then(|| pa - pc.base..pb - pc.base)
        };
        let line_row = r - k0;
        // The rows' rectangles of bytes `a..b` of the text (those in this line).
        let rects_of = |e: &TextEditor, a: usize, b: usize| {
            let (ls, le) = (e.starts[l], e.line_end(l));
            let mut rects: Vec<(usize, Rect)> = Vec::new();
            if a > le || b < ls {
                return rects;
            }
            let ba = e.lay_byte(l, a.max(ls) - ls);
            let bb = e.lay_byte(l, b.min(le) - ls);
            for pc in &pieces {
                let Some(range) = part_of(pc, ba, bb) else { continue };
                for rect in pc.lay.selection_rects(range) {
                    let Some(k) = pc.line_at_y(rect.y).and_then(|i| pc.row_of(i)) else { continue };
                    if k < k0 || k >= k1 {
                        continue;
                    }
                    let xa = (x0 as f32 + pc.dx + rect.x).round() as i32;
                    let xb = (x0 as f32 + pc.dx + rect.x + rect.w).round() as i32;
                    let r = line_row + k;
                    rects.push((k, Rect { x: xa, y: row_y(r), w: xb - xa, h: row_h(r) }));
                }
            }
            // The line break, selected: a little more after the line's last row (a mark of its own on an empty
            // or unselected row).
            let laid = e.lines[l].len() + e.composing().map_or(0, |c| if c.0 == l { c.2 } else { 0 });
            let end_piece = pieces.iter().find(|pc| pc.base + pc.lay.text().len() == laid);
            if let (true, Some(pc)) = (b > le && l + 1 < e.lines.len(), end_piece) {
                let kl = pc.row0 + pc.lay.lines().len().saturating_sub(1);
                if (k0..k1).contains(&kl) {
                    let end = pc.lay.caret(pc.lay.text().len(), Affinity::Downstream);
                    let x = (x0 as f32 + pc.dx + end.x).round() as i32;
                    match rects.iter_mut().find(|(k, r)| *k == kl && r.x + r.w == x) {
                        Some((_, r)) => r.w += look.nl_w,
                        None => {
                            let r = line_row + kl;
                            rects.push((kl, Rect { x, y: row_y(r), w: look.nl_w, h: row_h(r) }))
                        }
                    }
                }
            }
            rects
        };
        let mut paint = |e: &TextEditor, a: usize, b: usize, color: Color| {
            for (_, rr) in rects_of(e, a, b) {
                if rr.w > 0 && color.a > 0 {
                    cmds.push(DrawCmd::Rect { rect: rr, color });
                }
            }
        };
        // The matches of a search in what shows of the line, then the selection (unless it is one of them).
        let mut on_match = false;
        if let (true, Some(p), Some(q)) = (e.find.is_some(), pieces.first(), pieces.last()) {
            let mut shown = (e.line_byte(l, p.base), e.line_byte(l, q.base + q.lay.text().len()));
            if e.composing().is_none_or(|c| c.0 != l) && rows_here > 1 {
                let offs = e.line_rows(l);
                shown.0 = shown.0.max(offs[k0] as usize);
                shown.1 = offs.get(k1).map_or(shown.1, |&o| shown.1.min(o as usize));
            }
            for (x, y, current) in e.hits_in(l, shown.0, shown.1) {
                paint(e, x, y, look.find[usize::from(current)]);
                on_match |= current;
            }
        }
        if selecting && !on_match {
            paint(e, a, b, look.sel_color);
        }
        // Text: one command while rows sit at the line height, else one per row.
        for pc in pieces.iter().filter(|pc| look.color.a > 0 && !pc.lay.text().is_empty()) {
            let lines = pc.lay.lines();
            // Baselines on the pixel rows `Font` would draw them on (see `label::baseline_fix`), for rows of the
            // line height.
            let (fh, fa) = pc.first;
            let fix = if fh.round() as i32 == look.lh { ctx.ascent.round() as i32 - fa.round() as i32 } else { 0 };
            let dy = pc.dy.round() as i32;
            let hi = k1.min(pc.row0 + pc.rows).saturating_sub(pc.row0).min(lines.len());
            let mut k = k0.saturating_sub(pc.row0);
            while k < hi {
                // Where the line laid out whole would put it (a part's own tops differ by its top's fraction).
                let top = |k: usize| {
                    let t = (pc.top + f64::from(lines[k].top)).round() as i32 - pc.top.round() as i32;
                    row_y(line_row + pc.row0 + k) - t + fix + dy
                };
                let mut end = k + 1;
                while end < hi && top(end) == top(k) {
                    end += 1;
                }
                let layout = pc.lay.clone();
                let x = x0 + pc.dx as i32;
                cmds.push(DrawCmd::Layout { x, y: top(k), layout, lines: k..end, color: look.color });
                k = end;
            }
        }
        // The composition, underlined (its cursor part more heavily).
        if let (Some((p, cursor)), Some((cl, cb, n))) = (e.preedit.clone(), e.composing()) {
            if cl == l && look.focused && look.color.a > 0 {
                let underline = |range: std::ops::Range<usize>, h: i32, cmds: &mut Vec<DrawCmd>| {
                    for pc in &pieces {
                        let Some(part) = part_of(pc, range.start, range.end) else { continue };
                        for rect in pc.lay.selection_rects(part) {
                            let Some(k) = pc.line_at_y(rect.y).and_then(|i| pc.row_of(i)) else { continue };
                            if k < k0 || k >= k1 {
                                continue;
                            }
                            let xa = (x0 as f32 + pc.dx + rect.x).round() as i32;
                            let xb = (x0 as f32 + pc.dx + rect.x + rect.w).round() as i32;
                            let y = row_y(line_row + k) + row_h(line_row + k) - h;
                            cmds.push(DrawCmd::Rect { rect: Rect { x: xa, y, w: xb - xa, h }, color: look.color });
                        }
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
    let rect = Rect { x: cx, y: row_y(row), w: look.cw, h: row_h(row) };
    if look.caret && look.color.a > 0 {
        cmds.push(DrawCmd::Rect { rect, color: look.color });
    }
    Some(rect)
}

/// Draw an empty editor's placeholder (when it has one and nothing is being composed) in `color`.
fn draw_placeholder(cmds: &mut Vec<DrawCmd>, e: &mut TextEditor, ctx: &Ctx, look: &Look, color: Color) {
    if e.total > 0 || e.preedit.is_some() || e.placeholder.is_empty() || color.a == 0 {
        return;
    }
    let wrap = e.wrapping().then_some(e.geo.wrap_w);
    let key = (ctx.font.0, ctx.px.to_bits(), ctx.lh, wrap, e.align);
    let lay = match &e.ph_lay {
        Some((k, lay)) if *k == key => lay.clone(),
        _ => {
            let opts = match wrap {
                Some(w) => LayoutOptions::new().width(w.max(0) as f32).align(e.align),
                None => LayoutOptions::new(),
            };
            let lay = Arc::new(ctx.set.layout(&TextEditor::rich(ctx, &e.placeholder), &opts));
            e.ph_lay = Some((key, lay.clone()));
            lay
        }
    };
    let lines = lay.lines();
    let Some(first) = lines.first() else { return };
    // Lines that do not wrap sit as an empty line's caret does (see `TextEditor::shift`).
    let mut x = look.origin.0;
    if wrap.is_none() && matches!(e.align, Align::End | Align::Center) {
        let room = look.view.w - look.cw - lay.size().0.ceil().clamp(0.0, 1e9) as i32;
        x += match (room > 0, e.align) {
            (false, _) => 0,
            (true, Align::End) => room,
            (true, _) => room / 2,
        };
    }
    let fix = ctx.ascent.round() as i32 - (first.baseline - first.top).round() as i32;
    let y = look.origin.1 - first.top.round() as i32 + fix;
    let n = lines.len();
    cmds.push(DrawCmd::Layout { x, y, layout: lay, lines: 0..n, color });
}

/// The colours an editor is drawn in.
pub(in crate::ui) struct Paint {
    pub text: Color,
    pub selection: Color,
    /// A search's matches' and the selected one's.
    pub find: [Color; 2],
    /// The placeholder's.
    pub hint: Color,
}

/// Draw a text input or text area: placeholder, selection, text, IME composition and caret (the selection, the
/// composition and the caret only while it has focus), clipped to its text box.
pub(in crate::ui) fn draw(ui: &mut Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId, paint: Paint) {
    let Paint { text: color, selection: sel_color, find, hint } = paint;
    let cb = crate::ui::draw::content_box(ui, id);
    let focused = ui.focus == Some(id);
    let caret = focused && ui.caret_shown();
    let s = ui.scale;
    let cw = super::caret_width(&ui.theme, s);
    // A rich area's links: the theme's colours, the hover colour under the pointer while Ctrl (Command) is held.
    let hot = ui.hot_link.filter(|h| h.0 == id && ui.link_mod()).map_or(0, |h| h.1);
    let links = (ui.theme.link, ui.theme.link_hover, hot);
    let Some((e, ctx)) = ui.editor_ctx(id) else { return };
    e.caret_w = cw;
    e.relink(links);
    e.rows.begin_frame();
    let nl_w = ((ctx.px * 0.3).round() as i32).max(1);
    let mut moved = false;
    let caret_rect = if !e.multi {
        e.set_geo(&ctx, 0);
        e.geo.view = cb;
        let tw = if e.ensure_chunks(&ctx, 0) {
            e.rows.widths[0].unwrap_or(0)
        } else {
            e.lay(&ctx, 0).size().0.ceil() as i32
        };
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
            find,
            focused,
            caret,
            cw,
            line_w: cw,
            lh: th,
            view: Rect { x: cb.x, y, w: cb.w, h: th },
            origin: (cb.x - scroll, y),
            nl_w,
        };
        cmds.push(DrawCmd::PushClip(cb));
        draw_placeholder(cmds, e, &ctx, &look, hint);
        let r = draw_rows(cmds, e, &ctx, &look, 0, 1);
        cmds.push(DrawCmd::PopClip);
        r
    } else {
        let was = e.scroll.offset[1];
        e.ensure_rows(&ctx);
        // Rows that became exact above the view moved the scrolling: the scrollbar follows at the next layout.
        moved = e.scroll.offset[1] != was;
        let (view, lh) = (e.geo.view, ctx.lh.max(1));
        let (ox, oy) = ((e.scroll.offset[0] * s).round() as i32, (e.scroll.offset[1] * s).round() as i32);
        let rows = e.total_rows();
        let (first, last) = if e.uneven() {
            let first = e.row_at(&ctx, i64::from(oy));
            let last = e.row_at(&ctx, i64::from(oy) + i64::from(view.h.max(1)) - 1) + 1;
            (first.min(rows), last.min(rows))
        } else {
            (
                (oy.div_euclid(lh).max(0) as usize).min(rows),
                ((oy + view.h + lh - 1).div_euclid(lh).max(0) as usize).min(rows),
            )
        };
        let look = Look {
            color,
            sel_color,
            find,
            focused,
            caret,
            cw,
            line_w: cw,
            lh,
            view,
            origin: (view.x - ox, view.y - oy),
            nl_w,
        };
        cmds.push(DrawCmd::PushClip(view));
        draw_placeholder(cmds, e, &ctx, &look, hint);
        let r = draw_rows(cmds, e, &ctx, &look, first, last);
        cmds.push(DrawCmd::PopClip);
        r
    };
    e.caret_rect = caret_rect;
    if moved {
        ui.layout_dirty = true;
    }
}

#[cfg(test)]
#[path = "text_geo_tests.rs"]
mod tests;

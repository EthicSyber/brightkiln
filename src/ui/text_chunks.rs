//! Long lines in chunks (0.36 2b3): a line of more than [`CHUNK_ABOVE`] bytes is laid out as pieces ("parts") of
//! about [`CHUNK`] bytes, so an edit shapes the part it falls in (and one or two after it) instead of the whole line.
//!
//! Wrapping, a part starts where one of the line's rows starts: its layout runs on to a cut (a line break
//! opportunity about [`CHUNK`] bytes on, else a grapheme boundary), and the part keeps the rows before its layout's
//! last; the next part starts where that last row does. Rows depend only on where they start, so every row is the
//! one the whole line laid out at once would have (the break opportunities are the whole line's, found from a
//! restart point before the part: [`crate::unicode::line_breaks_in`]). After an edit the parts it touched are laid
//! out again from the last one before it, cut where the old parts were cut, until a part ends where an old one
//! (moved by the edit) starts: from there the old parts are kept.
//!
//! Not wrapping, the line is one row and its parts sit side by side, cut at line break opportunities. A part's layout
//! starts its pen where the part sits, that pen summed in `f32` cluster by cluster from each part's advances as the
//! whole line's pen is (so a tab stops where the whole line's does, to the bit: a tab's width jumps where the pen
//! passes a stop's threshold). An edit moves the parts after it: a part holding a tab is laid out again for it (without
//! shaping), the others only when they show. Lines of that kind holding a line or paragraph separator are not cut.
//!
//! Each part keeps its geometry (rows, tops, heights, widths) apart from its layout, which is cached with the
//! line's other layouts and dropped first when unused, then laid out alone again when it shows.

use super::*;
use crate::text::{LayoutOptions, Shaped};
use crate::unicode::{context_end, grapheme_indices, is_grapheme_boundary, line_breaks_in, restart_before, LineBreak};
use std::ops::Range;

/// Lines of more bytes than this are laid out in chunks.
pub(super) const CHUNK_ABOVE: usize = 8 << 10;

/// About how many bytes a chunk holds.
pub(super) const CHUNK: usize = 4 << 10;

thread_local! {
    /// [`set_text_chunks`].
    static SIZES: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((CHUNK_ABOVE, CHUNK)) };
}

#[cfg(test)]
thread_local! {
    /// Tests: how many parts were laid out, and how many pieces of text were shaped.
    pub(in crate::ui) static PARTS_LAID: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::ui) static SHAPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tests and fuzzing (hidden): text inputs and text areas made on this thread from now on lay a line of more than
/// `above` bytes out in chunks of about `size` bytes (0 for either: the default, 8 KiB and 4 KiB). Lines laid out in
/// chunks look as they would laid out whole (see [`crate::ui::Ui::check_text_field`], which compares them).
#[doc(hidden)]
pub fn set_text_chunks(above: usize, size: usize) {
    let above = if above == 0 { CHUNK_ABOVE } else { above };
    let size = if size == 0 { CHUNK } else { size.max(2) };
    SIZES.with(|c| c.set((above, size)));
}

/// The sizes [`set_text_chunks`] set on this thread.
pub(super) fn sizes() -> (usize, usize) {
    SIZES.with(|c| c.get())
}

/// One chunk of a long line.
#[derive(Clone, Debug)]
pub(in crate::ui) struct Part {
    /// Its first byte in the line (with the composition, in a composed line).
    pub start: usize,
    /// Where its layout's text ends (wrapping: past its own text, through the row the next part starts with).
    pub lay_end: usize,
    /// Where its own text ends: the next part's start, or the line's end.
    pub own_end: usize,
    /// Its rows: their first bytes (from `start`) and tops (from its top).
    pub rows: Vec<(u32, f32)>,
    /// Wrapping: its rows' height. Not wrapping: its row's height.
    pub height: f32,
    /// Not wrapping: its row's baseline below the row's top.
    pub above: f32,
    /// Its first row's height and baseline below its top.
    pub first: (f32, f32),
    /// Not wrapping: from its start to its last visible pixel.
    pub width: f32,
    /// Whether it holds a tab.
    pub tab: bool,
    /// Not wrapping: where it starts in the line (the pen there, as the whole line's pen would be: summed in `f32`
    /// cluster by cluster), and its layout's pen start when its geometry was found.
    pub x: f32,
    pub indent: f32,
    /// Not wrapping: its clusters' advances (no tab in it), or the pen after it (a tab in it, laid out from `x`).
    pub adv: Vec<f32>,
    pub tab_end: f32,
    /// Wrapping: its top in the line, and its first row's number in the line.
    pub top: f64,
    pub first_row: usize,
    /// Its layout if cached, with when it was last used.
    pub lay: Option<(Arc<Layout>, u64)>,
}

/// A long line's chunks.
#[derive(Clone, Debug, Default)]
pub(in crate::ui) struct Chunks {
    /// In order. While not ready: `parts[..gap]` cover the line from its start, the others are parts kept from before
    /// an edit (moved), waiting to be met again.
    pub parts: Vec<Part>,
    pub gap: usize,
    pub ready: bool,
}

impl Chunks {
    /// A long line that is not cut (it does not wrap and holds a separator).
    fn whole() -> Chunks {
        Chunks { parts: Vec::new(), gap: 0, ready: true }
    }

    /// Whether the line is in chunks (and they are ready).
    pub(super) fn chunked(&self) -> bool {
        self.ready && !self.parts.is_empty()
    }

    /// Bytes of text its cached layouts hold.
    pub(super) fn cached(&self) -> usize {
        self.parts.iter().filter_map(|p| p.lay.as_ref()).map(|(l, _)| l.text().len()).sum()
    }

    /// Wrapping: the part holding row `k`. Not wrapping: the part at `x`.
    fn part_of_row(&self, k: usize) -> usize {
        self.parts.partition_point(|p| p.first_row <= k).saturating_sub(1)
    }

    fn part_at_x(&self, x: f64) -> usize {
        self.parts.partition_point(|p| f64::from(p.x) <= x).saturating_sub(1)
    }

    /// The part holding byte `b` (at a part's start, upstream while wrapping: the part before, whose last row ends
    /// there).
    fn part_at(&self, b: usize, aff: Affinity, wrap: bool) -> usize {
        let mut j = self.parts.partition_point(|p| p.start <= b).saturating_sub(1);
        if wrap && aff == Affinity::Upstream && j > 0 && self.parts[j].start == b {
            j -= 1;
        }
        j
    }

    /// The rows' first bytes in the line.
    pub(super) fn row_starts(&self) -> impl Iterator<Item = usize> + '_ {
        self.parts.iter().flat_map(|p| p.rows.iter().map(move |r| p.start + r.0 as usize))
    }

    pub(super) fn row_count(&self, wrap: bool) -> usize {
        if wrap {
            self.parts.last().map_or(1, |p| p.first_row + p.rows.len())
        } else {
            1
        }
    }

    /// Row `k`'s top in the line (wrapping; not wrapping, the one row's at 0).
    pub(super) fn row_top(&self, k: usize, wrap: bool) -> f64 {
        if !wrap {
            return 0.0;
        }
        let p = &self.parts[self.part_of_row(k)];
        p.top + f64::from(p.rows.get(k - p.first_row).map_or(p.height, |r| r.1))
    }

    /// The line's height (unrounded).
    pub(super) fn height(&self, wrap: bool) -> f64 {
        if wrap {
            self.parts.last().map_or(0.0, |p| p.top + f64::from(p.height))
        } else {
            // (A small line height can put the baseline below the box's bottom: what is below it is then less
            // than nothing.)
            if self.parts.is_empty() {
                return 0.0;
            }
            f64::from(self.above() + self.parts.iter().map(|p| p.height - p.above).fold(f32::NEG_INFINITY, f32::max))
        }
    }

    /// Not wrapping: the line's baseline below its top (the lowest of its parts').
    fn above(&self) -> f32 {
        self.parts.iter().map(|p| p.above).fold(f32::NEG_INFINITY, f32::max)
    }

    /// Not wrapping: the line's width up to its last visible pixel.
    pub(super) fn width(&self) -> f64 {
        self.parts.last().map_or(0.0, |p| f64::from(p.x) + f64::from(p.width))
    }
}

/// Not wrapping: the pen after part `p` when it starts at `x`, added cluster by cluster as the whole line's is (a part
/// holding a tab: the pen its layout from `x` ended at, which holds only while `x` is where it was laid out).
fn end_from(p: &Part, x: f32) -> f32 {
    if p.tab {
        x + (p.tab_end - p.indent)
    } else {
        p.adv.iter().fold(x, |pen, w| pen + w)
    }
}

/// Where shaping bytes from `start` of `text` starts so that it shapes them as shaping all of `text` does: the last
/// grapheme cluster at or before `start` (within 4 KiB) starting with a character of an explicit script (`start`
/// when there is none).
fn shaping_start(text: &str, start: usize) -> usize {
    let explicit = |i: usize, c: char| crate::unicode::script(c).is_explicit() && is_grapheme_boundary(text, i);
    if text[start..].chars().next().is_some_and(|c| explicit(start, c)) {
        return start;
    }
    let from = text.floor_char_boundary(start.saturating_sub(4 << 10));
    text[from..start]
        .char_indices()
        .rev()
        .map(|(i, c)| (from + i, c))
        .find(|&(i, c)| explicit(i, c))
        .map_or(start, |(i, _)| i)
}

/// Whether a line holds a mandatory break other than its end (a line or paragraph separator; other controls are not
/// typed into editors).
fn has_separator(line: &str) -> bool {
    line.contains(['\u{2028}', '\u{2029}', '\u{b}', '\u{c}', '\u{85}'])
}

/// A line's shaped text in pieces as it was shaped (each piece's bytes, and its shaped text), covering the line
/// (0.36 2b3b: a new width cuts a long line again without shaping it again).
struct Shapes(Vec<(Range<usize>, Shaped)>);

impl Shapes {
    /// Bytes `a..b` of the line, shaped: cut from the pieces and joined.
    fn get(&self, a: usize, b: usize) -> Shaped {
        let mut out = Shaped { runs: Vec::new(), styles: Vec::new() };
        for (r, sh) in self.0.iter().filter(|(r, _)| r.end > a && r.start < b) {
            let (x, y) = (a.max(r.start), b.min(r.end));
            out.append(x - a, sh.slice(x - r.start..y - r.start));
        }
        out
    }
}

/// What laying out a line's parts needs.
struct Env<'a> {
    set: &'a FontSet,
    opts: LayoutOptions,
    wrap: bool,
    size: usize,
    text: &'a str,
    rich: &'a dyn Fn(Range<usize>) -> RichText,
    /// The line's shaped text, when parts are cut from it (else each part is shaped).
    shapes: Option<&'a Shapes>,
}

impl Env<'_> {
    /// Bytes `start..end` laid out (wrapping: with the line's break opportunities there).
    fn lay(&self, start: usize, end: usize, indent: f32) -> Layout {
        #[cfg(test)]
        PARTS_LAID.with(|c| c.set(c.get() + 1));
        let rich = (self.rich)(start..end);
        let shaped = match self.shapes {
            Some(s) => s.get(start, end),
            None => self.shape(start, end),
        };
        if self.wrap {
            let breaks: Vec<LineBreak> = line_breaks_in(self.text, start, end)
                .filter(|b| b.offset < end)
                .map(|b| LineBreak { offset: b.offset - start, kind: b.kind })
                .collect();
            Layout::new_shaped(self.set, &rich, shaped, &self.opts, Some(&breaks), 0.0)
        } else {
            Layout::new_shaped(self.set, &rich, shaped, &self.opts, None, indent)
        }
    }

    /// Bytes `start..end` of the line shaped as the line shaped whole would be: from the last grapheme cluster at or
    /// before `start` that starts with a character of an explicit script, where the script Common characters take
    /// (and so the runs) starts over, then cut at `start`. Every shaping of a part goes through here, so a part
    /// laid out again (its layout dropped, or cut from other parts' shaped text) is shaped the same each time.
    fn shape(&self, start: usize, end: usize) -> Shaped {
        #[cfg(test)]
        SHAPED.with(|c| c.set(c.get() + 1));
        let q = shaping_start(self.text, start);
        let shaped = self.set.shape(&(self.rich)(q..end));
        if q == start {
            shaped
        } else {
            shaped.slice(start - q..end - q)
        }
    }

    /// A wrapping part from `start` laid out to `end`: its rows but the last (all of them at the line's end); `None`
    /// when it has one row and is not at the end.
    fn wrap_part(&self, start: usize, end: usize, tick: u64) -> Option<Part> {
        let lay = self.lay(start, end, 0.0);
        let lines = lay.lines();
        let last = end >= self.text.len();
        let own = if last { lines.len() } else { lines.len().saturating_sub(1) };
        if own == 0 {
            return None;
        }
        let rows = lines[..own].iter().map(|ln| (ln.range.start as u32, ln.top)).collect();
        let first = (lines[0].height, lines[0].baseline - lines[0].top);
        let (own_end, height) = if last {
            (self.text.len(), lines.last().map_or(0.0, |ln| ln.top + ln.height))
        } else {
            (start + lines[own].range.start, lines[own].top)
        };
        Some(Part {
            start,
            lay_end: end,
            own_end,
            rows,
            height,
            above: 0.0,
            first,
            width: 0.0,
            tab: false,
            x: 0.0,
            indent: 0.0,
            adv: Vec::new(),
            tab_end: 0.0,
            top: 0.0,
            first_row: 0,
            lay: Some((Arc::new(lay), tick)),
        })
    }

    /// A part that does not wrap, `start..end`, sitting at `x`.
    fn flat_part(&self, start: usize, end: usize, x: f32, tick: u64) -> Part {
        let tab = self.text[start..end].contains('\t');
        let indent = x;
        let lay = self.lay(start, end, indent);
        let mut p = Part {
            start,
            lay_end: end,
            own_end: end,
            rows: vec![(0, 0.0)],
            height: 0.0,
            above: 0.0,
            first: (0.0, 0.0),
            width: 0.0,
            tab,
            x,
            indent,
            adv: Vec::new(),
            tab_end: 0.0,
            top: 0.0,
            first_row: 0,
            lay: None,
        };
        flat_geometry(&mut p, &lay);
        p.lay = Some((Arc::new(lay), tick));
        p
    }

    /// Where a part starting at `cur` is cut, about `size` bytes on: at the line's end when little is left; at the
    /// end of the first part kept from before an edit that is far enough on (wrapping: its layout's end, so the rows
    /// there come out as they did; else its start); else at the first line break opportunity `size` bytes on
    /// (within four times that), else at a grapheme boundary there.
    fn pick_end(&self, cur: usize, kept: &[Part], size: usize) -> usize {
        let len = self.text.len();
        if len - cur <= size + size / 2 {
            return len;
        }
        for p in kept {
            let e = if self.wrap { p.lay_end } else { p.start };
            if e >= cur + size / 2 {
                if e <= cur + 4 * size && e <= len {
                    return e;
                }
                break;
            }
        }
        let target = cur + size;
        let lim = (cur + 4 * size).min(len);
        for b in line_breaks_in(self.text, target - 1, lim) {
            if b.offset >= len {
                break;
            }
            if is_grapheme_boundary(self.text, b.offset) {
                return b.offset;
            }
        }
        grapheme_indices(&self.text[cur..]).map(|(i, _)| cur + i).find(|&i| i >= target).unwrap_or(len)
    }

    /// The parts of the whole line from what `ch` keeps (a prefix, and parts from before an edit to meet again).
    fn rebuild(&self, mut ch: Chunks, tick: u64) -> Chunks {
        let len = self.text.len();
        let gap = ch.gap.min(ch.parts.len());
        let mut kept = ch.parts.split_off(gap);
        let mut parts = ch.parts;
        while parts.last().is_some_and(|p| p.own_end > len) {
            parts.pop();
        }
        kept.retain(|p| p.lay_end <= len);
        let mut cur = parts.last().map_or(0, |p| p.own_end);
        let mut x = parts.last().map_or(0.0, |p| end_from(p, p.x));
        let mut si = 0;
        while cur < len {
            while si < kept.len() && kept[si].start < cur {
                si += 1;
            }
            // A kept part starting here is right again (kept parts need not follow one another).
            if si < kept.len() && kept[si].start == cur {
                let p = kept[si].clone();
                (cur, x) = (p.own_end, end_from(&p, x));
                parts.push(p);
                si += 1;
                continue;
            }
            let mut size = self.size;
            let part = loop {
                let end = self.pick_end(cur, &kept[si..], size);
                if !self.wrap {
                    break self.flat_part(cur, end, x, tick);
                }
                // One row past the cut (a wide wrap width): a part twice as long (at the line's end, every row).
                match self.wrap_part(cur, end, tick) {
                    Some(p) => break p,
                    None => size = size.saturating_mul(2),
                }
            };
            cur = part.own_end;
            x = end_from(&part, x);
            parts.push(part);
        }
        if self.wrap {
            let (mut top, mut row) = (0f64, 0usize);
            for p in &mut parts {
                (p.top, p.first_row) = (top, row);
                top += f64::from(p.height);
                row += p.rows.len();
            }
        } else {
            let mut x = 0f32;
            for p in &mut parts {
                p.x = x;
                let want = x;
                // A part holding a tab that moved: its tabs stop elsewhere and the pen after it changes (the parts
                // after it move again). Others are laid out again (without shaping) only where they show.
                if p.tab && want.to_bits() != p.indent.to_bits() {
                    match &mut p.lay {
                        Some((lay, _)) => {
                            let lay = Arc::make_mut(lay);
                            lay.relayout_part(self.set, &self.opts, want);
                            let snap = lay.clone();
                            flat_geometry(p, &snap);
                        }
                        None => {
                            let lay = self.lay(p.start, p.own_end, want);
                            flat_geometry(p, &lay);
                            p.lay = Some((Arc::new(lay), tick));
                        }
                    }
                    p.indent = want;
                }
                x = end_from(p, x);
            }
        }
        let gap = parts.len();
        Chunks { parts, gap, ready: true }
    }
}

/// A part that does not wrap: its row's height and baseline, width and advances (or end) from its layout.
fn flat_geometry(p: &mut Part, lay: &Layout) {
    let ln = lay.lines().first();
    p.height = ln.map_or(0.0, |l| l.height);
    p.above = ln.map_or(0.0, |l| l.baseline - l.top);
    p.first = (p.height, p.above);
    p.width = lay.size().0 - lay.indent();
    p.indent = lay.indent();
    p.tab_end = lay.end_pen();
    p.adv = if p.tab { Vec::new() } else { lay.advances() };
}

/// What of `ch` (laid out on `old`) is still right after `old[c0..c1]` is replaced, so that `old`'s byte `c1` is at
/// `new_c1`: the parts from the line's start whose text (and what the line break rules look at after it) ends by `c0`,
/// and the parts after the edit whose text (and what the rules look at before it) starts at `c1` or later, moved.
fn keep(ch: &Chunks, old: &str, c0: usize, c1: usize, new_c1: usize) -> (Vec<Part>, Vec<Part>) {
    let mut prefix: Vec<Part> = Vec::new();
    for p in &ch.parts[..ch.gap.min(ch.parts.len())] {
        if p.lay_end > c0 || context_end(old, p.lay_end) > c0 {
            break;
        }
        prefix.push(p.clone());
    }
    let mut after = Vec::new();
    for p in &ch.parts[prefix.len()..] {
        if p.start < c1 || p.start <= c0 {
            continue;
        }
        let q = restart_before(old, p.start);
        if q >= c1 && q > 0 {
            let mut p = p.clone();
            let mv = |v: usize| v - c1 + new_c1;
            (p.start, p.lay_end, p.own_end) = (mv(p.start), mv(p.lay_end), mv(p.own_end));
            after.push(p);
        }
    }
    (prefix, after)
}

/// Kept parts as chunks to rebuild from (`None` when none are kept).
fn kept_chunks(prefix: Vec<Part>, after: Vec<Part>) -> Option<Box<Chunks>> {
    if prefix.is_empty() && after.is_empty() {
        return None;
    }
    let gap = prefix.len();
    let mut parts = prefix;
    parts.extend(after);
    Some(Box::new(Chunks { parts, gap, ready: false }))
}

/// What an edit keeps of the chunks of its first and last lines, for the new first and last lines.
pub(in crate::ui) type Kept = (Option<Box<Chunks>>, Option<Box<Chunks>>);

/// A piece of a line's layout: a part (or the whole line's one layout) with where it sits.
#[derive(Clone)]
pub(super) struct Piece {
    pub lay: Arc<Layout>,
    /// The line's row of the layout's first line, and how many of its lines are the piece's (wrapping: a part's
    /// layout goes on with the next part's first row).
    pub row0: usize,
    pub rows: usize,
    /// Its x in the line (whole physical pixels), and how far down its glyphs go to sit on the row's baseline.
    pub dx: f32,
    pub dy: f32,
    /// The line's first row's height and baseline below its top (the baseline fix goes by them, as for the line
    /// laid out whole).
    pub first: (f32, f32),
    /// Its top in the line (wrapping).
    pub top: f64,
    /// Where its text starts in the line (with the composition).
    pub base: usize,
}

impl Piece {
    fn whole(lay: Arc<Layout>) -> Piece {
        let rows = lay.lines().len();
        let first = lay.lines().first().map_or((0.0, 0.0), |l| (l.height, l.baseline - l.top));
        Piece { lay, row0: 0, rows, dx: 0.0, dy: 0.0, first, top: 0.0, base: 0 }
    }

    /// The line's row of the layout's line `i`, if it is the piece's.
    pub(super) fn row_of(&self, i: usize) -> Option<usize> {
        (i < self.rows).then_some(self.row0 + i)
    }

    /// The layout's line at height `y` (the layout's own), as found by `top`.
    pub(super) fn line_at_y(&self, y: f32) -> Option<usize> {
        self.lay.lines().iter().position(|ln| (ln.top - y).abs() < 1e-3)
    }
}

impl TextEditor {
    /// Whether line `l` is long enough to be laid out in chunks.
    pub(super) fn long(&self, l: usize) -> bool {
        self.lines[l].len() > self.rows.sizes.0
    }

    /// The chunks line `l` is drawn from (the composed line's while composing in it), if it is in chunks.
    pub(super) fn line_chunks(&self, l: usize) -> Option<&Chunks> {
        if let Some((cl, cb, _)) = self.composing().filter(|c| c.0 == l) {
            let pre = &self.preedit.as_ref()?.0;
            return match &self.rows.composed_ch {
                Some((ll, lb, lp, ch)) if (*ll, *lb, lp.as_str()) == (cl, cb, pre.as_str()) => Some(ch),
                _ => None,
            };
        }
        self.rows.chunks.get(l)?.as_deref().filter(|c| c.chunked())
    }

    /// Make line `l`'s chunks ready if it is long (built, or laid out again after an edit), and the composed line's
    /// while composing in it; whether it is in chunks.
    pub(super) fn ensure_chunks(&mut self, ctx: &Ctx, l: usize) -> bool {
        if !self.long(l) {
            if let Some(ch) = self.rows.chunks[l].take() {
                self.rows.cached -= ch.cached();
            }
            return false;
        }
        let composing = self.composing().filter(|c| c.0 == l);
        // The line as it is (not while composing in it: as a line laid out whole, only the composed line is).
        if composing.is_none() {
            self.base_chunks(ctx, l);
        }
        if let Some((cl, cb, n)) = composing {
            if self.line_chunks(l).is_none() {
                let pre = self.preedit.as_ref().expect("composing").0.clone();
                let line = &self.lines[l];
                let text = format!("{}{}{}", &line[..cb], pre, &line[cb..]);
                if !self.wrapping() && has_separator(&text) {
                    self.rows.composed_ch = None;
                    return false;
                }
                let base = self.rows.chunks[l].as_deref().filter(|c| !c.parts.is_empty());
                let (p, a) = base.map_or_else(Default::default, |base| keep(base, line, cb, cb, cb + n));
                let kept = kept_chunks(p, a).map_or_else(Chunks::default, |b| *b);
                let rich = |r: Range<usize>| self.line_rich_in(ctx, l, &text, Some((cb, n)), Some(r));
                let new = self.env(ctx, &text, &rich).rebuild(kept, 0);
                self.rows.composed_ch = Some((cl, cb, pre, Box::new(new)));
            }
        } else if !self.rows.chunks[l].as_ref().is_some_and(|c| c.chunked()) {
            return false;
        } else {
            // A rich area's height for the line, once known (not while composing in it, as for a line laid out whole).
            let unknown = self.rows.hts.as_ref().is_some_and(|h| h.known.get(l) == Some(&false));
            if unknown {
                let ch = self.rows.chunks[l].as_deref().expect("chunked");
                let h = ch.height(self.wrapping()).round().clamp(1.0, 1e9) as i32;
                self.note_height_px(ctx, l, h);
            }
        }
        // Not wrapping: the line's width (the composed line's while composing).
        if !self.wrapping() {
            let w = self.line_chunks(l).map(|c| c.width().ceil().clamp(0.0, 1e9) as i32);
            self.rows.widths[l] = w;
        }
        true
    }

    /// Line `l`'s own chunks (without the composition) made ready, if it is long.
    pub(super) fn base_chunks(&mut self, ctx: &Ctx, l: usize) {
        if !self.long(l) || self.rows.chunks[l].as_ref().is_some_and(|c| c.ready) {
            return;
        }
        let ch = self.rows.chunks[l].take().map_or_else(Chunks::default, |b| *b);
        let before = ch.cached();
        let new = if !self.wrapping() && ch.parts.is_empty() && has_separator(&self.lines[l]) {
            Chunks::whole()
        } else {
            let text = &self.lines[l];
            let rich = |r: Range<usize>| self.line_rich_in(ctx, l, text, None, Some(r));
            self.env(ctx, text, &rich).rebuild(ch, 0)
        };
        self.rows.cached = self.rows.cached + new.cached() - before;
        let evict = new.chunked() && self.rows.cached > CACHE_TEXT;
        self.rows.chunks[l] = Some(Box::new(new));
        if evict {
            self.evict(l);
        }
    }

    /// A wrapping long line's chunks `old` cut again for the width now set, from their shaped text (the cached parts'
    /// as they were laid out, the others shaped again as they were): no part is shaped again where every part was
    /// cached (0.36 2b3b).
    pub(super) fn recut(&mut self, ctx: &Ctx, l: usize, old: Chunks) {
        let mut pieces = Vec::with_capacity(old.parts.len());
        for p in &old.parts {
            let own = 0..p.own_end - p.start;
            let sh = match &p.lay {
                Some((lay, _)) => lay.shaped().slice(own),
                None => {
                    let text = &self.lines[l];
                    let rich = |r: Range<usize>| self.line_rich_in(ctx, l, text, None, Some(r));
                    self.env(ctx, text, &rich).shape(p.start, p.lay_end).slice(own)
                }
            };
            pieces.push((p.start..p.own_end, sh));
        }
        let shapes = Shapes(pieces);
        let new = {
            let text = &self.lines[l];
            let rich = |r: Range<usize>| self.line_rich_in(ctx, l, text, None, Some(r));
            let env = Env { shapes: Some(&shapes), ..self.env(ctx, text, &rich) };
            env.rebuild(Chunks::default(), 0)
        };
        self.rows.cached += new.cached();
        if let Some(gone) = self.rows.chunks[l].replace(Box::new(new)) {
            self.rows.cached -= gone.cached();
        }
        if self.rows.cached > CACHE_TEXT {
            self.evict(l);
        }
    }

    fn env<'a>(&self, ctx: &Ctx<'a>, text: &'a str, rich: &'a dyn Fn(Range<usize>) -> RichText) -> Env<'a> {
        Env {
            set: ctx.set,
            opts: self.options(),
            wrap: self.wrapping(),
            size: self.rows.sizes.1,
            text,
            rich,
            shapes: None,
        }
    }

    /// Part `j` of line `l` (the composed line's while composing in it) as a piece, laid out again if its layout was
    /// dropped (or, not wrapping, moved by a fraction of a pixel since).
    fn piece(&mut self, ctx: &Ctx, l: usize, j: usize, used: bool) -> Piece {
        let composed = self.composing().is_some_and(|c| c.0 == l);
        self.rows.tick += 1;
        let tick = if used { self.rows.tick } else { 0 };
        let (wrap, opts) = (self.wrapping(), self.options());
        let ch = if composed {
            &self.rows.composed_ch.as_ref().expect("composed").3
        } else {
            self.line_chunks(l).expect("chunked")
        };
        let line_h = ch.height(wrap) as f32;
        let above_max = ch.above();
        let first = if wrap { ch.parts[0].first } else { (line_h, above_max) };
        let p = &ch.parts[j];
        let (start, end, x) = (p.start, p.lay_end, p.x);
        let want = if wrap { 0.0 } else { x };
        let cached = p.lay.as_ref().map(|(lay, _)| lay.clone());
        let lay = match cached {
            Some(mut lay) => {
                if lay.indent().to_bits() != want.to_bits() {
                    Arc::make_mut(&mut lay).relayout_part(ctx.set, &opts, want);
                }
                lay
            }
            None => {
                let lay = {
                    let base;
                    let (text, pre) = match self.composing().filter(|_| composed) {
                        Some((_, cb, n)) => {
                            let line = &self.lines[l];
                            let pre = &self.preedit.as_ref().expect("composing").0;
                            base = format!("{}{}{}", &line[..cb], pre, &line[cb..]);
                            (base.as_str(), Some((cb, n)))
                        }
                        None => (self.lines[l].as_str(), None),
                    };
                    let rich = |r: Range<usize>| self.line_rich_in(ctx, l, text, pre, Some(r));
                    Arc::new(self.env(ctx, text, &rich).lay(start, end, want))
                };
                if !composed {
                    self.rows.cached += lay.text().len();
                }
                lay
            }
        };
        let ch = if composed {
            &mut self.rows.composed_ch.as_mut().expect("composed").3
        } else {
            self.rows.chunks[l].as_deref_mut().expect("chunked")
        };
        let p = &mut ch.parts[j];
        let used_before = p.lay.as_ref().map_or(0, |(_, u)| *u);
        p.lay = Some((lay.clone(), used_before.max(tick)));
        let piece = Piece {
            lay,
            row0: p.first_row,
            rows: p.rows.len(),
            dx: 0.0,
            dy: if wrap { 0.0 } else { above_max - p.above },
            first,
            top: if wrap { p.top } else { 0.0 },
            base: p.start,
        };
        if !composed && self.rows.cached > CACHE_TEXT {
            self.evict(l);
        }
        piece
    }

    /// The piece of line `l` holding byte `b` of its layout (with the composition) with affinity `aff`.
    pub(super) fn piece_at(&mut self, ctx: &Ctx, l: usize, b: usize, aff: Affinity, used: bool) -> Piece {
        if self.ensure_chunks(ctx, l) {
            let j = self.line_chunks(l).expect("chunked").part_at(b, aff, self.wrapping());
            return self.piece(ctx, l, j, used);
        }
        Piece::whole(self.lay_as(ctx, l, used))
    }

    /// The piece of line `l` showing row `k` (not wrapping: at `x` in the line).
    pub(super) fn piece_on_row(&mut self, ctx: &Ctx, l: usize, k: usize, x: f32, used: bool) -> Piece {
        if self.ensure_chunks(ctx, l) {
            let ch = self.line_chunks(l).expect("chunked");
            let j = if self.wrapping() { ch.part_of_row(k) } else { ch.part_at_x(f64::from(x)) };
            return self.piece(ctx, l, j, used);
        }
        Piece::whole(self.lay_as(ctx, l, used))
    }

    /// The pieces of line `l` showing rows `rows` (not wrapping: between `xs` in the line), in order.
    pub(super) fn pieces(&mut self, ctx: &Ctx, l: usize, rows: Range<usize>, xs: (f32, f32), used: bool) -> Vec<Piece> {
        if !self.ensure_chunks(ctx, l) {
            return vec![Piece::whole(self.lay_as(ctx, l, used))];
        }
        let ch = self.line_chunks(l).expect("chunked");
        let (a, b) = if self.wrapping() {
            (ch.part_of_row(rows.start), ch.part_of_row(rows.end.saturating_sub(1).max(rows.start)))
        } else {
            (ch.part_at_x(f64::from(xs.0)), ch.part_at_x(f64::from(xs.1)))
        };
        (a..=b).map(|j| self.piece(ctx, l, j, used)).collect()
    }

    /// Before bytes `c0` of line `l0` to `c1` of line `l1` are replaced by `text` (becoming the lines `new`): what
    /// their chunks keep for the new first and last lines (the same line when one comes out).
    pub(in crate::ui) fn keep_chunks(
        &self,
        (l0, c0): (usize, usize),
        (l1, c1): (usize, usize),
        new: &[String],
        text: &str,
    ) -> Kept {
        if !self.wrapping() && has_separator(text) {
            return (None, None);
        }
        let get = |l: usize| self.rows.chunks.get(l).and_then(|c| c.as_deref()).filter(|c| !c.parts.is_empty());
        let n = new.len();
        let new_c1 = new[n - 1].len() - (self.lines[l1].len() - c1);
        let prefix = |c1x: usize| get(l0).map_or_else(Vec::new, |ch| keep(ch, &self.lines[l0], c0, c1x, new_c1).0);
        let after = |c0x: usize| get(l1).map_or_else(Vec::new, |ch| keep(ch, &self.lines[l1], c0x, c1, new_c1).1);
        if n == 1 && l0 == l1 {
            let (p, a) = get(l0).map_or_else(Default::default, |ch| keep(ch, &self.lines[l0], c0, c1, new_c1));
            (kept_chunks(p, a), None)
        } else if n == 1 {
            (kept_chunks(prefix(usize::MAX), after(0)), None)
        } else {
            (kept_chunks(prefix(usize::MAX), Vec::new()), kept_chunks(Vec::new(), after(0)))
        }
    }

    /// After the edit: the new lines from `l0` (`n` of them) take what [`Self::keep_chunks`] kept.
    pub(in crate::ui) fn put_kept(&mut self, l0: usize, n: usize, (first, last): Kept) {
        for (l, ch) in [(l0, first), (l0 + n - 1, last)] {
            if let Some(ch) = ch {
                self.rows.cached += ch.cached();
                if let Some(old) = self.rows.chunks[l].replace(ch) {
                    self.rows.cached -= old.cached();
                }
            }
        }
    }

    /// The link (its tag) at (`x`, `y`) of a long line (from its top-left corner), in its cached parts.
    pub(super) fn chunk_link_at(&self, ch: &Chunks, y: f64, x: f64) -> Option<u64> {
        let wrap = self.wrapping();
        if y < 0.0 || y >= ch.height(wrap) {
            return None;
        }
        let j = if wrap { ch.parts.partition_point(|p| p.top <= y).saturating_sub(1) } else { ch.part_at_x(x) };
        let p = &ch.parts[j];
        let (lay, _) = p.lay.as_ref()?;
        let above = ch.above();
        // (A part that does not wrap may have moved since its layout: by its pen's start then.)
        let moved = f64::from(lay.indent()) - f64::from(p.x);
        let (px, py) = if wrap { (x, y - p.top) } else { (x + moved, y - f64::from(above - p.above)) };
        if wrap && py >= f64::from(p.height) {
            return None;
        }
        lay.span_at(px as f32, py as f32).map(|t| t.tag)
    }

    /// Check line `l`'s chunks against the line laid out whole (fuzzing and tests: lines of up to 64 KiB).
    pub(super) fn check_chunks(&mut self, ctx: &Ctx, l: usize) -> Result<(), String> {
        let wrap = self.wrapping();
        let Some(ch) = self.rows.chunks[l].as_deref().filter(|c| c.chunked()) else { return Ok(()) };
        let len = self.lines[l].len();
        let mut at = 0;
        for (j, p) in ch.parts.iter().enumerate() {
            if p.start != at || p.own_end <= p.start || p.lay_end < p.own_end || p.rows.is_empty() {
                return Err(format!(
                    "line {l} part {j}: {}..{} (layout to {}) after {at}",
                    p.start, p.own_end, p.lay_end
                ));
            }
            if wrap && (j > 0 && p.first_row != ch.parts[j - 1].first_row + ch.parts[j - 1].rows.len()) {
                return Err(format!("line {l} part {j}: first row {}", p.first_row));
            }
            at = p.own_end;
        }
        if at != len {
            return Err(format!("line {l}: parts end at {at} of {len}"));
        }
        if len > 1 << 16 {
            return Ok(());
        }
        let whole = ctx.set.layout(&self.line_rich(ctx, l, &self.lines[l], None), &self.options());
        let ch = self.rows.chunks[l].as_deref().expect("chunked");
        if wrap {
            let want: Vec<usize> = whole.lines().iter().map(|ln| ln.range.start).collect();
            let got: Vec<usize> = ch.row_starts().collect();
            if want != got {
                return Err(format!("line {l}: rows {got:?} in chunks, {want:?} whole"));
            }
            for (k, ln) in whole.lines().iter().enumerate() {
                let t = ch.row_top(k, true);
                if (t - f64::from(ln.top)).abs() > 0.01 * (1.0 + k as f64) {
                    return Err(format!("line {l}: row {k} at {t} in chunks, {} whole", ln.top));
                }
            }
        } else {
            let w = f64::from(whole.size().0);
            if (ch.width() - w).abs() > 0.01 + w * 1e-5 {
                return Err(format!("line {l}: {} wide in chunks, {w} whole", ch.width()));
            }
        }
        let h = f64::from(whole.lines().last().map_or(0.0, |ln| ln.top + ln.height));
        if (ch.height(wrap) - h).abs() > 0.01 * (1.0 + whole.lines().len() as f64) {
            return Err(format!("line {l}: {} high in chunks, {h} whole", ch.height(wrap)));
        }
        Ok(())
    }
}

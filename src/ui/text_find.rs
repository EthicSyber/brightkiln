//! Find and replace in text inputs and text areas (0.36): a query kept on the field, its matches found line by line
//! when they are first needed and again after a line changes, the steps from match to match, and the replacements.

use super::rich::{runs_for, Run};
use super::*;
use crate::unicode::{FindOptions, Query};

/// A line's matches (bytes in the line).
type LineHits = Box<[(u32, u32)]>;

/// Where a query is in an editor's text.
#[derive(Clone, Debug)]
enum Hits {
    /// Each line's matches, where found since it last changed.
    Lines(Vec<Option<LineHits>>),
    /// A query with a line break: the whole text's, if found since it last changed.
    Whole(Option<Vec<(usize, usize)>>),
}

/// What [`Ui::set_find`] set.
#[derive(Clone, Debug)]
pub(super) struct Find {
    text: String,
    options: FindOptions,
    query: Arc<Query>,
    hits: Hits,
}

impl Find {
    pub(super) fn new(text: String, options: FindOptions, lines: usize) -> Find {
        let query = Arc::new(Query::new(&text, options));
        let hits = if text.contains('\n') { Hits::Whole(None) } else { Hits::Lines(vec![None; lines]) };
        Find { text, options, query, hits }
    }

    /// Lines `l0..=l1` became `n` lines.
    pub(super) fn splice(&mut self, l0: usize, l1: usize, n: usize) {
        match &mut self.hits {
            Hits::Lines(v) => {
                v.splice(l0..=l1, std::iter::repeat_n(None, n));
            }
            Hits::Whole(v) => *v = None,
        }
    }
}

/// Where [`Ui::find_next`] stands: see [`Ui::find_status`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindStatus {
    /// Which match is selected, from 1 in the text's order; 0 when the selection is not a match.
    pub current: usize,
    /// How many matches there are.
    pub count: usize,
}

/// A walk along a rich area's runs, copying them out.
struct RunWalk<'a> {
    e: &'a TextEditor,
    /// The line, the run in it and where (in the whole text) it starts.
    line: usize,
    run: usize,
    at: usize,
}

impl<'a> RunWalk<'a> {
    fn new(e: &'a TextEditor, pos: usize) -> RunWalk<'a> {
        let line = e.lc(pos).0;
        RunWalk { e, line, run: 0, at: e.starts[line] }
    }

    /// The run at `pos` (not before the last one asked for), `None` at a line break.
    fn run_at(&mut self, pos: usize) -> Option<&'a Run> {
        let runs = &self.e.rich.as_ref()?.runs;
        while pos > self.e.line_end(self.line) {
            self.line += 1;
            (self.run, self.at) = (0, self.e.starts[self.line]);
        }
        while let Some(r) = runs[self.line].get(self.run) {
            if pos < self.at + r.len {
                return Some(r);
            }
            self.at += r.len;
            self.run += 1;
        }
        None
    }

    /// Adds the runs of `a..b` to `out`.
    fn copy(&mut self, a: usize, b: usize, out: &mut RunLines) {
        let mut pos = a;
        while pos < b {
            match self.run_at(pos) {
                Some(r) => {
                    let end = (self.at + r.len).min(b);
                    let piece = Run { len: end - pos, style: r.style.clone(), tag: r.tag };
                    rich::join(out, vec![vec![piece]]);
                    pos = end;
                }
                None => {
                    out.push(Vec::new());
                    pos += 1;
                }
            }
        }
    }
}

impl TextEditor {
    /// Line `l`'s matches of a query without a line break, found if they are not known.
    fn line_hits(&mut self, l: usize) -> &[(u32, u32)] {
        let Some(Find { query, hits: Hits::Lines(v), .. }) = self.find.as_deref_mut() else { return &[] };
        let line = &self.lines[l];
        v[l].get_or_insert_with(|| query.find(line).map(|r| (r.start as u32, r.end as u32)).collect())
    }

    /// The matches of a query with a line break.
    fn whole_hits(&mut self) -> Option<&[(usize, usize)]> {
        if !matches!(self.find.as_deref()?.hits, Hits::Whole(_)) {
            return None;
        }
        self.text();
        let text = self.joined.get()?;
        let Some(Find { query, hits: Hits::Whole(v), .. }) = self.find.as_deref_mut() else { return None };
        Some(v.get_or_insert_with(|| query.find(text).map(|r| (r.start, r.end)).collect()))
    }

    /// The matches reaching into bytes `a..b` of line `l` (in the whole text), and whether each is the selection.
    pub(super) fn hits_in(&mut self, l: usize, a: usize, b: usize) -> Vec<(usize, usize, bool)> {
        if self.find.is_none() {
            return Vec::new();
        }
        let (start, sel) = (self.starts[l], self.sel());
        let found = |x: usize, y: usize| (x, y, (x, y) == sel);
        if let Some(v) = self.whole_hits() {
            let (a, b) = (start + a, start + b);
            let i = v.partition_point(|h| h.1 <= a);
            return v[i..].iter().take_while(|h| h.0 <= b).map(|h| found(h.0, h.1)).collect();
        }
        let v = self.line_hits(l);
        let i = v.partition_point(|h| h.1 as usize <= a);
        let shown = v[i..].iter().take_while(|h| (h.0 as usize) < b);
        shown.map(|h| found(start + h.0 as usize, start + h.1 as usize)).collect()
    }

    /// The first match starting at `pos` or after.
    fn hit_from(&mut self, pos: usize) -> Option<(usize, usize)> {
        if let Some(v) = self.whole_hits() {
            return v.get(v.partition_point(|h| h.0 < pos)).copied();
        }
        let first = self.lc(pos).0;
        (first..self.lines.len()).find_map(|l| {
            let s = self.starts[l];
            let v = self.line_hits(l);
            v.get(v.partition_point(|h| s + (h.0 as usize) < pos)).map(|h| (s + h.0 as usize, s + h.1 as usize))
        })
    }

    /// The last match ending at `pos` or before.
    fn hit_to(&mut self, pos: usize) -> Option<(usize, usize)> {
        if let Some(v) = self.whole_hits() {
            return v[..v.partition_point(|h| h.1 <= pos)].last().copied();
        }
        let last = self.lc(pos).0;
        (0..=last).rev().find_map(|l| {
            let s = self.starts[l];
            let v = self.line_hits(l);
            v[..v.partition_point(|h| s + h.1 as usize <= pos)].last().map(|h| (s + h.0 as usize, s + h.1 as usize))
        })
    }

    /// Whether the selection is a match.
    fn on_hit(&mut self) -> bool {
        let sel = self.sel();
        self.hit_from(sel.0) == Some(sel)
    }

    /// Select the next match after the selection (or, going back, the last before it), round the ends. A selection
    /// that is no match is searched too. Whether there is one.
    pub(super) fn find_next(&mut self, forward: bool) -> bool {
        let (a, b) = self.sel();
        let on = self.on_hit();
        let hit = if forward {
            self.hit_from(if on { b } else { a }).or_else(|| self.hit_from(0))
        } else {
            self.hit_to(if on { a } else { b }).or_else(|| self.hit_to(self.total))
        };
        if let Some(h) = hit {
            self.select(h);
        }
        hit.is_some()
    }

    pub(super) fn find_status(&mut self) -> FindStatus {
        let sel = self.sel();
        let on = self.on_hit();
        if let Some(v) = self.whole_hits() {
            let at = v.partition_point(|h| h.0 < sel.0);
            return FindStatus { current: if on { at + 1 } else { 0 }, count: v.len() };
        }
        let (line, _) = self.lc(sel.0);
        let mut s = FindStatus::default();
        for l in 0..self.lines.len() {
            let start = self.starts[l];
            let v = self.line_hits(l);
            if on && l == line {
                s.current = s.count + v.partition_point(|h| start + (h.0 as usize) < sel.0) + 1;
            }
            s.count += v.len();
        }
        s
    }

    /// Replace the selection, when it is a match, by `with`, in the style of the match's first character, and
    /// select the next match after it; `None` when the selection is no match or `with` does not fit, else whether the
    /// text changed.
    pub(super) fn replace_match(&mut self, with: &str, now: f64) -> Option<bool> {
        let (a, b) = self.sel();
        if !self.on_hit() || self.fit(a, b, with) != self.clean(with) {
            return None;
        }
        let with = self.clean(with);
        let runs = self.is_rich().then(|| {
            let (style, tag) = self.replacement_look(&mut RunWalk::new(self, a), a, b);
            runs_for(&with, &style, tag)
        });
        let same = self.slice(a, b) == with && runs.as_ref().is_none_or(|r| *r == self.runs_of(a, b));
        if !same {
            self.edit_runs(a, b, &with, EditKind::Own, now, runs.as_ref());
        } else {
            self.move_to(b, false);
        }
        self.find_next(true);
        Some(!same)
    }

    /// The style and tag text put in place of the match `a..b` takes: its first character's (a line break's are what
    /// typing there would take).
    fn replacement_look(&self, walk: &mut RunWalk, a: usize, b: usize) -> (Arc<crate::text::Style>, u64) {
        match walk.run_at(a) {
            Some(r) => (r.style.clone(), r.tag),
            None => self.inherit_at(a, b),
        }
    }

    /// Replace every match (inside the selection only, when asked) by `with` as one undo step, stopping before the
    /// first that would take the text past its character limit. The selection stays on the text it was on. How many
    /// were replaced, and whether the text changed.
    pub(super) fn replace_all(&mut self, with: &str, in_selection: bool) -> (usize, bool) {
        let with = self.clean(with);
        let sel = self.sel();
        let mut hits: Vec<(usize, usize)> = self.whole_hits().map(<[_]>::to_vec).unwrap_or_default();
        if matches!(self.find.as_deref(), Some(Find { hits: Hits::Lines(_), .. })) {
            for l in 0..self.lines.len() {
                let s = self.starts[l];
                hits.extend(self.line_hits(l).iter().map(|h| (s + h.0 as usize, s + h.1 as usize)));
            }
        }
        if in_selection {
            hits.retain(|h| h.0 >= sel.0 && h.1 <= sel.1);
        }
        let text = self.text();
        if let Some(max) = self.max_chars {
            let each = with.chars().count();
            let mut chars = self.chars;
            let mut fits = |h: &&(usize, usize)| {
                chars = chars - text[h.0..h.1].chars().count() + each;
                chars <= max
            };
            let n = hits.iter().take_while(&mut fits).count();
            hits.truncate(n);
        }
        let (Some(&(from, _)), Some(&(_, to))) = (hits.first(), hits.last()) else { return (0, false) };
        let mut new = String::new();
        let mut runs: Option<RunLines> = self.is_rich().then(|| vec![Vec::new()]);
        let mut walk = RunWalk::new(self, from);
        let mut at = from;
        for &(a, b) in &hits {
            new.push_str(&text[at..a]);
            new.push_str(&with);
            if let Some(runs) = &mut runs {
                walk.copy(at, a, runs);
                let (style, tag) = self.replacement_look(&mut walk, a, b);
                rich::join(runs, runs_for(&with, &style, tag));
            }
            at = b;
        }
        if new == text[from..to] && runs.as_ref().is_none_or(|r| *r == self.runs_of(from, to)) {
            return (hits.len(), false);
        }
        // The selection's ends: a match over one gives way to the new text's end.
        let moved = |pos: usize| {
            let n = hits.partition_point(|h| h.1 <= pos);
            let gone: usize = hits[..n].iter().map(|h| h.1 - h.0).sum();
            match hits.get(n) {
                Some(h) if h.0 < pos => h.0 - gone + (n + 1) * with.len(),
                _ => pos - gone + n * with.len(),
            }
        };
        let before = (self.anchor, self.caret);
        let after = (moved(self.anchor), moved(self.caret));
        let ins = runs.clone().map_or(Ins::Plain, Ins::Given);
        let (removed, removed_runs) = self.raw_replace(from, to, &new, ins);
        self.drop_typing();
        (self.anchor, self.caret) = after;
        (self.merge, self.goal, self.affinity) = (None, None, Affinity::Downstream);
        self.redo.clear();
        let runs = removed_runs.zip(runs).map(Box::new);
        self.push_group(Group { edits: vec![Edit { at: from, removed, inserted: new, runs }], before, after });
        (hits.len(), true)
    }

    /// Whether every match known is what a fresh search finds (for [`Ui::check_text_field`]).
    pub(super) fn check_find(&self) -> Result<(), String> {
        let Some(f) = self.find.as_deref() else { return Ok(()) };
        match &f.hits {
            Hits::Lines(v) => {
                if v.len() != self.lines.len() {
                    return Err(format!("{} lines of matches for {}", v.len(), self.lines.len()));
                }
                for (l, (known, line)) in v.iter().zip(&self.lines).enumerate() {
                    let Some(known) = known else { continue };
                    let fresh: Vec<_> = f.query.find(line).map(|r| (r.start as u32, r.end as u32)).collect();
                    if **known != *fresh {
                        return Err(format!("line {l}'s matches are {known:?}, not {fresh:?}"));
                    }
                }
            }
            Hits::Whole(Some(v)) => {
                let fresh: Vec<_> = f.query.find(self.text()).map(|r| (r.start, r.end)).collect();
                if *v != fresh {
                    return Err(format!("the matches are {v:?}, not {fresh:?}"));
                }
            }
            Hits::Whole(None) => {}
        }
        Ok(())
    }
}

impl Ui {
    /// Look for `query` in a text input or text area: every match is underlaid with the theme's
    /// [`find_match`](super::super::Theme::find_match) colour, and the one selected with
    /// [`find_current`](super::super::Theme::find_current), whether or not the field has the focus, and they follow the
    /// text as it is edited or set anew. An empty `query` ends it. Text matches as [`unicode::find`] says: whatever the
    /// case and however accents were typed, between grapheme clusters, left to right without overlapping; `query` is
    /// cleaned as typed text is, and in a text area may hold line breaks. The selection stays: go to a match with
    /// [`Ui::find_next`]. Lines are searched as they show (and all of them when [`Ui::find_status`] counts).
    ///
    /// ```
    /// use brightkiln::ui::{FindOptions, FindStatus, Ui};
    ///
    /// let mut ui = Ui::new(300, 200);
    /// let area = ui.add_text_area(ui.root(), "One stone, one road.\nSTONES").unwrap();
    /// ui.set_text_selection(area, 0, 0).unwrap();
    /// ui.set_find(area, "stone", FindOptions::default()).unwrap();
    /// assert!(ui.find_next(area, true).unwrap());
    /// assert_eq!(ui.text_selection(area), Some((4, 9)));
    /// assert_eq!(ui.find_status(area), Some(FindStatus { current: 1, count: 2 }));
    /// assert!(ui.replace_match(area, "brick").unwrap()); // and on to the next
    /// assert_eq!(ui.selected_text(area).as_deref(), Some("STONE"));
    /// assert_eq!(ui.replace_all(area, "Brick", false).unwrap(), 1);
    /// assert_eq!(ui.text(area), Some("One brick, one road.\nBrickS"));
    /// ui.undo(area).unwrap(); // all of them, one step
    /// ```
    pub fn set_find(&mut self, id: WidgetId, query: &str, options: FindOptions) -> Result<(), UiError> {
        let e = self.editor_or(id)?;
        let q = e.clean(query);
        if e.find.as_ref().is_some_and(|f| f.text == q && f.options == options) {
            return Ok(());
        }
        e.find = (!q.is_empty()).then(|| Box::new(Find::new(q, options, e.lines.len())));
        self.draw_dirty = true;
        Ok(())
    }

    /// What [`Ui::set_find`] looks for in a text input or text area, if anything.
    pub fn find_query(&self, id: WidgetId) -> Option<(&str, FindOptions)> {
        self.editor(id)?.find.as_ref().map(|f| (f.text.as_str(), f.options))
    }

    /// Select the next match of [`Ui::set_find`]'s query and scroll to it: the first after the selection when that
    /// is a match, else the first from the selection's start on (so a longer query goes on from the match it has);
    /// with `forward` false the last before it. Goes round at the text's ends. Whether there is a match. Queues nothing.
    pub fn find_next(&mut self, id: WidgetId, forward: bool) -> Result<bool, UiError> {
        let found = self.editor_or(id)?.find_next(forward);
        self.edited(id, false, false);
        Ok(found)
    }

    /// How many matches [`Ui::set_find`]'s query has and which one is selected (both 0 without a query). Searches
    /// the lines not searched since they changed; `None` for other widgets.
    pub fn find_status(&mut self, id: WidgetId) -> Option<FindStatus> {
        self.editor_mut(id).map(TextEditor::find_status)
    }

    /// Replace the match selected by `with` and select the next one ([`Ui::find_next`]): one undo step. When the
    /// selection is not a match, only goes to the next. Whether it replaced: not when `with` would take the text past
    /// [`Ui::set_max_chars`] either (it is never cut short; the selection then stays). `with` is cleaned as typed text
    /// is; in a rich text area it takes the style and link of the match's first character. Queues nothing.
    pub fn replace_match(&mut self, id: WidgetId, with: &str) -> Result<bool, UiError> {
        let now = self.time;
        let e = self.editor_or(id)?;
        let done = match e.replace_match(with, now) {
            Some(changed) => Some(changed),
            None => {
                if !e.on_hit() {
                    e.find_next(true);
                }
                None
            }
        };
        self.edited(id, done == Some(true), false);
        Ok(done.is_some())
    }

    /// Replace every match of [`Ui::set_find`]'s query by `with` (as [`Ui::replace_match`] puts it in) as one undo
    /// step, with `in_selection` only those wholly inside the selection: how many. Stops before the first that would
    /// take the text past [`Ui::set_max_chars`]. The new text is not searched again; the selection stays on the text it
    /// was on, and the view does not scroll to it. Queues nothing.
    pub fn replace_all(&mut self, id: WidgetId, with: &str, in_selection: bool) -> Result<usize, UiError> {
        let (n, changed) = self.editor_or(id)?.replace_all(with, in_selection);
        self.edited(id, changed, false);
        Ok(n)
    }
}

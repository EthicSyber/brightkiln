//! Rich text areas (0.36): a text area's runs of flat styles and tags, one list per line, and the calls that set,
//! style and read them.
//!
//! A rich area keeps, beside each line's text, runs covering it (a length, a flat style and a tag; an empty line has
//! none), neighbours differing in style or tag. Flat styles sit directly under the area's root style
//! ([`crate::text::flat`]): rich text given to the area is folded into them, and read back flat. Edits splice the
//! runs with the text, typed text taking the style it inherits ([`TextEditor::inherit_at`]); undo steps keep
//! the runs they removed and inserted, and a style change is a step replacing text with itself in new runs.

use super::*;
use crate::text::flat::{self, FlatSpan};
use crate::text::{Computed, RichText, Style};

/// A piece of a line with one flat style and one tag (0: no link).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Run {
    pub len: usize,
    pub style: Arc<Style>,
    pub tag: u64,
}

/// Runs of some text, one list per line (one more than its line breaks).
pub(super) type RunLines = Vec<Vec<Run>>;

/// How text put in by an edit is styled.
pub(super) enum Ins {
    /// No style (a plain area's text, or an undo step from before the area was rich).
    Plain,
    /// These runs.
    Given(RunLines),
}

/// A rich area's styling.
#[derive(Clone, Debug)]
pub(super) struct Rich {
    /// The root style its rich text was given with (under the UI's font, size and colour).
    pub root: Style,
    pub runs: RunLines,
    /// The style the next typed text takes at this caret position (set by styling an empty selection).
    pub typing: Option<(usize, Arc<Style>)>,
    /// The rich text read back, made when asked.
    pub out: OnceCell<RichText>,
    /// How links were last laid out: the theme's link colours and the tag under the pointer (0.36 2b2b).
    pub links: (Color, Color, u64),
    /// The root's decoration is each run's own unless the run sets one, rather than drawn across them all, so a run
    /// can be without it (0.36 3b2: the editor app's Text dialog).
    pub own_lines: bool,
}

/// The runs of the text a rich area last copied, kept by the `Ui` beside the text it put on the clipboard (0.36
/// 2b2b): a paste of that same text into a rich area brings them along.
#[derive(Clone, Debug)]
pub(in crate::ui) struct ClipRuns(pub(super) RunLines);

/// A rich area's root style: the UI's (font, size, colour) with `own` over it, and a line height that is a factor
/// of the font size (the UI's line height over its size) unless `own` sets one, so larger text gets taller rows.
pub(super) fn area_root_style(own: &Style, ctx: &geo::Ctx) -> Style {
    let mut root = crate::ui::label::ui_root_over(own, ctx.font, ctx.px, ctx.lh);
    if own.line_height.is_none() && ctx.px > 0.0 {
        root.line_height = Some(crate::text::LineHeight::Number(ctx.lh as f32 / ctx.px));
    }
    root
}

/// No link colours yet (lines are laid out again once they are known).
const NO_LINKS: (Color, Color, u64) = (Color { r: 0, g: 0, b: 0, a: 0 }, Color { r: 0, g: 0, b: 0, a: 0 }, 0);

fn rgba(c: Color) -> crate::text::Rgba {
    [c.r, c.g, c.b, c.a].map(|v| f32::from(v) / 255.0)
}

fn plain() -> Arc<Style> {
    Arc::new(Style::new())
}

/// Add a run at the end of a line's runs, joining the last when they match (empty runs are dropped).
fn push_run(v: &mut Vec<Run>, r: Run) {
    if r.len == 0 {
        return;
    }
    if let Some(last) = v.last_mut() {
        if last.tag == r.tag && (Arc::ptr_eq(&last.style, &r.style) || *last.style == *r.style) {
            last.len += r.len;
            return;
        }
    }
    v.push(r);
}

/// Bytes `a..b` of a line's runs.
fn cut(runs: &[Run], a: usize, b: usize) -> Vec<Run> {
    let mut out = Vec::new();
    let mut at = 0usize;
    for r in runs {
        let (s, e) = (at.max(a), (at + r.len).min(b));
        if s < e {
            push_run(&mut out, Run { len: e - s, style: r.style.clone(), tag: r.tag });
        }
        at += r.len;
        if at >= b {
            break;
        }
    }
    out
}

fn concat(mut a: Vec<Run>, b: Vec<Run>) -> Vec<Run> {
    for r in b {
        push_run(&mut a, r);
    }
    a
}

/// `text`'s runs, all in one style and tag.
pub(super) fn runs_for(text: &str, style: &Arc<Style>, tag: u64) -> RunLines {
    text.split('\n')
        .map(|l| if l.is_empty() { Vec::new() } else { vec![Run { len: l.len(), style: style.clone(), tag }] })
        .collect()
}

/// `b`'s runs after `a`'s (the text of `b` following the text of `a`).
pub(super) fn join(a: &mut RunLines, b: RunLines) {
    let mut b = b.into_iter();
    if let (Some(last), Some(first)) = (a.last_mut(), b.next()) {
        let l = std::mem::take(last);
        *last = concat(l, first);
    }
    a.extend(b);
}

/// The run holding byte `b` of a line (`b` < the line's length).
fn run_at(line: &[Run], b: usize) -> Option<&Run> {
    let mut at = 0usize;
    line.iter().find(|r| {
        at += r.len;
        b < at
    })
}

impl TextEditor {
    pub(super) fn is_rich(&self) -> bool {
        self.rich.is_some()
    }

    /// The style and tag text put in at `a..b` takes: the pending typing style at the caret if any; else the style
    /// of the character before `a` (a line break skipped: the end of the line before an empty one), at a line's
    /// start the character after the edit's end, at the text's start its first character's; plain for empty text.
    /// The tag only inside a link (its characters on both sides), never at its edges.
    pub(super) fn inherit_at(&self, a: usize, b: usize) -> (Arc<Style>, u64) {
        let Some(r) = &self.rich else { return (plain(), 0) };
        if let Some((pos, st)) = &r.typing {
            if *pos == a && a == b && a == self.caret {
                return (st.clone(), 0);
            }
        }
        let ((l0, c0), (l1, c1)) = (self.lc(a), self.lc(b));
        let before = (c0 > 0).then(|| run_at(&r.runs[l0], c0 - 1)).flatten();
        let after = (c1 < self.lines[l1].len()).then(|| run_at(&r.runs[l1], c1)).flatten();
        let style = match (before, after) {
            (Some(x), _) => x.style.clone(),
            (None, Some(y)) => y.style.clone(),
            (None, None) => {
                // An empty line (after the edit): the end of the nearest line before with text.
                let prev = (0..l0).rev().find_map(|l| r.runs[l].last());
                prev.map_or_else(plain, |x| x.style.clone())
            }
        };
        let tag = match (before, after) {
            (Some(x), Some(y)) if x.tag != 0 && x.tag == y.tag => x.tag,
            _ => 0,
        };
        (style, tag)
    }

    /// Splice the runs for an edit of `a..b` (lines `l0..=l1` becoming `n` lines) putting in `text` styled by
    /// `ins`; the runs taken out. Called before the lines change.
    pub(super) fn splice_runs(&mut self, a: usize, b: usize, text: &str, ins: Ins) -> Option<RunLines> {
        let ((l0, c0), (l1, c1)) = (self.lc(a), self.lc(b));
        let r = self.rich.as_mut()?;
        r.out = OnceCell::new();
        let mut removed: RunLines = Vec::with_capacity(l1 - l0 + 1);
        for l in l0..=l1 {
            let (s, e) = (if l == l0 { c0 } else { 0 }, if l == l1 { c1 } else { usize::MAX });
            removed.push(cut(&r.runs[l], s, e));
        }
        let mut new = match ins {
            Ins::Given(g) => g,
            Ins::Plain => runs_for(text, &plain(), 0),
        };
        let head = cut(&r.runs[l0], 0, c0);
        let tail = cut(&r.runs[l1], c1, usize::MAX);
        let first = std::mem::take(&mut new[0]);
        new[0] = concat(head, first);
        let last = new.len() - 1;
        let l = std::mem::take(&mut new[last]);
        new[last] = concat(l, tail);
        r.runs.splice(l0..=l1, new);
        Some(removed)
    }

    /// The runs of `a..b`.
    pub(super) fn runs_of(&self, a: usize, b: usize) -> RunLines {
        let Some(r) = &self.rich else { return runs_for(&self.slice(a, b), &plain(), 0) };
        let ((l0, c0), (l1, c1)) = (self.lc(a), self.lc(b));
        (l0..=l1)
            .map(|l| cut(&r.runs[l], if l == l0 { c0 } else { 0 }, if l == l1 { c1 } else { usize::MAX }))
            .collect()
    }

    /// Make the area rich (keeping its text, unstyled) if it is not.
    fn make_rich(&mut self) {
        if self.rich.is_none() {
            let runs = self.lines.iter().map(|l| runs_for(l, &plain(), 0).remove(0)).collect();
            self.rich = Some(Box::new(Rich {
                root: Style::new(),
                runs,
                typing: None,
                out: OnceCell::new(),
                links: NO_LINKS,
                own_lines: false,
            }));
        }
    }

    /// Restyle `a..b` run by run with `f` as one undo step (the selection kept). Whether anything changed.
    fn restyle(&mut self, a: usize, b: usize, f: &mut dyn FnMut(&Run) -> Run) -> bool {
        self.make_rich();
        let old = self.runs_of(a, b);
        let new: RunLines = old
            .iter()
            .map(|line| {
                let mut v = Vec::with_capacity(line.len());
                for r in line {
                    push_run(&mut v, f(r));
                }
                v
            })
            .collect();
        if old == new {
            return false;
        }
        let text = self.slice(a, b);
        let sel = (self.anchor, self.caret);
        self.raw_replace(a, b, &text, Ins::Given(new.clone()));
        (self.anchor, self.caret) = sel;
        self.redo.clear();
        self.merge = None;
        self.push_group(Group {
            edits: vec![Edit { at: a, removed: text.clone(), inserted: text, runs: Some(Box::new((old, new))) }],
            before: sel,
            after: sel,
        });
        true
    }

    /// Take rich text: its text (cleaned and limited as typed text is) and its spans folded into flat runs under its
    /// root, whose computed style is `root`. The caret goes to the end; the history is cleared.
    pub(super) fn set_rich(&mut self, rich: &RichText, root: &Computed) {
        let spans = flat::flat_spans(rich, root);
        let src = rich.text();
        let mut text = String::with_capacity(src.len());
        let mut runs: RunLines = vec![Vec::new()];
        let mut chars = 0usize;
        let mut si = 0usize;
        let mut it = src.char_indices().peekable();
        let span_of = |si: &mut usize, i: usize| -> Option<&FlatSpan> {
            while *si < spans.len() && spans[*si].range.end <= i {
                *si += 1;
            }
            spans.get(*si)
        };
        while let Some((i, c)) = it.next() {
            if self.max_chars.is_some_and(|m| chars >= m) {
                break;
            }
            let c = match c {
                '\r' => {
                    if it.peek().is_some_and(|&(_, n)| n == '\n') {
                        continue; // "\r\n": the "\n" is the line break
                    }
                    '\n'
                }
                c if c == '\n' || c == '\t' => c,
                c if c.is_control() => continue,
                c => c,
            };
            chars += 1;
            if c == '\n' {
                text.push('\n');
                runs.push(Vec::new());
                continue;
            }
            text.push(c);
            let (style, tag) = span_of(&mut si, i).map_or_else(|| (plain(), 0), |s| (s.style.clone(), s.tag));
            let line = runs.last_mut().expect("one line or more");
            push_run(line, Run { len: c.len_utf8(), style, tag });
        }
        self.rich = None;
        self.set(&text);
        self.rich = Some(Box::new(Rich {
            root: rich.root().clone(),
            runs,
            typing: None,
            out: OnceCell::new(),
            links: NO_LINKS,
            own_lines: false,
        }));
    }

    /// The area's text read back as rich text (see [`Ui::rich_text`]): one span per styled run, inside one tagged
    /// span per link (a link going on across a line break stays one).
    pub(super) fn rich_out(&self) -> Option<&RichText> {
        let r = self.rich.as_ref()?;
        Some(r.out.get_or_init(|| {
            let mut out = RichText::new(self.text(), r.root.clone());
            let mut links: Vec<(usize, usize, u64)> = Vec::new();
            let mut styled: Vec<(usize, usize, Arc<Style>)> = Vec::new();
            for (l, line) in r.runs.iter().enumerate() {
                let mut at = self.starts[l];
                for run in line {
                    let (s, e) = (at, at + run.len);
                    at = e;
                    if *run.style != Style::default() {
                        styled.push((s, e, run.style.clone()));
                    }
                    if run.tag == 0 {
                        continue;
                    }
                    match links.last_mut() {
                        Some(last)
                            if last.2 == run.tag && (last.1 == s || (last.1 + 1 == s && s == self.starts[l])) =>
                        {
                            last.1 = e
                        }
                        _ => links.push((s, e, run.tag)),
                    }
                }
            }
            for (s, e, tag) in links {
                let _ = out.push_tagged_span(s..e, Style::new(), tag);
            }
            for (s, e, st) in styled {
                let _ = out.push_span(s..e, (*st).clone());
            }
            out
        }))
    }

    /// Line `l` as rich text over the UI's root (`text`: the line, or the line with a composition of `n` bytes put
    /// in at byte `at`, styled as typed text there).
    pub(super) fn line_rich(&self, ctx: &geo::Ctx, l: usize, text: &str, pre: Option<(usize, usize)>) -> RichText {
        self.line_rich_in(ctx, l, text, pre, None)
    }

    /// [`Self::line_rich`] of bytes `range` of `text` alone (0.36 2b3: a piece of a long line).
    pub(super) fn line_rich_in(
        &self,
        ctx: &geo::Ctx,
        l: usize,
        text: &str,
        pre: Option<(usize, usize)>,
        range: Option<std::ops::Range<usize>>,
    ) -> RichText {
        let piece = range.as_ref().map_or(text, |r| &text[r.clone()]);
        let Some(r) = &self.rich else {
            return RichText::new(piece, crate::ui::label::ui_root(ctx.font, ctx.px, ctx.lh));
        };
        let mut root = area_root_style(&r.root, ctx);
        let lines = flat::own_lines(&r.root).filter(|_| r.own_lines);
        if lines.is_some() {
            root = flat::clear(&root, flat::DECORATION);
        }
        let mut out = RichText::new(piece, root);
        let mut line = r.runs[l].clone();
        if let Some((at, n)) = pre {
            let p = self.starts[l] + at;
            let (st, _) = self.inherit_at(p, p);
            line =
                concat(concat(cut(&line, 0, at), vec![Run { len: n, style: st, tag: 0 }]), cut(&line, at, usize::MAX));
        }
        if let Some(rg) = range {
            line = cut(&line, rg.start, rg.end);
        }
        let mut at = 0usize;
        let (color, hover, hot) = r.links;
        for run in &line {
            let lines = lines.as_ref().filter(|_| run.style.text_decoration_line.is_none());
            if *run.style != Style::default() || run.tag != 0 || lines.is_some() {
                let style = lines.map_or_else(|| (*run.style).clone(), |l| flat::with_lines(&run.style, l, ctx.px));
                let _ = out.push_tagged_span(at..at + run.len, style, run.tag);
            }
            if run.tag != 0 && run.style.color.is_none() {
                // The link's colour: the same range pushed later, inside the run's span.
                let c = if run.tag == hot { hover } else { color };
                let _ = out.push_span(at..at + run.len, Style::new().color(rgba(c)));
            }
            at += run.len;
        }
        out
    }

    /// Lay links out in `links` (the link colour, the hover colour, the tag under the pointer) from now on: the lines
    /// whose links look different are laid out again.
    pub(super) fn relink(&mut self, links: (Color, Color, u64)) {
        let Some(r) = &mut self.rich else { return };
        if r.links == links {
            return;
        }
        let old = std::mem::replace(&mut r.links, links);
        let all = (old.0, old.1) != (links.0, links.1);
        let r = self.rich.as_ref().expect("rich");
        let touched: Vec<usize> = r
            .runs
            .iter()
            .enumerate()
            .filter(|(_, line)| line.iter().any(|x| x.tag != 0 && (all || x.tag == old.2 || x.tag == links.2)))
            .map(|(l, _)| l)
            .collect();
        for l in touched {
            self.rows.drop_layout(l);
        }
    }

    /// The link (its tag) at the caret: its run's, with nothing selected (0.36 2b2b).
    pub(super) fn link_at_caret(&self) -> Option<u64> {
        let r = self.rich.as_ref()?;
        if self.anchor != self.caret {
            return None;
        }
        let (l, c) = self.lc(self.caret);
        run_at(&r.runs[l], c).map(|x| x.tag).filter(|&t| t != 0)
    }

    /// The runs `text` takes when it was `given` with them but went in as `fitted` (cut by the character limit):
    /// cut to it, or `None` when cleaning changed more than its end.
    pub(super) fn fit_runs(given: &RunLines, text: &str, fitted: &str) -> Option<RunLines> {
        if !text.starts_with(fitted) {
            return None;
        }
        Some(fitted.split('\n').zip(given).map(|(piece, line)| cut(line, 0, piece.len())).collect())
    }

    /// The runs' own consistency (for [`TextEditor::check`]).
    pub(super) fn check_runs(&self) -> Result<(), String> {
        let Some(r) = &self.rich else { return Ok(()) };
        if r.runs.len() != self.lines.len() {
            return Err(format!("{} run lines for {} lines", r.runs.len(), self.lines.len()));
        }
        for (l, (runs, line)) in r.runs.iter().zip(&self.lines).enumerate() {
            let mut at = 0usize;
            for (i, run) in runs.iter().enumerate() {
                if run.len == 0 {
                    return Err(format!("line {l}: an empty run"));
                }
                if i > 0 && runs[i - 1].tag == run.tag && *runs[i - 1].style == *run.style {
                    return Err(format!("line {l}: runs {} and {i} match", i - 1));
                }
                at += run.len;
                if at > line.len() || !line.is_char_boundary(at) {
                    return Err(format!("line {l}: a run ends at {at}, inside a character or past {}", line.len()));
                }
            }
            if at != line.len() {
                return Err(format!("line {l}: runs cover {at} of {} bytes", line.len()));
            }
        }
        Ok(())
    }
}

impl Ui {
    /// A text area's root style computed over the UI's (font, size, line height, colour): what its flat styles sit
    /// under. `None` for other widgets.
    fn area_root(&mut self, id: WidgetId) -> Option<Computed> {
        let (e, ctx) = self.editor_ctx(id)?;
        let own = e.rich.as_ref().map(|r| r.root.clone()).unwrap_or_default();
        Some(area_root_style(&own, &ctx).compute(&Computed::default()))
    }

    /// The area `id`'s editor, refusing other widgets (text inputs too).
    fn area_or(&mut self, id: WidgetId) -> Result<&mut TextEditor, UiError> {
        let e = self.editor_or(id)?;
        if !e.multi {
            return Err(UiError::WrongKind);
        }
        Ok(e)
    }

    /// Checks `start..end` for a text area: its editor.
    fn area_range(&mut self, id: WidgetId, start: usize, end: usize) -> Result<&mut TextEditor, UiError> {
        let e = self.area_or(id)?;
        crate::ui::check(start <= end, "a text range is start <= end")?;
        e.check_pos(start)?;
        e.check_pos(end)?;
        Ok(e)
    }

    /// Show rich text in a text area, for [`Ui::set_rich_text`].
    pub(in crate::ui) fn area_set_rich(&mut self, id: WidgetId, rich: &RichText) -> Result<(), UiError> {
        self.area_or(id)?;
        let root = {
            let (_, ctx) = self.editor_ctx(id).ok_or(UiError::WrongKind)?;
            area_root_style(rich.root(), &ctx).compute(&Computed::default())
        };
        let e = self.editor_mut(id).expect("checked above");
        e.set_rich(rich, &root);
        self.edited(id, true, false);
        Ok(())
    }

    /// [`Ui::set_rich_text`] on a text area whose runs each carry the root's decoration unless they set their own
    /// (`Rich::own_lines`; 0.36 3b2). A root size in `em` is not for this call.
    pub(crate) fn set_area_own_lines(&mut self, id: WidgetId, rich: &RichText) -> Result<(), UiError> {
        self.area_set_rich(id, rich)?;
        if let Some(r) = self.editor_mut(id).and_then(|e| e.rich.as_mut()) {
            r.own_lines = true;
        }
        Ok(())
    }

    /// The flat styles in bytes `start..end` of a text area, each once, as [`Ui::text_style_at`] takes them: with
    /// `start == end`, the one text typed there would take. None for other widgets or an invalid range.
    pub(crate) fn area_styles(&mut self, id: WidgetId, start: usize, end: usize) -> Option<Vec<Arc<Style>>> {
        self.area_range(id, start, end).ok()?;
        let e = self.editor(id)?;
        if start == end {
            return Some(vec![e.inherit_at(start, end).0]);
        }
        let mut v: Vec<Arc<Style>> = Vec::new();
        for r in e.runs_of(start, end).into_iter().flatten() {
            if !v.iter().any(|s| Arc::ptr_eq(s, &r.style) || **s == *r.style) {
                v.push(r.style);
            }
        }
        if v.is_empty() {
            v.push(e.inherit_at(start, start).0); // only line breaks
        }
        Some(v)
    }

    /// Change the flat style of each run of bytes `start..end` of a text area with `f`, as one undo step (none when
    /// nothing changes), or with `start == end` the style the next typed text takes at the caret.
    pub(crate) fn area_restyle(
        &mut self,
        id: WidgetId,
        start: usize,
        end: usize,
        f: &mut dyn FnMut(&Style) -> Style,
    ) -> Result<(), UiError> {
        self.area_range(id, start, end)?;
        let e = self.editor_mut(id).expect("checked above");
        let changed = if start == end {
            e.restyle_typing(start, f);
            false
        } else {
            e.restyle(start, end, &mut |r| {
                let s = f(&r.style);
                let style = if s == *r.style { r.style.clone() } else { Arc::new(s) };
                Run { len: r.len, style, tag: r.tag }
            })
        };
        self.edited(id, changed, false);
        Ok(())
    }

    /// Forget the styles kept beside the clipboard's text: it pastes plain from now on.
    pub(crate) fn drop_rich_clip(&mut self) {
        self.rich_clip = None;
    }

    /// Add a text area showing rich text ([`Ui::add_text_area`], then [`Ui::set_rich_text`]): its spans folded into
    /// flat runs, one style and one tag each, under its root style (which sits over the area's font, size and
    /// colour). Read back ([`Ui::rich_text`]) the text comes flat: one span per run, links as tagged spans around
    /// them, the same look but not the same nesting (see [`crate::text`]'s "Rich text areas" for what folding keeps).
    ///
    /// ```
    /// use brightkiln::text::{FontWeight, RichText, Style};
    /// use brightkiln::ui::Ui;
    ///
    /// let mut ui = Ui::new(300, 200);
    /// let mut rich = RichText::plain("one bold word");
    /// rich.push_span(4..8, Style::new().weight(FontWeight::bold())).unwrap();
    /// let area = ui.add_rich_text_area(ui.root(), &rich).unwrap();
    /// ui.set_text_selection(area, 8, 8).unwrap(); // after "bold"
    /// ui.focus(area).unwrap();
    /// ui.type_text("er"); // takes the style of the character before it
    /// let back = ui.rich_text(area).unwrap();
    /// assert_eq!((back.text(), back.spans()[0].range.clone()), ("one bolder word", 4..10));
    /// ```
    pub fn add_rich_text_area(&mut self, parent: WidgetId, rich: &RichText) -> Result<WidgetId, UiError> {
        let id = self.add_text_area(parent, "")?;
        self.area_set_rich(id, rich)?;
        Ok(id)
    }

    /// Apply `style` to bytes `start..end` of a text area, property by property: what `style` sets replaces what
    /// the text had, what it leaves unset stays (as a span directly under the area's root style: an `em` size is
    /// of the root's size, `bolder` and `lighter` go from the root's weight). An area that was not rich becomes
    /// rich. One undo step (none when nothing changes); the selection stays; queues nothing.
    ///
    /// With `start == end` at the caret, `style` is merged into the style the next typed text takes there (until
    /// the caret moves), as a word processor's Bold does with nothing selected.
    ///
    /// Errors: [`UiError::WrongKind`] for widgets other than text areas; [`UiError::InvalidValue`] unless
    /// `start <= end <= ` [`Ui::text_len`], both on character boundaries.
    ///
    /// ```
    /// use brightkiln::text::{FontWeight, Style};
    /// use brightkiln::ui::Ui;
    ///
    /// let mut ui = Ui::new(300, 200);
    /// let area = ui.add_text_area(ui.root(), "plain and bold").unwrap();
    /// ui.apply_text_style(area, 10, 14, &Style::new().weight(FontWeight::bold())).unwrap();
    /// let at = ui.text_style_at(area, 10, 14).unwrap();
    /// assert_eq!(at.font_weight, Some(FontWeight::Absolute(700.0)));
    /// assert_eq!(ui.text_style_at(area, 0, 14).unwrap().font_weight, None); // mixed
    /// ui.undo(area).unwrap();
    /// assert_eq!(ui.text_style_at(area, 10, 14).unwrap().font_weight, Some(FontWeight::Absolute(400.0)));
    /// ```
    pub fn apply_text_style(&mut self, id: WidgetId, start: usize, end: usize, style: &Style) -> Result<(), UiError> {
        self.area_range(id, start, end)?;
        let root = self.area_root(id).ok_or(UiError::WrongKind)?;
        let e = self.editor_mut(id).expect("checked above");
        let changed = if start == end {
            e.restyle_typing(start, &mut |s| flat::apply(s, style, &root));
            false
        } else {
            let mut memo: Vec<(Arc<Style>, Arc<Style>)> = Vec::new();
            e.restyle(start, end, &mut |r| {
                let style = match memo.iter().find(|(a, _)| Arc::ptr_eq(a, &r.style)) {
                    Some((_, b)) => b.clone(),
                    None => {
                        let b = Arc::new(flat::apply(&r.style, style, &root));
                        memo.push((r.style.clone(), b.clone()));
                        b
                    }
                };
                Run { len: r.len, style, tag: r.tag }
            })
        };
        self.edited(id, changed, false);
        Ok(())
    }

    /// [`Ui::apply_text_style`] on a text area's selection (with nothing selected, on the style the next typed text
    /// takes at the caret).
    pub fn style_selection(&mut self, id: WidgetId, style: &Style) -> Result<(), UiError> {
        let (a, b) = self.area_or(id)?.sel();
        self.apply_text_style(id, a, b, style)
    }

    /// Take properties off bytes `start..end` of a text area, back to its root style's: `properties` are CSS
    /// property names (`font` and `text-decoration` name all of theirs), none for every property. Links stay
    /// ([`Ui::set_text_link`]). One undo step (none when nothing changes); with `start == end` at the caret, on the
    /// style the next typed text takes there.
    ///
    /// Errors: as [`Ui::apply_text_style`], and [`UiError::InvalidValue`] for a name that is not one of the
    /// properties a style has.
    pub fn clear_text_style(
        &mut self,
        id: WidgetId,
        start: usize,
        end: usize,
        properties: &[&str],
    ) -> Result<(), UiError> {
        self.area_range(id, start, end)?;
        let mask = if properties.is_empty() {
            u16::MAX
        } else {
            flat::property_mask(properties.iter().copied())
                .ok_or(UiError::InvalidValue("a property to clear is one a style has, such as font-weight or color"))?
        };
        let e = self.editor_mut(id).expect("checked above");
        let changed = if start == end {
            e.restyle_typing(start, &mut |s| flat::clear(s, mask));
            false
        } else {
            e.restyle(start, end, &mut |r| {
                let s = flat::clear(&r.style, mask);
                let style = if s == *r.style { r.style.clone() } else { Arc::new(s) };
                Run { len: r.len, style, tag: r.tag }
            })
        };
        self.edited(id, changed, false);
        Ok(())
    }

    /// Make bytes `start..end` of a text area a link with `tag` (a number of the program's own, as
    /// [`RichText::push_tagged_span`] takes it), or no link with 0, as one undo step. Links show and open in 0.36's
    /// 2b2b. Errors: as [`Ui::apply_text_style`].
    pub fn set_text_link(&mut self, id: WidgetId, start: usize, end: usize, tag: u64) -> Result<(), UiError> {
        let e = self.area_range(id, start, end)?;
        let changed = start < end && e.restyle(start, end, &mut |r| Run { len: r.len, style: r.style.clone(), tag });
        self.edited(id, changed, false);
        Ok(())
    }

    /// The style of bytes `start..end` of a text area, for a toolbar: every property set to its value there,
    /// resolved (the root's and the UI's included: `font-weight: 400`, the font size in pixels, the theme's text
    /// colour), and unset where the range's text differs in it. With `start == end`, the style text typed there
    /// would take. `None` for other widgets or an invalid range.
    pub fn text_style_at(&mut self, id: WidgetId, start: usize, end: usize) -> Option<Style> {
        let text = self.node(id).ok().map(|n| n.style.unwrap_or(self.theme.text_input).normal.text)?;
        let rgba = [text.r, text.g, text.b, text.a].map(|v| f32::from(v) / 255.0);
        self.area_range(id, start, end).ok()?;
        let root = self.area_root(id)?;
        let styles = self.area_styles(id, start, end)?;
        let mut out: Option<Style> = None;
        for s in styles {
            let rep = flat::report(&s.compute(&root), rgba);
            out = Some(match out {
                None => rep,
                Some(o) => flat::common(&o, &rep),
            });
        }
        out
    }
}

impl TextEditor {
    /// Change the style the next typed text takes at `pos` (only at the caret with nothing selected).
    fn restyle_typing(&mut self, pos: usize, f: &mut dyn FnMut(&Style) -> Style) {
        if pos != self.caret || self.anchor != self.caret {
            return;
        }
        self.make_rich();
        let (st, _) = self.inherit_at(pos, pos);
        let new = Arc::new(f(&st));
        if let Some(r) = &mut self.rich {
            r.typing = Some((pos, new));
        }
    }
}

impl Ui {
    /// Whether Ctrl (Command on a Mac) is held, as of the last key: what makes a text area's links open (0.36 2b2b).
    pub(in crate::ui) fn link_mod(&self) -> bool {
        let held = if self.menus.platform == crate::ui::Platform::Mac { Mods::SUPER } else { Mods::CTRL };
        self.mods.contains(held)
    }

    /// The link (its tag) under window pixel (x, y) of an enabled rich text area, as last laid out (0.36 2b2b).
    pub(in crate::ui) fn area_link_at(&self, id: WidgetId, x: i32, y: i32) -> Option<u64> {
        let n = self.node(id).ok()?;
        let Content::Text(e) = &n.content else { return None };
        if !e.multi || !e.is_rich() || !self.enabled_here(id) {
            return None;
        }
        let view = e.geo.view;
        if !contains(crate::ui::intersect(view, n.clip), x, y) {
            return None;
        }
        let s = self.scale;
        let (ox, oy) = ((e.scroll.offset[0] * s).round() as i32, (e.scroll.offset[1] * s).round() as i32);
        e.link_at(i64::from(y - view.y) + i64::from(oy), x - view.x + ox)
    }

    /// The link at a text area's caret (0.36 2b2b).
    pub(in crate::ui) fn area_link_at_caret(&self, id: WidgetId) -> Option<u64> {
        self.editor(id).filter(|e| e.multi).and_then(TextEditor::link_at_caret)
    }

    /// A rich text area's text read back ([`Ui::rich_text`]).
    pub(in crate::ui) fn text_area_rich(&self, id: WidgetId) -> Option<&RichText> {
        self.editor(id).and_then(TextEditor::rich_out)
    }
}

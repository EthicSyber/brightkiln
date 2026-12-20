//! Text editing behind text inputs (one line) and text areas (many lines): one editor with a selection, undo and
//! redo, a clipboard hook and IME composition, and how it is laid out, drawn and driven by keys and the pointer.
//!
//! Positions are byte offsets into the whole text (UTF-8; a line break is one byte), as the text engine counts.
//! The buffer keeps one `String` per line with cached line starts (in bytes and in characters, for callers that
//! count characters), so an edit touches only its own lines. Lines are laid out by the
//! text engine, one layout per line (`text_geo.rs`): only the lines that show are laid out and drawn (with wrapping
//! on, every line is laid out once and its row starts kept until it is edited or the width changes).

#[path = "text_find.rs"]
mod finding;
#[path = "text_geo.rs"]
mod geo;
#[path = "text_rich.rs"]
mod rich;

pub use finding::FindStatus;
pub use geo::set_text_chunks;
use geo::{Ctx, Lines};
pub(super) use rich::ClipRuns;
use rich::{Ins, Rich, RunLines};
use std::cell::OnceCell;
use std::collections::VecDeque;
use std::sync::Arc;

use super::panels::{Drag, Part, PartKind, ScrollState};
use super::{contains, Content, DrawCmd, FontId, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind};
use crate::actions::Mods;
use crate::surface::{Color, Rect};
use crate::text::{Affinity, Align};
use crate::unicode;

/// Where copied and cut text goes and pasted text comes from ([`Ui::set_clipboard`]). The default keeps a string
/// inside the `Ui`; an app connects the system clipboard by giving its own. It carries plain text: what a rich text
/// area copies, the `Ui` keeps the styles and links of beside it (0.36), and a paste of that same text into a rich
/// text area brings them along (Ctrl+Shift+V pastes plain).
///
/// ```
/// use brightkiln::ui::{Clipboard, Ui};
/// struct Shared(std::sync::Arc<std::sync::Mutex<String>>);
/// impl Clipboard for Shared {
///     fn get(&mut self) -> Option<String> {
///         Some(self.0.lock().unwrap().clone())
///     }
///     fn set(&mut self, text: &str) {
///         *self.0.lock().unwrap() = text.to_string();
///     }
/// }
/// let board = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
/// let mut ui = Ui::new(300, 100);
/// ui.set_clipboard(Box::new(Shared(board.clone())));
/// let t = ui.add_text_input(ui.root(), "copy me").unwrap();
/// ui.focus(t).unwrap();
/// ui.key(brightkiln::keys::BK_K_A, true, brightkiln::actions::Mods::CTRL);
/// ui.key(brightkiln::keys::BK_K_C, true, brightkiln::actions::Mods::CTRL);
/// assert_eq!(*board.lock().unwrap(), "copy me");
/// ```
pub trait Clipboard: Send {
    /// The text on the clipboard, if any.
    fn get(&mut self) -> Option<String>;
    /// Put `text` on the clipboard.
    fn set(&mut self, text: &str);
}

/// The default clipboard: a string kept in the `Ui`.
#[derive(Default)]
pub(super) struct LocalClipboard(Option<String>);

impl Clipboard for LocalClipboard {
    fn get(&mut self) -> Option<String> {
        self.0.clone()
    }

    fn set(&mut self, text: &str) {
        self.0 = Some(text.to_string());
    }
}

const DEFAULT_UNDO_LIMIT: usize = 1000;
/// Seconds of step time without typing that end an undo group.
const MERGE_PAUSE: f64 = 1.0;
/// Seconds within which presses count as a double or triple click.
const MULTI_CLICK: f64 = 0.5;
/// How far (physical pixels) apart the presses of a double click may be.
const MULTI_CLICK_SLOP: i32 = 4;

/// The caret's width in physical pixels.
pub(super) fn caret_width(theme: &super::Theme, scale: f32) -> i32 {
    ((theme.caret_width * scale).round() as i32).max(1)
}

/// Seconds the caret shows for after typing or moving, before it blinks.
const CARET_HOLD: f64 = 0.5;
/// A text area's `Fit` height, in lines.
pub(super) const AREA_FIT_LINES: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Typing,
    Deleting,
    /// A paste, cut, IME commit or call: always a group of its own.
    Own,
}

/// One change: at `at`, `removed` gave way to `inserted`; in a rich text area, with the runs of each (removed,
/// inserted; `None` for unstyled text).
#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
    runs: Option<Box<(RunLines, RunLines)>>,
}

/// What one undo step takes back, with the selection (anchor, caret) before and after.
#[derive(Clone, Debug)]
struct Group {
    edits: Vec<Edit>,
    before: (usize, usize),
    after: (usize, usize),
}

/// The typing or deleting that the next edit may join.
#[derive(Clone, Copy, Debug)]
struct Merge {
    kind: EditKind,
    time: f64,
    caret: usize,
}

/// Layout facts, in physical pixels: the font, size and line height the layouts were made with, the wrap width,
/// the alignment and the box the text shows through.
#[derive(Clone, Copy, Debug)]
struct Geo {
    font: u32,
    px: f32,
    lh: i32,
    wrap_w: i32,
    align: Align,
    view: Rect,
}

/// A text input's or text area's text and editing state.
#[derive(Clone, Debug)]
pub(super) struct TextEditor {
    pub multi: bool,
    lines: Vec<String>,
    /// Where each line starts (bytes before it, line breaks included).
    starts: Vec<usize>,
    /// Where each line starts in characters (for [`Ui::text_bytes_to_chars`] and back).
    cstarts: Vec<usize>,
    /// The text's length in bytes and in characters.
    total: usize,
    chars: usize,
    joined: OnceCell<String>,
    anchor: usize,
    caret: usize,
    max_chars: Option<usize>,
    /// Where (physical pixels from the row start) Up and Down aim, kept across vertical moves.
    goal: Option<i32>,
    undo: VecDeque<Group>,
    redo: Vec<Group>,
    undo_limit: usize,
    merge: Option<Merge>,
    preedit: Option<(String, Option<(usize, usize)>)>,
    wrap: bool,
    /// A text input's horizontal scroll (physical pixels), kept by drawing so the caret shows.
    hscroll: i32,
    /// A text area's scrolling.
    pub scroll: ScrollState,
    /// Scroll a text area so the caret shows at the next layout.
    reveal: bool,
    /// The lines' layouts, widths and rows.
    rows: Lines,
    /// Which side of a wrap point the caret is on.
    affinity: Affinity,
    /// How lines sit in a text area (or a text input) that is wider than them.
    pub(super) align: Align,
    /// The caret's width (physical pixels) at the last draw.
    caret_w: i32,
    geo: Geo,
    caret_rect: Option<Rect>,
    /// Tab queues `Complete` instead of moving the focus (text inputs; 0.34).
    pub completes: bool,
    /// After a double or triple click: the word or line it selected, which drag-selecting extends by words or
    /// lines (`true`: lines).
    unit: Option<(bool, usize, usize)>,
    /// Text shown while the field is empty, and its layout with what it was made for.
    placeholder: String,
    ph_lay: Option<(PhKey, Arc<crate::text::Layout>)>,
    /// A rich text area's runs (0.36; `None` for plain text).
    rich: Option<Box<Rich>>,
    /// Counts the changes to the text (for the find bar).
    edits: u64,
    /// What [`Ui::set_find`] looks for, and where it is.
    find: Option<Box<finding::Find>>,
}

/// What a placeholder's layout was made for: font, size (bits), line height, wrap width (`None`: no wrapping),
/// alignment.
type PhKey = (u32, u32, i32, Option<i32>, Align);

/// What a word segment is, for word moves and double clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SegKind {
    White,
    Word,
    Other,
}

fn seg_kind(seg: &str) -> SegKind {
    if seg.chars().all(char::is_whitespace) {
        SegKind::White
    } else if unicode::is_word_like(seg) {
        SegKind::Word
    } else {
        SegKind::Other
    }
}

/// Code points that make Backspace remove their whole cluster: ZWJ, the keycap mark, variation selectors, skin
/// tones, regional indicators and tags.
fn goes_whole(c: char) -> bool {
    matches!(c, '\u{200D}' | '\u{20E3}' | '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}'
        | '\u{1F3FB}'..='\u{1F3FF}' | '\u{1F1E6}'..='\u{1F1FF}' | '\u{E0020}'..='\u{E007F}')
}

/// Where a word move right from byte `b` of `line` ends: white space skipped, then a word, or a run of other
/// segments; `None` when only white space is left.
fn word_end(line: &str, mut b: usize) -> Option<usize> {
    while b < line.len() {
        let e = unicode::next_word_boundary(line, b);
        match seg_kind(&line[b..e]) {
            SegKind::White => b = e,
            SegKind::Word => return Some(e),
            SegKind::Other => {
                let mut q = e;
                while q < line.len() {
                    let n = unicode::next_word_boundary(line, q);
                    if seg_kind(&line[q..n]) != SegKind::Other {
                        break;
                    }
                    q = n;
                }
                return Some(q);
            }
        }
    }
    None
}

/// Where a word move left from byte `b` of `line` ends ([`word_end`] going left).
fn word_start(line: &str, mut b: usize) -> Option<usize> {
    while b > 0 {
        let p = unicode::prev_word_boundary(line, b);
        match seg_kind(&line[p..b]) {
            SegKind::White => b = p,
            SegKind::Word => return Some(p),
            SegKind::Other => {
                let mut q = p;
                while q > 0 {
                    let n = unicode::prev_word_boundary(line, q);
                    if seg_kind(&line[n..q]) != SegKind::Other {
                        break;
                    }
                    q = n;
                }
                return Some(q);
            }
        }
    }
    None
}

impl TextEditor {
    pub fn new(multi: bool, text: &str) -> Self {
        let mut e = Self {
            multi,
            lines: vec![String::new()],
            starts: vec![0],
            cstarts: vec![0],
            total: 0,
            chars: 0,
            joined: OnceCell::new(),
            anchor: 0,
            caret: 0,
            max_chars: None,
            goal: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
            undo_limit: DEFAULT_UNDO_LIMIT,
            merge: None,
            preedit: None,
            wrap: false,
            hscroll: 0,
            scroll: ScrollState { axes: [true, true], ..ScrollState::default() },
            reveal: false,
            rows: Lines::new(1),
            affinity: Affinity::Downstream,
            align: Align::Start,
            caret_w: 1,
            geo: Geo { font: 0, px: 0.0, lh: 1, wrap_w: 0, align: Align::Start, view: Rect { x: 0, y: 0, w: 0, h: 0 } },
            caret_rect: None,
            completes: false,
            unit: None,
            placeholder: String::new(),
            ph_lay: None,
            rich: None,
            edits: 0,
            find: None,
        };
        e.set(text);
        e
    }

    /// Replace the whole text (cleaned and limited), caret at the end, history cleared (a rich area stays rich,
    /// its text unstyled).
    pub fn set(&mut self, text: &str) {
        let t = self.fit(0, self.total, text);
        self.raw_replace(0, self.total, &t, Ins::Plain);
        if let Some(r) = &mut self.rich {
            r.typing = None;
        }
        (self.anchor, self.caret) = (self.total, self.total);
        self.undo.clear();
        self.redo.clear();
        (self.merge, self.goal, self.preedit) = (None, None, None);
        self.reveal = true;
    }

    pub fn text(&self) -> &str {
        self.joined.get_or_init(|| self.lines.join("\n"))
    }

    /// Typed or pasted text as this editor takes it: control characters dropped (a text area keeps line breaks,
    /// turning "\r\n" and "\r" into "\n").
    fn clean(&self, s: &str) -> String {
        if self.multi {
            let s = s.replace("\r\n", "\n").replace('\r', "\n");
            s.chars().filter(|&c| c == '\n' || c == '\t' || !c.is_control()).collect()
        } else {
            s.chars().filter(|c| !c.is_control()).collect()
        }
    }

    /// `text` cleaned and cut to what the character limit allows in place of bytes `a..b`.
    fn fit(&self, a: usize, b: usize, text: &str) -> String {
        let t = self.clean(text);
        match self.max_chars {
            Some(m) => {
                let gone = self.slice(a, b).chars().count();
                t.chars().take(m.saturating_sub(self.chars - gone)).collect()
            }
            None => t,
        }
    }

    fn line_len(&self, l: usize) -> usize {
        self.line_end(l) - self.starts[l]
    }

    /// The position at the end of line `l` (before its line break).
    fn line_end(&self, l: usize) -> usize {
        if l + 1 < self.lines.len() {
            self.starts[l + 1] - 1
        } else {
            self.total
        }
    }

    /// `Ok` for a position in the text on a character boundary (a line break is one).
    fn check_pos(&self, pos: usize) -> Result<(), UiError> {
        super::check(pos <= self.total, "a text position is at most the text's length in bytes")?;
        let (l, b) = self.lc(pos);
        super::check(self.lines[l].is_char_boundary(b), "a text position is on a character boundary (in bytes)")
    }

    /// (line, byte in the line) of a position.
    fn lc(&self, pos: usize) -> (usize, usize) {
        let l = self.starts.partition_point(|&s| s <= pos).saturating_sub(1);
        (l, pos - self.starts[l])
    }

    pub fn slice(&self, a: usize, b: usize) -> String {
        let ((l0, c0), (l1, c1)) = (self.lc(a), self.lc(b));
        let (first, last) = (&self.lines[l0], &self.lines[l1]);
        if l0 == l1 {
            return first[c0..c1].to_string();
        }
        let mut out = first[c0..].to_string();
        for line in &self.lines[l0 + 1..l1] {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(&last[..c1]);
        out
    }

    /// Replace `a..b` by `text` (already cleaned), touching only the lines involved, `text` styled by `ins` in a
    /// rich area; the removed text, and its runs in a rich area.
    fn raw_replace(&mut self, a: usize, b: usize, text: &str, ins: Ins) -> (String, Option<RunLines>) {
        let removed = self.slice(a, b);
        let removed_runs = self.splice_runs(a, b, text, ins);
        let ((l0, c0), (l1, c1)) = (self.lc(a), self.lc(b));
        let head = self.lines[l0][..c0].to_string();
        let tail = self.lines[l1][c1..].to_string();
        let mut new: Vec<String> = text.split('\n').map(str::to_string).collect();
        new[0].insert_str(0, &head);
        new.last_mut().expect("split gives one piece or more").push_str(&tail);
        let n = new.len();
        let delta = text.len() as isize - (b - a) as isize;
        let cdelta = text.chars().count() as isize - removed.chars().count() as isize;
        for s in &mut self.starts[l1 + 1..] {
            *s = (*s as isize + delta) as usize;
        }
        for s in &mut self.cstarts[l1 + 1..] {
            *s = (*s as isize + cdelta) as usize;
        }
        let kept = self.keep_chunks((l0, c0), (l1, c1), &new, text);
        self.lines.splice(l0..=l1, new);
        self.rows.splice(l0, l1, n);
        if let Some(f) = &mut self.find {
            f.splice(l0, l1, n);
        }
        self.put_kept(l0, n, kept);
        let (mut s, mut cs) = (self.starts[l0], self.cstarts[l0]);
        let mut add = Vec::with_capacity(n - 1);
        let mut cadd = Vec::with_capacity(n - 1);
        for line in &self.lines[l0..l0 + n - 1] {
            s += line.len() + 1;
            cs += line.chars().count() + 1;
            add.push(s);
            cadd.push(cs);
        }
        self.starts.splice(l0 + 1..=l1, add);
        self.cstarts.splice(l0 + 1..=l1, cadd);
        self.total = (self.total as isize + delta) as usize;
        self.chars = (self.chars as isize + cdelta) as usize;
        self.joined = OnceCell::new();
        self.edits += 1;
        (removed, removed_runs)
    }

    fn sel(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    fn move_to(&mut self, pos: usize, extend: bool) {
        self.caret_line_change(pos);
        self.drop_typing();
        self.caret = pos.min(self.total);
        if !extend {
            self.anchor = self.caret;
        }
        (self.goal, self.merge, self.affinity) = (None, None, Affinity::Downstream);
        self.reveal = true;
    }

    fn select(&mut self, (a, b): (usize, usize)) {
        self.caret_line_change(b);
        self.drop_typing();
        (self.anchor, self.caret) = (a.min(self.total), b.min(self.total));
        (self.goal, self.merge, self.affinity) = (None, None, Affinity::Downstream);
        self.reveal = true;
    }

    /// Forget the style set for the next typed text (the caret moved).
    fn drop_typing(&mut self) {
        if let Some(r) = &mut self.rich {
            r.typing = None;
        }
    }

    /// Add an undo step (the oldest dropped past the limit; none kept with a limit of 0).
    fn push_group(&mut self, g: Group) {
        if self.undo_limit > 0 {
            self.undo.push_back(g);
            while self.undo.len() > self.undo_limit {
                self.undo.pop_front();
            }
        }
    }

    /// While composing, a caret going to another line takes the composition's rows with it.
    fn caret_line_change(&mut self, pos: usize) {
        if self.preedit.is_some() {
            let (from, to) = (self.lc(self.caret).0, self.lc(pos.min(self.total)).0);
            if from != to {
                self.rows.line_stale(from);
                self.rows.line_stale(to);
            }
        }
    }

    /// Replace `a..b` by `text` (cleaned and limited) as an undoable edit; the caret goes after it. Whether the text
    /// changed.
    fn edit(&mut self, a: usize, b: usize, text: &str, kind: EditKind, now: f64) -> bool {
        self.edit_runs(a, b, text, kind, now, None)
    }

    /// [`Self::edit`] putting `text` in with runs of its own (a paste of what a rich area copied), when given and
    /// the area is rich.
    fn edit_runs(
        &mut self,
        a: usize,
        b: usize,
        given: &str,
        kind: EditKind,
        now: f64,
        runs: Option<&RunLines>,
    ) -> bool {
        let text = self.fit(a, b, given);
        if a == b && text.is_empty() {
            return false;
        }
        let before = (self.anchor, self.caret);
        let ins = match (self.is_rich(), runs.and_then(|r| TextEditor::fit_runs(r, given, &text))) {
            (true, Some(r)) => Ins::Given(r),
            (true, None) => {
                let (style, tag) = self.inherit_at(a, b);
                Ins::Given(rich::runs_for(&text, &style, tag))
            }
            (false, _) => Ins::Plain,
        };
        let inserted_runs = match &ins {
            Ins::Given(g) => Some(g.clone()),
            _ => None,
        };
        let (removed, removed_runs) = self.raw_replace(a, b, &text, ins);
        self.drop_typing();
        let runs = removed_runs.zip(inserted_runs).map(Box::new);
        let pos = a + text.len();
        (self.anchor, self.caret, self.goal, self.affinity) = (pos, pos, None, Affinity::Downstream);
        self.reveal = true;
        self.redo.clear();
        let can = self.merge.is_some_and(|m| {
            m.kind == kind
                && kind != EditKind::Own
                && before == (m.caret, m.caret)
                && (0.0..MERGE_PAUSE).contains(&(now - m.time))
        });
        let edit = Edit { at: a, removed, inserted: text, runs };
        let merged = can && self.undo.back_mut().is_some_and(|g| merge_into(g, kind, &edit));
        if merged {
            self.undo.back_mut().expect("merged into it").after = (pos, pos);
        } else {
            self.push_group(Group { edits: vec![edit], before, after: (pos, pos) });
        }
        self.merge = (kind != EditKind::Own).then_some(Merge { kind, time: now, caret: pos });
        true
    }

    fn undo(&mut self) -> bool {
        let Some(g) = self.undo.pop_back() else { return false };
        for e in g.edits.iter().rev() {
            let ins = e.runs.as_ref().map_or(Ins::Plain, |r| Ins::Given(r.0.clone()));
            self.raw_replace(e.at, e.at + e.inserted.len(), &e.removed, ins);
        }
        self.select(g.before);
        self.redo.push(g);
        true
    }

    fn redo(&mut self) -> bool {
        let Some(g) = self.redo.pop() else { return false };
        for e in &g.edits {
            let ins = e.runs.as_ref().map_or(Ins::Plain, |r| Ins::Given(r.1.clone()));
            self.raw_replace(e.at, e.at + e.removed.len(), &e.inserted, ins);
        }
        self.select(g.after);
        self.undo.push_back(g);
        while self.undo.len() > self.undo_limit {
            self.undo.pop_front();
        }
        true
    }

    /// The position after the grapheme cluster at `pos` (a line break counts as one).
    fn next_cluster(&self, pos: usize) -> usize {
        if pos >= self.total {
            return self.total;
        }
        let (l, c) = self.lc(pos);
        let line = &self.lines[l];
        if c >= line.len() {
            return pos + 1;
        }
        self.starts[l] + unicode::next_grapheme_boundary(line, c)
    }

    /// The position before the grapheme cluster that ends at `pos` (a line break counts as one).
    fn prev_cluster(&self, pos: usize) -> usize {
        let (l, c) = self.lc(pos.min(self.total));
        if c == 0 {
            return pos.min(self.total).saturating_sub(1);
        }
        self.starts[l] + unicode::prev_grapheme_boundary(&self.lines[l], c)
    }

    /// Where the text Backspace removes before `pos` starts: one code point of the cluster before it, but the whole
    /// cluster for emoji sequences (ZWJ sequences, flags, keycaps, skin tones, tags, variation selectors), as
    /// Chrome does; a line break.
    fn backspace_start(&self, pos: usize) -> usize {
        let (l, c) = self.lc(pos.min(self.total));
        if c == 0 {
            return pos.min(self.total).saturating_sub(1);
        }
        let line = &self.lines[l];
        let p = unicode::prev_grapheme_boundary(line, c);
        let cluster = &line[p..c];
        match cluster.char_indices().next_back() {
            Some(_) if cluster.chars().any(goes_whole) => self.starts[l] + p,
            Some((i, _)) => self.starts[l] + p + i,
            None => self.starts[l] + c,
        }
    }

    /// The end of the next word: white space skipped (across lines), then a word, or a run of other segments
    /// (punctuation, symbols).
    /// Where Alt+Up (`down` false) or Alt+Down goes: the caret's line's start or end, or the line before's start
    /// (the line after's end) when the caret is already there.
    fn paragraph_edge(&self, down: bool) -> usize {
        let (l, c) = self.lc(self.caret);
        match down {
            false if c == 0 && l > 0 => self.starts[l - 1],
            false => self.starts[l],
            true if self.caret == self.line_end(l) && l + 1 < self.lines.len() => self.line_end(l + 1),
            true => self.line_end(l),
        }
    }

    fn word_right(&self, p: usize) -> usize {
        let (mut l, mut b) = self.lc(p.min(self.total));
        loop {
            let line = &self.lines[l];
            if let Some(e) = word_end(line, b) {
                return self.starts[l] + e;
            }
            if l + 1 == self.lines.len() {
                return self.total;
            }
            (l, b) = (l + 1, 0);
        }
    }

    /// The start of the previous word: [`Self::word_right`] going left.
    fn word_left(&self, p: usize) -> usize {
        let (mut l, mut b) = self.lc(p.min(self.total));
        loop {
            let line = &self.lines[l];
            if let Some(s) = word_start(line, b) {
                return self.starts[l] + s;
            }
            if l == 0 {
                return 0;
            }
            l -= 1;
            b = self.lines[l].len();
        }
    }

    /// The word at a position (within its line): the word segment there, or the run of white space or of other
    /// segments it is in. At the end of a line, the one before it.
    fn word_at(&self, pos: usize) -> (usize, usize) {
        let (l, c) = self.lc(pos.min(self.total));
        let line = &self.lines[l];
        if line.is_empty() {
            return (pos, pos);
        }
        let b = c.min(unicode::prev_grapheme_boundary(line, line.len()));
        let mut a = if unicode::is_word_boundary(line, b) { b } else { unicode::prev_word_boundary(line, b) };
        let mut e = unicode::next_word_boundary(line, a);
        let kind = seg_kind(&line[a..e]);
        if kind != SegKind::Word {
            while a > 0 {
                let p = unicode::prev_word_boundary(line, a);
                if seg_kind(&line[p..a]) != kind {
                    break;
                }
                a = p;
            }
            while e < line.len() {
                let n = unicode::next_word_boundary(line, e);
                if seg_kind(&line[e..n]) != kind {
                    break;
                }
                e = n;
            }
        }
        let start = self.starts[l];
        (start + a, start + e)
    }

    /// The line at a position, with its line break.
    fn line_at(&self, pos: usize) -> (usize, usize) {
        let l = self.lc(pos).0;
        (self.starts[l], (self.line_end(l) + 1).min(self.total))
    }
}

/// Join an edit to the group's last one when it continues it: typing right after it (but not a word after a
/// space), or deleting next to it (with their runs, in a rich area).
fn merge_into(g: &mut Group, kind: EditKind, e: &Edit) -> bool {
    let Some(last) = g.edits.last_mut() else { return false };
    let (a, removed, inserted) = (e.at, e.removed.as_str(), e.inserted.as_str());
    if last.runs.is_some() != e.runs.is_some() {
        return false;
    }
    match kind {
        EditKind::Typing => {
            let space_then_word =
                last.inserted.ends_with(char::is_whitespace) && !inserted.starts_with(char::is_whitespace);
            if !removed.is_empty() || a != last.at + last.inserted.len() || space_then_word {
                return false;
            }
            last.inserted.push_str(inserted);
            if let (Some(l), Some(n)) = (&mut last.runs, &e.runs) {
                rich::join(&mut l.1, n.1.clone());
            }
            true
        }
        EditKind::Deleting => {
            if !inserted.is_empty() || !last.inserted.is_empty() {
                return false;
            }
            if a + removed.len() == last.at {
                last.at = a;
                last.removed.insert_str(0, removed);
                if let (Some(l), Some(n)) = (&mut last.runs, &e.runs) {
                    let mut r = n.0.clone();
                    rich::join(&mut r, std::mem::take(&mut l.0));
                    l.0 = r;
                }
            } else if a == last.at {
                last.removed.push_str(removed);
                if let (Some(l), Some(n)) = (&mut last.runs, &e.runs) {
                    rich::join(&mut l.0, n.0.clone());
                }
            } else {
                return false;
            }
            true
        }
        EditKind::Own => false,
    }
}

impl Ui {
    /// Add a single-line text input showing `text` (control characters such as line breaks dropped). When it has
    /// focus it edits like a text area ([`Ui::add_text_area`]: selection, clipboard, undo, IME), except that line
    /// breaks are refused, Up and Down move the focus, and Enter queues [`UiEventKind::Submitted`]. Each edit queues
    /// [`UiEventKind::Changed`]. The text scrolls sideways to keep the caret in view. Its `Fit` width is the
    /// theme's `text_input_length`.
    ///
    /// ```
    /// use brightkiln::keys::BK_K_BACKSPACE;
    /// use brightkiln::actions::Mods;
    /// use brightkiln::ui::Ui;
    /// let mut ui = Ui::new(300, 100);
    /// let name = ui.add_text_input(ui.root(), "Ad").unwrap();
    /// ui.focus(name).unwrap();
    /// assert!(ui.type_text("ax"));
    /// ui.key(BK_K_BACKSPACE, true, Mods::NONE);
    /// assert_eq!(ui.text(name), Some("Ada"));
    /// ```
    pub fn add_text_input(&mut self, parent: WidgetId, text: &str) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Text(Box::new(TextEditor::new(false, text))))
    }

    /// Add a multi-line text area showing `text` ([`WidgetKind::TextArea`], styled by the theme's `text_input`).
    /// Lines are laid out by the text engine ([`crate::text`]), one layout per line, and only the lines that show
    /// are laid out and drawn, so it holds long texts. Lines scroll sideways unless wrapping is on
    /// ([`Ui::set_wrap`]: rows break where Unicode's line breaking allows, white space hanging at a row's end);
    /// scrollbars show as needed, and the wheel scrolls it. Lines can be aligned ([`Ui::set_text_align`]). A text
    /// area keeps tabs (set or pasted; the Tab key moves the focus), drawn to tab stops every eight spaces. Its
    /// `Fit` size is the theme's `text_input_length` by four lines; along a `Fill` axis it asks for nothing.
    ///
    /// Editing (positions are byte offsets into the whole text, on character boundaries, as the text engine
    /// counts; a line break is one byte):
    /// typed text ([`Ui::type_text`]) replaces the selection; Enter starts a new line and Ctrl+Enter queues
    /// [`UiEventKind::Submitted`] (in a rich text area with the caret in a link, nothing selected, it opens the link:
    /// [`UiEventKind::LinkActivated`]). Arrows move the caret (Up and Down by rows, aiming at the same x), Shift with a
    /// move extends the selection, Ctrl or Alt with Left/Right moves by words, Home/End (or Super+Left/Right) go to
    /// the row's ends (End on a wrapped row goes after the space it ends with and stays on that row), Ctrl+Home/End
    /// (or Super+Up/Down) to the text's ends, Alt+Up/Down (or Ctrl+Up/Down) to the paragraph's start or end (the
    /// one before's start or the one after's end when already there; in a text input, the text's ends), and Page
    /// Up/Down move by a page. The caret blinks while the `Ui` steps ([`Theme::caret_blink`](super::Theme::caret_blink),
    /// [`Ui::set_window_focus`]); an empty field can show a placeholder ([`Ui::set_placeholder`]).
    /// Backspace and Delete remove the selection or a character (with Ctrl or Alt a word, with Super up to the
    /// line's start or end). Ctrl (or Super on a Mac) with A selects everything; with C, X and V copies, cuts and
    /// pastes through the clipboard ([`Ui::set_clipboard`]; Shift+V pastes plain text into a rich text area); with Z
    /// undoes and with Shift+Z (or Ctrl+Y) redoes.
    ///
    /// The pointer: a press places the caret (Shift+press extends the selection), dragging selects (scrolling when
    /// the pointer leaves the text, also while it is held still and the `Ui` steps), a double click selects a word
    /// and a triple click a line (presses within half a second of [`Ui::step`] time).
    ///
    /// Undo keeps up to 1000 steps ([`Ui::set_undo_limit`]). Typing and deleting join the step before until a
    /// pause of a second of step time, a caret move or click, a switch between typing and deleting, or a new word
    /// after a space; a paste, a cut and an IME commit are steps of their own.
    ///
    /// A text area can hold rich text (0.36: [`Ui::add_rich_text_area`], [`Ui::set_rich_text`]) and have ranges
    /// styled ([`Ui::apply_text_style`], [`Ui::clear_text_style`], [`Ui::set_text_link`]); typed text takes the
    /// style of the character before it. Its links show in the theme's link colours; Ctrl+click (Command+click on
    /// a Mac) opens one, and the hand cursor and the hover colour show over one only while Ctrl (Command) is held.
    ///
    /// ```
    /// use brightkiln::actions::Mods;
    /// use brightkiln::keys::{BK_K_LEFT, BK_K_RETURN, BK_K_Z};
    /// use brightkiln::ui::{Ui, UiEventKind};
    /// let mut ui = Ui::new(300, 200);
    /// let notes = ui.add_text_area(ui.root(), "one").unwrap();
    /// ui.focus(notes).unwrap();
    /// ui.key(BK_K_RETURN, true, Mods::NONE);
    /// ui.type_text("two");
    /// assert_eq!(ui.text(notes), Some("one\ntwo"));
    /// assert_eq!(ui.text_line_count(notes), Some(2));
    /// ui.key(BK_K_LEFT, true, Mods::SHIFT | Mods::CTRL); // select the word "two"
    /// assert_eq!(ui.selected_text(notes).as_deref(), Some("two"));
    /// ui.key(BK_K_Z, true, Mods::CTRL); // the new word after the line break was a step of its own
    /// assert_eq!(ui.text(notes), Some("one\n"));
    /// ui.key(BK_K_Z, true, Mods::CTRL);
    /// assert_eq!(ui.text(notes), Some("one"));
    /// assert_eq!(ui.poll().map(|e| e.kind), Some(UiEventKind::Changed));
    /// ```
    pub fn add_text_area(&mut self, parent: WidgetId, text: &str) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Text(Box::new(TextEditor::new(true, text))))
    }

    fn editor(&self, id: WidgetId) -> Option<&TextEditor> {
        match &self.node(id).ok()?.content {
            Content::Text(e) => Some(e),
            _ => None,
        }
    }

    fn editor_mut(&mut self, id: WidgetId) -> Option<&mut TextEditor> {
        match &mut self.node_mut(id).ok()?.content {
            Content::Text(e) => Some(e),
            _ => None,
        }
    }

    /// A text widget's editor, or the error for `id`.
    fn editor_or(&mut self, id: WidgetId) -> Result<&mut TextEditor, UiError> {
        self.node(id)?;
        self.editor_mut(id).ok_or(UiError::WrongKind)
    }

    /// The editor and what laying its lines out needs.
    fn editor_ctx(&mut self, id: WidgetId) -> Option<(&mut TextEditor, Ctx<'_>)> {
        let n = self.node(id).ok()?;
        let px = n.style.unwrap_or(self.theme.text_input).text_px * self.scale;
        let font = n.font;
        let f = &mut self.fonts[font.0 as usize - 1];
        let (lh, ascent) = (f.measure("", px).1.max(1), f.ascent(px));
        let Ui { nodes, set, scale, .. } = self;
        let n = nodes.get_mut((id.0 as usize).wrapping_sub(1))?.as_mut()?;
        match &mut n.content {
            Content::Text(e) => Some((e, Ctx { set, font, px, lh, ascent, scale: *scale })),
            _ => None,
        }
    }

    /// After a change to an editor: redraw, lay a text area out again when it changed or should reveal the caret,
    /// and queue `Changed` when asked.
    fn edited(&mut self, id: WidgetId, changed: bool, notify: bool) {
        self.draw_dirty = true;
        if self.focus == Some(id) {
            self.blink = (Some(id), self.time); // typing or moving shows the caret
        }
        if self.editor(id).is_some_and(|e| e.multi && (changed || e.reveal)) {
            self.layout_dirty = true;
        }
        if changed && notify {
            self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
        }
    }

    /// Whether the focused text field's caret shows now (see [`Theme::caret_blink`](super::Theme::caret_blink)).
    /// A field that took the focus since its blinking last restarted shows it (the next step restarts it).
    pub(super) fn caret_shown(&mut self) -> bool {
        let Some(f) = self.focused_editor() else { return true };
        if !self.window_focus {
            return false;
        }
        if self.blink.0 != Some(f) {
            self.blink = (Some(f), self.time);
            return true;
        }
        let (phase, t) = (self.theme.caret_blink as f64, self.time - self.blink.1);
        if phase <= 0.0 || self.time == 0.0 || t < CARET_HOLD {
            return true;
        }
        // After the hold: hidden for a phase, shown for a phase, and so on.
        ((t - CARET_HOLD) / phase).floor() as u64 % 2 == 1
    }

    /// Tell the UI whether its window has the keyboard focus (true at first): while it does not, the focused text
    /// field's caret is hidden and does not blink; getting it back shows the caret and restarts its blinking.
    /// `Ui::handle_event` (feature `window`) does this for `BK_EV_FOCUSLOST` and `BK_EV_FOCUSGAINED`.
    pub fn set_window_focus(&mut self, focused: bool) {
        if focused != self.window_focus {
            self.window_focus = focused;
            self.blink = (self.focused_editor(), self.time);
            self.draw_dirty = true;
        }
    }

    /// Whether the UI's window has the keyboard focus, as last told ([`Ui::set_window_focus`]).
    pub fn window_focus(&self) -> bool {
        self.window_focus
    }

    /// Where a text input's or text area's caret is: a byte offset into its text (0.36: bytes, as the text engine
    /// counts; before, characters).
    pub fn caret(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).map(|e| e.caret)
    }

    /// A text input's or text area's selection as (anchor, caret), byte offsets; they are equal when nothing is
    /// selected. The anchor is the end that stays when Shift+arrows move the caret.
    pub fn text_selection(&self, id: WidgetId) -> Option<(usize, usize)> {
        self.editor(id).map(|e| (e.anchor, e.caret))
    }

    /// For the find bar and the editor app's Text dialog: how many changes a text field's text has had, the selection
    /// (in the text's order) and whether it goes over a line break.
    pub(crate) fn text_state(&self, id: WidgetId) -> Option<(u64, (usize, usize), bool)> {
        self.editor(id).map(|e| {
            let (a, b) = e.sel();
            (e.edits, (a, b), e.lc(a).0 != e.lc(b).0)
        })
    }

    /// Whether a composition is under way in a text field.
    pub(super) fn ime_composing(&self, id: WidgetId) -> bool {
        self.editor(id).is_some_and(|e| e.preedit.is_some())
    }

    /// Select from `anchor` to `caret` (byte offsets on character boundaries, at most [`Ui::text_len`]) and scroll
    /// the caret into view. Queues nothing. [`UiError::InvalidValue`] for an offset past the end or inside a character.
    ///
    /// ```
    /// use brightkiln::ui::Ui;
    /// let mut ui = Ui::new(300, 100);
    /// let t = ui.add_text_input(ui.root(), "café au lait").unwrap();
    /// ui.set_text_selection(t, 0, 5).unwrap(); // "é" is two bytes
    /// assert_eq!(ui.selected_text(t).as_deref(), Some("café"));
    /// assert!(ui.set_text_selection(t, 0, 4).is_err()); // inside "é"
    /// assert_eq!(ui.text_bytes_to_chars(t, 5), Some(4)); // Python's str index, say
    /// ```
    pub fn set_text_selection(&mut self, id: WidgetId, anchor: usize, caret: usize) -> Result<(), UiError> {
        let e = self.editor_or(id)?;
        e.check_pos(anchor)?;
        e.check_pos(caret)?;
        e.select((anchor, caret));
        self.edited(id, false, false);
        Ok(())
    }

    /// The selected text of a text input or text area (empty when nothing is selected).
    pub fn selected_text(&self, id: WidgetId) -> Option<String> {
        self.editor(id).map(|e| {
            let (a, b) = e.sel();
            e.slice(a, b)
        })
    }

    /// How long a text input's or text area's text is in bytes (0.36: bytes; before, characters).
    pub fn text_len(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).map(|e| e.total)
    }

    /// How many characters (Unicode scalar values) a text input's or text area's text has: what
    /// [`Ui::set_max_chars`] limits, and its length as Python's `str` counts.
    pub fn text_chars(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).map(|e| e.chars)
    }

    /// How many characters come before byte `byte` of a text input's or text area's text: a byte offset as a
    /// character offset (Python's `str` index). `None` for other widgets, or a byte past the end or inside a
    /// character. Takes the line's start from a table, so it counts only within one line.
    pub fn text_bytes_to_chars(&self, id: WidgetId, byte: usize) -> Option<usize> {
        let e = self.editor(id)?;
        e.check_pos(byte).ok()?;
        let (l, b) = e.lc(byte);
        Some(e.cstarts[l] + e.lines[l][..b].chars().count())
    }

    /// The byte offset of character `chars` of a text input's or text area's text ([`Ui::text_bytes_to_chars`]
    /// the other way). `None` for other widgets or past the end.
    pub fn text_chars_to_bytes(&self, id: WidgetId, chars: usize) -> Option<usize> {
        let e = self.editor(id)?;
        if chars > e.chars {
            return None;
        }
        let l = e.cstarts.partition_point(|&s| s <= chars).saturating_sub(1);
        let line = &e.lines[l];
        let b = line.char_indices().nth(chars - e.cstarts[l]).map_or(line.len(), |(b, _)| b);
        Some(e.starts[l] + b)
    }

    /// How many lines a text area's text has (1 for an empty one, and always 1 for a text input).
    pub fn text_line_count(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).map(|e| e.lines.len())
    }

    /// Replace bytes `start..end` of a text input's or text area's text with `text` (cleaned and limited as typed
    /// text is), as one undo step; the caret goes after the new text. Queues nothing. [`UiError::InvalidValue`] unless
    /// `start <= end <= ` [`Ui::text_len`], both on character boundaries.
    pub fn replace_range(&mut self, id: WidgetId, start: usize, end: usize, text: &str) -> Result<(), UiError> {
        let now = self.time;
        let e = self.editor_or(id)?;
        super::check(start <= end, "a text range is start <= end")?;
        e.check_pos(start)?;
        e.check_pos(end)?;
        let changed = e.edit(start, end, text, EditKind::Own, now);
        if !changed {
            e.move_to(end, false);
        }
        self.edited(id, changed, false);
        Ok(())
    }

    /// Makes Tab in a text input queue [`UiEventKind::Complete`] instead of moving the focus on (0.34): for
    /// completing what was typed, as a path field does. Shift+Tab still moves back. [`UiError::WrongKind`] for
    /// other widgets.
    pub fn set_tab_completes(&mut self, id: WidgetId, on: bool) -> Result<(), UiError> {
        if self.kind(id) != Some(WidgetKind::TextInput) {
            return Err(UiError::WrongKind);
        }
        self.editor_or(id)?.completes = on;
        Ok(())
    }

    /// Whether Tab in a text input queues [`UiEventKind::Complete`].
    pub fn tab_completes(&self, id: WidgetId) -> bool {
        self.editor(id).is_some_and(|e| e.completes && !e.multi)
    }

    /// The most characters a text input or text area holds (`None`, the default, for no limit): a count of
    /// characters (Unicode scalar values, as [`Ui::text_chars`] counts), the one count in the UI's text API that
    /// is not in bytes. Longer text is cut at once (which clears its undo history).
    pub fn set_max_chars(&mut self, id: WidgetId, max: Option<usize>) -> Result<(), UiError> {
        let e = self.editor_or(id)?;
        e.max_chars = max;
        let cut = max.is_some_and(|m| e.chars > m);
        if let Some(m) = max.filter(|_| cut) {
            let l = e.cstarts.partition_point(|&s| s <= m).saturating_sub(1);
            let line = &e.lines[l];
            let m = e.starts[l] + line.char_indices().nth(m - e.cstarts[l]).map_or(line.len(), |(b, _)| b);
            e.raw_replace(m, e.total, "", Ins::Plain);
            (e.anchor, e.caret) = (e.anchor.min(m), e.caret.min(m));
            e.undo.clear();
            e.redo.clear();
            e.merge = None;
        }
        self.edited(id, cut, false);
        Ok(())
    }

    /// The most characters a text input or text area holds (`None` for no limit, or for other widgets).
    pub fn max_chars(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).and_then(|e| e.max_chars)
    }

    /// Whether a text area wraps its lines at its width (off by default: lines scroll sideways), or a label wraps
    /// at the width the layout gives it (its height then follows: height for width). Text areas and labels only.
    ///
    /// A wrapping label asks for its unwrapped width and wraps when its parent gives it less: stretched across a
    /// column, along a [`Size::Fill`](super::Size::Fill) axis, in a split's pane or a box of fixed width. A `Fit`
    /// label in a row keeps its unwrapped width. [`Ui::set_wrap_width`] wraps at a width of its own instead.
    pub fn set_wrap(&mut self, id: WidgetId, wrap: bool) -> Result<(), UiError> {
        if self.kind(id) == Some(super::WidgetKind::Label) {
            let l = self.label_mut(id)?;
            l.wrap = wrap;
            l.given_w = None;
            return Ok(());
        }
        let e = self.editor_or(id)?;
        if !e.multi {
            return Err(UiError::WrongKind);
        }
        if e.wrap != wrap {
            e.wrap = wrap;
            e.rows.rows_stale();
            e.rows.clear_layouts();
            e.scroll.offset[0] = 0.0;
            e.reveal = true;
            self.layout_dirty = true;
            self.draw_dirty = true;
        }
        Ok(())
    }

    /// Whether a text area or a label wraps its lines (a label also when it has a [wrap width](Ui::set_wrap_width)).
    pub fn wrap(&self, id: WidgetId) -> Option<bool> {
        if self.kind(id) == Some(super::WidgetKind::Label) {
            return Some(self.label_wraps(id));
        }
        self.editor(id).filter(|e| e.multi).map(|e| e.wrap)
    }

    /// Shows `text` in a text input or text area while it is empty, focused or not, until typing or an IME
    /// composition starts: a hint of what goes there. It is drawn in the field's style's disabled text colour,
    /// with the field's font, size and alignment (wrapping in a text area that wraps; a text input shows one line);
    /// it is not text (no caret moves into it, nothing selects or copies it, and it adds nothing to the scrolling).
    /// An empty `text` removes it. In immediate style, set it on [`Ui::imm_last`] after [`Ui::imm_text_input`]
    /// (it is kept from frame to frame). [`UiError::WrongKind`] for other widgets.
    pub fn set_placeholder(&mut self, id: WidgetId, text: &str) -> Result<(), UiError> {
        let e = self.editor_or(id)?;
        let multi = e.multi;
        e.placeholder = text
            .chars()
            .filter_map(|c| match c {
                '\n' if multi => Some(c),
                '\t' | '\n' => Some(' '),
                c if c.is_control() => None,
                c => Some(c),
            })
            .collect();
        e.ph_lay = None;
        self.draw_dirty = true;
        Ok(())
    }

    /// Checks a text input's or text area's inner consistency (for fuzz targets): positions within the text and
    /// converting as counting does, the selection in order, the rows in order and matching the caret line's layout,
    /// and the caret found again by hit testing its layout. `Ok` for other widgets.
    #[doc(hidden)]
    pub fn check_text_field(&mut self, id: WidgetId) -> Result<(), String> {
        match self.editor_ctx(id) {
            Some((e, ctx)) => e.check(&ctx),
            None => Ok(()),
        }
    }

    /// A text input's or text area's placeholder ([`Ui::set_placeholder`]; empty when it has none).
    pub fn placeholder(&self, id: WidgetId) -> Option<&str> {
        self.editor(id).map(|e| e.placeholder.as_str())
    }

    /// How many undo steps a text input or text area keeps (1000 by default; 0 keeps none). The oldest go first.
    pub fn set_undo_limit(&mut self, id: WidgetId, limit: usize) -> Result<(), UiError> {
        let e = self.editor_or(id)?;
        e.undo_limit = limit;
        while e.undo.len() > limit {
            e.undo.pop_front();
        }
        Ok(())
    }

    /// How many undo steps a text input or text area keeps.
    pub fn undo_limit(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).map(|e| e.undo_limit)
    }

    /// Take back the last undo step of a text input or text area (as Ctrl+Z does, but queueing nothing). Whether
    /// there was one.
    pub fn undo(&mut self, id: WidgetId) -> Result<bool, UiError> {
        let done = self.editor_or(id)?.undo();
        self.edited(id, done, false);
        Ok(done)
    }

    /// Do again the last step taken back (as Ctrl+Shift+Z does, but queueing nothing). Whether there was one.
    pub fn redo(&mut self, id: WidgetId) -> Result<bool, UiError> {
        let done = self.editor_or(id)?.redo();
        self.edited(id, done, false);
        Ok(done)
    }

    /// Whether a text input or text area has a step to undo.
    pub fn can_undo(&self, id: WidgetId) -> bool {
        self.editor(id).is_some_and(|e| !e.undo.is_empty())
    }

    /// Whether a text input or text area has a step to redo.
    pub fn can_redo(&self, id: WidgetId) -> bool {
        self.editor(id).is_some_and(|e| !e.redo.is_empty())
    }

    /// Use `clipboard` for copying, cutting and pasting in every text input and text area (the default keeps the
    /// text inside this `Ui`).
    pub fn set_clipboard(&mut self, clipboard: Box<dyn Clipboard>) {
        self.clipboard = clipboard;
    }

    /// The focused text input or text area, if any.
    fn focused_editor(&self) -> Option<WidgetId> {
        self.focus.filter(|&f| matches!(self.kind(f), Some(WidgetKind::TextInput | WidgetKind::TextArea)))
    }

    /// Type `text` into the focused text input or text area, replacing the selection (control characters are
    /// dropped; a text area keeps line breaks), or find a row with it in a focused list, tree, table or grid
    /// (type-ahead: [`Ui::add_list`]). Returns whether either took it (so the game should not take the text as
    /// input).
    pub fn type_text(&mut self, text: &str) -> bool {
        if self.menus_active() {
            return true; // keys drive the open menu; their text goes nowhere
        }
        let Some(f) = self.focused_editor() else {
            // Type-ahead find in a focused list, tree, table or grid.
            return match self.focus.filter(|&f| self.kind(f).is_some_and(WidgetKind::is_view)) {
                Some(v) => self.view_type(v, text),
                None => false,
            };
        };
        let now = self.time;
        let e = self.editor_mut(f).expect("a text widget");
        let (a, b) = e.sel();
        let changed = e.edit(a, b, text, EditKind::Typing, now);
        self.edited(f, changed, true);
        true
    }

    /// Whether a text input or text area has focus, so the app should turn the system's text composition (IME) on.
    pub fn ime_wanted(&self) -> bool {
        self.focused_editor().is_some()
    }

    /// Show the IME's composition (`text`, not yet typed) at the focused editor's caret, underlined; `cursor` is
    /// the part of it the IME is working on, (start, end) in bytes of `text` (as winit and the platforms give it;
    /// 0.36: before, characters), underlined more heavily, with the caret at its end. An offset inside a character
    /// counts as the next one's start. An empty `text` removes it. The composition is not in the text or the undo history.
    /// Returns whether a text input or text area has focus.
    pub fn ime_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) -> bool {
        let Some(f) = self.focused_editor() else { return false };
        let e = self.editor_mut(f).expect("a text widget");
        // The cursor's bytes are of `text`: map them onto the text without its control characters.
        let mut clean = String::with_capacity(text.len());
        let mut kept = Vec::new();
        for (i, c) in text.char_indices() {
            if !c.is_control() {
                kept.push((i, clean.len()));
                clean.push(c);
            }
        }
        let n = clean.len();
        let to_clean = |p: usize| match kept.partition_point(|&(i, _)| i < p) {
            k if k < kept.len() => kept[k].1,
            _ => n,
        };
        let cursor = cursor.map(|(a, b)| (to_clean(a.min(b)), to_clean(a.max(b))));
        e.preedit = (!clean.is_empty()).then_some((clean, cursor));
        e.rows.line_stale(e.lc(e.caret).0);
        e.reveal = true;
        self.edited(f, false, false);
        true
    }

    /// The IME finished composing: type `text` as one undo step (replacing the selection) and remove the
    /// composition. Returns whether a text input or text area has focus.
    pub fn ime_commit(&mut self, text: &str) -> bool {
        let Some(f) = self.focused_editor() else { return false };
        let now = self.time;
        let e = self.editor_mut(f).expect("a text widget");
        e.preedit = None;
        e.rows.line_stale(e.lc(e.caret).0);
        let (a, b) = e.sel();
        let changed = e.edit(a, b, text, EditKind::Own, now);
        self.edited(f, changed, true);
        true
    }

    /// The IME dropped its composition. Returns whether a text input or text area has focus.
    pub fn ime_cancel(&mut self) -> bool {
        let Some(f) = self.focused_editor() else { return false };
        let e = self.editor_mut(f).expect("a text widget");
        e.preedit = None;
        e.rows.line_stale(e.lc(e.caret).0);
        self.edited(f, false, false);
        true
    }

    /// The focused editor's caret rectangle in physical pixels, as of the last draw (where the IME's candidate
    /// window should go); `None` when no text input or text area has focus or it has not been drawn focused.
    pub fn ime_rect(&self) -> Option<Rect> {
        self.focused_editor().and_then(|f| self.editor(f)).and_then(|e| e.caret_rect)
    }

    /// After a key that only moved the caret: redraw (and reveal it). Always true (the key was taken).
    fn keyed(&mut self, id: WidgetId) -> bool {
        self.edited(id, false, true);
        true
    }

    /// Apply an editing key to the focused text input or text area. Whether it was one.
    pub(super) fn text_key(&mut self, id: WidgetId, code: i32, mods: Mods) -> bool {
        use crate::keys::*;
        let cmd = mods.contains(Mods::CTRL) || mods.contains(Mods::SUPER);
        let (shift, sup) = (mods.contains(Mods::SHIFT), mods.contains(Mods::SUPER));
        let word = mods.contains(Mods::CTRL) || mods.contains(Mods::ALT);
        let now = self.time;
        let paste = if cmd && code == BK_K_V { self.clipboard.get() } else { None };
        // Pasting what a rich area copied brings its styles and links along (not with Shift: plain).
        let clip = match (&paste, &self.rich_clip) {
            (Some(p), Some((t, r))) if !shift && p == t => Some(r.0.clone()),
            _ => None,
        };
        let Some((e, ctx)) = self.editor_ctx(id) else { return false };
        let multi = e.multi;
        let page = if multi { (e.geo.view.h / e.geo.lh.max(1)).max(1) as isize } else { 1 };
        let mut copy = None;
        let changed = match code {
            BK_K_A if cmd => {
                e.select((0, e.total));
                false
            }
            BK_K_C | BK_K_X if cmd => {
                let (a, b) = e.sel();
                let runs = e.is_rich().then(|| ClipRuns(e.runs_of(a, b)));
                copy = Some(e.slice(a, b)).filter(|s| !s.is_empty()).map(|t| (t, runs));
                code == BK_K_X && e.edit(a, b, "", EditKind::Own, now)
            }
            BK_K_V if cmd => {
                let (a, b) = e.sel();
                paste.is_some_and(|p| e.edit_runs(a, b, &p, EditKind::Own, now, clip.as_ref()))
            }
            BK_K_Z if cmd => {
                if shift {
                    e.redo()
                } else {
                    e.undo()
                }
            }
            BK_K_Y if mods.contains(Mods::CTRL) => e.redo(),
            BK_K_LEFT | BK_K_RIGHT => {
                let right = code == BK_K_RIGHT;
                let (a, b) = e.sel();
                if sup {
                    let (pos, aff) = e.row_edge(&ctx, right);
                    e.move_to(pos, shift);
                    e.affinity = aff;
                    return self.keyed(id);
                }
                let pos = if word {
                    if right {
                        e.word_right(e.caret)
                    } else {
                        e.word_left(e.caret)
                    }
                } else if a != b && !shift {
                    if right {
                        b
                    } else {
                        a
                    }
                } else if right {
                    e.next_cluster(e.caret)
                } else {
                    e.prev_cluster(e.caret)
                };
                e.move_to(pos, shift);
                false
            }
            BK_K_UP | BK_K_DOWN if word && !sup => {
                // By paragraph (Alt on a Mac, Ctrl elsewhere): to the start or end of the caret's line, or of the
                // line before or after when already there; a text input's whole text.
                let down = code == BK_K_DOWN;
                let pos = e.paragraph_edge(down);
                e.move_to(pos, shift);
                false
            }
            BK_K_UP | BK_K_DOWN if multi => {
                let down = code == BK_K_DOWN;
                if sup {
                    e.move_to(if down { e.total } else { 0 }, shift);
                } else {
                    e.vertical(&ctx, if down { 1 } else { -1 }, shift);
                }
                false
            }
            BK_K_PAGEUP | BK_K_PAGEDOWN if multi => {
                e.vertical(&ctx, if code == BK_K_PAGEDOWN { page } else { -page }, shift);
                false
            }
            BK_K_HOME | BK_K_END => {
                let end = code == BK_K_END;
                let (pos, aff) = match (mods.contains(Mods::CTRL), end) {
                    (true, true) => (e.total, Affinity::Downstream),
                    (true, false) => (0, Affinity::Downstream),
                    (false, _) => e.row_edge(&ctx, end),
                };
                e.move_to(pos, shift);
                e.affinity = aff;
                false
            }
            BK_K_BACKSPACE | BK_K_DELETE => {
                let fwd = code == BK_K_DELETE;
                let (a, b) = e.sel();
                let (x, y) = if a != b {
                    (a, b)
                } else {
                    let c = e.caret;
                    let l = e.lc(c).0;
                    match (fwd, word, sup) {
                        (true, _, true) => (c, e.line_end(l)),
                        (false, _, true) => (e.starts[l], c),
                        (true, true, _) => (c, e.word_right(c)),
                        (false, true, _) => (e.word_left(c), c),
                        (true, false, _) => (c, e.next_cluster(c)),
                        (false, false, _) => (e.backspace_start(c), c),
                    }
                };
                e.edit(x, y, "", EditKind::Deleting, now)
            }
            BK_K_RETURN | BK_K_KP_ENTER if multi && !cmd => {
                let (a, b) = e.sel();
                e.edit(a, b, "\n", EditKind::Typing, now)
            }
            _ => return false,
        };
        if let Some((t, runs)) = copy {
            self.clipboard.set(&t);
            self.rich_clip = runs.map(|r| (t, r));
        }
        self.edited(id, changed, true);
        true
    }

    /// The text position nearest to window pixel (x, y) in a text input or text area, with its affinity, as of the
    /// last layout and draw.
    fn text_pos_at(&mut self, id: WidgetId, x: i32, y: i32) -> (usize, Affinity) {
        let cb = super::draw::content_box(self, id);
        let s = self.scale;
        let Some((e, ctx)) = self.editor_ctx(id) else { return (0, Affinity::Downstream) };
        if !e.multi {
            return e.pos_at(&ctx, 0, 0, (x - cb.x + e.hscroll) as f32);
        }
        let was = e.scroll.offset[1];
        e.ensure_rows(&ctx);
        let view = e.geo.view;
        let (ox, oy) = ((e.scroll.offset[0] * s).round() as i32, (e.scroll.offset[1] * s).round() as i32);
        let at = i64::from(y - view.y) + i64::from(oy);
        let row = e.row_at(&ctx, at);
        e.exact_line(&ctx, e.line_of_row(row).0);
        // Rowing the line exactly may move what lies at that height (and the scrolling).
        let oy2 = (e.scroll.offset[1] * s).round() as i32;
        let row = e.row_at(&ctx, i64::from(y - view.y) + i64::from(oy2));
        let (l, k) = e.line_of_row(row);
        let r = e.pos_at(&ctx, l, k, (x - view.x + ox) as f32);
        if e.scroll.offset[1] != was {
            self.layout_dirty = true;
        }
        r
    }

    /// A left press on the text of a text input or text area: place the caret (Shift: extend the selection),
    /// select a word or line on a double or triple click, and start drag-selecting.
    pub(super) fn text_press(&mut self, id: WidgetId, x: i32, y: i32) {
        let (pos, aff) = self.text_pos_at(id, x, y);
        let (now, stepped, shift) = (self.time, self.stepped, self.mods.contains(Mods::SHIFT));
        let near = |p: (i32, i32)| (p.0 - x).abs() <= MULTI_CLICK_SLOP && (p.1 - y).abs() <= MULTI_CLICK_SLOP;
        let count = match self.text_click {
            Some((w, t, c, p)) if stepped && !shift && w == id && now - t <= MULTI_CLICK && near(p) => c % 3 + 1,
            _ => 1,
        };
        self.text_click = stepped.then_some((id, now, count, (x, y)));
        let e = self.editor_mut(id).expect("a text widget");
        e.unit = None;
        match count {
            1 => {
                e.move_to(pos, shift);
                e.affinity = aff;
            }
            _ => {
                let lines = count == 3;
                let (a, b) = if lines { e.line_at(pos) } else { e.word_at(pos) };
                e.select((a, b));
                e.unit = Some((lines, a, b));
            }
        }
        // No capture: a press that comes without a release (a lost window event) still goes where it lands.
        self.drag = Some(Drag::Text { widget: id });
        self.edited(id, false, false);
    }

    /// The pointer moved to (x, y) while drag-selecting: the caret follows (the anchor stays).
    pub(super) fn text_drag(&mut self, id: WidgetId, x: i32, y: i32) {
        if self.editor(id).is_none() {
            return;
        }
        let (pos, aff) = self.text_pos_at(id, x, y);
        let e = self.editor_mut(id).expect("a text widget");
        if let Some((lines, a0, b0)) = e.unit.filter(|u| u.2 <= e.total) {
            // By whole words or lines: the first one stays selected, the one under the pointer joins it.
            let (a, b) = if lines { e.line_at(pos) } else { e.word_at(pos) };
            let sel = if a < a0 { (b0, a) } else { (a0, b.max(b0)) };
            if sel != (e.anchor, e.caret) {
                e.select(sel);
                self.edited(id, false, false);
            }
        } else if pos != e.caret || aff != e.affinity {
            e.move_to(pos, true);
            e.affinity = aff;
            self.edited(id, false, false);
        }
    }

    /// While drag-selecting with the pointer outside the text, each step scrolls on.
    pub(super) fn text_step(&mut self) {
        let (Some(Drag::Text { widget }), Some((x, y))) = (self.drag, self.pointer) else { return };
        let Some(multi) = self.editor(widget).map(|e| e.multi) else { return };
        self.layout();
        let r = if multi {
            self.editor(widget).expect("a text widget").geo.view
        } else {
            super::draw::content_box(self, widget)
        };
        if !contains(r, x, y) {
            self.text_drag(widget, x, y);
            self.layout();
        }
    }

    /// Lay a text area out in its rectangle: wrap and measure what is needed, set its scrolling (revealing the
    /// caret when asked) and make its scrollbar parts.
    pub(super) fn text_arrange(&mut self, id: WidgetId) {
        let s = self.scale;
        let n = self.node(id).expect("a live text area");
        let pad = super::layout::padding(self, n);
        let r = n.lrect;
        let lo = [r[0] + pad.left, r[1] + pad.top];
        let hi = [(r[2] - pad.right).max(lo[0]), (r[3] - pad.bottom).max(lo[1])];
        let bw = self.theme.scrollbar_width;
        let cw = caret_width(&self.theme, s);
        let Some((e, ctx)) = self.editor_ctx(id) else { return };
        e.caret_w = cw;
        let avail = [hi[0] - lo[0], hi[1] - lo[1]];
        // Start from the scrollbars shown last time, so a text area that keeps them lays out at one width (a trial
        // width would drop every line's rows).
        let mut need = e.scroll.bars;
        let mut content = [0.0f32; 2];
        for _ in 0..3 {
            let w = (avail[0] - if need[1] { bw } else { 0.0 }).max(0.0);
            let h = (avail[1] - if need[0] { bw } else { 0.0 }).max(0.0);
            e.set_geo(&ctx, ((w * s).floor() as i32 - cw).max(0));
            e.geo.view.w = ((w * s).floor() as i32).max(0);
            e.ensure_rows(&ctx);
            content[1] = e.text_height(&ctx) as f32 / s;
            content[0] = if e.wrap {
                w
            } else {
                let (first, last) = if e.uneven() {
                    let y0 = (e.scroll.offset[1] * s).floor() as i64;
                    (e.row_at(&ctx, y0), e.row_at(&ctx, y0 + (h * s).ceil() as i64) + 1)
                } else {
                    let lhl = ctx.lh as f32 / s;
                    let first = (e.scroll.offset[1] / lhl).floor().max(0.0) as usize;
                    (first, ((e.scroll.offset[1] + h) / lhl).ceil().max(0.0) as usize + 1)
                };
                (e.measured_width(&ctx, first, last) + cw) as f32 / s
            };
            need = [!e.wrap && content[0] > w + 0.001, content[1] > h + 0.001];
        }
        let view = [
            lo[0],
            lo[1],
            (hi[0] - if need[1] { bw } else { 0.0 }).max(lo[0]),
            (hi[1] - if need[0] { bw } else { 0.0 }).max(lo[1]),
        ];
        let vlen = [view[2] - view[0], view[3] - view[1]];
        let wrap = e.wrap;
        let st = &mut e.scroll;
        st.axes = [!wrap, true];
        st.content = [content[0].max(vlen[0]), content[1].max(vlen[1])];
        st.view = view;
        st.bars = need;
        st.track = [(view[0], view[2]), (view[1], view[3])];
        for a in 0..2 {
            st.offset[a] = st.offset[a].min(st.max_offset(a)).max(0.0);
        }
        e.geo.view = super::layout::prect(s, view);
        // Estimating rows: the lines near the view become exact (which can move the scrolling and the caret's row),
        // so rowing and revealing go round until the caret stays put.
        let est = e.estimating();
        for _ in 0..if est { 4 } else { 1 } {
            if est {
                e.ensure_rows(&ctx);
                content[1] = e.text_height(&ctx) as f32 / s;
                let st = &mut e.scroll;
                st.content[1] = content[1].max(vlen[1]);
                st.offset[1] = st.offset[1].min(st.max_offset(1)).max(0.0);
            }
            if !e.reveal {
                break;
            }
            let (x, row) = e.caret_at(&ctx);
            let x = x / s;
            let (top, rh) = e.row_geo(&ctx, row);
            let b = [x, top as f32 / s, x + cw as f32 / s, (top + i64::from(rh)) as f32 / s];
            let st = &mut e.scroll;
            let was = st.offset;
            for a in 0..2 {
                let off = st.offset[a];
                let new = if b[a] < off {
                    b[a]
                } else if b[a + 2] > off + vlen[a] {
                    (b[a + 2] - vlen[a]).min(b[a])
                } else {
                    off
                };
                st.offset[a] = new.min(st.max_offset(a)).max(0.0);
            }
            if st.offset == was {
                break;
            }
        }
        e.reveal = false;
        let mut parts = Vec::new();
        for a in 0..2 {
            if !need[a] {
                continue;
            }
            let st = &e.scroll;
            let mut track = [0.0f32; 4];
            (track[a], track[a + 2]) = st.track[a];
            (track[1 - a], track[3 - a]) = (view[3 - a], view[3 - a] + bw);
            let (t, len) = st.thumb(a, bw);
            let mut thumb = track;
            (thumb[a], thumb[a + 2]) = (t, t + len);
            parts.push(Part { kind: PartKind::Track(a), rect: super::layout::prect(s, track) });
            parts.push(Part { kind: PartKind::Thumb(a), rect: super::layout::prect(s, thumb) });
        }
        if let Ok(n) = self.node_mut(id) {
            n.parts = parts;
        }
    }
}

pub(super) use geo::{draw, Paint};

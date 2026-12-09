//! Text editing behind text inputs (one line) and text areas (many lines): one editor with a selection, undo and
//! redo, a clipboard hook and IME composition, and how it is laid out, drawn and driven by keys and the pointer.
//!
//! Positions are character offsets into the whole text (a line break counts as one character). The buffer keeps
//! one `String` per line with cached line starts, so an edit touches only its own lines; only the lines that show
//! are measured and drawn (with wrapping on, every line is wrapped once and the wrap points are kept until it is
//! edited or the width changes).

use std::cell::OnceCell;
use std::collections::VecDeque;

use super::panels::{Drag, Part, PartKind, ScrollState};
use super::{contains, Content, DrawCmd, FontId, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind};
use crate::actions::Mods;
use crate::surface::{Color, Rect};
use crate::text::Font;
use crate::unicode;

/// Where copied and cut text goes and pasted text comes from ([`Ui::set_clipboard`]). The default keeps a string
/// inside the `Ui`; an app connects the system clipboard by giving its own.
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
/// A text area's `Fit` height, in lines.
pub(super) const AREA_FIT_LINES: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Typing,
    Deleting,
    /// A paste, cut, IME commit or call: always a group of its own.
    Own,
}

/// One change: at `at`, `removed` gave way to `inserted`.
#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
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

/// Layout facts, in physical pixels: the font and size the caches were made with, the line height, the wrap width
/// and (text areas) the box the text shows through.
#[derive(Clone, Copy, Debug)]
struct Geo {
    font: u32,
    px: f32,
    lh: i32,
    wrap_w: i32,
    view: Rect,
}

/// A text input's or text area's text and editing state.
#[derive(Clone, Debug)]
pub(super) struct TextEditor {
    pub multi: bool,
    lines: Vec<String>,
    /// Where each line starts (characters before it, line breaks included).
    starts: Vec<usize>,
    total: usize,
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
    widths: Vec<Option<i32>>,
    wraps: Vec<Option<Vec<usize>>>,
    /// With wrapping: the first row of each line, then the number of rows.
    row_starts: Vec<usize>,
    rows_dirty: bool,
    geo: Geo,
    caret_rect: Option<Rect>,
    /// Tab queues `Complete` instead of moving the focus (text inputs; 0.34).
    pub completes: bool,
    /// After a double or triple click: the word or line it selected, which drag-selecting extends by words or
    /// lines (`true`: lines).
    unit: Option<(bool, usize, usize)>,
}

/// Byte offset of character `col` in `line` (its length past the end).
fn byte_at(line: &str, col: usize) -> usize {
    line.char_indices().nth(col).map_or(line.len(), |(b, _)| b)
}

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

/// Where a line breaks into rows no wider than `width`: the character offsets the later rows start at. Rows break
/// after the last space that fits (spaces hang at a row's end), or inside a word too long for a row (between its
/// grapheme clusters).
fn wrap_points(font: &mut Font, line: &str, px: f32, width: i32) -> Vec<usize> {
    let mut points = Vec::new();
    if width <= 0 || font.measure(line, px).0 <= width {
        return points;
    }
    let idx: Vec<usize> = line.char_indices().map(|(b, _)| b).chain([line.len()]).collect();
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut start = 0;
    while start < n {
        if font.measure(&line[idx[start]..], px).0 <= width {
            break;
        }
        let (mut lo, mut hi) = (start + 1, n);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if font.measure(&line[idx[start]..idx[mid]], px).0 <= width {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let mut end = lo;
        // Rows break between grapheme clusters (a cluster wider than the row gets a row of its own).
        if !unicode::is_grapheme_boundary(line, idx[end]) {
            let down = unicode::prev_grapheme_boundary(line, idx[end]);
            let to = if down > idx[start] { down } else { unicode::next_grapheme_boundary(line, idx[end]) };
            end = idx.partition_point(|&b| b < to);
        }
        if let Some(sp) = (start + 2..=end).rev().find(|&i| chars[i - 1].is_whitespace()) {
            end = sp;
        }
        while end < n && chars[end].is_whitespace() {
            end += 1;
        }
        if end >= n {
            break;
        }
        points.push(end);
        start = end;
    }
    points
}

impl TextEditor {
    pub fn new(multi: bool, text: &str) -> Self {
        let mut e = Self {
            multi,
            lines: vec![String::new()],
            starts: vec![0],
            total: 0,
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
            widths: vec![None],
            wraps: vec![None],
            row_starts: Vec::new(),
            rows_dirty: true,
            geo: Geo { font: 0, px: 0.0, lh: 1, wrap_w: 0, view: Rect { x: 0, y: 0, w: 0, h: 0 } },
            caret_rect: None,
            completes: false,
            unit: None,
        };
        e.set(text);
        e
    }

    /// Replace the whole text (cleaned and limited), caret at the end, history cleared.
    pub fn set(&mut self, text: &str) {
        let t = self.fit(0, self.total, text);
        self.raw_replace(0, self.total, &t);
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
            s.chars().filter(|&c| c == '\n' || !c.is_control()).collect()
        } else {
            s.chars().filter(|c| !c.is_control()).collect()
        }
    }

    /// `text` cleaned and cut to what the limit allows in place of `a..b`.
    fn fit(&self, a: usize, b: usize, text: &str) -> String {
        let t = self.clean(text);
        match self.max_chars {
            Some(m) => t.chars().take(m.saturating_sub(self.total - (b - a))).collect(),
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

    /// (line, column) of a position.
    fn lc(&self, pos: usize) -> (usize, usize) {
        let l = self.starts.partition_point(|&s| s <= pos).saturating_sub(1);
        (l, pos - self.starts[l])
    }

    pub fn slice(&self, a: usize, b: usize) -> String {
        let ((l0, c0), (l1, c1)) = (self.lc(a), self.lc(b));
        let (first, last) = (&self.lines[l0], &self.lines[l1]);
        if l0 == l1 {
            return first[byte_at(first, c0)..byte_at(first, c1)].to_string();
        }
        let mut out = first[byte_at(first, c0)..].to_string();
        for line in &self.lines[l0 + 1..l1] {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(&last[..byte_at(last, c1)]);
        out
    }

    /// Replace `a..b` by `text` (already cleaned), touching only the lines involved; the removed text.
    fn raw_replace(&mut self, a: usize, b: usize, text: &str) -> String {
        let removed = self.slice(a, b);
        let ((l0, c0), (l1, c1)) = (self.lc(a), self.lc(b));
        let head = self.lines[l0][..byte_at(&self.lines[l0], c0)].to_string();
        let tail = self.lines[l1][byte_at(&self.lines[l1], c1)..].to_string();
        let mut new: Vec<String> = text.split('\n').map(str::to_string).collect();
        new[0].insert_str(0, &head);
        new.last_mut().expect("split gives one piece or more").push_str(&tail);
        let n = new.len();
        let delta = text.chars().count() as isize - (b - a) as isize;
        for s in &mut self.starts[l1 + 1..] {
            *s = (*s as isize + delta) as usize;
        }
        self.lines.splice(l0..=l1, new);
        self.widths.splice(l0..=l1, std::iter::repeat_n(None, n));
        self.wraps.splice(l0..=l1, std::iter::repeat_n(None, n));
        let mut s = self.starts[l0];
        let mut add = Vec::with_capacity(n - 1);
        for line in &self.lines[l0..l0 + n - 1] {
            s += line.chars().count() + 1;
            add.push(s);
        }
        self.starts.splice(l0 + 1..=l1, add);
        self.total = (self.total as isize + delta) as usize;
        self.joined = OnceCell::new();
        self.rows_dirty = true;
        removed
    }

    fn sel(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    fn move_to(&mut self, pos: usize, extend: bool) {
        self.caret = pos.min(self.total);
        if !extend {
            self.anchor = self.caret;
        }
        (self.goal, self.merge) = (None, None);
        self.reveal = true;
    }

    fn select(&mut self, (a, b): (usize, usize)) {
        (self.anchor, self.caret) = (a.min(self.total), b.min(self.total));
        (self.goal, self.merge) = (None, None);
        self.reveal = true;
    }

    /// Replace `a..b` by `text` (cleaned and limited) as an undoable edit; the caret goes after it. Whether the text
    /// changed.
    fn edit(&mut self, a: usize, b: usize, text: &str, kind: EditKind, now: f64) -> bool {
        let text = self.fit(a, b, text);
        if a == b && text.is_empty() {
            return false;
        }
        let before = (self.anchor, self.caret);
        let removed = self.raw_replace(a, b, &text);
        let pos = a + text.chars().count();
        (self.anchor, self.caret, self.goal) = (pos, pos, None);
        self.reveal = true;
        self.redo.clear();
        let can = self.merge.is_some_and(|m| {
            m.kind == kind
                && kind != EditKind::Own
                && before == (m.caret, m.caret)
                && (0.0..MERGE_PAUSE).contains(&(now - m.time))
        });
        let merged = can && self.undo.back_mut().is_some_and(|g| merge_into(g, kind, a, &removed, &text));
        if merged {
            self.undo.back_mut().expect("merged into it").after = (pos, pos);
        } else if self.undo_limit > 0 {
            self.undo.push_back(Group {
                edits: vec![Edit { at: a, removed, inserted: text }],
                before,
                after: (pos, pos),
            });
            while self.undo.len() > self.undo_limit {
                self.undo.pop_front();
            }
        }
        self.merge = (kind != EditKind::Own).then_some(Merge { kind, time: now, caret: pos });
        true
    }

    fn undo(&mut self) -> bool {
        let Some(g) = self.undo.pop_back() else { return false };
        for e in g.edits.iter().rev() {
            self.raw_replace(e.at, e.at + e.inserted.chars().count(), &e.removed);
        }
        self.select(g.before);
        self.redo.push(g);
        true
    }

    fn redo(&mut self) -> bool {
        let Some(g) = self.redo.pop() else { return false };
        for e in &g.edits {
            self.raw_replace(e.at, e.at + e.removed.chars().count(), &e.inserted);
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
        let b = byte_at(line, c);
        if b >= line.len() {
            return pos + 1;
        }
        pos + line[b..unicode::next_grapheme_boundary(line, b)].chars().count()
    }

    /// The position before the grapheme cluster that ends at `pos` (a line break counts as one).
    fn prev_cluster(&self, pos: usize) -> usize {
        let (l, c) = self.lc(pos.min(self.total));
        if c == 0 {
            return pos.min(self.total).saturating_sub(1);
        }
        let line = &self.lines[l];
        let b = byte_at(line, c);
        self.starts[l] + c - line[unicode::prev_grapheme_boundary(line, b)..b].chars().count()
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
        let b = byte_at(line, c);
        let cluster = &line[unicode::prev_grapheme_boundary(line, b)..b];
        if cluster.chars().any(goes_whole) {
            self.starts[l] + c - cluster.chars().count()
        } else {
            self.starts[l] + c - 1
        }
    }

    /// The end of the next word: white space skipped (across lines), then a word, or a run of other segments
    /// (punctuation, symbols).
    fn word_right(&self, p: usize) -> usize {
        let (mut l, c) = self.lc(p.min(self.total));
        let mut b = byte_at(&self.lines[l], c);
        loop {
            let line = &self.lines[l];
            if let Some(e) = word_end(line, b) {
                return self.starts[l] + line[..e].chars().count();
            }
            if l + 1 == self.lines.len() {
                return self.total;
            }
            (l, b) = (l + 1, 0);
        }
    }

    /// The start of the previous word: [`Self::word_right`] going left.
    fn word_left(&self, p: usize) -> usize {
        let (mut l, c) = self.lc(p.min(self.total));
        let mut b = byte_at(&self.lines[l], c);
        loop {
            let line = &self.lines[l];
            if let Some(s) = word_start(line, b) {
                return self.starts[l] + line[..s].chars().count();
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
        let b = byte_at(line, c).min(unicode::prev_grapheme_boundary(line, line.len()));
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
        (start + line[..a].chars().count(), start + line[..e].chars().count())
    }

    /// The line at a position, with its line break.
    fn line_at(&self, pos: usize) -> (usize, usize) {
        let l = self.lc(pos).0;
        (self.starts[l], (self.line_end(l) + 1).min(self.total))
    }

    // ---- rows (a line is one row unless a text area wraps it)

    fn wrapping(&self) -> bool {
        self.multi && self.wrap
    }

    fn points(&self, l: usize) -> &[usize] {
        if self.wrapping() {
            self.wraps[l].as_deref().unwrap_or(&[])
        } else {
            &[]
        }
    }

    fn rows_in(&self, l: usize) -> usize {
        self.points(l).len() + 1
    }

    fn rows_valid(&self) -> bool {
        self.wrapping() && !self.rows_dirty && self.row_starts.len() == self.lines.len() + 1
    }

    fn total_rows(&self) -> usize {
        if self.rows_valid() {
            self.row_starts[self.lines.len()]
        } else {
            self.lines.len()
        }
    }

    fn first_row(&self, l: usize) -> usize {
        if self.rows_valid() {
            self.row_starts[l]
        } else {
            l
        }
    }

    /// (line, row within it) of a row.
    fn line_of_row(&self, row: usize) -> (usize, usize) {
        let last = self.lines.len() - 1;
        if self.rows_valid() {
            let l = self.row_starts.partition_point(|&s| s <= row).saturating_sub(1).min(last);
            (l, (row - self.row_starts[l]).min(self.rows_in(l) - 1))
        } else {
            (row.min(last), 0)
        }
    }

    /// The columns a row of a line covers.
    fn row_cols(&self, l: usize, k: usize) -> (usize, usize) {
        let pts = self.points(l);
        let start = if k == 0 { 0 } else { pts[k - 1] };
        (start, pts.get(k).copied().unwrap_or(self.line_len(l)))
    }

    /// (row, line, row within the line) of a position (at a wrap point: the later row).
    fn pos_row(&self, pos: usize) -> (usize, usize, usize) {
        let (l, c) = self.lc(pos);
        let k = self.points(l).partition_point(|&p| p <= c);
        (self.first_row(l) + k, l, k)
    }

    /// The column a caret may stop at at the end of a row: a wrapped row's last cluster start (before the space it
    /// ends with, or before its last cluster when a word too long was cut), otherwise its end.
    fn row_end(&self, l: usize, k: usize) -> usize {
        let (rs, re) = self.row_cols(l, k);
        if k + 1 < self.rows_in(l) && re > rs {
            let line = &self.lines[l];
            let b = byte_at(line, re);
            (re - line[unicode::prev_grapheme_boundary(line, b)..b].chars().count()).max(rs)
        } else {
            re
        }
    }

    fn set_geo(&mut self, font: u32, px: f32, lh: i32, wrap_w: i32) {
        if font != self.geo.font || px.to_bits() != self.geo.px.to_bits() {
            self.widths.iter_mut().for_each(|w| *w = None);
            self.wraps.iter_mut().for_each(|w| *w = None);
            self.rows_dirty = true;
        } else if wrap_w != self.geo.wrap_w {
            self.wraps.iter_mut().for_each(|w| *w = None);
            self.rows_dirty = true;
        }
        (self.geo.font, self.geo.px, self.geo.lh, self.geo.wrap_w) = (font, px, lh, wrap_w);
    }

    /// Wrap the lines not wrapped yet and index the rows.
    fn ensure(&mut self, font: &mut Font) {
        if !self.wrapping() {
            return;
        }
        let (px, w) = (self.geo.px, self.geo.wrap_w);
        for (l, wrap) in self.wraps.iter_mut().enumerate() {
            if wrap.is_none() {
                *wrap = Some(wrap_points(font, &self.lines[l], px, w));
                self.rows_dirty = true;
            }
        }
        if self.rows_dirty || self.row_starts.len() != self.lines.len() + 1 {
            self.row_starts.clear();
            let mut s = 0;
            for l in 0..self.lines.len() {
                self.row_starts.push(s);
                s += self.rows_in(l);
            }
            self.row_starts.push(s);
            self.rows_dirty = false;
        }
    }

    /// How far (physical pixels) column `col` of line `l` is from column `rs`.
    fn x_of(&self, font: &mut Font, px: f32, l: usize, rs: usize, col: usize) -> i32 {
        let line = &self.lines[l];
        font.measure(&line[byte_at(line, rs)..byte_at(line, col)], px).0
    }

    /// The column of a row nearest to `x` (physical pixels from the row's start), at a grapheme cluster boundary
    /// (or the row's own ends).
    fn col_at(&self, font: &mut Font, px: f32, l: usize, (rs, re): (usize, usize), x: i32) -> usize {
        let line = &self.lines[l];
        let (b0, b1) = (byte_at(line, rs), byte_at(line, re));
        // (byte, column) of each cluster boundary of the row.
        let mut bounds = vec![(b0, rs)];
        for g in unicode::graphemes(&line[b0..b1]) {
            let (b, c) = bounds[bounds.len() - 1];
            bounds.push((b + g.len(), c + g.chars().count()));
        }
        let mut width = |i: usize| font.measure(&line[b0..bounds[i].0], px).0;
        let (mut lo, mut hi) = (0, bounds.len() - 1);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if width(mid) >= x {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        if lo > 0 && x - width(lo - 1) <= width(lo) - x {
            lo -= 1;
        }
        bounds[lo].1
    }

    /// The widest line measured so far after measuring the rows `first..last` and the caret's line.
    fn measured_width(&mut self, font: &mut Font, first: usize, last: usize) -> i32 {
        let px = self.geo.px;
        let caret_line = self.lc(self.caret).0;
        let lines = (first..last.min(self.lines.len())).chain([caret_line]);
        for l in lines {
            if self.widths[l].is_none() {
                self.widths[l] = Some(font.measure(&self.lines[l], px).0);
            }
        }
        self.widths.iter().flatten().copied().max().unwrap_or(0)
    }

    /// Move the caret `delta` rows (keeping the column it aims for); past the first or last row, to the very start
    /// or end.
    fn vertical(&mut self, font: &mut Font, delta: isize, extend: bool) {
        self.ensure(font);
        let px = self.geo.px;
        let (row, l, k) = self.pos_row(self.caret);
        let goal = self.goal.unwrap_or_else(|| self.x_of(font, px, l, self.row_cols(l, k).0, self.caret));
        let target = row as isize + delta;
        let pos = if target < 0 {
            0
        } else if target >= self.total_rows() as isize {
            self.total
        } else {
            let (tl, tk) = self.line_of_row(target as usize);
            let cols = (self.row_cols(tl, tk).0, self.row_end(tl, tk));
            self.starts[tl] + self.col_at(font, px, tl, cols, goal)
        };
        self.move_to(pos, extend);
        self.goal = Some(goal);
    }

    /// The start or end of the caret's row.
    fn row_edge(&mut self, font: &mut Font, end: bool) -> usize {
        self.ensure(font);
        let (_, l, k) = self.pos_row(self.caret);
        self.starts[l] + if end { self.row_end(l, k) } else { self.row_cols(l, k).0 }
    }
}

/// Join an edit to the group's last one when it continues it: typing right after it (but not a word after a
/// space), or deleting next to it.
fn merge_into(g: &mut Group, kind: EditKind, a: usize, removed: &str, inserted: &str) -> bool {
    let Some(last) = g.edits.last_mut() else { return false };
    match kind {
        EditKind::Typing => {
            let space_then_word =
                last.inserted.ends_with(char::is_whitespace) && !inserted.starts_with(char::is_whitespace);
            if !removed.is_empty() || a != last.at + last.inserted.chars().count() || space_then_word {
                return false;
            }
            last.inserted.push_str(inserted);
            true
        }
        EditKind::Deleting => {
            if !inserted.is_empty() || !last.inserted.is_empty() {
                return false;
            }
            if a + removed.chars().count() == last.at {
                last.at = a;
                last.removed.insert_str(0, removed);
            } else if a == last.at {
                last.removed.push_str(removed);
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
    /// Only the lines that show are measured and drawn, so it holds long texts. Lines scroll sideways unless
    /// wrapping is on ([`Ui::set_wrap`]); scrollbars show as needed, and the wheel scrolls it. Its `Fit` size is the
    /// theme's `text_input_length` by four lines; along a `Fill` axis it asks for nothing.
    ///
    /// Editing (positions are character offsets into the whole text, a line break counting as one):
    /// typed text ([`Ui::type_text`]) replaces the selection; Enter starts a new line and Ctrl+Enter queues
    /// [`UiEventKind::Submitted`]. Arrows move the caret (Up and Down by rows, aiming at the same x), Shift with a
    /// move extends the selection, Ctrl or Alt with Left/Right moves by words, Home/End (or Super+Left/Right) go to
    /// the row's ends, Ctrl+Home/End (or Super+Up/Down) to the text's ends, and Page Up/Down move by a page.
    /// Backspace and Delete remove the selection or a character (with Ctrl or Alt a word, with Super up to the
    /// line's start or end). Ctrl (or Super on a Mac) with A selects everything; with C, X and V copies, cuts and
    /// pastes through the clipboard ([`Ui::set_clipboard`]); with Z undoes and with Shift+Z (or Ctrl+Y) redoes.
    ///
    /// The pointer: a press places the caret (Shift+press extends the selection), dragging selects (scrolling when
    /// the pointer leaves the text, also while it is held still and the `Ui` steps), a double click selects a word
    /// and a triple click a line (presses within half a second of [`Ui::step`] time).
    ///
    /// Undo keeps up to 1000 steps ([`Ui::set_undo_limit`]). Typing and deleting join the step before until a
    /// pause of a second of step time, a caret move or click, a switch between typing and deleting, or a new word
    /// after a space; a paste, a cut and an IME commit are steps of their own.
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

    /// The editor and its font together.
    fn editor_font(&mut self, id: WidgetId) -> Option<(&mut TextEditor, &mut Font)> {
        let Ui { nodes, fonts, .. } = self;
        let n = nodes.get_mut((id.0 as usize).wrapping_sub(1))?.as_mut()?;
        let font = n.font.0 as usize - 1;
        match &mut n.content {
            Content::Text(e) => Some((e, &mut fonts[font])),
            _ => None,
        }
    }

    /// After a change to an editor: redraw, lay a text area out again when it changed or should reveal the caret,
    /// and queue `Changed` when asked.
    fn edited(&mut self, id: WidgetId, changed: bool, notify: bool) {
        self.draw_dirty = true;
        if self.editor(id).is_some_and(|e| e.multi && (changed || e.reveal)) {
            self.layout_dirty = true;
        }
        if changed && notify {
            self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
        }
    }

    /// Where a text input's or text area's caret is: a character offset into its text.
    pub fn caret(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).map(|e| e.caret)
    }

    /// A text input's or text area's selection as (anchor, caret), character offsets; they are equal when nothing
    /// is selected. The anchor is the end that stays when Shift+arrows move the caret.
    pub fn text_selection(&self, id: WidgetId) -> Option<(usize, usize)> {
        self.editor(id).map(|e| (e.anchor, e.caret))
    }

    /// Select from `anchor` to `caret` (character offsets, at most [`Ui::text_len`]) and scroll the caret into
    /// view. Queues nothing.
    pub fn set_text_selection(&mut self, id: WidgetId, anchor: usize, caret: usize) -> Result<(), UiError> {
        let e = self.editor_or(id)?;
        super::check(anchor.max(caret) <= e.total, "text positions are at most the text's length in characters")?;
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

    /// How many characters a text input's or text area's text has (line breaks count one each).
    pub fn text_len(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).map(|e| e.total)
    }

    /// How many lines a text area's text has (1 for an empty one, and always 1 for a text input).
    pub fn text_line_count(&self, id: WidgetId) -> Option<usize> {
        self.editor(id).map(|e| e.lines.len())
    }

    /// Replace the characters `start..end` of a text input's or text area's text with `text` (cleaned and limited
    /// as typed text is), as one undo step; the caret goes after the new text. Queues nothing.
    pub fn replace_range(&mut self, id: WidgetId, start: usize, end: usize, text: &str) -> Result<(), UiError> {
        let now = self.time;
        let e = self.editor_or(id)?;
        super::check(start <= end && end <= e.total, "a text range is start <= end <= the text's length")?;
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

    /// The most characters a text input or text area holds (`None`, the default, for no limit). Longer text is cut
    /// at once (which clears its undo history).
    pub fn set_max_chars(&mut self, id: WidgetId, max: Option<usize>) -> Result<(), UiError> {
        let e = self.editor_or(id)?;
        e.max_chars = max;
        let cut = max.is_some_and(|m| e.total > m);
        if let Some(m) = max.filter(|_| cut) {
            e.raw_replace(m, e.total, "");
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
            e.rows_dirty = true;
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
    /// the part of it the IME is working on, (start, end) in characters of `text`, underlined more heavily, with
    /// the caret at its end. An empty `text` removes it. The composition is not in the text or the undo history.
    /// Returns whether a text input or text area has focus.
    pub fn ime_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) -> bool {
        let Some(f) = self.focused_editor() else { return false };
        let e = self.editor_mut(f).expect("a text widget");
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        let n = clean.chars().count();
        let cursor = cursor.map(|(a, b)| (a.min(b).min(n), a.max(b).min(n)));
        e.preedit = (!clean.is_empty()).then_some((clean, cursor));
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
        let (a, b) = e.sel();
        let changed = e.edit(a, b, text, EditKind::Own, now);
        self.edited(f, changed, true);
        true
    }

    /// The IME dropped its composition. Returns whether a text input or text area has focus.
    pub fn ime_cancel(&mut self) -> bool {
        let Some(f) = self.focused_editor() else { return false };
        self.editor_mut(f).expect("a text widget").preedit = None;
        self.edited(f, false, false);
        true
    }

    /// The focused editor's caret rectangle in physical pixels, as of the last draw (where the IME's candidate
    /// window should go); `None` when no text input or text area has focus or it has not been drawn focused.
    pub fn ime_rect(&self) -> Option<Rect> {
        self.focused_editor().and_then(|f| self.editor(f)).and_then(|e| e.caret_rect)
    }

    /// Apply an editing key to the focused text input or text area. Whether it was one.
    pub(super) fn text_key(&mut self, id: WidgetId, code: i32, mods: Mods) -> bool {
        use crate::keys::*;
        let cmd = mods.contains(Mods::CTRL) || mods.contains(Mods::SUPER);
        let (shift, sup) = (mods.contains(Mods::SHIFT), mods.contains(Mods::SUPER));
        let word = mods.contains(Mods::CTRL) || mods.contains(Mods::ALT);
        let now = self.time;
        let paste = if cmd && code == BK_K_V { self.clipboard.get() } else { None };
        let Some((e, font)) = self.editor_font(id) else { return false };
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
                copy = Some(e.slice(a, b)).filter(|s| !s.is_empty());
                code == BK_K_X && e.edit(a, b, "", EditKind::Own, now)
            }
            BK_K_V if cmd => {
                let (a, b) = e.sel();
                paste.is_some_and(|p| e.edit(a, b, &p, EditKind::Own, now))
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
                let pos = if sup {
                    e.row_edge(font, right)
                } else if word {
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
            BK_K_UP | BK_K_DOWN if multi => {
                let down = code == BK_K_DOWN;
                if sup {
                    e.move_to(if down { e.total } else { 0 }, shift);
                } else {
                    e.vertical(font, if down { 1 } else { -1 }, shift);
                }
                false
            }
            BK_K_PAGEUP | BK_K_PAGEDOWN if multi => {
                e.vertical(font, if code == BK_K_PAGEDOWN { page } else { -page }, shift);
                false
            }
            BK_K_HOME | BK_K_END => {
                let end = code == BK_K_END;
                let pos = match (mods.contains(Mods::CTRL), end) {
                    (true, true) => e.total,
                    (true, false) => 0,
                    (false, _) => e.row_edge(font, end),
                };
                e.move_to(pos, shift);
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
        if let Some(t) = copy {
            self.clipboard.set(&t);
        }
        self.edited(id, changed, true);
        true
    }

    /// The text position nearest to window pixel (x, y) in a text input or text area, as of the last layout and
    /// draw.
    fn text_pos_at(&mut self, id: WidgetId, x: i32, y: i32) -> usize {
        let cb = super::draw::content_box(self, id);
        let n = self.node(id).expect("a live widget");
        let px = n.style.unwrap_or(self.theme.text_input).text_px * self.scale;
        let s = self.scale;
        let Some((e, font)) = self.editor_font(id) else { return 0 };
        if !e.multi {
            return e.col_at(font, px, 0, (0, e.total), x - cb.x + e.hscroll);
        }
        e.ensure(font);
        let (view, lh) = (e.geo.view, e.geo.lh.max(1));
        let (ox, oy) = ((e.scroll.offset[0] * s).round() as i32, (e.scroll.offset[1] * s).round() as i32);
        let row = (y - view.y + oy).div_euclid(lh).clamp(0, e.total_rows() as i32 - 1) as usize;
        let (l, k) = e.line_of_row(row);
        let cols = (e.row_cols(l, k).0, e.row_end(l, k));
        e.starts[l] + e.col_at(font, e.geo.px, l, cols, x - view.x + ox)
    }

    /// A left press on the text of a text input or text area: place the caret (Shift: extend the selection),
    /// select a word or line on a double or triple click, and start drag-selecting.
    pub(super) fn text_press(&mut self, id: WidgetId, x: i32, y: i32) {
        let pos = self.text_pos_at(id, x, y);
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
            1 => e.move_to(pos, shift),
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
        let pos = self.text_pos_at(id, x, y);
        let e = self.editor_mut(id).expect("a text widget");
        if let Some((lines, a0, b0)) = e.unit.filter(|u| u.2 <= e.total) {
            // By whole words or lines: the first one stays selected, the one under the pointer joins it.
            let (a, b) = if lines { e.line_at(pos) } else { e.word_at(pos) };
            let sel = if a < a0 { (b0, a) } else { (a0, b.max(b0)) };
            if sel != (e.anchor, e.caret) {
                e.select(sel);
                self.edited(id, false, false);
            }
        } else if pos != e.caret {
            e.move_to(pos, true);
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
        let px = n.style.unwrap_or(self.theme.text_input).text_px * s;
        let fid = n.font.0;
        let lo = [r[0] + pad.left, r[1] + pad.top];
        let hi = [(r[2] - pad.right).max(lo[0]), (r[3] - pad.bottom).max(lo[1])];
        let bw = self.theme.scrollbar_width;
        let cw = (s.round() as i32).max(1);
        let Some((e, font)) = self.editor_font(id) else { return };
        let lh = font.measure("", px).1.max(1);
        let lhl = lh as f32 / s;
        let avail = [hi[0] - lo[0], hi[1] - lo[1]];
        let mut need = [false; 2];
        let mut content = [0.0f32; 2];
        for _ in 0..3 {
            let w = (avail[0] - if need[1] { bw } else { 0.0 }).max(0.0);
            let h = (avail[1] - if need[0] { bw } else { 0.0 }).max(0.0);
            e.set_geo(fid, px, lh, ((w * s).floor() as i32 - cw).max(0));
            e.ensure(font);
            content[1] = e.total_rows() as f32 * lhl;
            content[0] = if e.wrap {
                w
            } else {
                let first = (e.scroll.offset[1] / lhl).floor().max(0.0) as usize;
                let last = ((e.scroll.offset[1] + h) / lhl).ceil().max(0.0) as usize + 1;
                (e.measured_width(font, first, last) + cw) as f32 / s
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
        if e.reveal {
            let (row, l, k) = e.pos_row(e.caret);
            let x = e.x_of(font, px, l, e.row_cols(l, k).0, e.caret) as f32 / s;
            let pre = e.preedit.as_ref().map_or(0, |(p, _)| font.measure(p, px).0) as f32 / s;
            let b = [x, row as f32 * lhl, x + pre + cw as f32 / s, (row + 1) as f32 * lhl];
            let st = &mut e.scroll;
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
            e.reveal = false;
        }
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

/// How text rows are drawn.
struct Look<'a> {
    px: f32,
    fid: FontId,
    color: Color,
    sel_color: Color,
    focused: bool,
    sel: (usize, usize),
    pre: Option<&'a (String, Option<(usize, usize)>)>,
    cw: i32,
    line_w: i32,
}

/// Draw one row (line `l`, columns rs..re) with its left edge at x0 and top at y, `h` tall: its selection, text,
/// and the composition and caret if the caret is on it. The caret's rectangle, if drawn.
#[allow(clippy::too_many_arguments)]
fn draw_row(
    cmds: &mut Vec<DrawCmd>,
    font: &mut Font,
    e: &TextEditor,
    look: &Look,
    l: usize,
    (rs, re): (usize, usize),
    x0: i32,
    y: i32,
    h: i32,
) -> Option<Rect> {
    let (px, color) = (look.px, look.color);
    let line = &e.lines[l];
    let base = e.starts[l];
    let shown = &line[byte_at(line, rs)..byte_at(line, re)];
    let (_, cl, ck) = e.pos_row(e.caret);
    let caret_here = look.focused && cl == l && e.row_cols(l, ck).0 == rs;
    let split = if caret_here { byte_at(shown, e.caret - base - rs) } else { 0 };
    let x_caret = if caret_here { font.measure(&shown[..split], px).0 } else { 0 };
    let (a, b) = look.sel;
    if look.focused && look.pre.is_none() && a < b {
        let (sa, sb) = (a.max(base + rs), b.min(base + re));
        let newline = re == e.line_len(l) && l + 1 < e.lines.len() && b > base + re && a <= base + re;
        if sa < sb || newline {
            let xa = e.x_of(font, px, l, rs, sa.min(base + re) - base);
            let xb = e.x_of(font, px, l, rs, sb.max(sa) - base);
            let extra = if newline { ((px * 0.3).round() as i32).max(1) } else { 0 };
            let r = Rect { x: x0 + xa, y, w: xb - xa + extra, h };
            if r.w > 0 && look.sel_color.a > 0 {
                cmds.push(DrawCmd::Rect { rect: r, color: look.sel_color });
            }
        }
    }
    let text = match look.pre {
        Some((p, _)) if caret_here => format!("{}{}{}", &shown[..split], p, &shown[split..]),
        _ => shown.to_string(),
    };
    if !text.is_empty() && color.a > 0 {
        cmds.push(DrawCmd::Text { x: x0, y, text, px, color, font: look.fid });
    }
    if !caret_here {
        return None;
    }
    let mut cx = x0 + x_caret;
    if let Some((p, cursor)) = look.pre {
        let lw = look.line_w;
        let pw = font.measure(p, px).0;
        if color.a > 0 {
            cmds.push(DrawCmd::Rect { rect: Rect { x: cx, y: y + h - lw, w: pw, h: lw }, color });
        }
        if let Some((ca, cb)) = cursor.filter(|c| c.0 < c.1) {
            let xa = font.measure(&p[..byte_at(p, ca)], px).0;
            let xb = font.measure(&p[..byte_at(p, cb)], px).0;
            if color.a > 0 {
                let heavy = Rect { x: cx + xa, y: y + h - 2 * lw, w: xb - xa, h: 2 * lw };
                cmds.push(DrawCmd::Rect { rect: heavy, color });
            }
        }
        let end = cursor.map_or(p.chars().count(), |c| c.1);
        cx += font.measure(&p[..byte_at(p, end)], px).0;
    }
    let r = Rect { x: cx, y, w: look.cw, h };
    if color.a > 0 {
        cmds.push(DrawCmd::Rect { rect: r, color });
    }
    Some(r)
}

/// Draw a text input or text area: selection, text, IME composition and caret (the last three only while it has
/// focus), clipped to its text box.
pub(super) fn draw(ui: &mut Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId, color: Color, px: f32, fid: FontId) {
    let cb = super::draw::content_box(ui, id);
    let focused = ui.focus == Some(id);
    let (s, sel_color) = (ui.scale, ui.theme.selection);
    let cw = (s.round() as i32).max(1);
    let Some((e, font)) = ui.editor_font(id) else { return };
    let pre = e.preedit.clone().filter(|_| focused);
    let look = Look { px, fid, color, sel_color, focused, sel: e.sel(), pre: pre.as_ref(), cw, line_w: cw };
    let mut caret_rect = None;
    if !e.multi {
        // Scroll so the caret (and the composition) shows, and no further than the text needs.
        let line = &e.lines[0];
        let pre_w = pre.as_ref().map_or(0, |(p, _)| font.measure(p, px).0);
        let (tw, th) = font.measure(line, px);
        let caret_x = font.measure(&line[..byte_at(line, e.caret)], px).0 + pre_w;
        let mut scroll = e.hscroll;
        if caret_x - scroll > cb.w - cw {
            scroll = caret_x - (cb.w - cw);
        }
        if caret_x < scroll {
            scroll = caret_x;
        }
        scroll = scroll.min((tw + pre_w + cw - cb.w).max(0)).max(0);
        e.hscroll = scroll;
        let y = cb.y + (cb.h - th).div_euclid(2);
        cmds.push(DrawCmd::PushClip(cb));
        caret_rect = draw_row(cmds, font, e, &look, 0, (0, e.total), cb.x - scroll, y, th);
        cmds.push(DrawCmd::PopClip);
    } else {
        e.ensure(font);
        let (view, lh) = (e.geo.view, e.geo.lh.max(1));
        let (ox, oy) = ((e.scroll.offset[0] * s).round() as i32, (e.scroll.offset[1] * s).round() as i32);
        let rows = e.total_rows();
        let first = (oy.div_euclid(lh).max(0) as usize).min(rows);
        let last = ((oy + view.h + lh - 1).div_euclid(lh).max(0) as usize).min(rows);
        cmds.push(DrawCmd::PushClip(view));
        for r in first..last {
            let (l, k) = e.line_of_row(r);
            let y = view.y + r as i32 * lh - oy;
            if let Some(c) = draw_row(cmds, font, e, &look, l, e.row_cols(l, k), view.x - ox, y, lh) {
                caret_rect = Some(c);
            }
        }
        cmds.push(DrawCmd::PopClip);
    }
    e.caret_rect = caret_rect;
}

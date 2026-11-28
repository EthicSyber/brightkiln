//! Session scripts: the commands of a session, recorded from a [`History`] and played back onto a document (the
//! text form is in `imaging::batch::text::session`).

use super::history::{bbox, crop, History};
use super::*;
use crate::data::{self, DataError};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// A recorded session: the commands of a [`History`] in their steps, with the steps undone and redone, as
/// [`History::record`] and [`History::take_script`] give it. Its text form (`brightkiln_session`, JSON or the
/// binary form) holds every command's values, pixels as PNG files (inline, or beside the script); see the editor
/// guide. Playing it ([`Script::play`]) onto the document it was recorded from gives the document the session
/// ended with, whatever the thread count.
///
/// ```
/// use brightkiln::imaging::doc::{Document, History, Layer, Script};
/// use brightkiln::imaging::{Depth, PixelFormat, Raster};
///
/// let start = Document::new(4, 4, Depth::U8).unwrap();
/// let mut h = History::new(start.clone(), Default::default());
/// h.record();
/// let red = Raster::from_bytes(2, 2, PixelFormat::RGBA8, &[255, 0, 0, 255].repeat(4)).unwrap();
/// let id = h.push(Layer::pixels("red", red)).unwrap();
/// h.edit(id, |l| l.opacity = 0.5).unwrap();
/// h.undo().unwrap();
/// let script = h.take_script().unwrap();
///
/// let text = script.to_text().unwrap();
/// let back = Script::from_text(&text, &Default::default()).unwrap();
/// let mut doc = start.clone();
/// back.play_document(&mut doc, &Default::default()).unwrap();
/// assert_eq!(doc, *h.document());
/// ```
#[derive(Clone, Debug)]
pub struct Script {
    /// The canvas it was recorded on: width, height, depth.
    pub(crate) canvas: (u32, u32, Depth),
    /// The history's limits when the recording started.
    pub(crate) limits: HistoryLimits,
    /// The entries, each with where it was read (scripts read from text).
    pub(crate) entries: Vec<(Entry, Option<data::Pos>)>,
}

impl Default for Script {
    fn default() -> Script {
        Script { canvas: (1, 1, Depth::U8), limits: HistoryLimits::default(), entries: Vec::new() }
    }
}

/// One entry of a script.
#[derive(Clone, Debug)]
pub(crate) enum Entry {
    /// A step: its name, its merge key and its commands.
    Step {
        name: String,
        merge: Option<String>,
        commands: Vec<Recorded>,
    },
    Undo,
    Redo,
    /// The history's limits changed.
    Limits(HistoryLimits),
}

/// A command as recorded, with the ids of the layers it made (depth first) and where it was read.
#[derive(Clone, Debug)]
pub(crate) struct Recorded {
    pub(crate) cmd: Command,
    pub(crate) ids: Vec<u64>,
    /// Ids the recorded document gave before this command that the script makes no layer with (layers of a
    /// cancelled step, say): playing skips them, so the layers get the ids they were recorded with.
    pub(crate) skip: u64,
    pub(crate) at: Option<data::Pos>,
}

/// How [`Script::play`] runs.
#[derive(Clone, Debug, Default)]
pub struct PlayOptions {
    /// Set to stop between entries (an error names the entry).
    pub cancel: Option<Arc<AtomicBool>>,
}

/// How [`Script::save`] writes a script.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptSaveOptions {
    /// Writes each picture as a PNG file in a `pixels` folder beside the script (`pixels/0001.png`, ...; files of
    /// that name are replaced) instead of inline (default false: everything in the one file).
    pub files: bool,
}

impl Script {
    /// The canvas the script was recorded on: width, height and depth. It plays only onto a document of that
    /// size and depth.
    pub fn canvas(&self) -> (u32, u32, Depth) {
        self.canvas
    }

    /// The history limits the session was recorded with (playing uses them, so the same steps are kept).
    pub fn limits(&self) -> HistoryLimits {
        self.limits
    }

    /// How many entries it has: steps, undos, redos and changes of the limits.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when it has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// A new empty document of the script's canvas (what a session recorded from an empty document starts from).
    pub fn new_document(&self) -> Result<Document, ImagingError> {
        Document::new(self.canvas.0, self.canvas.1, self.canvas.2)
    }

    /// Plays the script onto a history's document: its steps (and undos and redos) are made as recorded, in a
    /// history of the script's own limits, then the document and those steps are given to `h` (what was left to
    /// redo there is dropped; with `h`'s history off, only the document changes). Layers the script made are
    /// named by the ids the document gives them; the others by the ids recorded. Fails, changing nothing, when a
    /// step is open in `h`, the canvas differs from the script's, an entry fails (the error names the entry and
    /// the command, with its line and column for a script read from text) or the play is cancelled.
    pub fn play(&self, h: &mut History, o: &PlayOptions) -> Result<(), DataError> {
        if h.in_step() {
            return Err(DataError::new(data::Pos::default(), "a step is open: end it before playing a script"));
        }
        let d = h.document();
        let (w, ht, depth) = self.canvas;
        if (d.width(), d.height(), d.depth()) != self.canvas {
            return Err(DataError::new(
                data::Pos::default(),
                format!(
                    "the script was recorded on a {w} x {ht} canvas at {} bits; this document is {} x {} at {} bits",
                    bits(depth),
                    d.width(),
                    d.height(),
                    bits(d.depth())
                ),
            )
            .in_key("canvas"));
        }
        let mut p = History::new(d.clone(), self.limits);
        p.set_threads(h.threads());
        if h.recording() {
            p.record();
        }
        let mut map: HashMap<u64, LayerId> = HashMap::new();
        for (i, (e, pos)) in self.entries.iter().enumerate() {
            let at = |msg: String| DataError::new(pos.unwrap_or_default(), msg).in_index(i).in_key("entries");
            if o.cancel.as_ref().is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
                return Err(at("cancelled".into()));
            }
            match e {
                Entry::Limits(l) => p.set_limits(*l),
                Entry::Undo => {
                    if !p.undo().map_err(|e| at(e.message))? {
                        return Err(at("undo: there is no step to undo".into()));
                    }
                }
                Entry::Redo => {
                    if !p.redo().map_err(|e| at(e.message))? {
                        return Err(at("redo: there is no step to redo".into()));
                    }
                }
                Entry::Step { name, merge, commands } => {
                    match merge {
                        Some(k) => p.begin_merging(name, k),
                        None => p.begin(name),
                    }
                    for (j, r) in commands.iter().enumerate() {
                        let fail = |msg: String| {
                            DataError::new(r.at.or(*pos).unwrap_or_default(), msg)
                                .in_index(j)
                                .in_key("commands")
                                .in_key("step")
                                .in_index(i)
                                .in_key("entries")
                        };
                        p.doc.next_id = p.doc.next_id.saturating_add(r.skip);
                        let cmd = remap(&r.cmd, &map);
                        let made = p.apply(cmd).map_err(|e| fail(format!("{}: {}", r.cmd.name(), e.message)))?;
                        if r.ids.is_empty() {
                            continue;
                        }
                        let top = match (&r.cmd, made) {
                            (_, Some(id)) => id,
                            (Command::Replace { id, .. }, None) => find(&map, *id),
                            _ => continue,
                        };
                        let mut actual = Vec::new();
                        if let Some(l) = p.document().layer(top) {
                            depth_first(l, &mut actual);
                        }
                        if actual.len() != r.ids.len() {
                            return Err(fail(format!(
                                "{}: the script names {} layers made, the document made {}",
                                r.cmd.name(),
                                r.ids.len(),
                                actual.len()
                            )));
                        }
                        for (&rec, act) in r.ids.iter().zip(actual) {
                            map.insert(rec, act);
                        }
                    }
                    p.end().map_err(|e| at(e.message))?;
                }
            }
        }
        h.adopt(p);
        Ok(())
    }

    /// [`Script::play`] onto a document with no history of its own.
    pub fn play_document(&self, doc: &mut Document, o: &PlayOptions) -> Result<(), DataError> {
        let mut h = History::untracked(std::mem::replace(doc, Document::new(1, 1, Depth::U8).expect("one pixel")));
        let r = self.play(&mut h, o);
        *doc = h.into_document();
        r
    }
}

fn bits(d: Depth) -> u32 {
    if d == Depth::U16 {
        16
    } else {
        8
    }
}

fn find(map: &HashMap<u64, LayerId>, id: LayerId) -> LayerId {
    map.get(&id.get()).copied().unwrap_or(id)
}

/// A layer's id and those of the layers in it, depth first (as [`Document::ids`] lists them).
pub(crate) fn depth_first(l: &Layer, out: &mut Vec<LayerId>) {
    out.push(l.id());
    for c in l.children() {
        depth_first(c, out);
    }
}

/// The ids in a layer given by a command, through the map (layers to be made keep theirs: the document
/// renumbers them, or keeps them when free, as when recorded).
fn remap_layer(l: &mut Layer, map: &HashMap<u64, LayerId>) {
    if l.id.0 != 0 {
        l.id = find(map, l.id);
    }
    if let Content::Group { children, .. } = &mut l.content {
        for c in children {
            remap_layer(c, map);
        }
    }
}

/// A command with the ids recorded turned into the document's.
fn remap(cmd: &Command, map: &HashMap<u64, LayerId>) -> Command {
    let f = |id: &LayerId| find(map, *id);
    let fp = |p: &Option<LayerId>| p.map(|g| find(map, g));
    let mut c = cmd.clone();
    match &mut c {
        Command::Insert { parent, .. } => *parent = fp(parent),
        Command::Remove(id) | Command::Duplicate(id) | Command::SelectionToMask(id) | Command::SelectionToAlpha(id) => {
            *id = f(id)
        }
        Command::Move { id, parent, .. } => (*id, *parent) = (f(id), fp(parent)),
        Command::SetSettings { id, .. }
        | Command::SetOffset { id, .. }
        | Command::SetPixels { id, .. }
        | Command::WritePixels { id, .. }
        | Command::SetMask { id, .. }
        | Command::WriteMask { id, .. }
        | Command::SetStep { id, .. } => *id = f(id),
        Command::Replace { id, layer } => {
            *id = f(id);
            remap_layer(layer, map);
        }
        Command::Select { op, .. } => match op {
            SelectOp::Wand(Wand { sample: Sample::Layer(id), .. })
            | SelectOp::ColorRange(ColorRange { sample: Sample::Layer(id), .. })
            | SelectOp::FromLayer { id, .. } => *id = f(id),
            _ => {}
        },
        Command::SetMeta(_) | Command::SetDepth(_) => {}
    }
    c
}

/// What a history records while [`History::record`] is on.
#[derive(Clone, Debug)]
pub(crate) struct Recorder {
    pub(crate) script: Script,
    /// The open step: its name, merge key and commands so far.
    pub(crate) open: Option<(String, Option<String>, Vec<Recorded>)>,
    /// Writes to one layer's pixels (`false`) or mask (`true`) not recorded yet: their bounding box, recorded
    /// from the raster as it is when another change comes (a stroke becomes one write).
    pub(crate) pending: Option<(LayerId, Rect, bool)>,
    /// The document's `next_id` as the script plays to here, and as it was when the open step began.
    pub(crate) next: u64,
    pub(crate) open_next: u64,
}

/// A change to record: a command (with the layer it made) or a write to a layer's pixels (`false`) or mask (`true`).
pub(crate) enum Logged {
    Cmd(Box<Command>, Option<LayerId>),
    Write(LayerId, Rect, bool),
}

impl Recorder {
    /// Adds commands: to the open step, else as a step of their own.
    pub(crate) fn log(&mut self, name: &str, cmds: Vec<Recorded>) {
        if cmds.is_empty() {
            return;
        }
        match &mut self.open {
            Some((_, _, v)) => v.extend(cmds),
            None => {
                self.script.entries.push((Entry::Step { name: name.to_string(), merge: None, commands: cmds }, None))
            }
        }
    }
}

impl History {
    /// Starts recording a [`Script`] of what follows: every change, step, undo and redo, until
    /// [`take_script`](History::take_script). The steps kept so far are dropped (a script undoes only its own),
    /// and a recording already going is started again.
    pub fn record(&mut self) {
        self.clear();
        let d = self.document();
        let script = Script { canvas: (d.width(), d.height(), d.depth()), limits: self.limits(), entries: Vec::new() };
        let open = self.open_name().map(|(n, k)| (n, k, Vec::new()));
        let next = self.doc.next_id;
        self.rec = Some(Recorder { script, open, pending: None, next, open_next: next });
    }

    /// Whether a recording is going.
    pub fn recording(&self) -> bool {
        self.rec.is_some()
    }

    /// Stops recording and gives the script (`None` when no recording was going). A step still open is left out.
    pub fn take_script(&mut self) -> Option<Script> {
        self.rec.take().map(|r| r.script)
    }

    /// Records the pending writes (unless the change coming is another write to the same raster).
    pub(crate) fn flush(&mut self, keep: Option<(LayerId, bool)>) {
        let Some(r) = &mut self.rec else { return };
        let Some((id, rect, mask)) = r.pending else { return };
        if keep == Some((id, mask)) {
            return;
        }
        r.pending = None;
        let raster = self.doc.layer(id).and_then(|l| match (mask, &l.content, &l.mask) {
            (false, Content::Pixels { raster, .. }, _) => Some(raster),
            (true, _, Some(m)) => Some(&m.raster),
            _ => None,
        });
        let Some(pixels) = raster.and_then(|r| crop(r, rect).ok()) else { return };
        let (x, y) = (rect.x, rect.y);
        let cmd =
            if mask { Command::WriteMask { id, x, y, pixels } } else { Command::WritePixels { id, x, y, pixels } };
        if let Some(r) = &mut self.rec {
            r.log("paint", vec![Recorded { cmd, ids: Vec::new(), skip: 0, at: None }]);
        }
    }

    /// Records changes that were made (each changed something), as the document now holds their results: in the
    /// open step, else as one step named `name`. Writes to a raster are joined while they follow each other.
    ///
    /// `before` is the document's `next_id` before the changes: ids it gave since the script last made a layer
    /// are skipped by the first command.
    pub(crate) fn log(&mut self, name: &str, before: u64, done: Vec<Logged>) {
        let Some(r) = &mut self.rec else { return };
        if done.is_empty() {
            return;
        }
        let mut skip = before.saturating_sub(r.next);
        let own = r.open.is_none();
        if own {
            r.open = Some((name.to_string(), None, Vec::new()));
        }
        for item in done {
            let (cmd, made) = match item {
                Logged::Write(id, rect, mask) => {
                    self.flush(Some((id, mask)));
                    if let Some(r) = &mut self.rec {
                        r.pending = Some(match r.pending {
                            Some((p, q, m)) if (p, m) == (id, mask) => (id, bbox(q, rect), mask),
                            _ => (id, rect, mask),
                        });
                    }
                    continue;
                }
                Logged::Cmd(c, made) => (*c, made),
            };
            self.flush(None);
            let d = &self.doc;
            let ids = |id: LayerId| {
                let mut v = Vec::new();
                if let Some(l) = d.layer(id) {
                    depth_first(l, &mut v);
                }
                v.into_iter().map(LayerId::get).collect::<Vec<u64>>()
            };
            let (cmd, ids) = match cmd {
                Command::Insert { parent, index, layer } => match made.and_then(|id| d.layer(id).map(|l| (id, l))) {
                    Some((id, l)) => (Command::Insert { parent, index, layer: l.clone() }, ids(id)),
                    None => (Command::Insert { parent, index, layer }, Vec::new()),
                },
                Command::Duplicate(src) => {
                    let v = made.map(ids).unwrap_or_default();
                    (Command::Duplicate(src), v)
                }
                Command::Replace { id, layer } => match d.layer(id) {
                    Some(l) => (Command::Replace { id, layer: l.clone() }, ids(id)),
                    None => (Command::Replace { id, layer }, Vec::new()),
                },
                Command::SetPixels { id, raster } => match d.layer(id).map(|l| &l.content) {
                    Some(Content::Pixels { raster: r, .. }) => (Command::SetPixels { id, raster: r.clone() }, vec![]),
                    _ => (Command::SetPixels { id, raster }, vec![]),
                },
                Command::SetMask { id, mask } => match d.layer(id) {
                    Some(l) => (Command::SetMask { id, mask: l.mask.clone() }, vec![]),
                    None => (Command::SetMask { id, mask }, vec![]),
                },
                c => (c, Vec::new()),
            };
            if let Some(r) = &mut self.rec {
                r.log(name, vec![Recorded { cmd, ids, skip, at: None }]);
            }
            skip = 0;
        }
        let next = self.doc.next_id;
        if let Some(r) = &mut self.rec {
            if skip == 0 {
                r.next = next;
            }
        }
        if own {
            self.flush(None);
            if let Some(r) = &mut self.rec {
                if let Some((n, _, cmds)) = r.open.take() {
                    r.log(&n, cmds);
                }
            }
        }
    }

    /// Opens the recorder's step (the history opened one).
    pub(crate) fn log_open(&mut self, name: &str, merge: Option<&str>) {
        self.flush(None);
        if let Some(r) = &mut self.rec {
            r.open = Some((name.to_string(), merge.map(str::to_string), Vec::new()));
            r.open_next = r.next;
        }
    }

    /// Closes the recorder's step: kept (`true`, the step ended) or dropped (cancelled).
    pub(crate) fn log_close(&mut self, keep: bool) {
        if keep {
            self.flush(None);
        }
        if let Some(r) = &mut self.rec {
            r.pending = None;
            if !keep {
                // the cancelled step's layers are not made when playing: their ids are skipped later
                r.next = r.open_next;
            }
            if let Some((n, k, cmds)) = r.open.take() {
                if keep && !cmds.is_empty() {
                    r.script.entries.push((Entry::Step { name: n, merge: k, commands: cmds }, None));
                }
            }
        }
    }

    /// Records an entry that is not a step (an undo, a redo, new limits).
    pub(crate) fn log_entry(&mut self, e: Entry) {
        if let Some(r) = &mut self.rec {
            r.script.entries.push((e, None));
        }
    }

    /// Takes the document and steps a script was played into.
    pub(crate) fn adopt(&mut self, mut p: History) {
        let played_next = p.rec.as_ref().map(|r| r.next);
        let script = p.take_script();
        let base_next = self.doc.next_id;
        let changed = !p.undo.is_empty() || !p.redo.is_empty();
        self.doc = std::mem::replace(&mut p.doc, Document::new(1, 1, Depth::U8).expect("one pixel"));
        if self.tracking {
            if changed {
                self.redo.clear();
            }
            self.undo.extend(p.undo.drain(..));
            self.redo.append(&mut p.redo);
            self.account();
        }
        if let (Some(r), Some(s)) = (&mut self.rec, script) {
            // the ids this history gave since its script last made a layer go with the first command played
            let mut gap = base_next.saturating_sub(r.next);
            let mut made = false;
            for (mut e, _) in s.entries {
                if let Entry::Step { commands, .. } = &mut e {
                    if let Some(first) = commands.first_mut() {
                        first.skip = first.skip.saturating_add(gap);
                        (gap, made) = (0, true);
                    }
                }
                r.script.entries.push((e, None));
            }
            if let (true, Some(n)) = (made, played_next) {
                r.next = n;
            }
        }
    }
}

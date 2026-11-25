//! What a batch run did: [`Report`].

use super::super::{Format, ImagingError};
use crate::data::{Document, Value};
use std::path::{Path, PathBuf};

/// Why an item was skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// Its output exists ([`Existing::Skip`](super::Existing::Skip)).
    Exists,
    /// Its output is at least as new as its input ([`Existing::SkipUpToDate`](super::Existing::SkipUpToDate)).
    UpToDate,
}

/// What became of an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemStatus {
    /// Processed and written (to its file, to memory, or given to the sink).
    Done,
    /// Planned only ([`DryRun::Plan`](super::DryRun::Plan)): nothing was decoded.
    Planned,
    /// Processed but not written ([`DryRun::Process`](super::DryRun::Process)).
    Processed,
    /// Skipped.
    Skipped(SkipReason),
    /// Failed; see [`ItemResult::step`] and [`ItemResult::frame`] for where.
    Failed(ImagingError),
    /// Not run: an earlier item failed with [`RunOptions::stop_on_error`](super::RunOptions::stop_on_error), the
    /// run was cancelled, or the run could not start ([`Report::error`]).
    NotRun,
}

/// One output of an item: a file (or, with [`AnimationOut::Frames`](super::AnimationOut::Frames), one frame).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemOutput {
    /// The name inside the output folder, `/` between folders. For [`Output::Memory`](super::Output::Memory) and
    /// [`Output::Sink`](super::Output::Sink) it is `{stem}.{ext}`. `None` in a plan when the name needs the result
    /// (`{width}`, `{height}`, `{frame}`).
    pub name: Option<String>,
    /// The file's path, for a folder output once the name is known.
    pub path: Option<PathBuf>,
    /// The format written.
    pub format: Format,
    /// The written image's width (0 in a plan).
    pub width: u32,
    /// The written image's height (0 in a plan).
    pub height: u32,
    /// The frame, when an animation is written as frames.
    pub frame: Option<usize>,
    /// The file's size in bytes (0 in a plan).
    pub size: u64,
    /// The file's bytes, for [`Output::Memory`](super::Output::Memory) (the sink is given them, and they are not
    /// kept).
    pub bytes: Option<Vec<u8>>,
}

/// What happened to one item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemResult {
    /// The item's index, from 0.
    pub index: usize,
    /// The input's file name, or the name given with it.
    pub name: String,
    /// The input file, for file and folder inputs.
    pub path: Option<PathBuf>,
    /// The folder inside a folder input (`/` between parts; empty otherwise).
    pub dir: String,
    /// The input's format, when it is a file of a known format.
    pub format: Option<Format>,
    /// What became of it.
    pub status: ItemStatus,
    /// The pipeline step that failed, from 0.
    pub step: Option<usize>,
    /// The frame that failed, for an animation.
    pub frame: Option<usize>,
    /// Problems that did not stop the item (decoder warnings, frames dropped, ...).
    pub warnings: Vec<ImagingError>,
    /// What it wrote, in order. A skipped frame of an item written as frames is left out.
    pub outputs: Vec<ItemOutput>,
}

/// Counts over a [`Report`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// Items.
    pub items: usize,
    /// Items [`ItemStatus::Done`].
    pub done: usize,
    /// Items [`ItemStatus::Planned`].
    pub planned: usize,
    /// Items [`ItemStatus::Processed`].
    pub processed: usize,
    /// Items skipped.
    pub skipped: usize,
    /// Items failed.
    pub failed: usize,
    /// Items not run.
    pub not_run: usize,
    /// Outputs of done and processed items.
    pub outputs: usize,
    /// Bytes of those outputs.
    pub bytes: u64,
    /// Warnings, the report's and its items'.
    pub warnings: usize,
}

/// What a batch run did, item by item in order. With the same inputs and options it is the same whatever the
/// thread count (cancelling aside). It holds no timings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Every item, in order.
    pub items: Vec<ItemResult>,
    /// Counts.
    pub totals: Totals,
    /// Problems with the run as a whole that did not stop it (a file given twice, a folder that could not be read).
    pub warnings: Vec<ImagingError>,
    /// Why the run could not start (then every item listed is [`ItemStatus::NotRun`]).
    pub error: Option<ImagingError>,
    /// Files in folder inputs that were not selected.
    pub ignored: usize,
    /// Whether the run was cancelled.
    pub cancelled: bool,
}

impl Totals {
    pub(crate) fn of(items: &[ItemResult], warnings: usize) -> Totals {
        let mut t = Totals { items: items.len(), warnings, ..Totals::default() };
        for i in items {
            match i.status {
                ItemStatus::Done => t.done += 1,
                ItemStatus::Planned => t.planned += 1,
                ItemStatus::Processed => t.processed += 1,
                ItemStatus::Skipped(_) => t.skipped += 1,
                ItemStatus::Failed(_) => t.failed += 1,
                ItemStatus::NotRun => t.not_run += 1,
            }
            if matches!(i.status, ItemStatus::Done | ItemStatus::Processed) {
                t.outputs += i.outputs.len();
                t.bytes = i.outputs.iter().fold(t.bytes, |b, o| b.saturating_add(o.size));
            }
            t.warnings += i.warnings.len();
        }
        t
    }
}

fn int(v: u64) -> Value {
    Value::Int(i64::try_from(v).unwrap_or(i64::MAX))
}

fn opt<T>(v: Option<T>, f: impl FnOnce(T) -> Value) -> Value {
    v.map_or(Value::Null, f)
}

fn messages(w: &[ImagingError]) -> Value {
    Value::Array(w.iter().map(|e| Value::String(e.to_string())).collect())
}

fn path(p: &Option<PathBuf>) -> Value {
    opt(p.as_ref(), |p| Value::String(p.to_string_lossy().into_owned()))
}

impl ItemStatus {
    fn word(&self) -> &'static str {
        match self {
            ItemStatus::Done => "done",
            ItemStatus::Planned => "planned",
            ItemStatus::Processed => "processed",
            ItemStatus::Skipped(_) => "skipped",
            ItemStatus::Failed(_) => "failed",
            ItemStatus::NotRun => "not_run",
        }
    }
}

impl Report {
    /// One line: the counts that are not zero, then whether it was cancelled or could not start.
    ///
    /// ```
    /// use brightkiln::imaging::batch::Report;
    /// assert_eq!(Report::default().summary(), "0 items");
    /// ```
    pub fn summary(&self) -> String {
        let t = &self.totals;
        let mut s = format!("{} item{}", t.items, if t.items == 1 { "" } else { "s" });
        let parts = [
            (t.done, "done"),
            (t.planned, "planned"),
            (t.processed, "processed"),
            (t.skipped, "skipped"),
            (t.failed, "failed"),
            (t.not_run, "not run"),
        ];
        let mut first = true;
        for (n, w) in parts {
            if n > 0 {
                s.push_str(if first { ": " } else { ", " });
                s.push_str(&format!("{n} {w}"));
                first = false;
            }
        }
        if self.cancelled {
            s.push_str(" (cancelled)");
        }
        if let Some(e) = &self.error {
            s.push_str(&format!(" (not run: {e})"));
        }
        s
    }

    /// The report as a data tree (write it with [`brightkiln::data`](crate::data) as JSON, XML or binary): an object
    /// with `items`, `totals`, `warnings`, `error`, `ignored` and `cancelled`. Each item has `index`, `name`,
    /// `path`, `dir`, `format`, `status` (`done`, `planned`, `processed`, `skipped`, `failed`, `not_run`), `skip`
    /// (`exists` or `up_to_date`), `error`, `step`, `frame`, `warnings` and `outputs` (`name`, `path`, `format`,
    /// `width`, `height`, `frame`, `size`; no bytes). Absent values are null.
    ///
    /// ```
    /// use brightkiln::imaging::batch::Report;
    /// let d = Report::default().to_data();
    /// let root = d.node(d.root()).unwrap();
    /// assert_eq!(root.get("items").unwrap().len(), 0);
    /// assert_eq!(root.get("cancelled").unwrap().as_bool(), Some(false));
    /// ```
    pub fn to_data(&self) -> Document {
        Document::from_value(&self.value(None)).unwrap_or_default()
    }

    /// The report as a `brightkiln_report` document in JSON text: `format`, `version` (1), then what
    /// [`Report::to_data`] holds, each error followed by its kind (`error_kind`: `"limit"`, `"format"`, `"io"`,
    /// `"invalid"`, `"cancelled"` or null), paths inside `base` written relative to it. It is written only: no
    /// brightkiln reads it.
    ///
    /// ```
    /// use brightkiln::imaging::batch::Report;
    /// let t = Report::default().to_text("".as_ref());
    /// assert!(t.starts_with("{\n  \"format\": \"brightkiln_report\",\n  \"version\": 1,\n  \"items\": [],"), "{t}");
    /// ```
    pub fn to_text(&self, base: &Path) -> String {
        super::text::layout(&self.value(Some(base)))
    }

    /// Writes [`Report::to_text`] to a file, paths relative to its folder.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), crate::data::DataError> {
        let path = path.as_ref();
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        std::fs::write(path, self.to_text(&base)).map_err(|e| {
            crate::data::DataError::new(crate::data::Pos::default(), format!("could not write {}: {e}", path.display()))
        })
    }

    /// The tree: `to_data`'s with no base, the document (header, kinds, relative paths) with one.
    fn value(&self, base: Option<&Path>) -> Value {
        let path = |p: &Option<PathBuf>| match (p, base) {
            (Some(p), Some(b)) => {
                let shown = super::text::io::relative(p, b).unwrap_or_else(|| p.clone());
                Value::String(shown.to_string_lossy().into_owned())
            }
            _ => path(p),
        };
        let doc = base.is_some();
        let kind = |e: Option<&ImagingError>| {
            opt(e, |e| {
                Value::String(
                    match e.kind {
                        crate::imaging::ErrorKind::Limit => "limit",
                        crate::imaging::ErrorKind::Format => "format",
                        crate::imaging::ErrorKind::Io => "io",
                        crate::imaging::ErrorKind::Invalid => "invalid",
                        crate::imaging::ErrorKind::Cancelled => "cancelled",
                    }
                    .into(),
                )
            })
        };
        let items = self.items.iter().map(|i| {
            let outputs = i.outputs.iter().map(|o| {
                Value::Object(vec![
                    ("name".into(), opt(o.name.clone(), Value::String)),
                    ("path".into(), path(&o.path)),
                    ("format".into(), Value::String(o.format.name().into())),
                    ("width".into(), Value::from(o.width)),
                    ("height".into(), Value::from(o.height)),
                    ("frame".into(), opt(o.frame, |f| int(f as u64))),
                    ("size".into(), int(o.size)),
                ])
            });
            let mut f = vec![
                ("index".into(), int(i.index as u64)),
                ("name".into(), Value::String(i.name.clone())),
                ("path".into(), path(&i.path)),
                ("dir".into(), Value::String(i.dir.clone())),
                ("format".into(), opt(i.format, |f| Value::String(f.name().into()))),
                ("status".into(), Value::String(i.status.word().into())),
                (
                    "skip".into(),
                    match i.status {
                        ItemStatus::Skipped(SkipReason::Exists) => Value::String("exists".into()),
                        ItemStatus::Skipped(SkipReason::UpToDate) => Value::String("up_to_date".into()),
                        _ => Value::Null,
                    },
                ),
                (
                    "error".into(),
                    match &i.status {
                        ItemStatus::Failed(e) => Value::String(e.to_string()),
                        _ => Value::Null,
                    },
                ),
                ("step".into(), opt(i.step, |s| int(s as u64))),
                ("frame".into(), opt(i.frame, |f| int(f as u64))),
                ("warnings".into(), messages(&i.warnings)),
                ("outputs".into(), Value::Array(outputs.collect())),
            ];
            if doc {
                let e = match &i.status {
                    ItemStatus::Failed(e) => Some(e),
                    _ => None,
                };
                f.insert(8, ("error_kind".into(), kind(e)));
            }
            Value::Object(f)
        });
        let t = &self.totals;
        let totals = [
            ("items", t.items as u64),
            ("done", t.done as u64),
            ("planned", t.planned as u64),
            ("processed", t.processed as u64),
            ("skipped", t.skipped as u64),
            ("failed", t.failed as u64),
            ("not_run", t.not_run as u64),
            ("outputs", t.outputs as u64),
            ("bytes", t.bytes),
            ("warnings", t.warnings as u64),
        ];
        let mut v = vec![
            ("items".into(), Value::Array(items.collect())),
            ("totals".into(), Value::Object(totals.iter().map(|(k, v)| ((*k).into(), int(*v))).collect())),
            ("warnings".into(), messages(&self.warnings)),
            ("error".into(), opt(self.error.as_ref(), |e| Value::String(e.to_string()))),
            ("ignored".into(), int(self.ignored as u64)),
            ("cancelled".into(), Value::Bool(self.cancelled)),
        ];
        if doc {
            v.insert(4, ("error_kind".into(), kind(self.error.as_ref())));
            v.insert(0, ("version".into(), Value::Int(1)));
            v.insert(0, ("format".into(), Value::String("brightkiln_report".into())));
        }
        Value::Object(v)
    }
}

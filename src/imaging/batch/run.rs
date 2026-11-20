//! Batch runs: [`Batch`] and [`Batch::run`].

use super::input::{self, file_id, FileId, Item, Src};
use super::report::{ItemOutput, ItemResult, ItemStatus, Report, SkipReason, Totals};
use super::sched::{apng_frames, canvases, panic_message, three, Sched, Ticket};
use super::template::{clean, Field, Fields, Template};
use super::{step_error, ApplyOptions, Input, Pipeline};
use crate::imaging::{
    decode, decode_animated, encode, encode_animated, probe, AnimatedRaster, ComposeOptions, EncodeOptions, ErrorKind,
    Format, ImageMeta, ImagingError, OpenOptions, Raster, Runner,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::fmt;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::SystemTime;

/// A sink ([`Output::Sink`]): given each output with its bytes ([`ItemOutput::bytes`]), in item order. An error
/// fails the item.
pub type SinkFn = dyn Fn(&ItemResult, &ItemOutput) -> Result<(), ImagingError> + Send + Sync;

/// Called with each item's result once it is final, in item order ([`RunOptions::on_item`]).
pub type OnItemFn = dyn Fn(&ItemResult) + Send + Sync;

/// A folder to write into ([`Output::Folder`]). It is made if missing (and so are folders inside it that names
/// ask for).
///
/// ```
/// use brightkiln::imaging::batch::{OutputFolder, Template};
/// let o = OutputFolder::new("out");
/// assert_eq!(o.template, Template::default());
/// assert!(!o.keep_structure);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputFolder {
    /// The folder.
    pub path: PathBuf,
    /// How files are named (default `{stem}.{ext}`).
    pub template: Template,
    /// Put each name under its input's folder inside a folder input (`{dir}`), keeping the input's layout
    /// (default false).
    pub keep_structure: bool,
}

impl OutputFolder {
    /// A folder written with the defaults.
    pub fn new(path: impl Into<PathBuf>) -> OutputFolder {
        OutputFolder { path: path.into(), template: Template::default(), keep_structure: false }
    }
}

/// Where a batch run's files go.
#[derive(Clone)]
pub enum Output {
    /// Files in a folder.
    Folder(OutputFolder),
    /// Kept in the report ([`ItemOutput::bytes`]).
    Memory,
    /// Given to a function, in item order.
    Sink(Arc<SinkFn>),
}

/// Equal when both are the same folder, both memory, or both the same sink (the same `Arc`).
impl PartialEq for Output {
    fn eq(&self, o: &Output) -> bool {
        match (self, o) {
            (Output::Folder(a), Output::Folder(b)) => a == b,
            (Output::Memory, Output::Memory) => true,
            (Output::Sink(a), Output::Sink(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Output::Folder(o) => f.debug_tuple("Folder").field(o).finish(),
            Output::Memory => f.write_str("Memory"),
            Output::Sink(_) => f.write_str("Sink(..)"),
        }
    }
}

/// Which format each output is written in.
#[derive(Clone, Debug, PartialEq)]
pub enum OutputFormat {
    /// Always this one.
    Fixed(EncodeOptions),
    /// The input's own format: with the entry of `options` for that format (PFM and the other PNM forms are told
    /// apart), else its defaults; `fallback` for inputs without a format ([`Input::Image`], [`Input::Animation`])
    /// and formats not written yet.
    SameAsInput {
        /// Options for some formats.
        options: Vec<EncodeOptions>,
        /// For everything else.
        fallback: EncodeOptions,
    },
    /// The entry for the input's format; `fallback` for the rest.
    ByInput {
        /// Input format and what to write for it.
        map: Vec<(Format, EncodeOptions)>,
        /// For everything else.
        fallback: EncodeOptions,
    },
}

impl Default for OutputFormat {
    /// [`OutputFormat::SameAsInput`] with PNG as the fallback.
    fn default() -> OutputFormat {
        OutputFormat::SameAsInput { options: Vec::new(), fallback: EncodeOptions::Png(Default::default()) }
    }
}

/// What to do when an output file exists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Existing {
    /// Fail the item (the default).
    #[default]
    Error,
    /// Skip the item ([`SkipReason::Exists`]).
    Skip,
    /// Replace the file. Only this lets an item write over its own input; writing over another item's input is
    /// always refused (whether it read the old file or the new one would depend on timing).
    Replace,
    /// Skip when the output is at least as new as the input file, else replace it. Inputs that are not files are
    /// never up to date.
    SkipUpToDate,
}

/// How animated inputs are read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimationIn {
    /// As animations (the default); see [`AnimationOut`] for formats that cannot hold one.
    #[default]
    Keep,
    /// As their first image (what [`decode`] gives).
    FirstFrame,
}

/// What happens to an animation written to a format that cannot hold one ([`Format::can_animate`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimationOut {
    /// Only the first image is read and processed, with a warning (the default). Steps that look at every frame
    /// together (auto levels, equalize, quantize) then see this one alone.
    #[default]
    FirstFrame,
    /// Fail the item.
    Error,
    /// Process the whole animation and write each composed frame as its own file, named through `{frame}` (a
    /// folder template must hold it).
    Frames,
}

/// Whether a run writes anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DryRun {
    /// A real run (the default).
    #[default]
    Off,
    /// List the items, their formats and names, and the checks that need no decoding; nothing is decoded.
    Plan,
    /// Decode, process and encode everything, but write no file and call no sink ([`Output::Memory`] is still
    /// filled).
    Process,
}

/// How far a run has got, readable from another thread while it runs ([`Progress::snapshot`]).
#[derive(Debug, Default)]
pub struct Progress {
    total: AtomicUsize,
    finished: AtomicUsize,
    done: AtomicUsize,
    skipped: AtomicUsize,
    failed: AtomicUsize,
    pub(super) in_flight: AtomicUsize,
    pub(super) bytes_in_flight: AtomicU64,
}

/// A [`Progress`] reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgressSnapshot {
    /// Items in the run (known once the inputs are listed).
    pub total: usize,
    /// Items whose result is final.
    pub finished: usize,
    /// Of those, done (or planned or processed in a dry run).
    pub done: usize,
    /// Of those, skipped.
    pub skipped: usize,
    /// Of those, failed.
    pub failed: usize,
    /// Items being worked on.
    pub in_flight: usize,
    /// The memory estimate of those items, in bytes.
    pub bytes_in_flight: u64,
}

impl Progress {
    /// A new counter, all zero.
    pub fn new() -> Progress {
        Progress::default()
    }

    /// The counts now.
    ///
    /// ```
    /// use brightkiln::imaging::batch::Progress;
    /// assert_eq!(Progress::new().snapshot().total, 0);
    /// ```
    pub fn snapshot(&self) -> ProgressSnapshot {
        let l = |a: &AtomicUsize| a.load(Ordering::Relaxed);
        ProgressSnapshot {
            total: l(&self.total),
            finished: l(&self.finished),
            done: l(&self.done),
            skipped: l(&self.skipped),
            failed: l(&self.failed),
            in_flight: l(&self.in_flight),
            bytes_in_flight: self.bytes_in_flight.load(Ordering::Relaxed),
        }
    }

    fn start(&self, total: usize) {
        for a in [&self.finished, &self.done, &self.skipped, &self.failed, &self.in_flight] {
            a.store(0, Ordering::Relaxed);
        }
        self.bytes_in_flight.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    fn finish(&self, s: &ItemStatus) {
        let c = match s {
            ItemStatus::Done | ItemStatus::Planned | ItemStatus::Processed => Some(&self.done),
            ItemStatus::Skipped(_) => Some(&self.skipped),
            ItemStatus::Failed(_) => Some(&self.failed),
            ItemStatus::NotRun => None,
        };
        if let Some(c) = c {
            c.fetch_add(1, Ordering::Relaxed);
        }
        self.finished.fetch_add(1, Ordering::Relaxed);
    }
}

/// How a batch runs.
///
/// ```
/// use brightkiln::imaging::batch::{DryRun, RunOptions};
/// let o = RunOptions::default();
/// assert_eq!((o.threads, o.in_flight, o.max_in_flight_bytes), (0, 0, 2 << 30));
/// assert!(!o.stop_on_error && o.cancel.is_none() && o.on_item.is_none());
/// assert_eq!(o.dry_run, DryRun::Off);
/// ```
#[derive(Clone)]
pub struct RunOptions {
    /// Threads in all (0: one per core).
    pub threads: usize,
    /// Items worked on at once (0: as many as threads), taken in item order. An item counts from when it is taken
    /// until it is committed, so one made and waiting for an earlier item's commit still counts. Each image's
    /// operations get `max(1, threads / in_flight)` threads.
    pub in_flight: usize,
    /// The memory the items being worked on may take together, estimated from their headers
    /// ([`probe`](crate::imaging::probe)); default 2 GiB. An item takes 3 x its decoded bytes (an animation read
    /// whole: 3 x one composed canvas per frame; an item whose header gives no size, all of it) before it is
    /// decoded, keeps what it holds in memory for [`Output::Memory`] or [`Output::Sink`] once made, and gives it
    /// back at its commit. Items are admitted strictly in item order, so a later item never overtakes one that
    /// does not fit yet. An image larger than all of it runs alone. The estimate does not cover the input files'
    /// bytes, nor the report's [`Output::Memory`] outputs once committed.
    pub max_in_flight_bytes: u64,
    /// Stop at the first failure: a failure at item i leaves items 0 to i-1 written and nothing after
    /// ([`ItemStatus::NotRun`]).
    pub stop_on_error: bool,
    /// Set to stop: items not yet written are not written.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Called with each item's result, in item order.
    pub on_item: Option<Arc<OnItemFn>>,
    /// Counts to read while the run goes.
    pub progress: Arc<Progress>,
    /// Whether to write anything.
    pub dry_run: DryRun,
}

impl Default for RunOptions {
    fn default() -> RunOptions {
        RunOptions {
            threads: 0,
            in_flight: 0,
            max_in_flight_bytes: 2 << 30,
            stop_on_error: false,
            cancel: None,
            on_item: None,
            progress: Arc::new(Progress::new()),
            dry_run: DryRun::Off,
        }
    }
}

impl fmt::Debug for RunOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunOptions")
            .field("threads", &self.threads)
            .field("in_flight", &self.in_flight)
            .field("max_in_flight_bytes", &self.max_in_flight_bytes)
            .field("stop_on_error", &self.stop_on_error)
            .field("cancel", &self.cancel)
            .field("on_item", &self.on_item.as_ref().map(|_| ".."))
            .field("progress", &self.progress)
            .field("dry_run", &self.dry_run)
            .finish()
    }
}

/// A batch job: inputs, a [`Pipeline`] for each image, and where the results go.
///
/// Files are opened with `apply_orientation: false` whatever [`Batch::open`] says, so images keep their stored
/// orientation until a [`Step::AutoOrient`](super::Step::AutoOrient) turns them (put it first to get what a viewer
/// shows).
///
/// ```
/// use brightkiln::imaging::batch::{Batch, Input, ItemStatus, Output, Pipeline, Size, Step};
/// use brightkiln::imaging::{PixelFormat, Raster};
///
/// let img = Raster::new(40, 20, PixelFormat::RGB8).unwrap();
/// let pipeline =
///     Pipeline::new().then(Step::Resize { size: Size::Width(10), only_shrink: false, options: Default::default() });
/// let mut batch = Batch::new(pipeline, Output::Memory);
/// batch.inputs.push(Input::Image { name: "a.png".into(), raster: img, meta: Default::default() });
/// let report = batch.run(&Default::default());
/// assert_eq!(report.items[0].status, ItemStatus::Done);
/// let out = &report.items[0].outputs[0];
/// assert_eq!((out.name.as_deref(), out.width, out.height), (Some("a.png"), 10, 5));
/// assert_eq!(report.summary(), "1 item: 1 done");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    /// What to read, in order.
    pub inputs: Vec<Input>,
    /// The steps for each image.
    pub pipeline: Pipeline,
    /// Where results go.
    pub output: Output,
    /// Which format to write (default the input's own, PNG for the rest).
    pub format: OutputFormat,
    /// What to do about existing files (default [`Existing::Error`]).
    pub existing: Existing,
    /// How animated inputs are read (default [`AnimationIn::Keep`]).
    pub animation_in: AnimationIn,
    /// What happens to animations written to a format that cannot hold them (default
    /// [`AnimationOut::FirstFrame`]).
    pub animation_out: AnimationOut,
    /// How files are read (limits, metadata, damage); `apply_orientation` and `threads` are set by the run.
    pub open: OpenOptions,
}

/// The bytes read from the start of each file while planning.
const HEAD: u64 = 64 << 10;

impl Batch {
    /// A batch with no inputs yet and the defaults.
    pub fn new(pipeline: Pipeline, output: Output) -> Batch {
        Batch {
            inputs: Vec::new(),
            pipeline,
            output,
            format: OutputFormat::default(),
            existing: Existing::Error,
            animation_in: AnimationIn::Keep,
            animation_out: AnimationOut::FirstFrame,
            open: OpenOptions::default(),
        }
    }

    /// Adds an input.
    pub fn input(mut self, input: Input) -> Batch {
        self.inputs.push(input);
        self
    }

    /// Runs the batch. It never panics: every problem is in the [`Report`].
    ///
    /// Items are planned and committed on the calling thread in item order; with more than one item in flight
    /// they are read, decoded, processed and encoded on worker threads, and a folder output is first written to
    /// a hidden temporary file in the output folder (`.bktmp-...`), renamed (or linked) into place at its
    /// commit. An item is committed (its files renamed, the sink and [`RunOptions::on_item`] called) only after
    /// every earlier item, so the files, their bytes, the report and the order of calls are the same whatever
    /// the thread count, [`RunOptions::in_flight`] and the memory budget. On failure with
    /// [`RunOptions::stop_on_error`] or on cancelling, items made after that point are thrown away with their
    /// temporary files; nothing partial is left (unless the process itself is killed).
    ///
    /// Panics in a [`Step::Custom`](super::Step::Custom) (that step's error), in the sink (the item's error; any
    /// outputs it was already given for that item stay given) and in [`RunOptions::on_item`] (the item's status
    /// becomes [`ItemStatus::Failed`] after the call; its files stay written) are caught, except in builds made
    /// with `panic = "abort"`.
    pub fn run(&self, o: &RunOptions) -> Report {
        let mut report = Report::default();
        o.progress.start(0);
        let listing = match input::list(&self.inputs) {
            Ok(l) => l,
            Err(e) => {
                report.error = Some(e);
                return report;
            }
        };
        report.warnings = listing.warnings;
        report.ignored = listing.ignored;
        o.progress.start(listing.items.len());
        let ids: HashMap<FileId, usize> =
            listing.items.iter().enumerate().filter_map(|(i, it)| it.id.clone().map(|id| (id, i))).collect();
        let run = Run { batch: self, opts: o, ids, id: RUNS.fetch_add(1, Ordering::Relaxed) };
        let mut plans: Vec<Plan> = Vec::with_capacity(listing.items.len());
        let mut keys: HashMap<String, usize> = HashMap::new();
        for (index, item) in listing.items.into_iter().enumerate() {
            plans.push(run.plan(index, item, &mut keys));
        }
        if let Err(e) = self.check() {
            return run.finish_all(report, plans, Some(e));
        }
        if o.dry_run == DryRun::Plan {
            return run.finish_all(report, plans, None);
        }
        if let (Output::Folder(f), DryRun::Off) = (&self.output, o.dry_run) {
            if let Err(e) = std::fs::create_dir_all(&f.path) {
                let e = io(&f.path, "cannot make the output folder", e);
                return run.finish_all(report, plans, Some(e));
            }
        }
        run.process_all(&mut report, plans);
        let w = report.warnings.len();
        report.totals = Totals::of(&report.items, w);
        report
    }

    /// Checks that do not depend on any item.
    fn check(&self) -> Result<(), ImagingError> {
        if let Output::Folder(f) = &self.output {
            if self.animation_out == AnimationOut::Frames && !f.template.uses(|x| matches!(x, Field::Frame(_))) {
                return Err(ImagingError::invalid("AnimationOut::Frames needs {frame} in the output template"));
            }
            if f.path.exists() && !f.path.is_dir() {
                return Err(ImagingError::invalid(format!("the output {} is not a folder", f.path.display())));
            }
        }
        Ok(())
    }
}

fn io(path: &Path, what: &str, e: std::io::Error) -> ImagingError {
    ImagingError::new(ErrorKind::Io, format!("{what} {}: {e}", path.display()))
}

/// An item with what planning found.
struct Plan<'a> {
    item: Item<'a>,
    result: ItemResult,
    enc: Option<EncodeOptions>,
    /// stem, src_ext of the name.
    stem: String,
    src_ext: String,
}

/// Where an output file goes, by what is there now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// Nothing there.
    Free,
    /// A file to replace.
    Replace,
    /// Skip it.
    Skip(SkipReason),
}

/// Why making an item's outputs failed: the step and frame (when known) and the error.
type MakeError = (Option<usize>, Option<usize>, ImagingError);

/// One output made, before it is written.
struct Made {
    /// The bytes, unless they are in `tmp`.
    bytes: Vec<u8>,
    /// The temporary file holding them (folder outputs of a real run).
    tmp: Option<PathBuf>,
    size: u64,
    width: u32,
    height: u32,
    frame: Option<usize>,
}

impl Made {
    fn new(bytes: Vec<u8>, width: u32, height: u32, frame: Option<usize>) -> Made {
        Made { size: bytes.len() as u64, bytes, tmp: None, width, height, frame }
    }
}

/// Removes the temporary files of outputs that are not written.
fn discard(made: &[Made]) {
    for t in made.iter().filter_map(|m| m.tmp.as_ref()) {
        let _ = std::fs::remove_file(t);
    }
}

/// An item made by a worker, back for its commit: the plan, what it is still charged, and what was made.
struct Arrival<'i> {
    plan: Plan<'i>,
    charge: u64,
    made: Result<Vec<Made>, MakeError>,
}

impl Arrival<'_> {
    fn discard(&self) {
        if let Ok(m) = &self.made {
            discard(m);
        }
    }
}

/// Runs started in this process, to keep temporary names apart.
static RUNS: AtomicU64 = AtomicU64::new(0);

struct Run<'a> {
    batch: &'a Batch,
    opts: &'a RunOptions,
    ids: HashMap<FileId, usize>,
    /// This run's number in the process.
    id: u64,
}

type Queue<'i> = Sched<Plan<'i>>;

fn ext_of(e: &EncodeOptions) -> &'static str {
    match e {
        EncodeOptions::Pfm => "pfm",
        e => e.format().extension(),
    }
}

fn fold(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// The encoder for one input: by the output format rule, its format and its first bytes.
fn choose(f: &OutputFormat, input: Option<Format>, head: &[u8]) -> Result<EncodeOptions, ImagingError> {
    let enc = match (f, input) {
        (OutputFormat::Fixed(e), _) => e.clone(),
        (OutputFormat::SameAsInput { options, fallback }, Some(fmt)) => {
            let pfm = fmt == Format::Pnm && head.len() >= 2 && head[0] == b'P' && matches!(head[1], b'f' | b'F');
            let same = |e: &EncodeOptions| {
                if fmt == Format::Pnm {
                    matches!(e, EncodeOptions::Pfm) == pfm && e.format() == Format::Pnm
                } else {
                    e.format() == fmt
                }
            };
            match options.iter().find(|e| same(e)) {
                Some(e) => e.clone(),
                None if pfm => EncodeOptions::Pfm,
                None => EncodeOptions::for_format(fmt).unwrap_or_else(|_| fallback.clone()),
            }
        }
        (OutputFormat::SameAsInput { fallback, .. }, None) => fallback.clone(),
        (OutputFormat::ByInput { map, fallback }, Some(fmt)) => {
            map.iter().find(|(k, _)| *k == fmt).map_or_else(|| fallback.clone(), |(_, e)| e.clone())
        }
        (OutputFormat::ByInput { fallback, .. }, None) => fallback.clone(),
    };
    let f = enc.format();
    if !f.can_encode() {
        return Err(ImagingError::format(format!("{} writing is not supported yet", f.name())));
    }
    Ok(enc)
}

fn stem_ext(name: &str) -> (String, String) {
    let p = Path::new(name);
    let s = |o: Option<&std::ffi::OsStr>| o.and_then(|v| v.to_str()).unwrap_or("").to_owned();
    (s(p.file_stem()), s(p.extension()))
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl<'a> Run<'a> {
    fn cancelled(&self) -> bool {
        self.opts.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    fn image_threads(&self) -> usize {
        let all = Runner::new(self.opts.threads).threads();
        let n = if self.opts.in_flight == 0 { all } else { self.opts.in_flight };
        (all / n.max(1)).max(1)
    }

    /// Gives an item's final result to `on_item`, then counts it. A panic in `on_item` fails the item (it is not
    /// called again).
    fn emit(&self, r: &mut ItemResult) {
        if let Some(f) = &self.opts.on_item {
            if let Err(p) = catch_unwind(AssertUnwindSafe(|| f(r))) {
                let m = format!("on_item panicked: {}", panic_message(p.as_ref()));
                r.status = ItemStatus::Failed(ImagingError::invalid(m));
            }
        }
        self.opts.progress.finish(&r.status);
    }

    /// The worker threads for `queued` items (1: none started, the calling thread makes them).
    fn workers(&self, queued: usize) -> usize {
        let all = Runner::new(self.opts.threads).threads();
        let n = if self.opts.in_flight == 0 { all } else { self.opts.in_flight };
        n.min(queued).max(1)
    }

    /// Makes and commits every planned item: made on workers (or here with one), committed here in item order.
    fn process_all<'i>(&self, report: &mut Report, plans: Vec<Plan<'i>>) {
        let n = plans.len();
        // With stop_on_error, nothing after the first item that failed in planning can be written.
        let limit = match self.opts.stop_on_error {
            true => plans.iter().position(|p| matches!(p.result.status, ItemStatus::Failed(_))).unwrap_or(n),
            false => n,
        };
        let mut base: Vec<ItemResult> = Vec::with_capacity(n);
        let mut kept: Vec<Option<Plan<'i>>> = Vec::with_capacity(n);
        let mut queue = VecDeque::new();
        for p in plans {
            base.push(p.result.clone());
            if p.result.status == ItemStatus::Planned && p.result.index < limit {
                kept.push(None);
                queue.push_back(p);
            } else {
                kept.push(Some(p));
            }
        }
        let workers = self.workers(queue.len());
        let sched: Queue<'i> = Sched::new(queue, self.opts.max_in_flight_bytes, workers);
        let (tx, rx) = mpsc::channel::<Arrival<'i>>();
        let progress = &*self.opts.progress;
        std::thread::scope(|s| {
            if workers > 1 {
                for _ in 0..workers {
                    let tx = tx.clone();
                    let sched = &sched;
                    s.spawn(move || {
                        while let Some((seq, plan)) = sched.take(progress) {
                            if tx.send(self.work(sched, seq, plan)).is_err() {
                                break;
                            }
                        }
                    });
                }
            }
            drop(tx);
            let mut arrived: Vec<Option<Arrival<'i>>> = (0..n).map(|_| None).collect();
            let mut taken: HashMap<String, usize> = HashMap::new();
            let mut stopped = false;
            for (index, (slot, mut result)) in kept.into_iter().zip(base).enumerate() {
                if !stopped && self.cancelled() {
                    report.cancelled = true;
                    stopped = true;
                    sched.halt();
                }
                if stopped {
                    result.status = ItemStatus::NotRun;
                    result.outputs.clear();
                } else if let Some(mut p) = slot {
                    if !matches!(p.result.status, ItemStatus::Planned) {
                        p.result.outputs.clear();
                    }
                    if p.result.status == ItemStatus::Planned {
                        // Planned but past the first failure with stop_on_error: never reached.
                        p.result.status = ItemStatus::NotRun;
                        p.result.outputs.clear();
                    }
                    result = p.result;
                } else {
                    let a = if workers > 1 {
                        Self::wait_for(index, &rx, &mut arrived)
                    } else {
                        sched.take(progress).map(|(seq, plan)| self.work(&sched, seq, plan))
                    };
                    match a {
                        Some(a) => {
                            let Arrival { mut plan, charge, made } = a;
                            self.finish(&mut plan, made, &mut taken);
                            sched.release(charge, progress);
                            result = plan.result;
                            if result.status == ItemStatus::NotRun {
                                report.cancelled = true;
                                stopped = true;
                                sched.halt();
                            }
                        }
                        None => {
                            let m = "the item was lost (a worker thread ended)";
                            result.status = ItemStatus::Failed(ImagingError::invalid(m));
                            result.outputs.clear();
                        }
                    }
                }
                self.emit(&mut result);
                if self.opts.stop_on_error && matches!(result.status, ItemStatus::Failed(_)) && !stopped {
                    stopped = true;
                    sched.halt();
                }
                report.items.push(result);
            }
            sched.halt();
            for a in arrived.into_iter().flatten() {
                a.discard();
            }
        });
        // Workers are joined: throw away whatever they made after the run stopped.
        for a in rx.try_iter() {
            a.discard();
        }
        sched.clear(progress);
    }

    /// Item `index`'s arrival, receiving others (kept for their turn) until it comes.
    fn wait_for<'i>(
        index: usize,
        rx: &mpsc::Receiver<Arrival<'i>>,
        arrived: &mut [Option<Arrival<'i>>],
    ) -> Option<Arrival<'i>> {
        loop {
            if let Some(a) = arrived.get_mut(index).and_then(Option::take) {
                return Some(a);
            }
            let a = rx.recv().ok()?;
            let k = a.plan.result.index;
            match arrived.get_mut(k) {
                Some(slot) => *slot = Some(a),
                None => a.discard(),
            }
        }
    }

    /// Makes one item on a worker: admitted in turn, decoded, processed and encoded, its folder outputs written to
    /// temporary files. Never panics: a panic becomes the item's failure.
    fn work<'i>(&self, sched: &Queue<'i>, seq: usize, mut p: Plan<'i>) -> Arrival<'i> {
        p.result.outputs.clear();
        let mut t = Ticket::new(sched, &self.opts.progress, seq);
        let made = match catch_unwind(AssertUnwindSafe(|| self.make(&mut p, &mut t))) {
            Ok(r) => r,
            Err(e) => {
                let m = format!("the item's processing panicked: {}", panic_message(e.as_ref()));
                Err((None, None, ImagingError::invalid(m)))
            }
        };
        t.finish();
        let made = made.and_then(|m| self.stage(&p, m).map_err(|e| (None, None, e)));
        // What the item still holds until its commit: bytes kept in memory.
        let held = match &made {
            Ok(m) => m.iter().fold(0u64, |a, m| a.saturating_add(m.bytes.len() as u64)),
            Err(_) => 0,
        };
        t.recharge(held);
        Arrival { plan: p, charge: t.charge, made }
    }

    /// Writes a folder output's bytes to temporary files in the output folder (a real run only).
    fn stage(&self, p: &Plan, mut made: Vec<Made>) -> Result<Vec<Made>, ImagingError> {
        let dry = self.opts.dry_run == DryRun::Process;
        let f = match &self.batch.output {
            Output::Folder(f) if !dry => f,
            // Kept for the report, or for the sink.
            Output::Memory => return Ok(made),
            Output::Sink(_) if !dry => return Ok(made),
            // A dry run's folder or sink output: only the sizes are needed.
            _ => {
                for m in &mut made {
                    m.bytes = Vec::new();
                }
                return Ok(made);
            }
        };
        for k in 0..made.len() {
            let tmp = f.path.join(format!(".bktmp-{}-{}-{}-{k}", std::process::id(), self.id, p.result.index));
            if let Err(e) = write_tmp(&tmp, &made[k].bytes) {
                let _ = std::fs::remove_file(&tmp);
                discard(&made);
                return Err(e);
            }
            made[k].tmp = Some(tmp);
            made[k].bytes = Vec::new();
        }
        Ok(made)
    }

    /// Ends a run that does not process anything (a plan, or a run that could not start).
    fn finish_all(&self, mut report: Report, plans: Vec<Plan>, error: Option<ImagingError>) -> Report {
        for mut p in plans {
            if error.is_some() {
                p.result.status = ItemStatus::NotRun;
            }
            self.emit(&mut p.result);
            report.items.push(p.result);
        }
        report.error = error;
        let w = report.warnings.len();
        report.totals = Totals::of(&report.items, w);
        report
    }

    fn fields<'f>(&self, p: &'f Plan, enc: &'f EncodeOptions) -> Fields<'f> {
        Fields {
            stem: &p.stem,
            name: &p.result.name,
            ext: ext_of(enc),
            src_ext: &p.src_ext,
            dir: &p.result.dir,
            index: p.result.index,
            width: None,
            height: None,
            format: enc.format().name(),
            frame: None,
        }
    }

    /// A folder output's name for these fields (`key`: unknown fields kept as NUL).
    fn name(f: &OutputFolder, v: &Fields, key: bool) -> Result<String, ImagingError> {
        let mut s = f.template.fill(v);
        if f.keep_structure && !v.dir.is_empty() {
            s = format!("{}/{s}", v.dir);
        }
        clean(&s, key)
    }

    /// What is at `path` now, and what to do about it.
    fn target(&self, path: &Path, p: &Plan) -> Result<Target, ImagingError> {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Target::Free),
            Err(e) => return Err(io(path, "cannot look at", e)),
        };
        if meta.is_dir() {
            return Err(ImagingError::invalid(format!("the output {} is a folder", path.display())));
        }
        let ex = self.batch.existing;
        if let Some(&k) = file_id(path).and_then(|id| self.ids.get(&id)) {
            if k != p.result.index {
                return Err(ImagingError::invalid(format!("the output {} is item {k}'s input", path.display())));
            }
            if ex != Existing::Replace {
                let m = format!(
                    "the output {} is the item's own input (only Existing::Replace writes over it)",
                    path.display()
                );
                return Err(ImagingError::invalid(m));
            }
            return Ok(Target::Replace);
        }
        match ex {
            Existing::Error => Err(ImagingError::invalid(format!("the output {} exists", path.display()))),
            Existing::Skip => Ok(Target::Skip(SkipReason::Exists)),
            Existing::Replace => Ok(Target::Replace),
            Existing::SkipUpToDate => {
                let input = match &p.item.src {
                    Src::File(f) => modified(f),
                    _ => None,
                };
                match (input, meta.modified().ok()) {
                    (Some(i), Some(out)) if out >= i => Ok(Target::Skip(SkipReason::UpToDate)),
                    _ => Ok(Target::Replace),
                }
            }
        }
    }

    fn plan<'i>(&self, index: usize, item: Item<'i>, keys: &mut HashMap<String, usize>) -> Plan<'i> {
        let path = match &item.src {
            Src::File(p) => Some(p.clone()),
            _ => None,
        };
        let shown = item.name.clone().unwrap_or_else(|| {
            path.as_ref().map_or_else(String::new, |p| {
                p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
            })
        });
        let (stem, src_ext) = stem_ext(&shown);
        let result = ItemResult {
            index,
            name: shown,
            path,
            dir: item.dir.clone(),
            format: None,
            status: ItemStatus::Planned,
            step: None,
            frame: None,
            warnings: Vec::new(),
            outputs: Vec::new(),
        };
        let mut p = Plan { item, result, enc: None, stem, src_ext };
        if let Err(e) = self.plan_checks(&mut p, keys) {
            p.result.status = ItemStatus::Failed(e);
        }
        p
    }

    fn plan_checks(&self, p: &mut Plan, keys: &mut HashMap<String, usize>) -> Result<(), ImagingError> {
        if p.item.name.is_none() {
            let m = format!("the file name of {} is not UTF-8", p.result.name);
            return Err(ImagingError::invalid(m));
        }
        let head: Vec<u8> = match &p.item.src {
            Src::File(path) => input::head(path, HEAD).map_err(|e| io(path, "cannot read", e))?,
            Src::Bytes(b) => b[..b.len().min(HEAD as usize)].to_vec(),
            _ => Vec::new(),
        };
        let fmt = match &p.item.src {
            Src::File(_) | Src::Bytes(_) => {
                let f = Format::detect(&head)
                    .ok_or_else(|| ImagingError::format("not an image file of a known format").at(0))?;
                Some(f)
            }
            _ => None,
        };
        p.result.format = fmt;
        let enc = choose(&self.batch.format, fmt, &head)?;
        let fields = self.fields(p, &enc);
        let mut out = ItemOutput {
            name: None,
            path: None,
            format: enc.format(),
            width: 0,
            height: 0,
            frame: None,
            size: 0,
            bytes: None,
        };
        let mut skip = None;
        match &self.batch.output {
            Output::Folder(f) => {
                let key = fold(&Self::name(f, &fields, true)?);
                if let Some(&k) = keys.get(&key) {
                    let m = format!("the output name {:?} is the same as item {k}'s", key.replace('\0', "?"));
                    return Err(ImagingError::invalid(m));
                }
                keys.insert(key, p.result.index);
                if !f.template.uses(Field::late) {
                    let name = Self::name(f, &fields, false)?;
                    let path = f.path.join(&name);
                    if let Target::Skip(r) = self.target(&path, p)? {
                        skip = Some(r);
                    }
                    out.name = Some(name);
                    out.path = Some(path);
                }
            }
            Output::Memory | Output::Sink(_) => out.name = Some(Template::default().fill(&fields)),
        }
        p.result.outputs.push(out);
        p.enc = Some(enc);
        if let Some(r) = skip {
            p.result.status = ItemStatus::Skipped(r);
        }
        Ok(())
    }

    /// Commits one made item (in item order); sets its status. Its temporary files never stay.
    fn finish(&self, p: &mut Plan, made: Result<Vec<Made>, MakeError>, taken: &mut HashMap<String, usize>) {
        match made {
            Ok(made) => {
                if self.cancelled() {
                    discard(&made);
                    p.result.status = ItemStatus::NotRun;
                    return;
                }
                let tmps: Vec<PathBuf> = made.iter().filter_map(|m| m.tmp.clone()).collect();
                p.result.status = match self.commit(p, made, taken) {
                    Ok(s) => s,
                    Err(e) => {
                        p.result.outputs.clear();
                        ItemStatus::Failed(e)
                    }
                };
                for t in tmps {
                    let _ = std::fs::remove_file(t);
                }
            }
            Err((step, frame, e)) => {
                if e.kind == ErrorKind::Cancelled {
                    p.result.status = ItemStatus::NotRun;
                    return;
                }
                p.result.step = step;
                p.result.frame = frame;
                p.result.status = ItemStatus::Failed(e);
            }
        }
    }

    /// Decodes, runs the steps and encodes, once admitted (`t`) with its memory estimate.
    fn make(&self, p: &mut Plan, t: &mut Ticket<Plan>) -> Result<Vec<Made>, MakeError> {
        let plain = |e: ImagingError| (None, None, e);
        let threads = self.image_threads();
        let enc = p.enc.as_ref().ok_or_else(|| plain(ImagingError::invalid("no output format")))?.with_threads(threads);
        let open = OpenOptions { apply_orientation: false, threads, ..self.batch.open };
        let ao =
            ApplyOptions { threads, cancel: self.opts.cancel.clone(), limits: self.batch.open.limits, compose: None };
        let animates = enc.format().can_animate();
        let pipeline = &self.batch.pipeline;
        let read;
        let bytes: Option<&[u8]> = match &p.item.src {
            Src::File(path) => {
                read = read_file(path, &self.batch.open).map_err(plain)?;
                Some(&read)
            }
            Src::Bytes(b) => Some(b),
            _ => None,
        };
        // What to read: a still image, or the whole animation.
        // Whether it is an animation, and its frame count when known.
        let probed = bytes.map(probe);
        let (animated, count) = match (&p.item.src, &probed) {
            (_, Some(Ok(pr))) if pr.animated => (pr.frames != Some(1), pr.frames.map(|n| n as usize)),
            (_, Some(_)) => (false, None),
            (Src::Anim(a), _) => (a.frames.len() > 1 || animates, Some(a.frames.len())),
            _ => (false, None),
        };
        let whole = animated;
        let as_anim = whole
            && self.batch.animation_in == AnimationIn::Keep
            && (animates || self.batch.animation_out == AnimationOut::Frames);
        // The memory estimate: 3 x the decoded picture, or x every composed canvas of an animation read whole;
        // the whole budget when the header cannot say.
        let estimate = match (&p.item.src, &probed) {
            (_, Some(Ok(pr))) if as_anim => {
                let frames = pr.frames.or_else(|| match pr.format {
                    Format::Png => bytes.and_then(apng_frames),
                    _ => None,
                });
                match frames {
                    Some(n) => three(canvases(pr.width, pr.height, n as u64, pr.bytes_per_pixel > 4)),
                    None => t.budget(),
                }
            }
            (_, Some(Ok(pr))) => three(pr.decoded_bytes().max(match whole {
                true => canvases(pr.width, pr.height, 1, pr.bytes_per_pixel > 4),
                false => 0,
            })),
            (_, Some(Err(_))) => t.budget(),
            (Src::Image(r, _), _) => three(r.byte_size()),
            (Src::Anim(a), _) => {
                let wide = a.frames.iter().any(|f| f.raster.format().bytes_per_pixel() > 4);
                let n = if as_anim { a.frames.len() as u64 } else { 1 };
                three(canvases(a.width, a.height, n, wide))
            }
            _ => 0,
        };
        if !t.admit(estimate) {
            return Err(plain(ImagingError::cancelled()));
        }
        if whole && !as_anim && self.batch.animation_in == AnimationIn::Keep && !animates {
            if self.batch.animation_out == AnimationOut::Error {
                let m = format!("{} files cannot hold animations (AnimationOut::Error)", enc.format().name());
                return Err(plain(ImagingError::invalid(m)));
            }
            let m = match count {
                Some(n) => format!("the animation has {n} frames; only the first image is written"),
                None => "the animation has more than one frame; only the first image is written".to_owned(),
            };
            p.result.warnings.push(ImagingError::invalid(m));
        }
        if as_anim {
            let anim: Cow<AnimatedRaster> = match (&p.item.src, bytes) {
                (_, Some(b)) => {
                    let d = decode_animated(b, &open).map_err(plain)?;
                    p.result.warnings.extend(d.warnings);
                    Cow::Owned(d.animation)
                }
                (Src::Anim(a), _) => Cow::Borrowed(*a),
                _ => return Err(plain(ImagingError::invalid("no animation"))),
            };
            let out = pipeline
                .apply_animated_at(&anim, &ao)
                .map_err(|(i, f, e)| ((i != usize::MAX).then_some(i), f, step_error(&pipeline.steps, i, f, e)))?;
            if animates {
                let bytes = encode_animated(&out, &enc).map_err(plain)?;
                return Ok(vec![Made::new(bytes, out.width, out.height, None)]);
            }
            let mut made = Vec::with_capacity(out.frames.len());
            for (k, c) in out.canvases(&ComposeOptions::default()).map_err(plain)?.enumerate() {
                let c = c.map_err(|e| (None, Some(k), e))?;
                let bytes = encode(&c, &out.meta, &enc).map_err(|e| (None, Some(k), e))?;
                made.push(Made::new(bytes, c.width(), c.height(), Some(k)));
            }
            return Ok(made);
        }
        let (raster, meta): (Cow<Raster>, Cow<ImageMeta>) = match (&p.item.src, bytes) {
            (_, Some(b)) => {
                let d = decode(b, &open).map_err(plain)?;
                p.result.warnings.extend(d.warnings);
                (Cow::Owned(d.raster), Cow::Owned(d.meta))
            }
            (Src::Image(r, m), _) => (Cow::Borrowed(*r), Cow::Borrowed(*m)),
            (Src::Anim(a), _) => (Cow::Owned(first_image(a).map_err(plain)?), Cow::Borrowed(&a.meta)),
            _ => return Err(plain(ImagingError::invalid("no image"))),
        };
        let out = pipeline
            .apply_at(&raster, &meta, &ao)
            .map_err(|(i, e)| (Some(i), None, step_error(&pipeline.steps, i, None, e)))?;
        let bytes = encode(&out.raster, &out.meta, &enc).map_err(plain)?;
        Ok(vec![Made::new(bytes, out.raster.width(), out.raster.height(), None)])
    }

    /// Writes an item's outputs (or keeps them, or gives them to the sink), in order.
    fn commit(
        &self,
        p: &mut Plan,
        made: Vec<Made>,
        taken: &mut HashMap<String, usize>,
    ) -> Result<ItemStatus, ImagingError> {
        let enc = p.enc.clone().ok_or_else(|| ImagingError::invalid("no output format"))?;
        let dry = self.opts.dry_run == DryRun::Process;
        let done = if dry { ItemStatus::Processed } else { ItemStatus::Done };
        let mut outs = Vec::with_capacity(made.len());
        for m in &made {
            outs.push(ItemOutput {
                name: None,
                path: None,
                format: enc.format(),
                width: m.width,
                height: m.height,
                frame: m.frame,
                size: m.size,
                bytes: None,
            });
        }
        match &self.batch.output {
            Output::Memory => {
                let name = Template::default().fill(&self.fields(p, &enc));
                for (o, m) in outs.iter_mut().zip(made) {
                    o.name = Some(name.clone());
                    o.bytes = Some(m.bytes);
                }
                p.result.outputs = outs;
                Ok(done)
            }
            Output::Sink(sink) => {
                let name = Template::default().fill(&self.fields(p, &enc));
                for o in &mut outs {
                    o.name = Some(name.clone());
                }
                if !dry {
                    for (o, m) in outs.iter_mut().zip(made) {
                        o.bytes = Some(m.bytes);
                        let r = match catch_unwind(AssertUnwindSafe(|| sink(&p.result, o))) {
                            Ok(r) => r,
                            Err(e) => {
                                let m = format!("the sink panicked: {}", panic_message(e.as_ref()));
                                Err(ImagingError::invalid(m))
                            }
                        };
                        o.bytes = None;
                        r?;
                    }
                }
                p.result.outputs = outs;
                Ok(done)
            }
            Output::Folder(f) => {
                let mut targets = Vec::with_capacity(made.len());
                for (o, m) in outs.iter_mut().zip(&made) {
                    let mut v = self.fields(p, &enc);
                    v.width = Some(m.width);
                    v.height = Some(m.height);
                    v.frame = Some(m.frame.unwrap_or(0));
                    let name = Self::name(f, &v, false)?;
                    let key = fold(&name);
                    if let Some(&k) = taken.get(&key) {
                        if k != p.result.index {
                            let m = format!("the output name {name:?} is the same as item {k}'s");
                            return Err(ImagingError::invalid(m));
                        }
                    }
                    let path = f.path.join(&name);
                    targets.push(self.target(&path, p)?);
                    o.name = Some(name);
                    o.path = Some(path);
                }
                let mut kept = Vec::new();
                let mut skipped = None;
                for ((mut o, m), t) in outs.into_iter().zip(made).zip(targets) {
                    let path = o.path.clone().unwrap_or_default();
                    let written = match t {
                        Target::Skip(r) => {
                            skipped.get_or_insert(r);
                            false
                        }
                        _ if dry => true,
                        _ => {
                            let replace = t == Target::Replace || self.batch.existing == Existing::Replace;
                            let tmp = m.tmp.as_deref().ok_or_else(|| ImagingError::invalid("no file made"))?;
                            let w = place(tmp, &path, replace)?;
                            if !w {
                                if self.batch.existing == Existing::Error {
                                    return Err(ImagingError::invalid(format!("the output {} exists", path.display())));
                                }
                                skipped.get_or_insert(SkipReason::Exists);
                            }
                            w
                        }
                    };
                    if written {
                        if let Some(n) = &o.name {
                            taken.insert(fold(n), p.result.index);
                        }
                        o.bytes = None;
                        kept.push(o);
                    }
                }
                let none = kept.is_empty();
                p.result.outputs = kept;
                Ok(match skipped {
                    Some(r) if none => ItemStatus::Skipped(r),
                    _ => done,
                })
            }
        }
    }
}

/// An animation's first image, as one picture.
fn first_image(a: &AnimatedRaster) -> Result<Raster, ImagingError> {
    a.validate()?;
    let f = &a.frames[0];
    if f.x == 0 && f.y == 0 && f.raster.width() == a.width && f.raster.height() == a.height {
        return Ok(f.raster.clone());
    }
    a.compose_frame(0, &ComposeOptions::default())
}

fn read_file(path: &Path, o: &OpenOptions) -> Result<Vec<u8>, ImagingError> {
    use std::io::Read;
    let f = std::fs::File::open(path).map_err(|e| io(path, "cannot open", e))?;
    let mut bytes = Vec::new();
    f.take(o.max_file_bytes.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| io(path, "cannot read", e))?;
    if bytes.len() as u64 > o.max_file_bytes {
        return Err(ImagingError::limit(format!("{} is larger than the file size limit", path.display())));
    }
    Ok(bytes)
}

/// Writes a temporary file (made by a worker; moved into place at commit).
fn write_tmp(tmp: &Path, bytes: &[u8]) -> Result<(), ImagingError> {
    let mut f = std::fs::File::create(tmp).map_err(|e| io(tmp, "cannot create", e))?;
    f.write_all(bytes).map_err(|e| io(tmp, "cannot write", e))?;
    f.sync_all().map_err(|e| io(tmp, "cannot write", e))
}

/// Moves `from` to `to`: replacing what is there when `replace`, else only when nothing is (false when something
/// is).
fn move_file(from: &Path, to: &Path, replace: bool) -> std::io::Result<bool> {
    if replace {
        return std::fs::rename(from, to).map(|_| true);
    }
    match std::fs::hard_link(from, to) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        // No hard links here (some file systems): look, then rename.
        Err(_) if std::fs::symlink_metadata(to).is_ok() => Ok(false),
        Err(_) => std::fs::rename(from, to).map(|_| true),
    }
}

/// Puts the temporary file `tmp` (in the output folder) at `path`, as [`move_file`] does. When it cannot be moved
/// there directly (`path`'s folder is on another disk), it is copied beside `path` first. The caller removes `tmp`;
/// the copy never stays.
fn place(tmp: &Path, path: &Path, replace: bool) -> Result<bool, ImagingError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| io(dir, "cannot make the folder", e))?;
    if let Ok(w) = move_file(tmp, path, replace) {
        return Ok(w);
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp_name = tmp.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let near = dir.join(format!(".{name}{tmp_name}"));
    let r = std::fs::copy(tmp, &near)
        .map_err(|e| io(&near, "cannot write", e))
        .and_then(|_| move_file(&near, path, replace).map_err(|e| io(path, "cannot write", e)));
    let _ = std::fs::remove_file(&near);
    r
}

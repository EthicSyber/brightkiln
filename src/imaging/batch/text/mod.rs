//! The text form of pipelines and batches: `brightkiln_pipeline` and `brightkiln_batch` documents (see the
//! [batch module documentation](super#the-text-form)).

mod batch;
pub(crate) mod browse;
pub(crate) mod doc;
pub(crate) mod edit;
pub(crate) mod io;
pub(crate) mod options;
mod session;
mod steps;
#[cfg(test)]
mod tests;
pub(crate) mod view;
mod zip;

use super::{Batch, Pipeline, Step};
use crate::data::{self, DataError, Document, NodeId, ReadOptions, Value, WriteOptions};
use crate::imaging::{ImagingError, OpenOptions, Raster};
use io::{Ctx, Dir, Obj, ReadEnv, WriteEnv};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
pub(crate) use steps::STEP_NAMES;

/// Reads a file a document names, for [`LoadOptions::files`].
pub type FileFn = dyn Fn(&Path) -> std::io::Result<Vec<u8>> + Send + Sync;

/// How a pipeline or batch document is read.
///
/// ```
/// use brightkiln::imaging::batch::LoadOptions;
/// let o = LoadOptions::default();
/// assert!(o.base.as_os_str().is_empty() && o.files.is_none());
/// ```
#[derive(Clone, Default)]
pub struct LoadOptions {
    /// Relative paths in the document are joined to this folder (default empty: kept as written, so they are
    /// taken from the current folder). [`Pipeline::load`] and [`Batch::load`] use the document's own folder when
    /// this is empty.
    pub base: PathBuf,
    /// Limits against hostile documents (depth, string length, size; repeated keys are always errors).
    pub read: ReadOptions,
    /// How the pictures a pipeline names are decoded (overlay images and masks). A batch document's own `open`
    /// options are used for its pipeline instead.
    pub open: OpenOptions,
    /// Reads the files a document names (pictures, ICC profiles); `None` (the default) reads them from disk.
    /// Inputs and folders are not read while loading: the run reads them.
    pub files: Option<Arc<FileFn>>,
}

impl fmt::Debug for LoadOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoadOptions")
            .field("base", &self.base)
            .field("read", &self.read)
            .field("open", &self.open)
            .field("files", &self.files.as_ref().map(|_| ".."))
            .finish()
    }
}

/// Where the pictures and data held by a pipeline's steps came from: the paths its text form writes for them.
///
/// Reading a document records every file it names (once per path; steps naming the same file share its image).
/// For a pipeline built in code, record the files its steps hold with [`Sources::open_image`] (or
/// [`Sources::image`]) and [`Sources::read_bytes`] (or [`Sources::bytes`]). Writing finds an image's path by its
/// storage: the image read from the file, or a clone of it, with no pixel changed since. An image made or changed
/// in code has no path, and writing a step that holds one is an error. Bytes are found by their value.
///
/// Sources are bookkeeping for writing: [`Pipeline`]'s equality leaves them out.
///
/// ```
/// use brightkiln::imaging::batch::Sources;
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let logo = Raster::new(4, 4, PixelFormat::RGBA8).unwrap();
/// let mut s = Sources::default();
/// s.image("logo.png", &logo);
/// assert_eq!(s.image_path(&logo.clone()).unwrap().to_str(), Some("logo.png"));
/// let mut changed = logo.clone();
/// changed.fill([1.0, 0.0, 0.0, 1.0]);
/// assert!(s.image_path(&changed).is_none());
/// ```
#[derive(Clone, Debug, Default)]
pub struct Sources {
    entries: Vec<(PathBuf, Held)>,
}

#[derive(Clone, Debug)]
enum Held {
    Image(Raster),
    Bytes(Vec<u8>),
}

impl Sources {
    /// Records that `raster` was read from `path` (replacing what that path held).
    pub fn image(&mut self, path: impl Into<PathBuf>, raster: &Raster) {
        self.set(path.into(), Held::Image(raster.clone()));
    }

    /// Records that `data` was read from `path` (replacing what that path held).
    pub fn bytes(&mut self, path: impl Into<PathBuf>, data: &[u8]) {
        self.set(path.into(), Held::Bytes(data.to_vec()));
    }

    fn set(&mut self, path: PathBuf, h: Held) {
        match self.entries.iter_mut().find(|(p, _)| *p == path) {
            Some(e) => e.1 = h,
            None => self.entries.push((path, h)),
        }
    }

    /// Opens an image with [`imaging::open`](crate::imaging::open) and records it.
    pub fn open_image(&mut self, path: impl AsRef<Path>, opts: &OpenOptions) -> Result<Raster, ImagingError> {
        let r = crate::imaging::open(path.as_ref(), opts)?.raster;
        self.image(path.as_ref(), &r);
        Ok(r)
    }

    /// Reads a file's bytes (an ICC profile) and records them.
    pub fn read_bytes(&mut self, path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
        let b = std::fs::read(path.as_ref())?;
        self.bytes(path.as_ref(), &b);
        Ok(b)
    }

    /// The path `raster` was read from: the first recorded image whose storage it shares.
    pub fn image_path(&self, raster: &Raster) -> Option<&Path> {
        self.entries.iter().find_map(|(p, h)| match h {
            Held::Image(r) if r.same_storage(raster) => Some(p.as_path()),
            _ => None,
        })
    }

    /// The path these bytes were read from: the first recorded bytes equal to them.
    pub fn bytes_path(&self, data: &[u8]) -> Option<&Path> {
        self.entries.iter().find_map(|(p, h)| match h {
            Held::Bytes(b) if b == data => Some(p.as_path()),
            _ => None,
        })
    }

    /// The paths recorded, in order.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.entries.iter().map(|(p, _)| p.as_path())
    }

    /// How many paths are recorded.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no path is recorded.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Forgets every path.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Copies what `other` holds for `path` (if anything) into these sources.
    pub(crate) fn take_from(&mut self, other: &Sources, path: &Path) {
        if let Some((p, h)) = other.entries.iter().find(|(p, _)| p == path) {
            self.set(p.clone(), h.clone());
        }
    }

    pub(crate) fn image_of(&self, path: &Path) -> Option<&Raster> {
        self.entries.iter().find_map(|(p, h)| match h {
            Held::Image(r) if p == path => Some(r),
            _ => None,
        })
    }

    pub(crate) fn bytes_of(&self, path: &Path) -> Option<&[u8]> {
        self.entries.iter().find_map(|(p, h)| match h {
            Held::Bytes(b) if p == path => Some(&b[..]),
            _ => None,
        })
    }
}

/// The first two keys of a document: its kind and version.
fn header(o: &mut Obj<'_, '_, '_>, kind: &'static str) {
    header_up_to(o, kind, 1, 1);
}

/// [`header`] for a kind read up to version `max`, written as version `write`.
pub(super) fn header_up_to(o: &mut Obj<'_, '_, '_>, kind: &'static str, max: u32, write: u32) {
    let mut f = kind.to_string();
    let mut v = write;
    if o.reading() {
        o.know(&["format", "version"]);
        let doc = o.node_of("format");
        let Some(fnode) = doc else {
            o.check_all(false, &format!("not a {kind} document: missing key \"format\""));
            return;
        };
        o.req("format", &mut f);
        o.check("format", f == kind, &format!("expected format \"{kind}\", found \"{f}\""));
        let reads = if max == 1 { "version 1".to_string() } else { format!("versions 1 to {max}") };
        if o.node_of("version").is_none() {
            o.check_all(false, &format!("missing key \"version\" (this brightkiln reads {kind} {reads})"));
            return;
        }
        let _ = fnode;
        o.req("version", &mut v);
        let msg = if max == 1 {
            format!("unknown {kind} version {v} (this brightkiln reads version 1)")
        } else {
            format!("unknown {kind} version {v} (made by a newer brightkiln? this one reads {reads})")
        };
        o.check("version", (1..=max).contains(&v), &msg);
    } else {
        o.req("format", &mut f);
        o.req("version", &mut v);
    }
}

/// The newest pipeline version: 2 holds the `project` step (0.34 2d2), 3 the `convert_profile` step (0.34 4a1).
pub(super) const PIPELINE_VERSION: u32 = 3;

/// The version a list of steps is written as: 1 unless a step needs a newer one, so older readers read every
/// document they can.
pub(super) fn steps_version(steps: &[Step]) -> u32 {
    if steps.iter().any(|s| matches!(s, Step::ConvertProfile(_))) {
        3
    } else if steps.iter().any(|s| matches!(s, Step::Project { .. })) {
        2
    } else {
        1
    }
}

/// A pipeline document's keys.
fn pipeline_doc(o: &mut Obj<'_, '_, '_>, p: &mut Pipeline) {
    let write = steps_version(&p.steps);
    header_up_to(o, "brightkiln_pipeline", PIPELINE_VERSION, write);
    o.req("steps", &mut p.steps);
}

/// Runs a reading visitor over the node `n` of `doc`.
pub(crate) fn read_with<T>(
    doc: &Document,
    node: NodeId,
    o: &LoadOptions,
    (open, sources): (OpenOptions, Sources),
    mut v: T,
    f: impl FnOnce(&mut Obj<'_, '_, '_>, &mut T),
) -> Result<(T, Sources), DataError> {
    let n = doc
        .node(node)
        .ok_or_else(|| DataError::new(data::Pos::default(), format!("no node {} in this document", node.get())))?;
    let disk = |p: &Path| std::fs::read(p);
    let files: &dyn Fn(&Path) -> std::io::Result<Vec<u8>> = match &o.files {
        Some(f) => &**f,
        None => &disk,
    };
    let env = ReadEnv { base: o.base.clone(), files, open, sources };
    let mut c = Ctx::new(Dir::Read(env));
    if let Some(mut ob) = Obj::new(&mut c, Some(n)) {
        f(&mut ob, &mut v);
        ob.finish();
    }
    if let Some(e) = c.err {
        return Err(e);
    }
    let sources = match c.dir {
        Dir::Read(r) => r.sources,
        Dir::Write(_) => Sources::default(),
    };
    Ok((v, sources))
}

/// Runs a writing visitor and gives the value made.
pub(crate) fn write_with<T: Clone>(
    v: &T,
    base: &Path,
    sources: &Sources,
    f: impl FnOnce(&mut Obj<'_, '_, '_>, &mut T),
) -> Result<Value, DataError> {
    let mut c = Ctx::new(Dir::Write(WriteEnv { base: base.to_path_buf(), sources: Some(sources) }));
    let mut w = v.clone();
    let out = Obj::new(&mut c, None).and_then(|mut ob| {
        f(&mut ob, &mut w);
        ob.finish()
    });
    match (c.err, out) {
        (Some(e), _) => Err(e),
        (None, Some(v)) => Ok(v),
        (None, None) => Err(DataError::new(data::Pos::default(), "the document could not be written")),
    }
}

/// Reads a document's bytes: the binary form when they start with `BKDT`, else JSON.
pub(crate) fn read_bytes(bytes: &[u8], o: &ReadOptions) -> Result<Document, DataError> {
    if bytes.starts_with(b"BKDT") {
        Document::read_binary(bytes, o)
    } else {
        Document::read_json(bytes, o)
    }
}

fn read_file(path: &Path, o: &LoadOptions) -> Result<(Document, LoadOptions), DataError> {
    let bytes = std::fs::read(path)
        .map_err(|e| DataError::new(data::Pos::default(), format!("could not read {}: {e}", path.display())))?;
    let doc = read_bytes(&bytes, &o.read)?;
    let mut o = o.clone();
    if o.base.as_os_str().is_empty() {
        o.base = path.parent().map(Path::to_path_buf).unwrap_or_default();
    }
    Ok((doc, o))
}

fn save_file(path: &Path, text: &str) -> Result<(), DataError> {
    std::fs::write(path, text)
        .map_err(|e| DataError::new(data::Pos::default(), format!("could not write {}: {e}", path.display())))
}

fn folder_of(path: &Path) -> PathBuf {
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

impl Pipeline {
    /// Reads a `brightkiln_pipeline` document from JSON text (see the
    /// [module documentation](super#the-text-form)). Every problem is an error with its line, column and the
    /// path to the value; the pictures and files the steps name are read now, through [`LoadOptions::files`],
    /// and recorded in [`Pipeline::sources`].
    ///
    /// ```
    /// use brightkiln::imaging::batch::{Pipeline, Size, Step};
    ///
    /// let text = r#"{"format": "brightkiln_pipeline", "version": 1, "steps": [
    ///     {"auto_orient": {}},
    ///     {"resize": {"long_edge": 1200, "only_shrink": true}}
    /// ]}"#;
    /// let p = Pipeline::from_text(text, &Default::default()).unwrap();
    /// assert!(matches!(p.steps[1], Step::Resize { size: Size::LongEdge(1200), only_shrink: true, .. }));
    /// assert_eq!(p.to_text("".as_ref()).unwrap(), "{\n  \"format\": \"brightkiln_pipeline\",\n  \"version\": 1,\n  \"steps\": [\n    {\"auto_orient\": {}},\n    {\"resize\": {\"long_edge\": 1200, \"only_shrink\": true}}\n  ]\n}\n");
    ///
    /// let e = Pipeline::from_text(r#"{"format": "brightkiln_pipeline", "version": 1,
    ///     "steps": [{"gaussian_blur": {"sigma": 2}}]}"#, &Default::default()).unwrap_err();
    /// assert_eq!(e.to_string(), "line 2, column 43: steps[0].gaussian_blur: unknown key \"sigma\" (known: sigma_x, sigma_y, method, edge, light, dither)");
    /// ```
    pub fn from_text(text: &str, o: &LoadOptions) -> Result<Pipeline, DataError> {
        let doc = Document::read_json(text.as_bytes(), &o.read)?;
        Pipeline::from_data(&doc, doc.root(), o)
    }

    /// Reads a `brightkiln_pipeline` document from a node of a tree read from any data format that gives this
    /// shape (JSON, the binary form).
    pub fn from_data(doc: &Document, node: NodeId, o: &LoadOptions) -> Result<Pipeline, DataError> {
        Pipeline::from_data_in(doc, node, o, Sources::default())
    }

    /// [`Pipeline::from_data`] with pictures and files looked up in `sources` first.
    pub(crate) fn from_data_in(
        doc: &Document,
        node: NodeId,
        o: &LoadOptions,
        sources: Sources,
    ) -> Result<Pipeline, DataError> {
        let (mut p, sources) = read_with(doc, node, o, (o.open, sources), Pipeline::new(), pipeline_doc)?;
        p.sources = sources;
        Ok(p)
    }

    /// [`Pipeline::from_text`] with pictures and files looked up in `sources` first.
    pub(crate) fn from_text_in(text: &str, o: &LoadOptions, sources: Sources) -> Result<Pipeline, DataError> {
        let doc = Document::read_json(text.as_bytes(), &o.read)?;
        Pipeline::from_data_in(&doc, doc.root(), o, sources)
    }

    /// [`Pipeline::load`] with pictures and files looked up in `sources` first.
    pub(crate) fn load_in(path: &Path, o: &LoadOptions, sources: Sources) -> Result<Pipeline, DataError> {
        let (doc, o) = read_file(path, o)?;
        Pipeline::from_data_in(&doc, doc.root(), &o, sources)
    }

    /// Reads a `brightkiln_pipeline` document from a file: the binary form when it starts with `BKDT`, else JSON.
    /// With an empty [`LoadOptions::base`], relative paths are taken from the file's folder.
    pub fn load(path: impl AsRef<Path>, o: &LoadOptions) -> Result<Pipeline, DataError> {
        let (doc, o) = read_file(path.as_ref(), o)?;
        Pipeline::from_data(&doc, doc.root(), &o)
    }

    /// The pipeline as a `brightkiln_pipeline` document, in JSON text: keys in their order, values equal to their
    /// defaults left out, short values on one line. Paths inside `base` are written relative to it. Steps that
    /// have no text form ([`Step::Custom`]), pictures with no recorded path
    /// ([`Pipeline::sources`]) and values a reader would refuse are errors naming the step and value.
    pub fn to_text(&self, base: &Path) -> Result<String, DataError> {
        Ok(layout(&self.to_value(base)?))
    }

    /// The pipeline as a document tree, to write in another data format (the binary form with
    /// [`Document::to_binary`], say).
    pub fn to_data(&self, base: &Path) -> Result<Document, DataError> {
        Document::from_value(&self.to_value(base)?)
    }

    /// Writes [`Pipeline::to_text`] to a file, paths relative to the file's folder.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), DataError> {
        let path = path.as_ref();
        save_file(path, &self.to_text(&folder_of(path))?)
    }

    fn to_value(&self, base: &Path) -> Result<Value, DataError> {
        write_with(self, base, &self.sources, pipeline_doc)
    }
}

impl Step {
    /// Reads one step from JSON text, as a pipeline document's `steps` holds it: an object with one key, the
    /// step's name, holding its options (`{"gaussian_blur": {"sigma_x": 2}}`). Every problem is an error with
    /// its line, column and path, as in [`Pipeline::from_text`].
    ///
    /// The pictures and files the step names (an overlay's image, a mask, a grey image, an ICC profile) are
    /// looked up in `sources` first, by their path joined to [`LoadOptions::base`]; the others are read through
    /// [`LoadOptions::files`] (from disk by default) and recorded in `sources`.
    ///
    /// ```
    /// use brightkiln::imaging::batch::{Sources, Step};
    /// use brightkiln::imaging::{PixelFormat, Raster};
    ///
    /// let s = Step::from_text(r#"{"resize_by": {"sx": 0.5, "sy": 0.5}}"#, &Default::default(), &mut Sources::default()).unwrap();
    /// assert!(matches!(s, Step::ResizeBy { sx: 0.5, sy: 0.5, .. }));
    ///
    /// let grey = Raster::new(4, 4, PixelFormat::GREY8).unwrap();
    /// let mut src = Sources::default();
    /// src.image("g", &grey);
    /// let s = Step::from_text(r#"{"alpha_from_grey": {"grey": "g"}}"#, &Default::default(), &mut src).unwrap();
    /// assert_eq!(s.to_text("".as_ref(), &src).unwrap(), r#"{"alpha_from_grey": {"grey": "g"}}"#);
    /// ```
    pub fn from_text(text: &str, o: &LoadOptions, sources: &mut Sources) -> Result<Step, DataError> {
        let doc = Document::read_json(text.as_bytes(), &o.read)?;
        let n = doc.node(doc.root()).ok_or_else(|| DataError::new(data::Pos::default(), "the text holds no value"))?;
        let disk = |p: &Path| std::fs::read(p);
        let files: &dyn Fn(&Path) -> std::io::Result<Vec<u8>> = match &o.files {
            Some(f) => &**f,
            None => &disk,
        };
        let env = ReadEnv { base: o.base.clone(), files, open: o.open, sources: std::mem::take(sources) };
        let mut c = Ctx::new(Dir::Read(env));
        let st = <Step as io::Text>::get(&mut c, n);
        if let Dir::Read(r) = &mut c.dir {
            *sources = std::mem::take(&mut r.sources);
        }
        match (c.err, st) {
            (Some(e), _) => Err(e),
            (None, Some(st)) => Ok(st),
            (None, None) => Err(DataError::new(data::Pos::default(), "the step could not be read")),
        }
    }

    /// The step as JSON text on one line (`{"name": {...}}`, values equal to their defaults left out), pictures
    /// and files written as their paths in `sources` (relative to `base` when inside it). A
    /// [`Step::Custom`], a picture with no recorded path and values a reader would refuse are errors.
    pub fn to_text(&self, base: &Path, sources: &Sources) -> Result<String, DataError> {
        let mut c = Ctx::new(Dir::Write(WriteEnv { base: base.to_path_buf(), sources: Some(sources) }));
        let v = io::Text::put(self, &mut c);
        match (c.err, v) {
            (Some(e), _) => Err(e),
            (None, Some(v)) => Ok(inline(&v)),
            (None, None) => Err(DataError::new(data::Pos::default(), "the step could not be written")),
        }
    }
}

impl Batch {
    /// Reads a `brightkiln_batch` document from JSON text (see the [module documentation](super#the-text-form)).
    /// Relative paths are joined to [`LoadOptions::base`]; the pictures its steps name are read now with the
    /// document's own `open` options, the inputs only when the batch runs.
    pub fn from_text(text: &str, o: &LoadOptions) -> Result<Batch, DataError> {
        let doc = Document::read_json(text.as_bytes(), &o.read)?;
        Batch::from_data(&doc, doc.root(), o)
    }

    /// Reads a `brightkiln_batch` document from a node of a tree (JSON, the binary form).
    pub fn from_data(doc: &Document, node: NodeId, o: &LoadOptions) -> Result<Batch, DataError> {
        batch::read(doc, node, o, Sources::default())
    }

    /// [`Batch::from_text`] with the steps' pictures and files looked up in `sources` first.
    pub(crate) fn from_text_in(text: &str, o: &LoadOptions, sources: Sources) -> Result<Batch, DataError> {
        let doc = Document::read_json(text.as_bytes(), &o.read)?;
        batch::read(&doc, doc.root(), o, sources)
    }

    /// [`Batch::load`] with the steps' pictures and files looked up in `sources` first.
    pub(crate) fn load_in(path: &Path, o: &LoadOptions, sources: Sources) -> Result<Batch, DataError> {
        let (doc, o) = read_file(path, o)?;
        batch::read(&doc, doc.root(), &o, sources)
    }

    /// Reads a `brightkiln_batch` document from a file (JSON or the binary form); with an empty
    /// [`LoadOptions::base`], relative paths are taken from the file's folder.
    pub fn load(path: impl AsRef<Path>, o: &LoadOptions) -> Result<Batch, DataError> {
        let (doc, o) = read_file(path.as_ref(), o)?;
        Batch::from_data(&doc, doc.root(), &o)
    }

    /// The batch as a `brightkiln_batch` document in JSON text (see [`Pipeline::to_text`]). Inputs held in
    /// memory and a sink output have no text form and are errors.
    pub fn to_text(&self, base: &Path) -> Result<String, DataError> {
        Ok(layout(&batch::write(self, base)?))
    }

    /// The batch as a document tree.
    pub fn to_data(&self, base: &Path) -> Result<Document, DataError> {
        Document::from_value(&batch::write(self, base)?)
    }

    /// Writes [`Batch::to_text`] to a file, paths relative to the file's folder.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), DataError> {
        let path = path.as_ref();
        save_file(path, &self.to_text(&folder_of(path))?)
    }
}

// ---- layout ----

/// The widest line written on one line.
const WIDTH: usize = 100;

/// JSON text with each value on one line when it fits in [`WIDTH`] columns, else one entry per line, two spaces
/// per level; ends with a newline.
pub(crate) fn layout(v: &Value) -> String {
    let mut out = String::new();
    block(v, 0, 0, &mut out);
    out.push('\n');
    out
}

/// One line of `v`, spaced as `{"a": 1, "b": [1, 2]}`.
fn inline(v: &Value) -> String {
    match v {
        Value::Array(a) => format!("[{}]", a.iter().map(inline).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => {
            let parts: Vec<String> =
                o.iter().map(|(k, v)| format!("{}: {}", data::json::quote_json(k), inline(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
        _ => scalar(v),
    }
}

/// A scalar as JSON.
fn scalar(v: &Value) -> String {
    Document::from_value(v)
        .and_then(|d| d.to_json(d.root(), &WriteOptions::compact()))
        .unwrap_or_else(|_| "null".to_string())
}

/// `v` written at `indent`, starting after `used` columns of its line.
fn block(v: &Value, indent: usize, used: usize, out: &mut String) {
    let one = inline(v);
    let short = used + one.chars().count() <= WIDTH;
    let pad = |n: usize| " ".repeat(n);
    match v {
        Value::Array(a) if (!short || indent == 2) && !a.is_empty() => {
            out.push_str("[\n");
            for (i, x) in a.iter().enumerate() {
                out.push_str(&pad(indent + 2));
                block(x, indent + 2, indent + 2, out);
                out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(indent));
            out.push(']');
        }
        Value::Object(o) if (!short || indent == 0) && !o.is_empty() => {
            out.push_str("{\n");
            for (i, (k, x)) in o.iter().enumerate() {
                let key = format!("{}: ", data::json::quote_json(k));
                out.push_str(&pad(indent + 2));
                out.push_str(&key);
                block(x, indent + 2, indent + 2 + key.chars().count(), out);
                out.push_str(if i + 1 < o.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(indent));
            out.push('}');
        }
        _ => out.push_str(&one),
    }
}

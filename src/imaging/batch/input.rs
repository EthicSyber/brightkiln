//! What a batch run reads: [`Input`], [`FolderInput`], [`Select`], and listing them as items.

use super::super::{AnimatedRaster, ErrorKind, Format, ImageMeta, ImagingError, Raster};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

/// One thing a batch run reads. Items are numbered from 0 in the order inputs are given; a folder's files come
/// sorted by their path inside the folder (compared as bytes).
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// One file.
    File(PathBuf),
    /// Files, in the order given.
    Files(Vec<PathBuf>),
    /// The files in a folder.
    Folder(FolderInput),
    /// A file's bytes, named for the template (`{name}`, `{stem}`, `{src_ext}`).
    Bytes {
        /// The name the template sees.
        name: String,
        /// The file's bytes.
        bytes: Vec<u8>,
    },
    /// An image already in memory.
    Image {
        /// The name the template sees.
        name: String,
        /// The pixels.
        raster: Raster,
        /// The metadata.
        meta: ImageMeta,
    },
    /// An animation already in memory.
    Animation {
        /// The name the template sees.
        name: String,
        /// The animation.
        animation: AnimatedRaster,
    },
}

/// Which files of a folder are items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Select {
    /// Files with one of these extensions (without the dot; compared ignoring ASCII case).
    Extensions(Vec<String>),
    /// Files whose first bytes are an image format brightkiln knows ([`Format::detect`]), whatever their name
    /// (the default).
    #[default]
    Detected,
    /// Every file (those that are not images fail).
    All,
}

/// A folder to read ([`Input::Folder`]).
///
/// ```
/// use brightkiln::imaging::batch::{FolderInput, Select};
/// let f = FolderInput::new("photos");
/// assert!(f.recursive && !f.hidden && !f.links);
/// assert_eq!(f.select, Select::Detected);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderInput {
    /// The folder.
    pub path: PathBuf,
    /// Read the folders inside it too (default true).
    pub recursive: bool,
    /// Which files are items (default [`Select::Detected`]).
    pub select: Select,
    /// Read files and folders whose name starts with `.` (default false; this also skips macOS `._` files).
    pub hidden: bool,
    /// Follow links to files and folders (default false: links are skipped). Each folder is read once.
    pub links: bool,
}

impl FolderInput {
    /// A folder read with the defaults.
    pub fn new(path: impl Into<PathBuf>) -> FolderInput {
        FolderInput { path: path.into(), recursive: true, select: Select::Detected, hidden: false, links: false }
    }
}

/// What a file is, for spotting the same file given twice.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FileId {
    #[cfg(unix)]
    Unix(u64, u64),
    #[cfg_attr(unix, allow(dead_code))]
    Path(PathBuf),
}

pub(crate) fn file_id(path: &Path) -> Option<FileId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).ok().map(|m| FileId::Unix(m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        std::fs::canonicalize(path).ok().map(FileId::Path)
    }
}

/// Where an item's image comes from.
pub(crate) enum Src<'a> {
    File(PathBuf),
    Bytes(&'a [u8]),
    Image(&'a Raster, &'a ImageMeta),
    Anim(&'a AnimatedRaster),
}

/// One item, before planning.
pub(crate) struct Item<'a> {
    pub src: Src<'a>,
    /// The file name (or the given name); `None` when a file's name is not UTF-8 or missing.
    pub name: Option<String>,
    /// The folder inside a folder input.
    pub dir: String,
    pub id: Option<FileId>,
}

/// Everything listing the inputs found.
pub(crate) struct Listing<'a> {
    pub items: Vec<Item<'a>>,
    pub warnings: Vec<ImagingError>,
    pub ignored: usize,
}

fn io(path: &Path, what: &str, e: std::io::Error) -> ImagingError {
    ImagingError::new(ErrorKind::Io, format!("{what} {}: {e}", path.display()))
}

/// Reads up to `n` bytes from the start of a file.
pub(crate) fn head(path: &Path, n: u64) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    std::fs::File::open(path)?.take(n).read_to_end(&mut v)?;
    Ok(v)
}

fn has_ext(name: &Path, exts: &[String]) -> bool {
    let Some(e) = name.extension().and_then(|e| e.to_str()) else { return false };
    exts.iter().any(|x| x.trim_start_matches('.').eq_ignore_ascii_case(e))
}

/// A file found in a folder: its path inside the folder (bytes), its folder part (`None` when not UTF-8), its
/// full path.
type Found = (Vec<u8>, Option<String>, PathBuf);

/// A folder's files, sorted by their path inside it as bytes: (relative path, folder part, full path).
fn scan(f: &FolderInput, warnings: &mut Vec<ImagingError>, ignored: &mut usize) -> Result<Vec<Found>, ImagingError> {
    let top = std::fs::read_dir(&f.path).map_err(|e| io(&f.path, "cannot read the folder", e))?;
    let mut seen = std::collections::HashSet::new();
    if let Some(id) = file_id(&f.path) {
        seen.insert(id);
    }
    let mut found = Vec::new();
    // (reader, relative folder as an OsString with / between parts)
    let mut stack = vec![(top, OsString::new())];
    while let Some((rd, rel)) = stack.pop() {
        let mut subs = Vec::new();
        for entry in rd {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    warnings.push(io(&f.path.join(&rel), "cannot read the folder", e));
                    continue;
                }
            };
            let name = entry.file_name();
            if !f.hidden && name.as_encoded_bytes().first() == Some(&b'.') {
                continue;
            }
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            let ft = if ft.is_symlink() {
                if !f.links {
                    continue;
                }
                match std::fs::metadata(&path) {
                    Ok(m) => m.file_type(),
                    Err(e) => {
                        warnings.push(io(&path, "cannot follow the link", e));
                        continue;
                    }
                }
            } else {
                ft
            };
            let mut relpath = rel.clone();
            if !relpath.is_empty() {
                relpath.push("/");
            }
            relpath.push(&name);
            if ft.is_dir() {
                if f.recursive && file_id(&path).is_none_or(|id| seen.insert(id)) {
                    subs.push((path, relpath));
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let take = match &f.select {
                Select::All => true,
                Select::Extensions(e) => has_ext(Path::new(&name), e),
                Select::Detected => match head(&path, 64) {
                    Ok(b) => Format::detect(&b).is_some(),
                    Err(e) => {
                        warnings.push(io(&path, "cannot read", e));
                        false
                    }
                },
            };
            if !take {
                *ignored += 1;
                continue;
            }
            let dir = rel.to_str().map(str::to_owned);
            found.push((relpath.into_encoded_bytes(), dir, path));
        }
        for (path, relpath) in subs {
            match std::fs::read_dir(&path) {
                Ok(rd) => stack.push((rd, relpath)),
                Err(e) => warnings.push(io(&path, "cannot read the folder", e)),
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

fn file_name(path: &Path) -> Option<String> {
    path.file_name().and_then(|n| n.to_str()).map(str::to_owned)
}

/// Lists every input's items in order, dropping files given more than once (with a warning).
pub(crate) fn list(inputs: &[Input]) -> Result<Listing<'_>, ImagingError> {
    let mut items: Vec<Item> = Vec::new();
    let mut warnings = Vec::new();
    let mut ignored = 0;
    let mut ids: HashMap<FileId, usize> = HashMap::new();
    let mut add_file = |items: &mut Vec<Item>, warnings: &mut Vec<ImagingError>, path: PathBuf, dir: Option<String>| {
        let id = file_id(&path);
        if let Some(id) = &id {
            if let Some(&k) = ids.get(id) {
                let m = format!("{} is given more than once; it runs once, as item {k}", path.display());
                warnings.push(ImagingError::invalid(m));
                return;
            }
            ids.insert(id.clone(), items.len());
        }
        let name = if dir.is_some() { file_name(&path) } else { None };
        items.push(Item { name, dir: dir.unwrap_or_default(), id, src: Src::File(path) });
    };
    for input in inputs {
        match input {
            Input::File(p) => add_file(&mut items, &mut warnings, p.clone(), Some(String::new())),
            Input::Files(ps) => {
                for p in ps {
                    add_file(&mut items, &mut warnings, p.clone(), Some(String::new()));
                }
            }
            Input::Folder(f) => {
                for (_, dir, path) in scan(f, &mut warnings, &mut ignored)? {
                    add_file(&mut items, &mut warnings, path, dir);
                }
            }
            Input::Bytes { name, bytes } => {
                items.push(Item { src: Src::Bytes(bytes), name: Some(name.clone()), dir: String::new(), id: None })
            }
            Input::Image { name, raster, meta } => items.push(Item {
                src: Src::Image(raster, meta),
                name: Some(name.clone()),
                dir: String::new(),
                id: None,
            }),
            Input::Animation { name, animation } => {
                items.push(Item { src: Src::Anim(animation), name: Some(name.clone()), dir: String::new(), id: None })
            }
        }
    }
    Ok(Listing { items, warnings, ignored })
}

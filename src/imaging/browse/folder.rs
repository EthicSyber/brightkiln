//! Listing a folder: entries, filters by format, hidden files, sorting, stable keys.

use crate::imaging::{ErrorKind, Format, ImagingError};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryKind {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// Anything else (a device, a socket, a link to nothing, an entry whose details could not be read).
    Other,
}

/// One entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name as the system gives it (it may not be UTF-8: see [`Entry::display_name`]).
    pub name: OsString,
    /// The entry's key in its listing: the same for the same name while the listing lives, whatever the order.
    pub key: u64,
    /// File, folder or other (a link counts as what it points to).
    pub kind: EntryKind,
    /// Whether the entry is a symbolic link.
    pub link: bool,
    /// The size in bytes (0 for folders).
    pub size: u64,
    /// When it was last changed, when the system says.
    pub modified: Option<SystemTime>,
    /// Hidden: a name starting with `.` (not on Windows), the hidden attribute on Windows, `UF_HIDDEN` on a Mac.
    pub hidden: bool,
    /// Why the entry's details could not be read (a link to nothing, no permission), when they could not.
    pub error: Option<String>,
}

impl Entry {
    /// The name to show: the name, with U+FFFD where it is not UTF-8.
    pub fn display_name(&self) -> String {
        self.name.to_string_lossy().into_owned()
    }

    /// The name's extension, lowercased (none for folders, or a name with none).
    pub fn extension(&self) -> Option<String> {
        if self.kind == EntryKind::Folder {
            return None;
        }
        extension_of(&self.name)
    }
}

fn extension_of(name: &OsStr) -> Option<String> {
    let ext = Path::new(name).extension()?;
    Some(ext.to_string_lossy().to_lowercase())
}

/// Which files a listing keeps (folders are always kept; other entries only with [`Filter::All`]). Files are
/// matched by their names' extensions; what a file holds is [`FileInfo`](super::FileInfo)'s to say.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    /// Every entry.
    All,
    /// Images brightkiln decodes (`Format::can_decode`, PSD's flattened image included).
    Images,
    /// Documents: `.bkimage`, OpenRaster (`.ora`) and PSD (`.psd`, `.psb`).
    Documents,
    /// Images and documents (the default).
    #[default]
    Openable,
    /// Files of these image formats.
    Formats(Vec<Format>),
}

fn is_document(ext: &str) -> bool {
    matches!(ext, "bkimage" | "ora" | "psd" | "psb")
}

impl Filter {
    /// Whether a file named with this extension (lowercased) passes.
    pub fn accepts(&self, ext: Option<&str>) -> bool {
        let image = |e: &str| Format::from_extension(e).is_some_and(|f| f.can_decode());
        match (self, ext) {
            (Filter::All, _) => true,
            (_, None) => false,
            (Filter::Images, Some(e)) => image(e),
            (Filter::Documents, Some(e)) => is_document(e),
            (Filter::Openable, Some(e)) => image(e) || is_document(e),
            (Filter::Formats(fs), Some(e)) => Format::from_extension(e).is_some_and(|f| fs.contains(&f)),
        }
    }
}

/// What a listing is sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SortKey {
    /// The name, in natural order: digits as numbers (`IMG_2` before `IMG_10`), letters without case.
    #[default]
    Name,
    /// The size in bytes.
    Size,
    /// The date changed (entries without one last).
    Modified,
    /// The extension, then the name.
    Kind,
    /// The picture's area in pixels, from [`FileInfo`](super::FileInfo)s given to the sort (entries without
    /// one last).
    Dimensions,
}

impl SortKey {
    /// This key, smallest first, folders first.
    pub fn ascending(self) -> Sort {
        Sort { key: self, descending: false, folders_first: true }
    }

    /// This key, largest first, folders first.
    pub fn descending(self) -> Sort {
        Sort { key: self, descending: true, folders_first: true }
    }
}

/// How a listing is sorted: entries equal by the key go by name (natural order, then the name's bytes), so the
/// order is always the same for the same entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sort {
    /// What to sort by.
    pub key: SortKey,
    /// Largest first (entries without a date or dimensions stay last either way).
    pub descending: bool,
    /// Folders before files, whatever the key (default true).
    pub folders_first: bool,
}

impl Default for Sort {
    fn default() -> Sort {
        SortKey::Name.ascending()
    }
}

/// How [`Listing::read`] lists a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListOptions {
    /// Which files to keep (images and documents by default).
    pub filter: Filter,
    /// Keep hidden entries (default false).
    pub hidden: bool,
    /// The most entries kept (default 1 000 000): a folder holding more lists the first ones the system gives,
    /// and says so ([`Listing::truncated`]).
    pub max_entries: usize,
    /// The order.
    pub sort: Sort,
}

impl Default for ListOptions {
    fn default() -> ListOptions {
        ListOptions { filter: Filter::default(), hidden: false, max_entries: 1_000_000, sort: Sort::default() }
    }
}

/// A folder's entries, filtered and sorted, each with a key that stays while the listing lives (selections and
/// thumbnails follow keys, not places in the order).
#[derive(Clone, Debug)]
pub struct Listing {
    path: PathBuf,
    options: ListOptions,
    entries: Vec<Entry>,
    /// Key to index in `entries`.
    index: HashMap<u64, usize>,
    /// Name to key.
    names: HashMap<OsString, u64>,
    /// Keys in use.
    used: HashSet<u64>,
    truncated: bool,
    skipped: usize,
    error: Option<String>,
}

impl Listing {
    /// Lists a folder (an error when it cannot be read; an entry whose details cannot be read is kept, with its
    /// [`Entry::error`]). Dimensions are not known yet: a [`SortKey::Dimensions`] sort puts every file last, by
    /// name, until [`Listing::set_sort`] is given them.
    pub fn read(path: impl AsRef<Path>, o: &ListOptions) -> Result<Listing, ImagingError> {
        let path = path.as_ref().to_path_buf();
        let scan = scan(&path, o)?;
        let mut l = Listing {
            path,
            options: o.clone(),
            entries: Vec::new(),
            index: HashMap::new(),
            names: HashMap::new(),
            used: HashSet::new(),
            truncated: scan.truncated,
            skipped: scan.skipped,
            error: None,
        };
        let mut entries = scan.entries;
        // keys in name order, so collisions resolve the same way whatever order the system gave
        entries.sort_by(|a, b| a.name.as_encoded_bytes().cmp(b.name.as_encoded_bytes()));
        for mut e in entries {
            e.key = l.new_key(&e.name);
            l.names.insert(e.name.clone(), e.key);
            l.entries.push(e);
        }
        l.resort(|_| None);
        Ok(l)
    }

    /// The folder listed.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The options it was listed with (with the current sort).
    pub fn options(&self) -> &ListOptions {
        &self.options
    }

    /// The entries, in order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry with this key.
    pub fn entry(&self, key: u64) -> Option<&Entry> {
        self.index.get(&key).map(|&i| &self.entries[i])
    }

    /// Where the entry with this key is in the order.
    pub fn index_of(&self, key: u64) -> Option<usize> {
        self.index.get(&key).copied()
    }

    /// The key of the entry with this name.
    pub fn key_of(&self, name: &OsStr) -> Option<u64> {
        self.names.get(name).copied()
    }

    /// The full path of the entry with this key.
    pub fn path_of(&self, key: u64) -> Option<PathBuf> {
        self.entry(key).map(|e| self.path.join(&e.name))
    }

    /// Whether the folder held more entries than [`ListOptions::max_entries`].
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Entries the system could not give at all (not even a name).
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// Why the folder cannot be read now, when a [`Watcher`](super::Watcher) found it so (its entries then gone).
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The current order.
    pub fn sort(&self) -> Sort {
        self.options.sort
    }

    /// Sorts again by `sort`; `dims` gives the dimensions known for a key (for [`SortKey::Dimensions`]).
    pub fn set_sort(&mut self, sort: Sort, dims: impl Fn(u64) -> Option<(u32, u32)>) {
        self.options.sort = sort;
        self.resort(dims);
    }

    /// Sorts again by the current order (after dimensions became known, say).
    pub fn resort(&mut self, dims: impl Fn(u64) -> Option<(u32, u32)>) {
        let s = self.options.sort;
        let area = |e: &Entry| dims(e.key).map(|(w, h)| w as u64 * h as u64);
        let mut keyed: Vec<(Option<u64>, Entry)> = self.entries.drain(..).map(|e| (area(&e), e)).collect();
        keyed.sort_by(|a, b| compare(&s, a, b));
        self.entries = keyed.into_iter().map(|(_, e)| e).collect();
        self.reindex();
    }

    fn reindex(&mut self) {
        self.index = self.entries.iter().enumerate().map(|(i, e)| (e.key, i)).collect();
    }

    /// A key for a new name: its FNV-1a, moved on past keys in use.
    fn new_key(&mut self, name: &OsStr) -> u64 {
        let mut k = fnv1a(name.as_encoded_bytes());
        while self.used.contains(&k) {
            k = k.wrapping_add(1);
        }
        self.used.insert(k);
        k
    }

    /// Adds, changes or removes entries by name (a watcher's changes); returns the keys touched.
    pub(crate) fn change(&mut self, added: Vec<Entry>, changed: Vec<Entry>, removed: &[OsString]) -> super::Applied {
        let mut out = super::Applied::default();
        for name in removed {
            if let Some(k) = self.names.remove(name) {
                self.used.remove(&k);
                out.removed.push(k);
            }
        }
        let gone: HashSet<u64> = out.removed.iter().copied().collect();
        self.entries.retain(|e| !gone.contains(&e.key));
        for mut e in changed {
            if let Some(&k) = self.names.get(&e.name) {
                e.key = k;
                if let Some(slot) = self.entries.iter_mut().find(|x| x.key == k) {
                    *slot = e;
                }
                out.changed.push(k);
            } else {
                e.key = self.new_key(&e.name);
                self.names.insert(e.name.clone(), e.key);
                out.added.push(e.key);
                self.entries.push(e);
            }
        }
        for mut e in added {
            if let Some(&k) = self.names.get(&e.name) {
                e.key = k;
                if let Some(slot) = self.entries.iter_mut().find(|x| x.key == k) {
                    *slot = e;
                }
                out.changed.push(k);
                continue;
            }
            e.key = self.new_key(&e.name);
            self.names.insert(e.name.clone(), e.key);
            out.added.push(e.key);
            self.entries.push(e);
        }
        self.reindex();
        out
    }

    pub(crate) fn set_error(&mut self, e: Option<String>) {
        self.error = e;
    }

    pub(crate) fn set_truncated(&mut self, t: bool) {
        self.truncated = t;
    }
}

fn compare(s: &Sort, a: &(Option<u64>, Entry), b: &(Option<u64>, Entry)) -> Ordering {
    let (da, ea) = a;
    let (db, eb) = b;
    if s.folders_first {
        let fa = ea.kind == EntryKind::Folder;
        let fb = eb.kind == EntryKind::Folder;
        if fa != fb {
            return fb.cmp(&fa);
        }
    }
    let dir = |o: Ordering| if s.descending { o.reverse() } else { o };
    // entries without the value go last whatever the direction
    let last = |x: Option<u64>, y: Option<u64>| match (x, y) {
        (Some(x), Some(y)) => dir(x.cmp(&y)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    };
    let secs = |e: &Entry| e.modified.map(nanos);
    let main = match s.key {
        SortKey::Name => dir(natural_cmp(&ea.display_name(), &eb.display_name())),
        SortKey::Size => dir(ea.size.cmp(&eb.size)),
        SortKey::Modified => last(secs(ea), secs(eb)),
        SortKey::Kind => dir(ea.extension().unwrap_or_default().cmp(&eb.extension().unwrap_or_default())),
        SortKey::Dimensions => last(*da, *db),
    };
    main.then_with(|| natural_cmp(&ea.display_name(), &eb.display_name()))
        .then_with(|| ea.name.as_encoded_bytes().cmp(eb.name.as_encoded_bytes()))
}

/// A time as nanoseconds from far before 1970, so times before and after it order as numbers.
fn nanos(t: SystemTime) -> u64 {
    const MID: u64 = 1 << 63;
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => MID.saturating_add(d.as_nanos().min(u64::MAX as u128) as u64),
        Err(e) => MID.saturating_sub(e.duration().as_nanos().min(u64::MAX as u128) as u64),
    }
}

/// Natural order: runs of ASCII digits compare as numbers (leading zeros left out), other characters by their
/// lowercase forms. Names equal this way (`a01` and `a1`, `A` and `a`) compare equal.
pub(crate) fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(|c| c.is_ascii_digit()) {
                        if !(s.is_empty() && c == '0') {
                            s.push(c);
                        }
                    }
                    s
                };
                let (m, n) = (run(&mut x), run(&mut y));
                let o = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(p), Some(q)) => {
                let o = p.to_lowercase().cmp(q.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// 64-bit FNV-1a.
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// What one reading of a folder found.
pub(crate) struct Scan {
    pub(crate) entries: Vec<Entry>,
    pub(crate) truncated: bool,
    pub(crate) skipped: usize,
}

/// Reads a folder's entries as the options keep them (keys left 0).
pub(crate) fn scan(path: &Path, o: &ListOptions) -> Result<Scan, ImagingError> {
    let rd = std::fs::read_dir(path)
        .map_err(|e| ImagingError::new(ErrorKind::Io, format!("cannot list {}: {e}", path.display())))?;
    let mut out = Scan { entries: Vec::new(), truncated: false, skipped: 0 };
    for item in rd {
        let Ok(item) = item else {
            out.skipped += 1;
            continue;
        };
        let e = entry(item.path().as_path(), item.file_name());
        if !o.hidden && e.hidden {
            continue;
        }
        let keep = match e.kind {
            EntryKind::Folder => true,
            EntryKind::File => o.filter.accepts(e.extension().as_deref()),
            EntryKind::Other => o.filter == Filter::All,
        };
        if !keep {
            continue;
        }
        if out.entries.len() >= o.max_entries {
            out.truncated = true;
            break;
        }
        out.entries.push(e);
    }
    Ok(out)
}

/// An entry's details (a link's are its target's, its hidden flag its own).
pub(crate) fn entry(path: &Path, name: OsString) -> Entry {
    let mut e = Entry {
        hidden: hidden_name(&name),
        name,
        key: 0,
        kind: EntryKind::Other,
        link: false,
        size: 0,
        modified: None,
        error: None,
    };
    let own = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) => {
            e.error = Some(err.to_string());
            return e;
        }
    };
    e.hidden |= hidden_flag(&own);
    e.link = own.file_type().is_symlink();
    let m = if e.link {
        match std::fs::metadata(path) {
            Ok(m) => m,
            Err(err) => {
                e.error = Some(format!("a link to nothing readable ({err})"));
                e.modified = own.modified().ok();
                return e;
            }
        }
    } else {
        own
    };
    e.kind = if m.is_dir() {
        EntryKind::Folder
    } else if m.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    };
    if e.kind == EntryKind::File {
        e.size = m.len();
    }
    e.modified = m.modified().ok();
    e
}

#[cfg(not(windows))]
fn hidden_name(name: &OsStr) -> bool {
    name.as_encoded_bytes().first() == Some(&b'.')
}

#[cfg(windows)]
fn hidden_name(_: &OsStr) -> bool {
    false
}

#[cfg(windows)]
fn hidden_flag(m: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 2 != 0
}

#[cfg(target_os = "macos")]
fn hidden_flag(m: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    m.st_flags() & 0x8000 != 0
}

#[cfg(not(any(windows, target_os = "macos")))]
fn hidden_flag(_: &Metadata) -> bool {
    false
}

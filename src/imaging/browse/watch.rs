//! Watching a folder for changes, by reading it again now and then (no system watcher: those need each system's
//! own calls, which brightkiln does not make yet).

use super::folder::{scan, Entry, ListOptions, Listing};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// A change a [`Watcher`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A new entry.
    Added(Entry),
    /// An entry gone (by name).
    Removed(OsString),
    /// An entry whose kind, size, date, link or hidden flag changed (a file written again, say).
    Changed(Entry),
    /// The folder cannot be read any more (deleted, unmounted, no permission): its entries are removed too.
    Failed(String),
    /// The folder can be read again after a [`Change::Failed`] (its entries come back as added).
    Readable,
    /// The folder now holds more entries than [`ListOptions::max_entries`], or no longer does.
    Truncated(bool),
}

/// The keys a [`Listing::apply`] touched (its entries' keys: those of removed entries are gone from it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// Entries added.
    pub added: Vec<u64>,
    /// Entries removed.
    pub removed: Vec<u64>,
    /// Entries changed (their thumbnails and details are stale).
    pub changed: Vec<u64>,
}

impl Applied {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

impl Listing {
    /// Applies a watcher's changes, then sorts again (`dims` as for [`Listing::set_sort`]); keys of entries that
    /// stay are kept.
    pub fn apply(&mut self, changes: &[Change], dims: impl Fn(u64) -> Option<(u32, u32)>) -> Applied {
        let (mut added, mut changed, mut removed) = (Vec::new(), Vec::new(), Vec::new());
        for c in changes {
            match c {
                Change::Added(e) => added.push(e.clone()),
                Change::Changed(e) => changed.push(e.clone()),
                Change::Removed(n) => removed.push(n.clone()),
                Change::Failed(m) => self.set_error(Some(m.clone())),
                Change::Readable => self.set_error(None),
                Change::Truncated(t) => self.set_truncated(*t),
            }
        }
        let out = self.change(added, changed, &removed);
        self.resort(dims);
        out
    }
}

/// What an entry is compared by (not its key).
type Snapshot = BTreeMap<OsString, Entry>;

struct State {
    snap: Snapshot,
    failed: Option<String>,
    truncated: bool,
    queue: Vec<Change>,
    stop: bool,
}

struct Shared {
    path: PathBuf,
    options: ListOptions,
    state: Mutex<State>,
    wake: Condvar,
    /// One reading at a time (the thread's and `poll_now`'s), so an older reading never lands after a newer.
    scanning: Mutex<()>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Reads the folder again and queues what changed since the last reading.
    fn rescan(&self) {
        let _one = self.scanning.lock().unwrap_or_else(|p| p.into_inner());
        let found = scan(&self.path, &self.options);
        let mut st = self.lock();
        match found {
            Err(e) => {
                if st.failed.as_deref() != Some(e.message.as_str()) {
                    let names: Vec<OsString> = st.snap.keys().cloned().collect();
                    st.queue.extend(names.into_iter().map(Change::Removed));
                    st.snap.clear();
                    st.failed = Some(e.message.clone());
                    st.queue.push(Change::Failed(e.message));
                }
            }
            Ok(s) => {
                if st.failed.take().is_some() {
                    st.queue.push(Change::Readable);
                }
                if s.truncated != st.truncated {
                    st.truncated = s.truncated;
                    st.queue.push(Change::Truncated(s.truncated));
                }
                let new: Snapshot = s.entries.into_iter().map(|e| (e.name.clone(), e)).collect();
                let mut changes = Vec::new();
                for (n, e) in &new {
                    match st.snap.get(n) {
                        None => changes.push(Change::Added(e.clone())),
                        Some(old) if !same(old, e) => changes.push(Change::Changed(e.clone())),
                        _ => {}
                    }
                }
                for n in st.snap.keys() {
                    if !new.contains_key(n) {
                        changes.push(Change::Removed(n.clone()));
                    }
                }
                st.snap = new;
                st.queue.extend(changes);
            }
        }
    }
}

fn same(a: &Entry, b: &Entry) -> bool {
    (a.kind, a.link, a.size, a.modified, a.hidden, &a.error) == (b.kind, b.link, b.size, b.modified, b.hidden, &b.error)
}

/// Watches a listed folder by reading it again every `interval` on a thread of its own, comparing each entry's
/// kind, size, date, link and hidden flag; [`Watcher::poll`] gives what changed, for [`Listing::apply`]. A file
/// changed twice within the interval, or changed without its size or date changing, may be seen once or not at
/// all.
///
/// ```
/// use brightkiln::imaging::browse::{Change, Listing, ListOptions, Watcher};
/// use std::time::Duration;
///
/// let dir = std::env::temp_dir().join(format!("bk_watch_doc_{}", std::process::id()));
/// std::fs::create_dir_all(&dir).unwrap();
/// let mut list = Listing::read(&dir, &ListOptions::default()).unwrap();
/// let watcher = Watcher::new(&list, Duration::ZERO);          // no thread: read again by poll_now only
/// std::fs::write(dir.join("new.png"), b"").unwrap();
/// let changes = watcher.poll_now();
/// assert!(matches!(&changes[..], [Change::Added(e)] if e.name == "new.png"));
/// let applied = list.apply(&changes, |_| None);
/// assert_eq!(list.entry(applied.added[0]).unwrap().name, "new.png");
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub struct Watcher {
    shared: Arc<Shared>,
}

impl Watcher {
    /// Watches the listing's folder with its options, starting from its entries (a zero `interval` starts no
    /// thread: only [`Watcher::poll_now`] reads the folder).
    pub fn new(listing: &Listing, interval: Duration) -> Watcher {
        let snap: Snapshot = listing.entries().iter().map(|e| (e.name.clone(), e.clone())).collect();
        let shared = Arc::new(Shared {
            path: listing.path().to_path_buf(),
            options: listing.options().clone(),
            state: Mutex::new(State {
                snap,
                failed: listing.error().map(str::to_string),
                truncated: listing.truncated(),
                queue: Vec::new(),
                stop: false,
            }),
            wake: Condvar::new(),
            scanning: Mutex::new(()),
        });
        if !interval.is_zero() {
            let sh = Arc::clone(&shared);
            // without a thread the watcher still works through poll_now
            let _ = std::thread::Builder::new().name("bk-watch".into()).spawn(move || run(sh, interval));
        }
        Watcher { shared }
    }

    /// The folder watched.
    pub fn path(&self) -> &Path {
        &self.shared.path
    }

    /// The changes found since the last poll, in the order found.
    pub fn poll(&self) -> Vec<Change> {
        std::mem::take(&mut self.shared.lock().queue)
    }

    /// Reads the folder now, on this thread, and gives every change found since the last poll.
    pub fn poll_now(&self) -> Vec<Change> {
        self.shared.rescan();
        self.poll()
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
    }
}

fn run(sh: Arc<Shared>, interval: Duration) {
    loop {
        {
            let st = sh.lock();
            let (st, _) = sh.wake.wait_timeout_while(st, interval, |s| !s.stop).unwrap_or_else(|p| p.into_inner());
            if st.stop {
                return;
            }
        }
        sh.rescan();
    }
}

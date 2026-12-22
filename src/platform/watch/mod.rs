//! [`FolderWatch`]: the system's own word that something changed in a folder (FSEvents on macOS, inotify on Linux,
//! `ReadDirectoryChangesW` on Windows). It says that, not what: what changed is found by reading the folder again,
//! which is right however many changes the system ran together or dropped.

use super::PlatformError;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

// The systems' own calls are declared in these; they are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(target_os = "macos")]
#[path = "fsevents.rs"]
mod sys;
/// cbindgen:ignore
#[cfg(target_os = "linux")]
#[path = "inotify.rs"]
mod sys;
/// cbindgen:ignore
#[cfg(windows)]
#[path = "windows.rs"]
mod sys;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod sys {
    use super::*;

    pub struct Watch;

    impl Watch {
        pub fn start(_path: &Path, _signal: Arc<Signal>) -> Result<Watch, PlatformError> {
            Err(PlatformError::new(crate::ErrorKind::Unsupported, "this system has no folder watching here"))
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) use sys::check_events;

type Told = Box<dyn Fn() + Send + Sync>;

/// Where a system's watcher leaves word, from a thread of its own.
pub(super) struct Signal {
    /// Something changed since last asked; the watch is over (the folder is gone, or the system stopped).
    state: Mutex<(bool, bool)>,
    wake: Condvar,
    told: Option<Told>,
}

impl Signal {
    fn new(told: Option<Told>) -> Arc<Signal> {
        Arc::new(Signal { state: Mutex::new((false, false)), wake: Condvar::new(), told })
    }

    /// Something changed, and with `over` nothing more will be told.
    pub fn tell(&self, over: bool) {
        {
            let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
            *s = (true, s.1 || over);
        }
        self.wake.notify_all();
        if let Some(f) = &self.told {
            f();
        }
    }

    fn live(&self) -> bool {
        !self.state.lock().unwrap_or_else(|p| p.into_inner()).1
    }

    fn wait(&self, most: Duration) -> bool {
        let s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let (mut s, _) = self.wake.wait_timeout_while(s, most, |s| !s.0 && !s.1).unwrap_or_else(|p| p.into_inner());
        std::mem::take(&mut s.0)
    }
}

/// Watches one folder through the system: whether anything directly inside it was added, removed, renamed or
/// written since last asked (a change deeper down may be told too). To know what changed, read the folder again:
/// [`browse::Watcher`](crate::imaging::browse::Watcher) does.
///
/// The system does not tell everything: changes made by other computers on a network drive, and (on Linux and
/// Windows) the date of a folder inside changing with its contents, may never be told. While watched on Windows, a
/// folder's parents cannot be renamed.
///
/// ```
/// use brightkiln::platform::FolderWatch;
/// use std::time::Duration;
///
/// let dir = std::env::temp_dir().join(format!("bk_folder_watch_doc_{}", std::process::id()));
/// std::fs::create_dir_all(&dir).unwrap();
/// if let Ok(watch) = FolderWatch::new(&dir) {
///     std::fs::write(dir.join("new.txt"), b"hello").unwrap();
///     assert!(watch.wait(Duration::from_secs(10)));               // returns as soon as it is told
/// }
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub struct FolderWatch {
    path: PathBuf,
    signal: Arc<Signal>,
    _sys: sys::Watch,
}

impl FolderWatch {
    /// Starts watching. An error of kind [`Io`](crate::ErrorKind::Io) when the folder cannot be opened or the system
    /// has no more watches to give, [`Unsupported`](crate::ErrorKind::Unsupported) on systems without them.
    pub fn new(path: impl AsRef<Path>) -> Result<FolderWatch, PlatformError> {
        FolderWatch::start(path.as_ref(), None)
    }

    /// `told` is called on the system's thread at each change, and must be quick.
    pub(crate) fn telling(path: &Path, told: Told) -> Result<FolderWatch, PlatformError> {
        FolderWatch::start(path, Some(told))
    }

    fn start(path: &Path, told: Option<Told>) -> Result<FolderWatch, PlatformError> {
        let io = |e: std::io::Error| PlatformError::io(format!("{}: {e}", path.display()));
        if !std::fs::metadata(path).map_err(io)?.is_dir() {
            return Err(PlatformError::io(format!("{}: not a folder", path.display())));
        }
        let signal = Signal::new(told);
        let sys = sys::Watch::start(path, Arc::clone(&signal))?;
        Ok(FolderWatch { path: path.to_path_buf(), signal, _sys: sys })
    }

    /// The folder watched.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether something changed since this or [`FolderWatch::wait`] last said so.
    pub fn changed(&self) -> bool {
        self.wait(Duration::ZERO)
    }

    /// Waits until something changes, at most `most`: whether it did. Returns at once when the watch is over.
    pub fn wait(&self, most: Duration) -> bool {
        self.signal.wait(most)
    }

    /// Whether the watch still goes on: it is over once the folder itself is removed, renamed (not told on Windows)
    /// or unmounted, and on macOS when the system refuses it after `new` stopped waiting for its answer.
    pub fn is_live(&self) -> bool {
        self.signal.live()
    }
}

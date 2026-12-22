//! Dragging files out of a window to other programs (0.36): `NSDraggingSession` on macOS, XDND on X11, OLE's
//! `DoDragDrop` on Windows. Copies only: the program they are dropped on is never offered to move the files.

pub(super) mod xdnd;

use crate::{ErrorKind, WindowError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use winit::window::Window;

#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod sys;
#[cfg(windows)]
#[path = "windows.rs"]
mod sys;
#[cfg(target_os = "linux")]
#[path = "x11.rs"]
mod sys;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod sys {
    use super::*;
    pub fn start(_: &Window, _: Vec<PathBuf>, _: Arc<Slot>) -> Result<(), WindowError> {
        Err(WindowError::new(ErrorKind::Unsupported, "this system has no dragging of files here"))
    }
}

/// The most files of one drag, and the most bytes of their paths.
const MOST: (usize, usize) = (10_000, 1 << 20);

/// Where a drag says how it ended: whether the files were taken.
#[derive(Default)]
pub(crate) struct Slot(Mutex<Option<bool>>);

impl Slot {
    fn end(&self, taken: bool) {
        let mut s = self.0.lock().unwrap_or_else(|p| p.into_inner());
        s.get_or_insert(taken);
    }

    pub fn ended(&self) -> Option<bool> {
        *self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Starts a drag of files from a window whose primary button is held. On Windows it returns when the drag is over,
/// elsewhere at once.
pub(crate) fn start(w: &Window, files: &[impl AsRef<Path>]) -> Result<Arc<Slot>, WindowError> {
    if files.is_empty() {
        return Err(WindowError::invalid("no files to drag"));
    }
    let mut all = Vec::with_capacity(files.len().min(MOST.0));
    let mut bytes = 0;
    for f in files {
        let f = f.as_ref();
        let io = |e: std::io::Error| WindowError::new(ErrorKind::Io, format!("{}: {e}", f.display()));
        std::fs::symlink_metadata(f).map_err(io)?;
        let p = std::path::absolute(f).map_err(io)?;
        bytes += p.as_os_str().len();
        all.push(p);
        if all.len() > MOST.0 || bytes > MOST.1 {
            return Err(WindowError::new(ErrorKind::Limit, "too many files for one drag"));
        }
    }
    let slot = Arc::new(Slot::default());
    sys::start(w, all, Arc::clone(&slot))?;
    Ok(slot)
}

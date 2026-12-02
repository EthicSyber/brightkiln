//! The places a browser starts from: the user's folders and the disks, plus the app's bookmarks and recent folders.

use std::path::{Path, PathBuf};

/// What a place is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaceKind {
    /// The home folder.
    Home,
    /// The desktop folder.
    Desktop,
    /// The documents folder.
    Documents,
    /// The downloads folder.
    Downloads,
    /// The pictures folder.
    Pictures,
    /// A disk or mounted volume (a drive letter on Windows).
    Volume,
    /// The file system's root (`/`; not on Windows, where the drives are volumes).
    Root,
    /// A folder the app bookmarked.
    Bookmark,
    /// A folder used lately.
    Recent,
}

/// A place: a name to show and a folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    /// The name shown.
    pub name: String,
    /// The folder.
    pub path: PathBuf,
    /// What it is.
    pub kind: PlaceKind,
}

impl Place {
    fn new(name: impl Into<String>, path: PathBuf, kind: PlaceKind) -> Place {
        Place { name: name.into(), path, kind }
    }
}

/// Which system's rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Os {
    Mac,
    Unix,
    Windows,
}

/// What the places are found from (the real system's by [`places`]; tests give their own).
#[derive(Clone, Debug)]
pub(crate) struct Env {
    pub(crate) os: Os,
    pub(crate) home: Option<PathBuf>,
    /// `XDG_CONFIG_HOME` (Unix), where `user-dirs.dirs` is.
    pub(crate) config: Option<PathBuf>,
    /// Folders whose folders are volumes (`/Volumes`; `/media/$USER`, `/run/media/$USER`).
    pub(crate) mounts: Vec<PathBuf>,
    /// The root (`/`), when there is one to show.
    pub(crate) root: Option<PathBuf>,
}

impl Env {
    fn system() -> Env {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let os = if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Unix
        };
        let home = match os {
            Os::Windows => var("USERPROFILE"),
            _ => var("HOME"),
        };
        let mut mounts = Vec::new();
        match os {
            Os::Mac => mounts.push(PathBuf::from("/Volumes")),
            Os::Unix => {
                if let Some(u) = std::env::var_os("USER").filter(|u| !u.is_empty()) {
                    mounts.push(Path::new("/media").join(&u));
                    mounts.push(Path::new("/run/media").join(&u));
                }
            }
            Os::Windows => {}
        }
        Env { os, home, config: var("XDG_CONFIG_HOME"), mounts, root: (os != Os::Windows).then(|| PathBuf::from("/")) }
    }
}

/// The system's places that exist now: the home folder, then the desktop, documents, downloads and pictures
/// folders (on Linux and other Unix systems as `user-dirs.dirs` names them), the disks (`/Volumes` on a Mac,
/// `/media/$USER` and `/run/media/$USER` elsewhere on Unix, the drive letters on Windows) and the root.
///
/// ```
/// use brightkiln::imaging::browse::{places, PlaceKind};
/// let p = places();
/// assert!(p.iter().all(|p| p.path.is_dir()));
/// assert!(p.iter().filter(|p| p.kind == PlaceKind::Home).count() <= 1);
/// ```
pub fn places() -> Vec<Place> {
    let mut p = places_in(&Env::system());
    if cfg!(windows) {
        for d in b'A'..=b'Z' {
            let path = PathBuf::from(format!("{}:\\", d as char));
            if path.is_dir() {
                p.push(Place::new(format!("{}:", d as char), path, PlaceKind::Volume));
            }
        }
    }
    p
}

/// The places of `env` that exist (the Windows drives aside).
pub(crate) fn places_in(env: &Env) -> Vec<Place> {
    let mut out = Vec::new();
    if let Some(home) = env.home.as_ref().filter(|h| h.is_dir()) {
        out.push(Place::new("Home", home.clone(), PlaceKind::Home));
        let named = |n: &str| Some(home.join(n));
        let dirs = if env.os == Os::Unix { xdg_dirs(env, home) } else { Default::default() };
        let pick = |x: Option<Option<PathBuf>>, n: &str| x.unwrap_or_else(|| named(n));
        let list = [
            ("Desktop", pick(dirs.desktop, "Desktop"), PlaceKind::Desktop),
            ("Documents", pick(dirs.documents, "Documents"), PlaceKind::Documents),
            ("Downloads", pick(dirs.downloads, "Downloads"), PlaceKind::Downloads),
            ("Pictures", pick(dirs.pictures, "Pictures"), PlaceKind::Pictures),
        ];
        for (name, path, kind) in list {
            // a folder set to the home folder itself means "not used"
            if let Some(path) = path.filter(|p| p.is_dir() && p != home) {
                out.push(Place::new(name, path, kind));
            }
        }
    }
    for m in &env.mounts {
        let Ok(rd) = std::fs::read_dir(m) else { continue };
        let mut vols: Vec<Place> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            // the Mac's start-up disk is a link to / in /Volumes: the root stands for it
            .filter(|p| env.root.as_ref().is_none_or(|r| std::fs::canonicalize(p).ok().as_ref() != Some(r)))
            .map(|p| {
                let name = p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                Place::new(name, p, PlaceKind::Volume)
            })
            .collect();
        vols.sort_by(|a, b| super::natural_cmp(&a.name, &b.name).then_with(|| a.path.cmp(&b.path)));
        out.extend(vols);
    }
    if let Some(r) = env.root.as_ref().filter(|r| r.is_dir()) {
        out.push(Place::new("Computer", r.clone(), PlaceKind::Root));
    }
    out
}

/// The folders `user-dirs.dirs` sets: `Some(None)` for one set to something unusable, `None` for one not set.
#[derive(Default)]
struct XdgDirs {
    desktop: Option<Option<PathBuf>>,
    documents: Option<Option<PathBuf>>,
    downloads: Option<Option<PathBuf>>,
    pictures: Option<Option<PathBuf>>,
}

fn xdg_dirs(env: &Env, home: &Path) -> XdgDirs {
    let config = env.config.clone().unwrap_or_else(|| home.join(".config"));
    let mut out = XdgDirs::default();
    // a missing or unreadable file leaves the defaults; the file is small, so a larger one is not read
    let Ok(text) = std::fs::read(config.join("user-dirs.dirs")) else { return out };
    if text.len() > 64 * 1024 {
        return out;
    }
    for line in String::from_utf8_lossy(&text).lines() {
        let line = line.trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let slot = match k.trim() {
            "XDG_DESKTOP_DIR" => &mut out.desktop,
            "XDG_DOCUMENTS_DIR" => &mut out.documents,
            "XDG_DOWNLOAD_DIR" => &mut out.downloads,
            "XDG_PICTURES_DIR" => &mut out.pictures,
            _ => continue,
        };
        *slot = Some(xdg_value(v.trim(), home));
    }
    out
}

/// A value of `user-dirs.dirs`: `"$HOME/Name"` or an absolute path, in double quotes.
fn xdg_value(v: &str, home: &Path) -> Option<PathBuf> {
    let v = v.strip_prefix('"')?.strip_suffix('"')?;
    let v = v.replace("\\\"", "\"").replace("\\\\", "\\");
    if v == "$HOME" || v == "$HOME/" {
        return Some(home.to_path_buf());
    }
    if let Some(rest) = v.strip_prefix("$HOME/") {
        return Some(home.join(rest));
    }
    v.starts_with('/').then(|| PathBuf::from(v))
}

/// The app's own places: bookmarked folders and the folders used lately, newest first, kept as text between runs
/// ([`UserPlaces::to_text`]).
///
/// ```
/// use brightkiln::imaging::browse::UserPlaces;
/// let mut u = UserPlaces::default();
/// u.add_bookmark("Shoot", "/photos/shoot");
/// u.add_recent("/photos/a");
/// u.add_recent("/photos/b");
/// u.add_recent("/photos/a");                    // to the front again
/// let text = u.to_text().unwrap();
/// let back = UserPlaces::from_text(&text).unwrap();
/// assert_eq!(back, u);
/// assert_eq!(back.recent, ["/photos/a", "/photos/b"].map(std::path::PathBuf::from));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserPlaces {
    /// Bookmarked folders (kind [`PlaceKind::Bookmark`]), in the app's order.
    pub bookmarks: Vec<Place>,
    /// Folders used lately, newest first.
    pub recent: Vec<PathBuf>,
    /// The most recent folders kept (default 10).
    pub max_recent: usize,
}

impl Default for UserPlaces {
    fn default() -> UserPlaces {
        UserPlaces { bookmarks: Vec::new(), recent: Vec::new(), max_recent: 10 }
    }
}

impl UserPlaces {
    /// Bookmarks a folder at the end (a folder already bookmarked gets the new name, keeping its place).
    pub fn add_bookmark(&mut self, name: &str, path: impl Into<PathBuf>) {
        let path = path.into();
        match self.bookmarks.iter_mut().find(|b| b.path == path) {
            Some(b) => b.name = name.to_string(),
            None => self.bookmarks.push(Place::new(name, path, PlaceKind::Bookmark)),
        }
    }

    /// Removes a folder's bookmark (whether there was one).
    pub fn remove_bookmark(&mut self, path: &Path) -> bool {
        let n = self.bookmarks.len();
        self.bookmarks.retain(|b| b.path != path);
        n != self.bookmarks.len()
    }

    /// Puts a folder first among the recent ones (only [`UserPlaces::max_recent`] are kept).
    pub fn add_recent(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(self.max_recent);
    }

    /// The recent folders as places (named by their last part).
    pub fn recent_places(&self) -> Vec<Place> {
        self.recent
            .iter()
            .map(|p| {
                let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
                Place::new(name, p.clone(), PlaceKind::Recent)
            })
            .collect()
    }
}

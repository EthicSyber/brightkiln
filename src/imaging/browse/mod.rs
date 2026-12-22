//! The image browser's model, without a window: folders listed, sorted, filtered and watched ([`Listing`],
//! [`Watcher`]), what each file is ([`FileInfo`], made on worker threads by [`Infos`]), thumbnails ([`thumbnail`],
//! made on worker threads with a memory cache and a [`DiskCache`] by [`Thumbnailer`]), and the places a browser
//! starts from ([`places`], [`UserPlaces`]).
//!
//! Everything here is plain data the app shows its own way: the open and save dialogs are built on it, and an app
//! can build its own browser from the same parts. Folders are read with `std::fs` only; files are read only as far
//! as the answer needs (a file's first 256 KiB for its size and format), and never trusted: an unreadable entry,
//! a damaged or hostile file, or one too large for the limits gives an error for that entry alone.
//!
//! ```
//! use brightkiln::imaging::browse::{Listing, ListOptions, SortKey};
//!
//! let dir = std::env::temp_dir().join(format!("bk_browse_doc_{}", std::process::id()));
//! std::fs::create_dir_all(dir.join("Holiday")).unwrap();
//! for name in ["IMG_10.png", "IMG_2.png", "notes.txt"] {
//!     std::fs::write(dir.join(name), b"").unwrap();
//! }
//! let list = Listing::read(&dir, &ListOptions::default()).unwrap();   // images and documents, folders first
//! let names: Vec<String> = list.entries().iter().map(|e| e.display_name()).collect();
//! assert_eq!(names, ["Holiday", "IMG_2.png", "IMG_10.png"]);          // natural order
//! let key = list.entries()[1].key;                                    // keys stay when the order changes
//! let mut list = list;
//! list.set_sort(SortKey::Name.descending(), |_| None);
//! assert_eq!(list.index_of(key), Some(2));
//! std::fs::remove_dir_all(&dir).unwrap();
//! ```

mod dialog;
mod disk;
mod folder;
mod info;
mod places;
pub(crate) mod pool;
mod preview;
mod thumb;
mod time;
mod watch;

#[cfg(test)]
mod tests;

pub use crate::imaging::batch::text::browse::{places_from_text, places_text as places_to_text};
pub use dialog::{
    Browser, BrowserEvent, BrowserOptions, BrowserParts, BrowserState, BrowserView, FileDialog, FileDialogMode,
    FileDialogOptions, FileDialogParts, FileDialogResult,
};
pub use disk::{DiskCache, Pruned, Stamp};
pub use folder::{Entry, EntryKind, Filter, ListOptions, Listing, Sort, SortKey};
pub use info::{file_info, info_of_bytes, FileInfo, InfoOptions, Infos};
pub use places::{places, Place, PlaceKind, UserPlaces};
pub use pool::Priority;
pub use thumb::{
    bucket, folder_thumbnail, thumbnail, thumbnail_of_bytes, Embedded, ThumbOptions, ThumbProfile, ThumbSource,
    Thumbnail, Thumbnailer, ThumbnailerOptions,
};
pub use time::{format_time, format_time_in};
pub use watch::{Applied, Change, Watcher};

pub(crate) use folder::natural_cmp;

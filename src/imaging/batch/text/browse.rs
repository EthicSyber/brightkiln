//! The browser's text forms: the app's own places.

use super::doc::{read_obj, write_obj};
use super::io::{text_names, text_struct, Obj};
use crate::data::DataError;
use crate::imaging::browse::{BrowserState, BrowserView, Place, PlaceKind, Sort, SortKey, UserPlaces};
use std::path::PathBuf;

/// A bookmark as text: its name and folder.
#[derive(Clone, Debug, Default, PartialEq)]
struct Mark {
    name: String,
    path: PathBuf,
}

text_struct!(Mark, mark_fields);

fn mark_fields(o: &mut Obj<'_, '_, '_>, v: &mut Mark) {
    o.req("name", &mut v.name);
    o.req("path", &mut v.path);
}

/// The places as text records (bookmarks as marks).
#[derive(Clone, Debug, PartialEq)]
struct Rec {
    bookmarks: Vec<Mark>,
    recent: Vec<PathBuf>,
    max_recent: usize,
}

impl Default for Rec {
    fn default() -> Rec {
        Rec { bookmarks: Vec::new(), recent: Vec::new(), max_recent: UserPlaces::default().max_recent }
    }
}

fn rec_fields(o: &mut Obj<'_, '_, '_>, v: &mut Rec) {
    let d = Rec::default();
    o.opt("bookmarks", &mut v.bookmarks, &d.bookmarks);
    o.opt("recent", &mut v.recent, &d.recent);
    o.opt("max_recent", &mut v.max_recent, &d.max_recent);
    o.check("max_recent", v.max_recent <= 1000, "max_recent is at most 1000");
}

impl UserPlaces {
    /// Reads the places from JSON text: `bookmarks` (objects of `name` and `path`), `recent` (paths, newest
    /// first; more than `max_recent` are cut) and `max_recent` (default 10, at most 1000). Paths are kept as
    /// written.
    pub fn from_text(text: &str) -> Result<UserPlaces, DataError> {
        let r = read_obj(text, Rec::default(), rec_fields)?;
        let mut recent = r.recent;
        recent.truncate(r.max_recent);
        Ok(UserPlaces {
            bookmarks: r
                .bookmarks
                .into_iter()
                .map(|m| Place { name: m.name, path: m.path, kind: PlaceKind::Bookmark })
                .collect(),
            recent,
            max_recent: r.max_recent,
        })
    }

    /// The places as one line of JSON (values equal to their defaults left out). A path that is not UTF-8 cannot
    /// be written (an error).
    pub fn to_text(&self) -> Result<String, DataError> {
        let r = Rec {
            bookmarks: self.bookmarks.iter().map(|b| Mark { name: b.name.clone(), path: b.path.clone() }).collect(),
            recent: self.recent.clone(),
            max_recent: self.max_recent,
        };
        write_obj(&r, rec_fields)
    }
}

text_names!(BrowserView, "a view", { BrowserView::List => "list", BrowserView::Grid => "grid" });
text_names!(SortKey, "a sort key", {
    SortKey::Name => "name",
    SortKey::Size => "size",
    SortKey::Modified => "date",
    SortKey::Kind => "kind",
    SortKey::Dimensions => "dimensions",
});

/// The state as text records.
#[derive(Clone, Debug, PartialEq)]
struct StateRec {
    folder: Option<PathBuf>,
    view: BrowserView,
    sort: SortKey,
    descending: bool,
    folders_first: bool,
    hidden: bool,
    panes: [f32; 3],
    thumbnail_size: f32,
}

impl Default for StateRec {
    fn default() -> StateRec {
        let s = BrowserState::default();
        StateRec {
            folder: None,
            view: s.view,
            sort: s.sort.key,
            descending: s.sort.descending,
            folders_first: s.sort.folders_first,
            hidden: s.hidden,
            panes: s.panes,
            thumbnail_size: s.thumbnail_size,
        }
    }
}

fn state_fields(o: &mut Obj<'_, '_, '_>, v: &mut StateRec) {
    let d = StateRec::default();
    o.some("folder", &mut v.folder);
    o.opt("view", &mut v.view, &d.view);
    o.opt("sort", &mut v.sort, &d.sort);
    o.opt("descending", &mut v.descending, &d.descending);
    o.opt("folders_first", &mut v.folders_first, &d.folders_first);
    o.opt("hidden", &mut v.hidden, &d.hidden);
    o.opt("panes", &mut v.panes, &d.panes);
    o.opt("thumbnail_size", &mut v.thumbnail_size, &d.thumbnail_size);
    let panes_ok = v.panes.iter().all(|w| w.is_finite() && *w > 0.0 && *w <= 1e6);
    o.check("panes", panes_ok, "pane weights are above 0, up to 1e6");
    o.check("thumbnail_size", (16.0..=1024.0).contains(&v.thumbnail_size), "a thumbnail size is 16 to 1024");
}

impl BrowserState {
    /// Reads a browser's state from JSON text: `folder`, `view` (`"list"`, the default, or `"grid"`), `sort`
    /// (`"name"`, the default, `"size"`, `"date"`, `"kind"` or `"dimensions"`), `descending`, `folders_first`
    /// (default true), `hidden`, `panes` (the places', the folder's and the preview's weights, default
    /// `[1, 4.4, 1.5]`) and `thumbnail_size` (16 to 1024, default 96).
    ///
    /// ```
    /// use brightkiln::imaging::browse::{BrowserState, BrowserView, SortKey};
    /// let s = BrowserState::from_text(r#"{"folder": "/photos", "view": "grid", "sort": "date", "descending": true}"#)
    ///     .unwrap();
    /// assert_eq!((s.view, s.sort, s.folder.as_deref()), (BrowserView::Grid, SortKey::Modified.descending(), Some("/photos".as_ref())));
    /// assert_eq!(BrowserState::from_text(&s.to_text().unwrap()).unwrap(), s);
    /// assert_eq!(BrowserState::default().to_text().unwrap(), "{}");
    /// ```
    pub fn from_text(text: &str) -> Result<BrowserState, DataError> {
        let r = read_obj(text, StateRec::default(), state_fields)?;
        Ok(BrowserState {
            folder: r.folder,
            view: r.view,
            sort: Sort { key: r.sort, descending: r.descending, folders_first: r.folders_first },
            hidden: r.hidden,
            panes: r.panes,
            thumbnail_size: r.thumbnail_size,
        })
    }

    /// The state as one line of JSON (values equal to their defaults left out).
    pub fn to_text(&self) -> Result<String, DataError> {
        let r = StateRec {
            folder: self.folder.clone(),
            view: self.view,
            sort: self.sort.key,
            descending: self.sort.descending,
            folders_first: self.sort.folders_first,
            hidden: self.hidden,
            panes: self.panes,
            thumbnail_size: self.thumbnail_size,
        };
        write_obj(&r, state_fields)
    }
}

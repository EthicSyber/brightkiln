//! The browser's text forms: the app's own places.

use super::doc::{read_obj, read_root, write_obj};
use super::io::{text_names, text_struct, Ctx, Obj, Text};
use crate::data::{DataError, Node, Value};
use crate::imaging::browse::{
    BrowserOptions, BrowserState, BrowserView, Embedded, FileDialogMode, FileDialogOptions, Filter, ListOptions, Place,
    PlaceKind, Sort, SortKey, ThumbOptions, ThumbnailerOptions, UserPlaces,
};
use crate::imaging::doc::SaveFormat;
use crate::imaging::Format;
use std::path::PathBuf;
use std::time::Duration;

/// A bookmark as text: its name and folder.
#[derive(Clone, Debug, Default, PartialEq)]
struct Mark {
    name: String,
    path: PathBuf,
}

text_struct!(Mark, mark_fields);
text_struct!(Rec, rec_fields);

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

// ------------------------------------------------------------------ 0.34: the options of C and Python

text_names!(PlaceKind, "a place kind", {
    PlaceKind::Home => "home",
    PlaceKind::Desktop => "desktop",
    PlaceKind::Documents => "documents",
    PlaceKind::Downloads => "downloads",
    PlaceKind::Pictures => "pictures",
    PlaceKind::Volume => "volume",
    PlaceKind::Root => "root",
    PlaceKind::Bookmark => "bookmark",
    PlaceKind::Recent => "recent",
});
text_names!(Embedded, "when previews are used", {
    Embedded::Never => "never",
    Embedded::IfLargeEnough => "if_large_enough",
    Embedded::Always => "always",
});
text_names!(FileDialogMode, "a dialog mode", { FileDialogMode::Open => "open", FileDialogMode::Save => "save" });

/// A place as text (with its kind).
#[derive(Clone, Debug, PartialEq)]
struct PlaceRec {
    name: String,
    path: PathBuf,
    kind: PlaceKind,
}

impl Default for PlaceRec {
    fn default() -> PlaceRec {
        PlaceRec { name: String::new(), path: PathBuf::new(), kind: PlaceKind::Bookmark }
    }
}

text_struct!(PlaceRec, place_fields);

fn place_fields(o: &mut Obj<'_, '_, '_>, v: &mut PlaceRec) {
    o.req("name", &mut v.name);
    o.req("path", &mut v.path);
    o.req("kind", &mut v.kind);
}

/// Places as one line of JSON: an array of `name`, `path` and `kind` (`"home"`, `"desktop"`, `"documents"`,
/// `"downloads"`, `"pictures"`, `"volume"`, `"root"`, `"bookmark"`, `"recent"`): what C and Python read
/// [`places`](crate::imaging::browse::places) as.
///
/// ```
/// use brightkiln::imaging::browse::{places_to_text, Place, PlaceKind};
/// let home = Place { name: "Home".into(), path: "/home/ada".into(), kind: PlaceKind::Home };
/// let text = places_to_text(&[home]).unwrap();
/// assert_eq!(text, r#"[{"name": "Home", "path": "/home/ada", "kind": "home"}]"#);
/// ```
pub fn places_text(places: &[Place]) -> Result<String, DataError> {
    #[derive(Clone, Default)]
    struct All(Vec<PlaceRec>);
    fn fields(o: &mut Obj<'_, '_, '_>, v: &mut All) {
        o.req("places", &mut v.0);
    }
    let all =
        All(places.iter().map(|p| PlaceRec { name: p.name.clone(), path: p.path.clone(), kind: p.kind }).collect());
    let t = write_obj(&all, fields)?;
    // the array alone
    Ok(t.strip_prefix("{\"places\": ").and_then(|t| t.strip_suffix('}')).unwrap_or(&t).to_string())
}

/// Places from the text [`places_to_text`](crate::imaging::browse::places_to_text) writes: a JSON array of
/// objects with `name`, `path` and `kind` (C's editor options take a place list this way).
///
/// ```
/// use brightkiln::imaging::browse::{places_from_text, places_to_text, Place, PlaceKind};
/// let text = r#"[{"name": "Photos", "path": "/photos", "kind": "pictures"}]"#;
/// let places = places_from_text(text).unwrap();
/// assert_eq!(places, [Place { name: "Photos".into(), path: "/photos".into(), kind: PlaceKind::Pictures }]);
/// assert_eq!(places_to_text(&places).unwrap(), text);
/// assert!(places_from_text(r#"[{"name": "x", "path": "/x", "kind": "attic"}]"#).is_err());
/// ```
pub fn places_from_text(text: &str) -> Result<Vec<Place>, DataError> {
    let v = read_root(text.as_bytes(), Vec::<PlaceRec>::get)?;
    Ok(v.into_iter().map(|p| Place { name: p.name, path: p.path, kind: p.kind }).collect())
}

/// A filter as text: `"openable"`, `"images"`, `"documents"`, `"all"`, or extensions separated by commas
/// (`"png,jpg"`: files of those formats).
#[derive(Clone, Debug, PartialEq, Default)]
struct FilterT(Filter);

impl Text for FilterT {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Self> {
        let s = String::get(c, n)?;
        let f = match s.as_str() {
            "openable" => Filter::Openable,
            "images" => Filter::Images,
            "documents" => Filter::Documents,
            "all" => Filter::All,
            list => {
                let mut fs = Vec::new();
                for x in list.split(',').map(str::trim) {
                    match Format::from_extension(x) {
                        Some(f) if !fs.contains(&f) => fs.push(f),
                        Some(_) => {}
                        None => {
                            c.fail(
                                n,
                                format!("\"{x}\" is not a format's extension (or openable, images, documents, all)"),
                            );
                            return None;
                        }
                    }
                }
                Filter::Formats(fs)
            }
        };
        Some(FilterT(f))
    }
    fn put(&self, _c: &mut Ctx<'_>) -> Option<Value> {
        let s = match &self.0 {
            Filter::Openable => "openable".to_string(),
            Filter::Images => "images".to_string(),
            Filter::Documents => "documents".to_string(),
            Filter::All => "all".to_string(),
            Filter::Formats(fs) => fs.iter().map(|f| f.extension()).collect::<Vec<_>>().join(","),
        };
        Some(Value::String(s))
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}

/// A list's options as text records.
#[derive(Clone, Debug, PartialEq)]
struct ListRec {
    filter: FilterT,
    hidden: bool,
    max_entries: usize,
    sort: SortKey,
    descending: bool,
    folders_first: bool,
}

impl Default for ListRec {
    fn default() -> ListRec {
        ListRec::of(&ListOptions::default())
    }
}

impl ListRec {
    fn of(o: &ListOptions) -> ListRec {
        ListRec {
            filter: FilterT(o.filter.clone()),
            hidden: o.hidden,
            max_entries: o.max_entries,
            sort: o.sort.key,
            descending: o.sort.descending,
            folders_first: o.sort.folders_first,
        }
    }
}

fn list_fields(o: &mut Obj<'_, '_, '_>, v: &mut ListRec) {
    let d = ListRec::default();
    o.opt("filter", &mut v.filter, &d.filter);
    o.opt("hidden", &mut v.hidden, &d.hidden);
    o.opt("max_entries", &mut v.max_entries, &d.max_entries);
    o.opt("sort", &mut v.sort, &d.sort);
    o.opt("descending", &mut v.descending, &d.descending);
    o.opt("folders_first", &mut v.folders_first, &d.folders_first);
}

impl ListOptions {
    /// Reads listing options from JSON text: `filter` (`"openable"`, the default, `"images"`, `"documents"`,
    /// `"all"`, or extensions separated by commas: `"png,jpg"`), `hidden`, `max_entries`, `sort` (`"name"`,
    /// `"size"`, `"date"`, `"kind"`, `"dimensions"`), `descending` and `folders_first` (default true).
    ///
    /// ```
    /// use brightkiln::imaging::browse::{Filter, ListOptions, SortKey};
    /// use brightkiln::imaging::Format;
    /// let o = ListOptions::from_text(r#"{"filter": "png,jpg", "hidden": true, "sort": "size"}"#).unwrap();
    /// assert_eq!((o.filter, o.hidden, o.sort), (Filter::Formats(vec![Format::Png, Format::Jpeg]), true, SortKey::Size.ascending()));
    /// assert_eq!(ListOptions::default().to_text().unwrap(), "{}");
    /// ```
    pub fn from_text(text: &str) -> Result<ListOptions, DataError> {
        let r = read_obj(text, ListRec::default(), list_fields)?;
        Ok(ListOptions {
            filter: r.filter.0,
            hidden: r.hidden,
            max_entries: r.max_entries,
            sort: Sort { key: r.sort, descending: r.descending, folders_first: r.folders_first },
        })
    }

    /// The options as one line of JSON (values equal to their defaults left out).
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(&ListRec::of(self), list_fields)
    }
}

/// A thumbnailer's options as text records (`disk`: absent for the default folder, empty for none).
#[derive(Clone, Debug, PartialEq)]
struct ThumbRec {
    threads: usize,
    memory_bytes: usize,
    disk: Option<String>,
    disk_bytes: u64,
    disk_min_file: u64,
    embedded: Embedded,
    max_file_bytes: u64,
    max_pixels: u64,
    flatten_documents: bool,
}

impl Default for ThumbRec {
    fn default() -> ThumbRec {
        let o = ThumbnailerOptions::default();
        ThumbRec { disk: None, ..ThumbRec::of(&o) }
    }
}

impl ThumbRec {
    fn of(o: &ThumbnailerOptions) -> ThumbRec {
        let disk = if o.disk == crate::imaging::browse::DiskCache::default_dir() {
            None
        } else {
            Some(o.disk.as_ref().map_or(String::new(), |d| d.to_string_lossy().into_owned()))
        };
        ThumbRec {
            threads: o.threads,
            memory_bytes: o.memory_bytes,
            disk,
            disk_bytes: o.disk_bytes,
            disk_min_file: o.disk_min_file,
            embedded: o.thumb.embedded,
            max_file_bytes: o.thumb.max_file_bytes,
            max_pixels: o.thumb.max_pixels,
            flatten_documents: o.thumb.flatten_documents,
        }
    }
}

fn thumb_fields(o: &mut Obj<'_, '_, '_>, v: &mut ThumbRec) {
    let d = ThumbRec::default();
    o.opt("threads", &mut v.threads, &d.threads);
    o.opt("memory_bytes", &mut v.memory_bytes, &d.memory_bytes);
    o.some("disk", &mut v.disk);
    o.opt("disk_bytes", &mut v.disk_bytes, &d.disk_bytes);
    o.opt("disk_min_file", &mut v.disk_min_file, &d.disk_min_file);
    o.opt("embedded", &mut v.embedded, &d.embedded);
    o.opt("max_file_bytes", &mut v.max_file_bytes, &d.max_file_bytes);
    o.opt("max_pixels", &mut v.max_pixels, &d.max_pixels);
    o.opt("flatten_documents", &mut v.flatten_documents, &d.flatten_documents);
    o.check("threads", v.threads <= 64, "at most 64 threads");
}

impl ThumbnailerOptions {
    /// Reads a thumbnailer's options from JSON text: `threads` (0: one per core, at most 4; up to 64),
    /// `memory_bytes`, `disk` (the disk cache's folder; `""` for none; absent: [`DiskCache::default_dir`]),
    /// `disk_bytes`, `disk_min_file`, and how thumbnails are made: `embedded` (`"never"`, `"if_large_enough"`, the
    /// default, `"always"`), `max_file_bytes`, `max_pixels` and `flatten_documents`.
    ///
    /// [`DiskCache::default_dir`]: crate::imaging::browse::DiskCache::default_dir
    ///
    /// ```
    /// use brightkiln::imaging::browse::{Embedded, ThumbnailerOptions};
    /// let o = ThumbnailerOptions::from_text(r#"{"threads": 2, "disk": "", "embedded": "never"}"#).unwrap();
    /// assert_eq!((o.threads, o.disk.as_deref(), o.thumb.embedded), (2, None, Embedded::Never));
    /// assert_eq!(o.to_text().unwrap(), r#"{"threads": 2, "disk": "", "embedded": "never"}"#);
    /// assert_eq!(ThumbnailerOptions::default().to_text().unwrap(), "{}");
    /// ```
    pub fn from_text(text: &str) -> Result<ThumbnailerOptions, DataError> {
        let r = read_obj(text, ThumbRec::default(), thumb_fields)?;
        Ok(ThumbnailerOptions {
            threads: r.threads,
            thumb: ThumbOptions {
                embedded: r.embedded,
                max_file_bytes: r.max_file_bytes,
                max_pixels: r.max_pixels,
                flatten_documents: r.flatten_documents,
            },
            memory_bytes: r.memory_bytes,
            disk: match r.disk {
                None => crate::imaging::browse::DiskCache::default_dir(),
                Some(d) if d.is_empty() => None,
                Some(d) => Some(PathBuf::from(d)),
            },
            disk_bytes: r.disk_bytes,
            disk_min_file: r.disk_min_file,
        })
    }

    /// The options as one line of JSON (values equal to their defaults left out).
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(&ThumbRec::of(self), thumb_fields)
    }
}

/// A browser's options as text records (those that are values: not the thumbnailer or the display map).
#[derive(Clone, Debug, PartialEq)]
struct BrowserRec {
    folder: Option<PathBuf>,
    root: Option<PathBuf>,
    view: BrowserView,
    sort: SortKey,
    descending: bool,
    folders_first: bool,
    hidden: bool,
    filter: FilterT,
    multiple: bool,
    places: Rec,
    system_places: Option<Vec<PlaceRec>>,
    utc_offset: Option<i32>,
    thumbnail_size: f32,
    watch_ms: u64,
}

impl Default for BrowserRec {
    fn default() -> BrowserRec {
        BrowserRec::of(&BrowserOptions::default())
    }
}

fn rec_of(u: &UserPlaces) -> Rec {
    Rec {
        bookmarks: u.bookmarks.iter().map(|b| Mark { name: b.name.clone(), path: b.path.clone() }).collect(),
        recent: u.recent.clone(),
        max_recent: u.max_recent,
    }
}

fn places_of(r: Rec) -> UserPlaces {
    let mut recent = r.recent;
    recent.truncate(r.max_recent);
    UserPlaces {
        bookmarks: r
            .bookmarks
            .into_iter()
            .map(|m| Place { name: m.name, path: m.path, kind: PlaceKind::Bookmark })
            .collect(),
        recent,
        max_recent: r.max_recent,
    }
}

impl BrowserRec {
    fn of(o: &BrowserOptions) -> BrowserRec {
        BrowserRec {
            folder: o.folder.clone(),
            root: o.root.clone(),
            view: o.view,
            sort: o.sort.key,
            descending: o.sort.descending,
            folders_first: o.sort.folders_first,
            hidden: o.hidden,
            filter: FilterT(o.filter.clone()),
            multiple: o.multiple,
            places: rec_of(&o.places),
            system_places: o.system_places.as_ref().map(|ps| {
                ps.iter().map(|p| PlaceRec { name: p.name.clone(), path: p.path.clone(), kind: p.kind }).collect()
            }),
            utc_offset: o.utc_offset,
            thumbnail_size: o.thumbnail_size,
            watch_ms: o.watch_interval.as_millis().min(u64::MAX as u128) as u64,
        }
    }

    fn options(self) -> BrowserOptions {
        BrowserOptions {
            folder: self.folder,
            root: self.root,
            view: self.view,
            sort: Sort { key: self.sort, descending: self.descending, folders_first: self.folders_first },
            hidden: self.hidden,
            filter: self.filter.0,
            multiple: self.multiple,
            places: places_of(self.places),
            system_places: self
                .system_places
                .map(|ps| ps.into_iter().map(|p| Place { name: p.name, path: p.path, kind: p.kind }).collect()),
            thumbnailer: None,
            display: None,
            utc_offset: self.utc_offset,
            thumbnail_size: self.thumbnail_size,
            watch_interval: Duration::from_millis(self.watch_ms),
        }
    }
}

fn browser_fields(o: &mut Obj<'_, '_, '_>, v: &mut BrowserRec) {
    let d = BrowserRec::default();
    o.some("folder", &mut v.folder);
    o.some("root", &mut v.root);
    o.opt("view", &mut v.view, &d.view);
    o.opt("sort", &mut v.sort, &d.sort);
    o.opt("descending", &mut v.descending, &d.descending);
    o.opt("folders_first", &mut v.folders_first, &d.folders_first);
    o.opt("hidden", &mut v.hidden, &d.hidden);
    o.opt("filter", &mut v.filter, &d.filter);
    o.opt("multiple", &mut v.multiple, &d.multiple);
    o.opt("places", &mut v.places, &d.places);
    o.some("system_places", &mut v.system_places);
    o.some("utc_offset", &mut v.utc_offset);
    o.opt("thumbnail_size", &mut v.thumbnail_size, &d.thumbnail_size);
    o.opt("watch_ms", &mut v.watch_ms, &d.watch_ms);
    o.check("thumbnail_size", (16.0..=1024.0).contains(&v.thumbnail_size), "a thumbnail size is 16 to 1024");
    let offset = v.utc_offset.unwrap_or(0).unsigned_abs();
    o.check("utc_offset", offset <= 26 * 3600, "a UTC offset is within 26 hours");
}

text_struct!(BrowserRec, browser_fields);

impl BrowserOptions {
    /// Reads a browser's options from JSON text (for C and Python; the thumbnailer and the display map are given
    /// apart): `folder`, `root` (the folder it keeps to), `view` (`"list"`, `"grid"`), `sort` (as [`BrowserState::from_text`]), `descending`,
    /// `folders_first`, `hidden`, `filter` (as [`ListOptions::from_text`]), `multiple`, `places` (as
    /// [`UserPlaces::from_text`]), `system_places` (an array of `name`, `path`, `kind`), `utc_offset` (seconds; left
    /// out: the system's time zone),
    /// `thumbnail_size` and `watch_ms` (milliseconds; 0: no watching thread).
    ///
    /// ```
    /// use brightkiln::imaging::browse::{BrowserOptions, BrowserView};
    /// let o = BrowserOptions::from_text(r#"{"folder": "/photos", "view": "grid", "watch_ms": 0}"#).unwrap();
    /// assert_eq!((o.view, o.watch_interval.as_millis()), (BrowserView::Grid, 0));
    /// let kept = BrowserOptions::from_text(r#"{"root": "/photos"}"#).unwrap();
    /// assert_eq!(kept.root.as_deref(), Some(std::path::Path::new("/photos")));
    /// assert_eq!(BrowserOptions::default().to_text().unwrap(), "{}");
    /// ```
    pub fn from_text(text: &str) -> Result<BrowserOptions, DataError> {
        Ok(read_obj(text, BrowserRec::default(), browser_fields)?.options())
    }

    /// The options that are values as one line of JSON (defaults left out).
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(&BrowserRec::of(self), browser_fields)
    }
}

/// A filter choice of the open dialog as text.
#[derive(Clone, Debug, Default, PartialEq)]
struct FilterChoice {
    name: String,
    filter: FilterT,
}

text_struct!(FilterChoice, filter_choice_fields);

fn filter_choice_fields(o: &mut Obj<'_, '_, '_>, v: &mut FilterChoice) {
    o.req("name", &mut v.name);
    o.req("filter", &mut v.filter);
}

/// A file dialog's options as text records.
#[derive(Clone, Debug)]
struct DialogRec {
    mode: FileDialogMode,
    title: Option<String>,
    browser: BrowserRec,
    filters: Vec<FilterChoice>,
    formats: Vec<SaveFormat>,
    name: String,
    size: [f32; 2],
}

impl DialogRec {
    fn of(o: &FileDialogOptions) -> DialogRec {
        DialogRec {
            mode: o.mode,
            title: o.title.clone(),
            browser: BrowserRec::of(&o.browser),
            filters: o
                .filters
                .iter()
                .map(|(n, f)| FilterChoice { name: n.clone(), filter: FilterT(f.clone()) })
                .collect(),
            formats: o.formats.clone(),
            name: o.name.clone(),
            size: [o.size.0, o.size.1],
        }
    }
}

fn dialog_fields(o: &mut Obj<'_, '_, '_>, v: &mut DialogRec) {
    let d = DialogRec::of(&match v.mode {
        FileDialogMode::Open => FileDialogOptions::open(),
        FileDialogMode::Save => FileDialogOptions::save(""),
    });
    o.opt("mode", &mut v.mode, &FileDialogMode::Open);
    o.some("title", &mut v.title);
    o.opt("browser", &mut v.browser, &d.browser);
    o.opt("filters", &mut v.filters, &d.filters);
    o.opt("formats", &mut v.formats, &d.formats);
    o.opt("name", &mut v.name, &d.name);
    o.opt("size", &mut v.size, &d.size);
    o.check("size", v.size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= 1e6), "a dialog's size is above 0");
}

impl FileDialogOptions {
    /// Reads a file dialog's options from JSON text (for C and Python): `mode` (`"open"`, the default, or
    /// `"save"`), `title`, `browser` (as [`BrowserOptions::from_text`]; a save dialog's selects one entry),
    /// `filters` (open: objects of `name` and `filter`), `formats` (save: as [`SaveFormat::from_text`] each),
    /// `name` (save) and `size` (`[width, height]`, logical pixels). Left out, each is
    /// [`FileDialogOptions::open`]'s or [`FileDialogOptions::save`]'s.
    ///
    /// ```
    /// use brightkiln::imaging::browse::{FileDialogMode, FileDialogOptions};
    /// let o = FileDialogOptions::from_text(r#"{"mode": "save", "name": "a", "formats": [{"ora": {}}]}"#).unwrap();
    /// assert_eq!((o.mode, o.name.as_str(), o.formats.len(), o.browser.multiple), (FileDialogMode::Save, "a", 1, false));
    /// assert_eq!(FileDialogOptions::open().to_text().unwrap(), "{}");
    /// ```
    pub fn from_text(text: &str) -> Result<FileDialogOptions, DataError> {
        // read once for the mode, then again over that mode's defaults
        let mut r = read_obj(text, DialogRec::of(&FileDialogOptions::open()), dialog_fields)?;
        if r.mode == FileDialogMode::Save {
            r = read_obj(text, DialogRec::of(&FileDialogOptions::save("")), dialog_fields)?;
        }
        let mut browser = r.browser.options();
        if r.mode == FileDialogMode::Save {
            browser.multiple = false;
        }
        Ok(FileDialogOptions {
            mode: r.mode,
            title: r.title,
            browser,
            filters: r.filters.into_iter().map(|c| (c.name, c.filter.0)).collect(),
            formats: r.formats,
            name: r.name,
            size: (r.size[0], r.size[1]),
        })
    }

    /// The options that are values as one line of JSON (defaults of its mode left out).
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(&DialogRec::of(self), dialog_fields)
    }
}

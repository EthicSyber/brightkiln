//! The browser's text forms: the app's own places.

use super::doc::{read_obj, write_obj};
use super::io::{text_struct, Obj};
use crate::data::DataError;
use crate::imaging::browse::{Place, PlaceKind, UserPlaces};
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

//! The row sources of the browser's views: the folder's entries (the table and the grid) and the places (a tree).

use super::text::{format_dims, format_size, kind_of};
use crate::imaging::browse::{format_time_in, Entry, EntryKind, Place};
use crate::platform::TimeZone;
use crate::ui::{starts_with_folded, ImageId, RowSource, ViewRow};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// What the entry views show, shared between the panel (which changes it) and the views' sources (which read it
/// during layout).
pub(crate) struct Files {
    pub entries: Vec<Entry>,
    /// Entry key to index in `entries`.
    pub index: HashMap<u64, usize>,
    /// Pictures' sizes as shown, by key, as the details come.
    pub dims: HashMap<u64, (u32, u32)>,
    /// The zone the dates are shown in.
    pub zone: TimeZone,
    pub folder_icon: Option<ImageId>,
    pub file_icon: Option<ImageId>,
}

impl Default for Files {
    fn default() -> Files {
        Files {
            entries: Vec::new(),
            index: HashMap::new(),
            dims: HashMap::new(),
            zone: TimeZone::utc(),
            folder_icon: None,
            file_icon: None,
        }
    }
}

/// The zone of a browser's `utc_offset`: the system's when there is none (an offset out of range: UTC).
pub(crate) fn zone_of(utc_offset: Option<i32>) -> TimeZone {
    utc_offset.map_or_else(TimeZone::local, |o| TimeZone::fixed(o).unwrap_or_else(|_| TimeZone::utc()))
}

impl Files {
    pub fn set_entries(&mut self, entries: &[Entry]) {
        self.entries = entries.to_vec();
        self.index = self.entries.iter().enumerate().map(|(i, e)| (e.key, i)).collect();
    }
}

pub(crate) type Shared = Arc<Mutex<Files>>;

pub(crate) fn lock(s: &Shared) -> MutexGuard<'_, Files> {
    s.lock().unwrap_or_else(|p| p.into_inner())
}

/// The table's and the grid's rows: one per entry, keyed by the entry's key.
pub(crate) struct FileRows(pub Shared);

impl RowSource for FileRows {
    fn count(&mut self, parent: Option<u64>) -> usize {
        if parent.is_some() {
            return 0;
        }
        lock(&self.0).entries.len()
    }

    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        let f = lock(&self.0);
        let Some(e) = f.entries.get(index) else { return };
        row.key = e.key;
        row.cell(&e.display_name());
        let folder = e.kind == EntryKind::Folder;
        row.cell(&if folder { String::new() } else { format_size(e.size) });
        row.cell(&kind_of(e));
        row.cell(&f.dims.get(&e.key).map(|&d| format_dims(d)).unwrap_or_default());
        row.cell(&e.modified.map(|t| format_time_in(t, &f.zone)).unwrap_or_default());
        row.icon = if folder { f.folder_icon } else { f.file_icon };
    }

    fn key(&mut self, _parent: Option<u64>, index: usize) -> u64 {
        lock(&self.0).entries.get(index).map_or(index as u64, |e| e.key)
    }

    fn find(&mut self, _parent: Option<u64>, key: u64) -> Option<usize> {
        lock(&self.0).index.get(&key).copied()
    }

    fn find_prefix(&mut self, prefix: &str, from: usize) -> Option<usize> {
        let f = lock(&self.0);
        let n = f.entries.len();
        let from = from.min(n);
        (from..n).chain(0..from).find(|&i| starts_with_folded(&f.entries[i].name.to_string_lossy(), prefix))
    }
}

/// The places tree's groups, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    System = 1,
    Bookmarks = 2,
    Recent = 3,
}

pub(crate) const GROUPS: [Group; 3] = [Group::System, Group::Bookmarks, Group::Recent];

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::System => "Places",
            Group::Bookmarks => "Bookmarks",
            Group::Recent => "Recent",
        }
    }

    pub fn of_key(key: u64) -> Option<Group> {
        GROUPS.into_iter().find(|g| *g as u64 == key >> 32)
    }
}

/// A place's key: its group in the high half, its index in the low.
pub(crate) fn place_key(g: Group, index: usize) -> u64 {
    ((g as u64) << 32) | index as u64
}

/// The places shown, by group (empty groups left out).
#[derive(Clone, Debug, Default)]
pub(crate) struct PlaceList {
    pub groups: Vec<(Group, Vec<Place>)>,
}

impl PlaceList {
    pub fn place(&self, key: u64) -> Option<&Place> {
        let g = Group::of_key(key)?;
        let (_, ps) = self.groups.iter().find(|(x, _)| *x == g)?;
        ps.get((key & 0xffff_ffff) as usize)
    }
}

/// The places tree's rows: each group (keyed by its number) holding its places; bookmarks can be dragged.
pub(crate) struct PlaceRows(pub Arc<Mutex<PlaceList>>);

impl RowSource for PlaceRows {
    fn count(&mut self, parent: Option<u64>) -> usize {
        let l = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match parent {
            None => l.groups.len(),
            Some(k) => l.groups.iter().find(|(g, _)| *g as u64 == k).map_or(0, |(_, ps)| ps.len()),
        }
    }

    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        let l = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match parent {
            None => {
                if let Some((g, _)) = l.groups.get(index) {
                    row.key = *g as u64;
                    row.cell(g.title());
                    row.has_children = true;
                }
            }
            Some(k) => {
                let Some((g, ps)) = l.groups.iter().find(|(g, _)| *g as u64 == k) else { return };
                let Some(p) = ps.get(index) else { return };
                row.key = place_key(*g, index);
                row.cell(&p.name);
                row.movable = *g == Group::Bookmarks;
            }
        }
    }

    fn parent(&mut self, key: u64) -> Option<u64> {
        (key >> 32 != 0).then_some(key >> 32)
    }

    fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
        let l = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match parent {
            None => l.groups.iter().position(|(g, _)| *g as u64 == key),
            Some(p) => {
                let (_, ps) = l.groups.iter().find(|(g, _)| *g as u64 == p)?;
                (key >> 32 == p && ((key & 0xffff_ffff) as usize) < ps.len()).then_some((key & 0xffff_ffff) as usize)
            }
        }
    }
}

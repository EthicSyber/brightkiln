//! Sparse-set storage: one column per component type.
//! Its items are public only so typed queries can name them; the module itself is private.

use super::layout::{decode, encode, Component, EcsError, FieldKind, Value};
use super::Entity;
use std::any::Any;

const PAGE: usize = 256;

/// A sparse set: paged slot index to dense row, plus the dense rows and their entities. Removal swaps the last
/// row into the hole, so the dense order depends only on the history of inserts and removals.
pub struct Storage<T> {
    pages: Vec<Option<Box<[u32; PAGE]>>>,
    pub(crate) dense: Vec<Entity>,
    pub(crate) rows: Vec<T>,
    pub(crate) added: Vec<u64>,
    pub(crate) changed: Vec<u64>,
}

impl<T> Default for Storage<T> {
    fn default() -> Self {
        Storage { pages: Vec::new(), dense: Vec::new(), rows: Vec::new(), added: Vec::new(), changed: Vec::new() }
    }
}

impl<T> Storage<T> {
    pub(crate) fn index_of(&self, e: Entity) -> Option<usize> {
        if e.is_none() {
            return None;
        }
        let slot = e.index() as usize;
        let d = self.pages.get(slot / PAGE)?.as_ref()?[slot % PAGE];
        let i = (d as usize).checked_sub(1)?;
        (self.dense[i] == e).then_some(i)
    }

    fn set_slot(&mut self, slot: usize, v: u32) {
        let p = slot / PAGE;
        if self.pages.len() <= p {
            self.pages.resize_with(p + 1, || None);
        }
        self.pages[p].get_or_insert_with(|| Box::new([0; PAGE]))[slot % PAGE] = v;
    }

    /// Store `row` for `e`, replacing (and returning) any row it had.
    pub(crate) fn insert(&mut self, e: Entity, row: T, tick: u64) -> Option<T> {
        if let Some(i) = self.index_of(e) {
            self.changed[i] = tick;
            return Some(std::mem::replace(&mut self.rows[i], row));
        }
        let i = self.dense.len();
        self.set_slot(e.index() as usize, i as u32 + 1);
        self.dense.push(e);
        self.rows.push(row);
        self.added.push(tick);
        self.changed.push(tick);
        None
    }

    pub(crate) fn remove(&mut self, e: Entity) -> Option<T> {
        let i = self.index_of(e)?;
        self.set_slot(e.index() as usize, 0);
        let last = self.dense.len() - 1;
        if i != last {
            let moved = self.dense[last];
            self.set_slot(moved.index() as usize, i as u32 + 1);
        }
        self.dense.swap_remove(i);
        self.added.swap_remove(i);
        self.changed.swap_remove(i);
        Some(self.rows.swap_remove(i))
    }

    fn ticks(&self, e: Entity) -> Option<(u64, u64)> {
        let i = self.index_of(e)?;
        Some((self.added[i], self.changed[i]))
    }
}

/// What the world needs from a column without knowing its row type.
pub trait Column: Send {
    fn dense(&self) -> &[Entity];
    fn has(&self, e: Entity) -> bool;
    /// (added, changed) ticks.
    fn ticks(&self, e: Entity) -> Option<(u64, u64)>;
    fn remove_entity(&mut self, e: Entity) -> bool;
    /// Add a default row; false when `e` already has one.
    fn add_default(&mut self, e: Entity, tick: u64) -> bool;
    fn get_value(&self, e: Entity, field: usize) -> Option<Value>;
    /// Field `field` of a default row.
    fn default_value(&self, field: usize) -> Option<Value>;
    /// The kind was checked by the caller.
    fn set_value(&mut self, e: Entity, field: usize, value: &Value, tick: u64) -> Result<(), EcsError>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Rows of a Rust component type.
pub(crate) struct TypedColumn<T>(pub(crate) Storage<T>);

impl<T: Component> Column for TypedColumn<T> {
    fn dense(&self) -> &[Entity] {
        &self.0.dense
    }
    fn has(&self, e: Entity) -> bool {
        self.0.index_of(e).is_some()
    }
    fn ticks(&self, e: Entity) -> Option<(u64, u64)> {
        self.0.ticks(e)
    }
    fn remove_entity(&mut self, e: Entity) -> bool {
        self.0.remove(e).is_some()
    }
    fn add_default(&mut self, e: Entity, tick: u64) -> bool {
        if self.has(e) {
            return false;
        }
        self.0.insert(e, T::default(), tick);
        true
    }
    fn default_value(&self, field: usize) -> Option<Value> {
        T::default().get(field)
    }
    fn get_value(&self, e: Entity, field: usize) -> Option<Value> {
        let i = self.0.index_of(e)?;
        self.0.rows[i].get(field)
    }
    fn set_value(&mut self, e: Entity, field: usize, value: &Value, tick: u64) -> Result<(), EcsError> {
        let i = self.0.index_of(e).ok_or(EcsError::Missing)?;
        if !self.0.rows[i].set(field, value) {
            return Err(EcsError::WrongKind);
        }
        self.0.changed[i] = tick;
        Ok(())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// One row of a runtime component: its bytes and its text fields in order.
pub(crate) struct BlobRow {
    pub(crate) bytes: Box<[u8]>,
    pub(crate) texts: Vec<String>,
}

/// Rows of a component registered at run time.
pub(crate) struct BlobColumn {
    pub(crate) store: Storage<BlobRow>,
    kinds: Vec<FieldKind>,
    offsets: Vec<Option<usize>>,
    /// For each field, its index among the text fields.
    text_slots: Vec<Option<usize>>,
    size: usize,
}

impl BlobColumn {
    pub(crate) fn new(kinds: Vec<FieldKind>, offsets: Vec<Option<usize>>, size: usize) -> BlobColumn {
        let mut n = 0;
        let text_slots = kinds
            .iter()
            .map(|k| {
                (*k == FieldKind::Text).then(|| {
                    n += 1;
                    n - 1
                })
            })
            .collect();
        BlobColumn { store: Storage::default(), kinds, offsets, text_slots, size }
    }

    fn default_row(&self) -> BlobRow {
        let mut bytes = vec![0u8; self.size].into_boxed_slice();
        for (k, o) in self.kinds.iter().zip(&self.offsets) {
            if let Some(o) = *o {
                encode(k, &k.default_value(), &mut bytes[o..]);
            }
        }
        let texts = vec![String::new(); self.text_slots.iter().flatten().count()];
        BlobRow { bytes, texts }
    }

    pub(crate) fn bytes(&self, e: Entity) -> Option<&[u8]> {
        let i = self.store.index_of(e)?;
        Some(&self.store.rows[i].bytes)
    }

    /// Check every field of `bytes` and store them, with padding zeroed.
    pub(crate) fn set_bytes(&mut self, e: Entity, bytes: &[u8], tick: u64) -> Result<(), EcsError> {
        let i = self.store.index_of(e).ok_or(EcsError::Missing)?;
        if bytes.len() != self.size {
            return Err(EcsError::BadBytes);
        }
        let mut clean = vec![0u8; self.size].into_boxed_slice();
        for (k, o) in self.kinds.iter().zip(&self.offsets) {
            if let Some(o) = *o {
                let v = decode(k, &bytes[o..]).ok_or(EcsError::BadBytes)?;
                encode(k, &v, &mut clean[o..]);
            }
        }
        self.store.rows[i].bytes = clean;
        self.store.changed[i] = tick;
        Ok(())
    }
}

impl Column for BlobColumn {
    fn dense(&self) -> &[Entity] {
        &self.store.dense
    }
    fn has(&self, e: Entity) -> bool {
        self.store.index_of(e).is_some()
    }
    fn ticks(&self, e: Entity) -> Option<(u64, u64)> {
        self.store.ticks(e)
    }
    fn remove_entity(&mut self, e: Entity) -> bool {
        self.store.remove(e).is_some()
    }
    fn add_default(&mut self, e: Entity, tick: u64) -> bool {
        if self.has(e) {
            return false;
        }
        let row = self.default_row();
        self.store.insert(e, row, tick);
        true
    }
    fn default_value(&self, field: usize) -> Option<Value> {
        self.kinds.get(field).map(|k| k.default_value())
    }
    fn get_value(&self, e: Entity, field: usize) -> Option<Value> {
        let row = &self.store.rows[self.store.index_of(e)?];
        if let Some(t) = *self.text_slots.get(field)? {
            return Some(Value::Text(row.texts[t].clone()));
        }
        decode(&self.kinds[field], &row.bytes[self.offsets[field]?..])
    }
    fn set_value(&mut self, e: Entity, field: usize, value: &Value, tick: u64) -> Result<(), EcsError> {
        let i = self.store.index_of(e).ok_or(EcsError::Missing)?;
        let row = &mut self.store.rows[i];
        match (self.text_slots[field], value) {
            (Some(t), Value::Text(s)) => row.texts[t].clone_from(s),
            (None, _) => match self.offsets[field] {
                Some(o) => encode(&self.kinds[field], value, &mut row.bytes[o..]),
                None => return Err(EcsError::WrongKind),
            },
            _ => return Err(EcsError::WrongKind),
        }
        self.store.changed[i] = tick;
        Ok(())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

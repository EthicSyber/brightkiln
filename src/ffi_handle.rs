//! Checked C handles for the game layer's objects (0.36 1c1): surfaces, fonts, timers, animations, GPU contexts,
//! canvases and images, windows and byte buffers. A handle is a number from [`crate::next_handle`] looked up in a
//! table, never reused, so a freed or made-up handle is `BK_ERR_HANDLE` instead of undefined behaviour, as the
//! other areas' handles have been.
//!
//! Two kinds of entry: [`Entry::Own`], an object the handle owns, locked for each call (any thread); and
//! [`Entry::Raw`], an object owned elsewhere that the handle names while its owner lives: a window (owned by the
//! C caller through its handle, used on the main thread, and re-entered from its own run loop's callbacks, so it
//! is never locked), a window's surface or canvas. Raw entries are removed when their owner goes.
//!
//! The fast path: each table keeps, per thread, the last handle it found, valid while the table's generation (bumped
//! by every removal) is unchanged; a hit costs an atomic load and the object's lock. A removal racing with a call
//! on another thread is safe: the call holds its own `Arc`, so the object lives until the call ends.

use crate::{set_last_error, BK_ERR_HANDLE, BK_ERR_INVALID, BK_ERR_NULL, BK_ERR_PANIC};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::thread::LocalKey;

/// Handles are unique numbers, so a multiply is hash enough.
#[derive(Default)]
pub(crate) struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 << 8 | b as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }
    fn write_usize(&mut self, n: usize) {
        self.0 = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

type Map<T> = HashMap<usize, Entry<T>, BuildHasherDefault<IdHasher>>;

/// What a handle names.
pub(crate) enum Entry<T> {
    /// An object the handle owns.
    Own(Arc<Mutex<T>>),
    /// An object owned elsewhere (see the module notes).
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Raw(RawPtr<T>),
}

impl<T> Clone for Entry<T> {
    fn clone(&self) -> Self {
        match self {
            Entry::Own(a) => Entry::Own(a.clone()),
            Entry::Raw(p) => Entry::Raw(*p),
        }
    }
}

/// A pointer to an object owned elsewhere, valid while its entry is in the table.
pub(crate) struct RawPtr<T>(pub(crate) *mut T);

impl<T> Clone for RawPtr<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for RawPtr<T> {}
// SAFETY: raw entries name objects the C API already shared across calls as raw pointers (windows, used on the
// main thread); the table only stores the pointer.
unsafe impl<T> Send for RawPtr<T> {}
unsafe impl<T> Sync for RawPtr<T> {}

/// The per-thread cache of a table: the last two handles found (most recent first), each with the generation it was
/// found in and its entry. Two, so a blit's source and target both hit.
pub(crate) type Cache<T> = RefCell<[Option<(usize, u64, Entry<T>)>; 2]>;

/// One kind of handle.
pub(crate) struct Table<T: 'static> {
    map: RwLock<Option<Map<T>>>,
    generation: AtomicU64,
    cache: &'static LocalKey<Cache<T>>,
    /// What the handles name, for messages ("surface").
    pub(crate) what: &'static str,
}

/// Declares a table and its per-thread cache: `table!(pub(crate) SURFACES: Surface, "surface");`.
macro_rules! handle_table {
    ($vis:vis $name:ident : $t:ty, $what:expr) => {
        $vis static $name: $crate::ffi_handle::Table<$t> = {
            ::std::thread_local! {
                static CACHE: $crate::ffi_handle::Cache<$t> = const { ::std::cell::RefCell::new([None, None]) };
            }
            $crate::ffi_handle::Table::new(&CACHE, $what)
        };
    };
}
pub(crate) use handle_table;

fn poisoned<G>(r: Result<G, std::sync::PoisonError<G>>) -> G {
    r.unwrap_or_else(|e| e.into_inner())
}

/// Lock an object, recovering from a panic in an earlier call (the C API catches panics; the object is left as
/// that call left it).
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    poisoned(m.lock())
}

impl<T: 'static> Table<T> {
    pub(crate) const fn new(cache: &'static LocalKey<Cache<T>>, what: &'static str) -> Self {
        Table { map: RwLock::new(None), generation: AtomicU64::new(0), cache, what }
    }

    /// Adds an object the handle owns; returns its handle.
    pub(crate) fn insert(&self, v: T) -> usize {
        self.insert_entry(Entry::Own(Arc::new(Mutex::new(v))))
    }

    /// Adds an object owned elsewhere (see [`Entry::Raw`]).
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub(crate) fn insert_raw(&self, p: *mut T) -> usize {
        self.insert_entry(Entry::Raw(RawPtr(p)))
    }

    fn insert_entry(&self, e: Entry<T>) -> usize {
        let h = crate::next_handle();
        poisoned(self.map.write()).get_or_insert_with(Map::default).insert(h, e);
        h
    }

    /// Removes a handle; `None` if it was not live. Every thread's cached lookups are dropped.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub(crate) fn remove(&self, h: usize) -> Option<Entry<T>> {
        let e = poisoned(self.map.write()).as_mut().and_then(|m| m.remove(&h));
        if e.is_some() {
            self.generation.fetch_add(1, Ordering::Release);
            self.forget_cached();
        }
        e
    }

    /// How many handles are live.
    pub(crate) fn live(&self) -> usize {
        poisoned(self.map.read()).as_ref().map_or(0, |m| m.len())
    }

    /// The entry behind `h`: `BK_ERR_NULL` for 0, `BK_ERR_HANDLE` (with a message) for a handle not live.
    pub(crate) fn entry(&self, h: usize) -> Result<Entry<T>, i32> {
        if h == 0 {
            set_last_error(format!("the {} is null", self.what));
            return Err(BK_ERR_NULL);
        }
        let found = poisoned(self.map.read()).as_ref().and_then(|m| m.get(&h).cloned());
        match found {
            Some(e) => Ok(e),
            None => {
                set_last_error(format!("not a live {} handle", self.what));
                Err(BK_ERR_HANDLE)
            }
        }
    }

    /// Remembers an entry found the slow way, if this thread's cache is not in use further up the stack.
    fn remember(&self, h: usize, gen: u64, e: &Entry<T>) {
        let _ = self.cache.try_with(|c| {
            if let Ok(mut c) = c.try_borrow_mut() {
                c[1] = c[0].take();
                c[0] = Some((h, gen, e.clone()));
            }
        });
    }

    /// Runs `f` with the object behind `h` (locked if owned). A hit in this thread's cache runs under a shared
    /// borrow of it (no reference counts change); calls re-entering this table from `f` (a window's callbacks) can
    /// still hit it, and only skip remembering what they miss.
    pub(crate) fn with<R>(&self, h: usize, f: impl FnOnce(&mut T) -> R) -> Result<R, i32> {
        let gen = self.generation.load(Ordering::Acquire);
        let mut f = Some(f);
        let hit = self.cache.with(|c| {
            let c = c.try_borrow().ok()?;
            let (_, _, e) = c.iter().flatten().find(|(ch, cg, _)| *ch == h && *cg == gen && h != 0)?;
            let f = f.take()?;
            Some(match e {
                Entry::Own(a) => f(&mut lock(a)),
                // SAFETY: a raw entry is in the table only while its object lives (see the module notes).
                Entry::Raw(p) => f(unsafe { &mut *p.0 }),
            })
        });
        if let Some(r) = hit {
            return Ok(r);
        }
        let e = self.entry(h)?;
        self.remember(h, gen, &e);
        let f = f.take().expect("not run yet");
        Ok(match &e {
            Entry::Own(a) => f(&mut lock(a)),
            // SAFETY: as above.
            Entry::Raw(p) => f(unsafe { &mut *p.0 }),
        })
    }

    /// Drops this thread's cached entries (a free on this thread lets the object go at once).
    fn forget_cached(&self) {
        let _ = self.cache.try_with(|c| {
            if let Ok(mut c) = c.try_borrow_mut() {
                *c = [None, None];
            }
        });
    }

    /// Runs `f` with two different objects of this table (`a`'s first), locked in handle order (so two threads
    /// drawing a and b onto each other cannot deadlock). The same handle twice is `BK_ERR_INVALID` with `same` as the
    /// message.
    pub(crate) fn with2<R>(
        &self,
        a: usize,
        b: usize,
        same: &str,
        f: impl FnOnce(&mut T, &mut T) -> R,
    ) -> Result<R, i32> {
        if a == b && a != 0 {
            self.entry(a)?;
            set_last_error(same);
            return Err(BK_ERR_INVALID);
        }
        let gen = self.generation.load(Ordering::Acquire);
        let mut f = Some(f);
        let hit = self.cache.with(|c| {
            let c = c.try_borrow().ok()?;
            let find = |h: usize| c.iter().flatten().find(|(ch, cg, _)| *ch == h && *cg == gen && h != 0);
            let (ea, eb) = (&find(a)?.2, &find(b)?.2);
            Some(both(a, ea, b, eb, f.take()?))
        });
        if let Some(r) = hit {
            return Ok(r);
        }
        let (ea, eb) = (self.entry(a)?, self.entry(b)?);
        self.remember(b, gen, &eb);
        self.remember(a, gen, &ea);
        Ok(both(a, &ea, b, &eb, f.take().expect("not run yet")))
    }

    /// Locks several objects at once, in ascending handle order (a handle given twice is locked once), for calls
    /// that take a list of them. [`Locked::get`] gives each object's pointer while the locks are held.
    pub(crate) fn lock_many(&self, hs: &[usize]) -> Result<Locked<'_, T>, i32> {
        let mut sorted: Vec<usize> = hs.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut entries = Vec::with_capacity(sorted.len());
        for &h in &sorted {
            entries.push((h, self.entry(h)?));
        }
        Ok(Locked { entries, guards: Vec::new(), _t: std::marker::PhantomData }.locked())
    }

    /// Frees an owned handle for a C `_free`: null is fine, a handle not live is `BK_ERR_HANDLE`, a raw entry (a
    /// window's surface or canvas) is `BK_ERR_INVALID` and stays.
    pub(crate) fn free(&self, h: usize) -> i32 {
        if h == 0 {
            return crate::BK_OK;
        }
        let mut m = poisoned(self.map.write());
        match m.as_mut().and_then(|m| m.get(&h)) {
            None => {
                set_last_error(format!("not a live {} handle", self.what));
                BK_ERR_HANDLE
            }
            Some(Entry::Raw(_)) => {
                set_last_error(format!("this {} belongs to its window, which frees it", self.what));
                BK_ERR_INVALID
            }
            Some(Entry::Own(_)) => {
                let e = m.as_mut().and_then(|m| m.remove(&h));
                drop(m);
                self.generation.fetch_add(1, Ordering::Release);
                self.forget_cached();
                // The object drops here (or when the last call using it ends), outside the table's lock.
                drop(e);
                crate::BK_OK
            }
        }
    }
}

/// Runs a C call's body, catching panics: `Ok(code)` or `Err(code)` both give the code.
pub(crate) fn run(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(c)) | Ok(Err(c)) => c,
        Err(_) => {
            set_last_error("brightkiln panicked (a bug; please report it)");
            BK_ERR_PANIC
        }
    }
}

/// Writes a handle to an `out_*` pointer: `BK_ERR_NULL` for a null pointer (nothing made then).
pub(crate) fn out_ptr<T>(out: *mut *mut T, what: &str) -> Result<&'static mut *mut T, i32> {
    // SAFETY: the caller passes a pointer to writable storage, or null.
    match unsafe { out.as_mut() } {
        Some(o) => Ok(o),
        None => {
            set_last_error(format!("{what} is null"));
            Err(BK_ERR_NULL)
        }
    }
}

/// A handle number as the C type's pointer.
pub(crate) fn as_ptr<T>(h: usize) -> *mut T {
    h as *mut T
}

/// Byte buffers handed out to C (address to length), so `bk_buffer_free` can check what it is given.
static BUFFERS: Mutex<Option<HashMap<usize, usize, BuildHasherDefault<IdHasher>>>> = Mutex::new(None);

/// Hands `b` out to C as `*data` / `*len`, to be freed with `bk_buffer_free`. An empty buffer is a dangling non-null
/// pointer with length 0, as a `Box<[u8]>` gives (not in the table; `bk_buffer_free` takes it).
pub(crate) fn give_bytes(b: Vec<u8>, data: &mut *mut u8, len: &mut usize) {
    let b = b.into_boxed_slice();
    *len = b.len();
    if b.is_empty() {
        *data = std::ptr::NonNull::<u8>::dangling().as_ptr();
        return;
    }
    let p = Box::into_raw(b) as *mut u8;
    lock(&BUFFERS).get_or_insert_with(HashMap::default).insert(p as usize, *len);
    *data = p;
}

/// [`give_bytes`] for C out-pointers: `BK_ERR_NULL` if either is null (nothing handed out then).
pub(crate) fn bytes_out(b: Vec<u8>, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    // SAFETY: the caller passes pointers to writable storage, or null.
    let (Some(d), Some(l)) = (unsafe { data.as_mut() }, unsafe { len.as_mut() }) else {
        set_last_error("an output pointer is null");
        return Err(BK_ERR_NULL);
    };
    give_bytes(b, d, l);
    Ok(crate::BK_OK)
}

/// `bk_buffer_free`'s body.
pub(crate) fn buffer_free(p: *mut u8, len: usize) -> i32 {
    if p.is_null() || (len == 0 && p == std::ptr::NonNull::<u8>::dangling().as_ptr()) {
        return crate::BK_OK;
    }
    let mut m = lock(&BUFFERS);
    match m.as_mut().and_then(|m| m.get(&(p as usize)).copied()) {
        None => {
            set_last_error("not a buffer the library handed out (or freed already)");
            BK_ERR_HANDLE
        }
        Some(n) if n != len => {
            set_last_error(format!("this buffer is {n} bytes long, not {len}"));
            BK_ERR_INVALID
        }
        Some(_) => {
            m.as_mut().map(|m| m.remove(&(p as usize)));
            drop(m);
            // SAFETY: `p` and `len` are a boxed slice `give_bytes` leaked, removed from the table just now.
            drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len)) });
            crate::BK_OK
        }
    }
}

/// How many buffers are handed out.
pub(crate) fn buffers_live() -> usize {
    lock(&BUFFERS).as_ref().map_or(0, |m| m.len())
}

#[cfg(feature = "window")]
type RawMap<T> = HashMap<usize, RawPtr<T>, BuildHasherDefault<IdHasher>>;

/// Handles for objects owned elsewhere and used on one thread, which need not be `Send`: windows (see the module
/// notes). Looked up and checked like a [`Table`]'s, never locked.
#[cfg(feature = "window")]
pub(crate) struct RawTable<T: 'static> {
    map: Mutex<Option<RawMap<T>>>,
    /// What the handles name, for messages ("window").
    pub(crate) what: &'static str,
}

#[cfg(feature = "window")]
impl<T: 'static> RawTable<T> {
    pub(crate) const fn new(what: &'static str) -> Self {
        RawTable { map: Mutex::new(None), what }
    }

    /// Adds an object; returns its handle.
    pub(crate) fn insert(&self, p: *mut T) -> usize {
        let h = crate::next_handle();
        lock(&self.map).get_or_insert_with(HashMap::default).insert(h, RawPtr(p));
        h
    }

    /// Removes a handle; whether it was live.
    pub(crate) fn remove(&self, h: usize) -> bool {
        lock(&self.map).as_mut().and_then(|m| m.remove(&h)).is_some()
    }

    /// How many handles are live.
    pub(crate) fn live(&self) -> usize {
        lock(&self.map).as_ref().map_or(0, |m| m.len())
    }

    /// The handle of the object at `p`, if it has one.
    pub(crate) fn handle_of(&self, p: *const T) -> Option<usize> {
        lock(&self.map).as_ref()?.iter().find_map(|(&h, r)| std::ptr::eq(r.0, p).then_some(h))
    }

    /// The object behind `h`: `BK_ERR_NULL` for 0, `BK_ERR_HANDLE` (with a message) for a handle not live.
    pub(crate) fn get(&self, h: usize) -> Result<*mut T, i32> {
        if h == 0 {
            set_last_error(format!("the {} is null", self.what));
            return Err(BK_ERR_NULL);
        }
        match lock(&self.map).as_ref().and_then(|m| m.get(&h).copied()) {
            Some(p) => Ok(p.0),
            None => {
                set_last_error(format!("not a live {} handle", self.what));
                Err(BK_ERR_HANDLE)
            }
        }
    }
}

/// An out-pointer for a value: `BK_ERR_NULL` if null.
pub(crate) fn out_ref<'a, T>(p: *mut T) -> Result<&'a mut T, i32> {
    // SAFETY: the caller passes a pointer to writable storage, or null.
    match unsafe { p.as_mut() } {
        Some(o) => Ok(o),
        None => {
            set_last_error("an output pointer is null");
            Err(BK_ERR_NULL)
        }
    }
}

/// Objects locked by [`Table::lock_many`].
pub(crate) struct Locked<'t, T: 'static> {
    entries: Vec<(usize, Entry<T>)>,
    guards: Vec<(usize, *mut T, Option<MutexGuard<'static, T>>)>,
    _t: std::marker::PhantomData<&'t T>,
}

impl<T: 'static> Locked<'_, T> {
    fn locked(mut self) -> Self {
        for (h, e) in &self.entries {
            let (p, g) = match e {
                Entry::Own(m) => {
                    // SAFETY: the guard borrows the mutex inside an `Arc` held in `self.entries`, which outlives it:
                    // `guards` is dropped first (field order of `Drop`) and the `Arc`s are never moved out.
                    let m: &'static Mutex<T> = unsafe { &*(&**m as *const Mutex<T>) };
                    let mut g = lock(m);
                    (&mut *g as *mut T, Some(g))
                }
                Entry::Raw(r) => (r.0, None),
            };
            self.guards.push((*h, p, g));
        }
        self
    }

    /// The object behind `h` (one of the handles given): valid while `self` lives; each handle names one object.
    pub(crate) fn get(&self, h: usize) -> *mut T {
        self.guards.iter().find(|g| g.0 == h).map_or(std::ptr::null_mut(), |g| g.1)
    }
}

impl<T: 'static> Drop for Locked<'_, T> {
    fn drop(&mut self) {
        // Unlock before the entries (and their `Arc`s) go.
        self.guards.clear();
    }
}

/// Locks two different objects' entries in handle order and runs `f` on them (`a`'s first in `f`'s arguments).
fn both<T, R>(a: usize, ea: &Entry<T>, b: usize, eb: &Entry<T>, f: impl FnOnce(&mut T, &mut T) -> R) -> R {
    enum G<'a, T> {
        L(MutexGuard<'a, T>),
        R(*mut T),
    }
    fn get<T>(e: &Entry<T>) -> G<'_, T> {
        match e {
            Entry::Own(m) => G::L(lock(m)),
            Entry::Raw(p) => G::R(p.0),
        }
    }
    fn mut_of<'x, T>(g: &'x mut G<'_, T>) -> &'x mut T {
        match g {
            G::L(l) => l,
            // SAFETY: a raw entry is in the table only while its object lives; two different handles name two
            // different objects (each object is entered once).
            G::R(p) => unsafe { &mut **p },
        }
    }
    let (mut ga, mut gb) = if a < b {
        let ga = get(ea);
        (ga, get(eb))
    } else {
        let gb = get(eb);
        (get(ea), gb)
    };
    f(mut_of(&mut ga), mut_of(&mut gb))
}

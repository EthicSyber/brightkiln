//! Dragging files out on Windows: OLE's `DoDragDrop`, with a data object holding the paths as `CF_HDROP` (what
//! Explorer gives) and a drop source, both brightkiln's own COM objects.

use super::*;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};

type Hresult = i32;
type Ptr = *mut c_void;

const S_OK: Hresult = 0;
const S_FALSE: Hresult = 1;
const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
const E_POINTER: Hresult = 0x8000_4003_u32 as i32;
const E_NOTIMPL: Hresult = 0x8000_4001_u32 as i32;
const E_OUTOFMEMORY: Hresult = 0x8007_000E_u32 as i32;
const DV_E_FORMATETC: Hresult = 0x8004_0064_u32 as i32;
const OLE_E_ADVISENOTSUPPORTED: Hresult = 0x8004_0003_u32 as i32;
const DRAGDROP_S_DROP: Hresult = 0x0004_0100;
const DRAGDROP_S_CANCEL: Hresult = 0x0004_0101;
const DRAGDROP_S_USEDEFAULTCURSORS: Hresult = 0x0004_0102;
const DROPEFFECT_COPY: u32 = 1;
const MK_LBUTTON: u32 = 1;
const CF_HDROP: u16 = 15;
const TYMED_HGLOBAL: u32 = 1;
const DVASPECT_CONTENT: u32 = 1;
const DATADIR_GET: u32 = 1;
const GMEM_MOVEABLE: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid(u32, u16, u16, [u8; 8]);

/// The three interfaces' ids differ in their first field alone.
const fn ole(n: u32) -> Guid {
    Guid(n, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46])
}
const IID_IUNKNOWN: Guid = ole(0);
const IID_IENUMFORMATETC: Guid = ole(0x103);
const IID_IDATAOBJECT: Guid = ole(0x10e);
const IID_IDROPSOURCE: Guid = ole(0x121);

#[repr(C)]
#[derive(Clone, Copy)]
struct FormatEtc {
    format: u16,
    device: Ptr,
    aspect: u32,
    index: i32,
    tymed: u32,
}

#[repr(C)]
struct StgMedium {
    tymed: u32,
    handle: Ptr,
    release: Ptr,
}

#[repr(C)]
struct DropFiles {
    files: u32,
    x: i32,
    y: i32,
    non_client: i32,
    wide: i32,
}

#[link(name = "ole32")]
extern "system" {
    fn OleInitialize(reserved: Ptr) -> Hresult;
    fn OleUninitialize();
    fn DoDragDrop(data: Ptr, source: Ptr, effects: u32, effect: *mut u32) -> Hresult;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> Ptr;
    fn GlobalLock(memory: Ptr) -> Ptr;
    fn GlobalUnlock(memory: Ptr) -> i32;
}

/// `IUnknown`'s part of a table.
#[repr(C)]
struct Unknown<T> {
    query_interface: unsafe extern "system" fn(*mut T, *const Guid, *mut Ptr) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
}

/// Objects made here: a table, a count, and which interface they are.
trait Object: Sized {
    const IID: Guid;
    fn count(&self) -> &AtomicU32;
}

unsafe extern "system" fn query_interface<T: Object>(this: *mut T, iid: *const Guid, out: *mut Ptr) -> Hresult {
    // SAFETY: COM's rules: `this` is a live object, `iid` and `out` are valid or null.
    unsafe {
        if iid.is_null() || out.is_null() {
            return E_POINTER;
        }
        if *iid == IID_IUNKNOWN || *iid == T::IID {
            (*this).count().fetch_add(1, Ordering::Relaxed);
            *out = this as Ptr;
            return S_OK;
        }
        *out = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref<T: Object>(this: *mut T) -> u32 {
    // SAFETY: a live object.
    unsafe { (*this).count().fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release<T: Object>(this: *mut T) -> u32 {
    // SAFETY: a live object, made by `Box::into_raw`, freed with its last reference.
    unsafe {
        let left = (*this).count().fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this));
        }
        left
    }
}

const fn unknown<T: Object>() -> Unknown<T> {
    Unknown { query_interface: query_interface::<T>, add_ref: add_ref::<T>, release: release::<T> }
}

// ---- the data object

#[repr(C)]
struct DataVtbl {
    unknown: Unknown<Data>,
    get_data: unsafe extern "system" fn(*mut Data, *const FormatEtc, *mut StgMedium) -> Hresult,
    get_data_here: unsafe extern "system" fn(*mut Data, *const FormatEtc, *mut StgMedium) -> Hresult,
    query_get_data: unsafe extern "system" fn(*mut Data, *const FormatEtc) -> Hresult,
    get_canonical_format_etc: unsafe extern "system" fn(*mut Data, *const FormatEtc, *mut FormatEtc) -> Hresult,
    set_data: unsafe extern "system" fn(*mut Data, *const FormatEtc, *mut StgMedium, i32) -> Hresult,
    enum_format_etc: unsafe extern "system" fn(*mut Data, u32, *mut Ptr) -> Hresult,
    d_advise: unsafe extern "system" fn(*mut Data, *const FormatEtc, u32, Ptr, *mut u32) -> Hresult,
    d_unadvise: unsafe extern "system" fn(*mut Data, u32) -> Hresult,
    enum_d_advise: unsafe extern "system" fn(*mut Data, *mut Ptr) -> Hresult,
}

#[repr(C)]
struct Data {
    vtbl: &'static DataVtbl,
    count: AtomicU32,
    /// The paths, each ending in a NUL, and one more.
    paths: Vec<u16>,
}

impl Object for Data {
    const IID: Guid = IID_IDATAOBJECT;
    fn count(&self) -> &AtomicU32 {
        &self.count
    }
}

const HDROP: FormatEtc =
    FormatEtc { format: CF_HDROP, device: null_mut(), aspect: DVASPECT_CONTENT, index: -1, tymed: TYMED_HGLOBAL };

unsafe extern "system" fn query_get_data(_: *mut Data, f: *const FormatEtc) -> Hresult {
    // SAFETY: valid or null, by COM's rules.
    match unsafe { f.as_ref() } {
        None => E_POINTER,
        Some(f) if f.format == CF_HDROP && f.tymed & TYMED_HGLOBAL != 0 && f.aspect == DVASPECT_CONTENT => S_OK,
        Some(_) => DV_E_FORMATETC,
    }
}

unsafe extern "system" fn get_data(this: *mut Data, f: *const FormatEtc, out: *mut StgMedium) -> Hresult {
    // SAFETY: a live object and valid pointers; the memory is allocated to hold the header and the paths, and is the
    // caller's from then on.
    unsafe {
        if out.is_null() {
            return E_POINTER;
        }
        let r = query_get_data(this, f);
        if r != S_OK {
            return r;
        }
        let (paths, head) = (&(*this).paths, std::mem::size_of::<DropFiles>());
        let h = GlobalAlloc(GMEM_MOVEABLE, head + 2 * paths.len());
        let p = if h.is_null() { h } else { GlobalLock(h) };
        if p.is_null() {
            return E_OUTOFMEMORY;
        }
        (p as *mut DropFiles).write_unaligned(DropFiles { files: head as u32, x: 0, y: 0, non_client: 0, wide: 1 });
        std::ptr::copy_nonoverlapping(paths.as_ptr() as *const u8, (p as *mut u8).add(head), 2 * paths.len());
        GlobalUnlock(h);
        out.write(StgMedium { tymed: TYMED_HGLOBAL, handle: h, release: null_mut() });
        S_OK
    }
}

unsafe extern "system" fn get_data_here(_: *mut Data, _: *const FormatEtc, _: *mut StgMedium) -> Hresult {
    E_NOTIMPL
}

unsafe extern "system" fn canonical(_: *mut Data, _: *const FormatEtc, out: *mut FormatEtc) -> Hresult {
    // SAFETY: valid or null.
    if let Some(o) = unsafe { out.as_mut() } {
        o.device = null_mut();
    }
    E_NOTIMPL
}

unsafe extern "system" fn set_data(_: *mut Data, _: *const FormatEtc, _: *mut StgMedium, _: i32) -> Hresult {
    E_NOTIMPL
}

unsafe extern "system" fn enum_format_etc(_: *mut Data, direction: u32, out: *mut Ptr) -> Hresult {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a valid pointer; the caller releases what it is given.
    unsafe {
        *out = null_mut();
        if direction != DATADIR_GET {
            return E_NOTIMPL;
        }
        *out =
            Box::into_raw(Box::new(Formats { vtbl: &FORMATS, count: AtomicU32::new(1), at: AtomicU32::new(0) })) as Ptr;
    }
    S_OK
}

unsafe extern "system" fn d_advise(_: *mut Data, _: *const FormatEtc, _: u32, _: Ptr, _: *mut u32) -> Hresult {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn d_unadvise(_: *mut Data, _: u32) -> Hresult {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn enum_d_advise(_: *mut Data, _: *mut Ptr) -> Hresult {
    OLE_E_ADVISENOTSUPPORTED
}

static DATA: DataVtbl = DataVtbl {
    unknown: unknown(),
    get_data,
    get_data_here,
    query_get_data,
    get_canonical_format_etc: canonical,
    set_data,
    enum_format_etc,
    d_advise,
    d_unadvise,
    enum_d_advise,
};

// ---- the list of its one format

#[repr(C)]
struct FormatsVtbl {
    unknown: Unknown<Formats>,
    next: unsafe extern "system" fn(*mut Formats, u32, *mut FormatEtc, *mut u32) -> Hresult,
    skip: unsafe extern "system" fn(*mut Formats, u32) -> Hresult,
    reset: unsafe extern "system" fn(*mut Formats) -> Hresult,
    clone: unsafe extern "system" fn(*mut Formats, *mut Ptr) -> Hresult,
}

#[repr(C)]
struct Formats {
    vtbl: &'static FormatsVtbl,
    count: AtomicU32,
    at: AtomicU32,
}

impl Object for Formats {
    const IID: Guid = IID_IENUMFORMATETC;
    fn count(&self) -> &AtomicU32 {
        &self.count
    }
}

unsafe extern "system" fn next(this: *mut Formats, n: u32, out: *mut FormatEtc, given: *mut u32) -> Hresult {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a live object; room for `n` formats at `out`; `given` valid or null.
    unsafe {
        let give = u32::from(n > 0 && (*this).at.swap(1, Ordering::Relaxed) == 0);
        if give == 1 {
            out.write(HDROP);
        }
        if let Some(g) = given.as_mut() {
            *g = give;
        }
        if give == n {
            S_OK
        } else {
            S_FALSE
        }
    }
}

unsafe extern "system" fn skip(this: *mut Formats, n: u32) -> Hresult {
    // SAFETY: a live object.
    let at = unsafe { &(*this).at };
    if n > 0 && (at.swap(1, Ordering::Relaxed) != 0 || n > 1) {
        return S_FALSE;
    }
    S_OK
}

unsafe extern "system" fn reset(this: *mut Formats) -> Hresult {
    // SAFETY: a live object.
    unsafe { (*this).at.store(0, Ordering::Relaxed) };
    S_OK
}

unsafe extern "system" fn clone(this: *mut Formats, out: *mut Ptr) -> Hresult {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a live object and a valid pointer.
    unsafe {
        let at = AtomicU32::new((*this).at.load(Ordering::Relaxed));
        *out = Box::into_raw(Box::new(Formats { vtbl: &FORMATS, count: AtomicU32::new(1), at })) as Ptr;
    }
    S_OK
}

static FORMATS: FormatsVtbl = FormatsVtbl { unknown: unknown(), next, skip, reset, clone };

// ---- the drop source

#[repr(C)]
struct SourceVtbl {
    unknown: Unknown<DropSource>,
    query_continue_drag: unsafe extern "system" fn(*mut DropSource, i32, u32) -> Hresult,
    give_feedback: unsafe extern "system" fn(*mut DropSource, u32) -> Hresult,
}

#[repr(C)]
struct DropSource {
    vtbl: &'static SourceVtbl,
    count: AtomicU32,
}

impl Object for DropSource {
    const IID: Guid = IID_IDROPSOURCE;
    fn count(&self) -> &AtomicU32 {
        &self.count
    }
}

unsafe extern "system" fn query_continue_drag(_: *mut DropSource, escape: i32, keys: u32) -> Hresult {
    if escape != 0 {
        DRAGDROP_S_CANCEL
    } else if keys & MK_LBUTTON == 0 {
        DRAGDROP_S_DROP
    } else {
        S_OK
    }
}

unsafe extern "system" fn give_feedback(_: *mut DropSource, _: u32) -> Hresult {
    DRAGDROP_S_USEDEFAULTCURSORS
}

static SOURCE: SourceVtbl = SourceVtbl { unknown: unknown(), query_continue_drag, give_feedback };

fn data(files: &[PathBuf]) -> *mut Data {
    let mut paths: Vec<u16> = Vec::new();
    for f in files {
        paths.extend(f.as_os_str().encode_wide().filter(|&c| c != 0));
        paths.push(0);
    }
    paths.push(0);
    Box::into_raw(Box::new(Data { vtbl: &DATA, count: AtomicU32::new(1), paths }))
}

pub fn start(_: &Window, files: Vec<PathBuf>, slot: Arc<Slot>) -> Result<(), WindowError> {
    // SAFETY: OLE on the window's thread, which the window library has set up already (this counts one more); the two
    // objects live until their last reference goes, ours after the drag.
    let (r, effect) = unsafe {
        let ole = OleInitialize(null_mut());
        if ole < 0 {
            return Err(WindowError::display(format!("OLE cannot be used here (error {ole:#x})")));
        }
        let d = data(&files);
        let s = Box::into_raw(Box::new(DropSource { vtbl: &SOURCE, count: AtomicU32::new(1) }));
        let mut effect = 0;
        let r = DoDragDrop(d as Ptr, s as Ptr, DROPEFFECT_COPY, &mut effect);
        release(s);
        release(d);
        OleUninitialize();
        (r, effect)
    };
    if r < 0 {
        return Err(WindowError::display(format!("the drag did not start (error {r:#x})")));
    }
    slot.end(r == DRAGDROP_S_DROP && effect & DROPEFFECT_COPY != 0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "ole32")]
    extern "system" {
        fn ReleaseStgMedium(medium: *mut StgMedium);
    }
    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(drop: Ptr, file: u32, name: *mut u16, size: u32) -> u32;
    }

    /// The data object as a target uses it: its format found, the paths read back by the shell's own call.
    #[test]
    fn the_shell_reads_the_paths() {
        let files = [PathBuf::from(r"C:\a b\é.png"), PathBuf::from(r"D:\x")];
        let d = data(&files);
        // SAFETY: the object's own calls, on a live object.
        unsafe {
            let mut e: Ptr = null_mut();
            assert_eq!((DATA.enum_format_etc)(d, DATADIR_GET, &mut e), S_OK);
            let e = e as *mut Formats;
            let (mut f, mut n) = (FormatEtc { format: 0, ..HDROP }, 0);
            assert_eq!(((*e).vtbl.next)(e, 1, &mut f, &mut n), S_OK);
            assert_eq!((f.format, n), (CF_HDROP, 1));
            assert_eq!(((*e).vtbl.next)(e, 1, &mut f, &mut n), S_FALSE);
            assert_eq!(((*e).vtbl.reset)(e), S_OK);
            assert_eq!(((*e).vtbl.skip)(e, 1), S_OK);
            assert_eq!(release(e), 0);
            let mut o: Ptr = null_mut();
            assert_eq!(query_interface(d, &IID_IDATAOBJECT, &mut o), S_OK);
            assert_eq!(query_interface(d, &IID_IDROPSOURCE, &mut o), E_NOINTERFACE);
            assert_eq!(release(d), 1);
            let mut m = StgMedium { tymed: 0, handle: null_mut(), release: null_mut() };
            assert_eq!(get_data(d, &FormatEtc { format: 1, ..HDROP }, &mut m), DV_E_FORMATETC);
            assert_eq!(get_data(d, &HDROP, &mut m), S_OK);
            assert_eq!(DragQueryFileW(m.handle, u32::MAX, null_mut(), 0), 2);
            for (i, f) in files.iter().enumerate() {
                let mut b = [0u16; 300];
                let n = DragQueryFileW(m.handle, i as u32, b.as_mut_ptr(), 300);
                assert_eq!(String::from_utf16_lossy(&b[..n as usize]), f.to_str().unwrap());
            }
            ReleaseStgMedium(&mut m);
            assert_eq!(release(d), 0);
        }
    }
}

"""The image browser (0.34): folders listed, sorted and watched (`Folder`), what files are (`file_info`, `Infos` on
worker threads), thumbnails (`thumbnail`, `folder_thumbnail`, `Thumbnailer` on worker threads with caches,
`DiskCache`), the system's places (`places`), dates (`format_time`), and the open and save dialogs (`FileDialog`)
and the browser panel (`Browser`) on a `ui.Ui`.

Paths are given as str or bytes (any path-like) and come back as str (names that are not UTF-8 decoded as
`os.fsdecode` does). Options are keyword arguments named as in the option text (``filter="images"``,
``sort="date"``, ``disk=""``, ...). Answers from worker threads are polled: `poll()` gives one, or None.
"""

import ctypes
import json as _json
import os
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_char_p, c_int32, c_int64, c_size_t, c_uint32, c_uint64, c_void_p

from . import _L
from .platform import UTC_LOCAL
from ._paths import fspath as _fspath, fsstr as _fsstr
from . import ui as _ui
from .imaging import (Cancelled, Format, FormatError, ImagingError, ImagingIOError, InvalidError, LimitError,
                      Raster, _check, _out, _text)
from ._imaging_color import Transform

__all__ = ["Entry", "Changes", "Folder", "FileInfo", "ThumbInfo", "Pruned", "file_info", "Infos", "thumbnail",
           "folder_thumbnail", "Thumbnailer", "DiskCache", "Place", "places", "format_time", "FileDialog",
           "DialogResult", "DialogParts", "BrowserParts", "Browser", "BrowserEvent", "PRIORITIES", "SORT_KEYS"]

_P, _S, _U, _B = c_void_p, c_size_t, c_uint32, c_char_p
_PP, _PS = POINTER(c_void_p), POINTER(c_size_t)

PRIORITIES = ("visible", "soon", "later")
"""How soon a job is wanted, most urgent first."""
SORT_KEYS = ("name", "size", "date", "kind", "dimensions")
"""What a folder is sorted by (``"dimensions"`` from `Folder.set_dims`)."""

_ENTRY_KINDS = ("file", "folder", "other")
_FILE_KINDS = ("bkimage", "openraster", "psd", "image")
_SOURCES = ("memory", "disk", "embedded", "decoded")
_PROFILES = ("converted", "assumed", "unsupported")
_ERRORS = {-11: LimitError, -5: FormatError, -9: ImagingIOError, -4: InvalidError, -12: Cancelled}
_ERROR_KINDS = {LimitError: "limit", FormatError: "format", ImagingIOError: "io", InvalidError: "invalid",
                Cancelled: "cancelled"}


class _CEntry(Structure):
    _fields_ = [("key", c_uint64), ("size", c_uint64), ("modified_sec", c_int64), ("modified_nsec", c_uint32),
                ("has_modified", c_uint32), ("kind", c_uint32), ("link", c_uint32), ("hidden", c_uint32),
                ("error", c_uint32)]


class _CChanges(Structure):
    _fields_ = [("added", c_size_t), ("removed", c_size_t), ("changed", c_size_t)]


class _CInfo(Structure):
    _fields_ = [(n, c_uint32) for n in ("kind", "format", "stored_width", "stored_height", "width", "height",
                                        "orientation", "animated", "frames", "extension_matches")]


class _CThumb(Structure):
    _fields_ = [(n, c_uint32) for n in ("source", "profile", "has_size", "width", "height")]


class _CPruned(Structure):
    _fields_ = [("old", c_size_t), ("gone", c_size_t), ("temporary", c_size_t), ("files", c_size_t),
                ("bytes", c_uint64)]


_BROWSER_PARTS = ("root", "back", "forward", "up", "path_bar", "more", "filler", "path_field", "view_button",
                  "view_menu", "places", "table", "grid", "message", "preview", "details", "entry_menu", "place_menu",
                  "side", "main")


class _CBrowserParts(Structure):
    _fields_ = [(n, c_uint32 * 5 if n == "details" else c_uint32) for n in _BROWSER_PARTS]


_DIALOG_PARTS = ("dialog", "accept", "cancel", "name", "chooser", "chooser_menu", "options", "new_folder")


class _CDialogParts(Structure):
    _fields_ = [(n, c_uint32) for n in _DIALOG_PARTS] + [("browser", _CBrowserParts)]


_PU, _PU64, _PI = POINTER(c_uint32), POINTER(c_uint64), POINTER(c_int32)
_EV = POINTER(_ui._CUiEvent)

for _n, _a in {
    "bk_img_folder_open": [_B, _S, _B, _S, c_uint64, _PP],
    "bk_img_folder_free": [_P],
    "bk_img_folder_count": [_P, _PS],
    "bk_img_folder_entry": [_P, _S, POINTER(_CEntry)],
    "bk_img_folder_index_of": [_P, c_uint64, _PS],
    "bk_img_folder_name": [_P, c_uint64, _P, _S, _PS],
    "bk_img_folder_path_of": [_P, c_uint64, _P, _S, _PS],
    "bk_img_folder_path": [_P, _P, _S, _PS],
    "bk_img_folder_sort": [_P, _U, c_int32, c_int32],
    "bk_img_folder_set_dims": [_P, c_uint64, _U, _U],
    "bk_img_folder_poll": [_P, POINTER(_CChanges)],
    "bk_img_folder_refresh": [_P, POINTER(_CChanges)],
    "bk_img_folder_changed_keys": [_P, _U, _PU64, _S, _PS],
    "bk_img_folder_error": [_P, _P, _S, _PS],
    "bk_img_folder_truncated": [_P],
    "bk_img_file_info": [_B, _S, POINTER(_CInfo)],
    "bk_img_infos_new": [_S, _PP],
    "bk_img_infos_free": [_P],
    "bk_img_infos_request": [_P, c_uint64, _B, _S, _U],
    "bk_img_infos_cancel": [_P, c_uint64, c_int32],
    "bk_img_infos_poll": [_P, _PU64, POINTER(_CInfo), _PI],
    "bk_img_infos_error": [_P, _P, _S, _PS],
    "bk_img_infos_pending": [_P, _PS],
    "bk_img_infos_wait": [_P, c_uint64],
    "bk_img_thumbnail": [_B, _S, _U, _B, _S, _PP, POINTER(_CThumb)],
    "bk_img_folder_thumbnail": [_B, _S, _U, _B, _S, _PP, POINTER(_CThumb)],
    "bk_img_thumbnailer_new": [_B, _S, _PP],
    "bk_img_thumbnailer_free": [_P],
    "bk_img_thumbnailer_request": [_P, c_uint64, _B, _S, _U, _U, c_int32],
    "bk_img_thumbnailer_cancel": [_P, c_uint64, c_int32],
    "bk_img_thumbnailer_poll": [_P, _PU64, _PP, POINTER(_CThumb), _PI],
    "bk_img_thumbnailer_error": [_P, _P, _S, _PS],
    "bk_img_thumbnailer_wait": [_P, c_uint64],
    "bk_img_thumbnailer_usage": [_P, _PS, _PS, _PS],
    "bk_img_thumbnailer_forget": [_P, _B, _S],
    "bk_img_disk_cache_new": [_B, _S, c_uint64, _PP],
    "bk_img_disk_cache_free": [_P],
    "bk_img_disk_cache_default_dir": [_P, _S, _PS],
    "bk_img_disk_cache_file_for": [_P, _B, _S, _U, _P, _S, _PS],
    "bk_img_disk_cache_get": [_P, _B, _S, _U, _PP],
    "bk_img_disk_cache_put": [_P, _B, _S, _U, _P],
    "bk_img_disk_cache_remove": [_P, _B, _S],
    "bk_img_disk_cache_usage": [_P, _PS, _PU64],
    "bk_img_disk_cache_prune": [_P, POINTER(_CPruned)],
    "bk_img_places": [_P, _S, _PS],
    "bk_img_format_time": [c_int64, c_uint32, c_int32, _P, _S, _PS],
    "bk_img_file_dialog_new": [_P, _B, _S, _P, _P, _PP],
    "bk_img_file_dialog_free": [_P],
    "bk_img_file_dialog_open": [_P, _P],
    "bk_img_file_dialog_close": [_P, _P],
    "bk_img_file_dialog_is_open": [_P, _P],
    "bk_img_file_dialog_update": [_P, _P],
    "bk_img_file_dialog_busy": [_P, _P],
    "bk_img_file_dialog_handle": [_P, _P, _EV],
    "bk_img_file_dialog_take_drag": [_P, _P, _PS],
    "bk_img_file_dialog_drag_path": [_P, _S, _P, _S, _PS],
    "bk_img_file_dialog_result": [_P, _PS],
    "bk_img_file_dialog_result_path": [_P, _S, _P, _S, _PS],
    "bk_img_file_dialog_result_format": [_P, _P, _S, _PS],
    "bk_img_file_dialog_parts": [_P, POINTER(_CDialogParts)],
    "bk_img_file_dialog_overlay": [_P, _U, _PU],
    "bk_img_file_dialog_folder": [_P, _P, _S, _PS],
    "bk_img_file_dialog_go": [_P, _P, _B, _S],
    "bk_img_file_dialog_refresh": [_P, _P],
    "bk_img_file_dialog_state": [_P, _P, _P, _S, _PS],
    "bk_img_file_dialog_set_state": [_P, _P, _B, _S],
    "bk_img_file_dialog_user_places": [_P, _P, _S, _PS],
    "bk_img_file_dialog_choice": [_P, _PS],
    "bk_img_file_dialog_set_choice": [_P, _P, _S],
    "bk_img_browser_new": [_P, _U, _B, _S, _P, _P, _PP],
    "bk_img_browser_free": [_P],
    "bk_img_browser_update": [_P, _P],
    "bk_img_browser_busy": [_P, _P],
    "bk_img_browser_handle": [_P, _P, _EV],
    "bk_img_browser_event_path": [_P, _S, _PS, _P, _S, _PS],
    "bk_img_browser_parts": [_P, POINTER(_CBrowserParts)],
    "bk_img_browser_folder": [_P, _P, _S, _PS],
    "bk_img_browser_go": [_P, _P, _B, _S],
    "bk_img_browser_state": [_P, _P, _P, _S, _PS],
    "bk_img_browser_set_state": [_P, _P, _B, _S],
    "bk_img_browser_ask_name": [_P, _P, c_int32],
    "bk_img_browser_user_places": [_P, _P, _S, _PS],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


Entry = _namedtuple("Entry", "key name kind size modified link hidden error")
Entry.__doc__ = """One entry of a `Folder`: its `key` (the same for the same name while the folder lives), `name`,
`kind` (``"file"``, ``"folder"`` or ``"other"``), `size` in bytes (0 for folders), `modified` (seconds from 1970, or
None), and whether it is a `link`, `hidden`, or its details could not be read (`error`)."""

Changes = _namedtuple("Changes", "added removed changed")
Changes.__doc__ = """What a `Folder.poll` took in: the keys `added`, `removed` and `changed` (tuples)."""

FileInfo = _namedtuple("FileInfo", "kind format stored_size size orientation animated frames extension_matches")
FileInfo.__doc__ = """What a file is: `kind` (``"bkimage"``, ``"openraster"``, ``"psd"`` or ``"image"``), `format`
(an `imaging.Format` for images and PSD, else None), `stored_size` and `size` as shown (``(width, height)``, turned
by the EXIF `orientation`, 1 to 8), `animated`, `frames` (None when the file does not say) and whether the name's
extension is one of the format's (`extension_matches`)."""

ThumbInfo = _namedtuple("ThumbInfo", "source profile size")
ThumbInfo.__doc__ = """How a thumbnail was made: `source` (``"memory"``, ``"disk"``, ``"embedded"`` or
``"decoded"``), `profile` (``"converted"``, ``"assumed"`` or ``"unsupported"``) and the picture's `size` as shown
(``(width, height)``, or None)."""

Pruned = _namedtuple("Pruned", "old gone temporary files bytes")
Pruned.__doc__ = """What `DiskCache.prune` did: entries dropped as least recently used (`old`), whose pictures are
gone (`gone`), leftover temporary files (`temporary`), and the entries (`files`) and `bytes` left."""

Place = _namedtuple("Place", "name path kind")
Place.__doc__ = """A place: its `name`, `path` and `kind` (``"home"``, ``"desktop"``, ``"documents"``,
``"downloads"``, ``"pictures"``, ``"volume"``, ``"root"``, ``"bookmark"`` or ``"recent"``)."""

DialogResult = _namedtuple("DialogResult", "kind paths format")
DialogResult.__doc__ = """What the user chose in a `FileDialog`: `kind` (``"opened"``, ``"saved"`` or
``"cancelled"``), the `paths` (a list; one when saved) and, when saved, the `format` with its options (a dict, as
``SaveFormat`` text gives it: ``{"image": {"format": {"png": {}}}}``, ...), else None."""

BrowserEvent = _namedtuple("BrowserEvent", "kind paths")
BrowserEvent.__doc__ = """What happened in a `Browser`: `kind` (``"activated"``: files opened, ``"selected"``: the
selection changed, ``"folder_changed"``, or
files and folders dragged out, ``"drag_out"``: give them to `Window.drag_files` while the button is held) and its `paths` (a list)."""

BrowserParts = _namedtuple("BrowserParts", _BROWSER_PARTS)
BrowserParts.__doc__ = """A browser's widgets (ids); `details` is a tuple of five (name, kind, dimensions, size,
date)."""

DialogParts = _namedtuple("DialogParts", _DIALOG_PARTS + ("browser",))
DialogParts.__doc__ = """A file dialog's widgets (ids; None for those its mode has none of) and its `browser`
(`BrowserParts`)."""


def _path(p, what="path"):
    return _fspath(p, what)


def _str(b):
    return _fsstr(b)


def _opts(options):
    return _text(options) if options else None


def _len(b):
    return len(b) if b is not None else 0


def _prio(p):
    if p not in PRIORITIES:
        raise ValueError(f"priority must be one of {', '.join(PRIORITIES)}, not {p!r}")
    return PRIORITIES.index(p)


def _key(k):
    if isinstance(k, bool) or not isinstance(k, int) or not 0 <= k < 2**64:
        raise TypeError(f"a key is an int in 0..2**64-1, not {k!r}")
    return k


def _info(c):
    kind = _FILE_KINDS[c.kind]
    fmt = Format._all[c.format - 1] if c.format else None
    return FileInfo(kind, fmt, (c.stored_width, c.stored_height), (c.width, c.height), c.orientation,
                    bool(c.animated), c.frames or None, bool(c.extension_matches))


def _thumb(c):
    return ThumbInfo(_SOURCES[c.source], _PROFILES[c.profile], (c.width, c.height) if c.has_size else None)


def _error(code, message):
    cls = _ERRORS.get(code, ImagingError)
    return cls(message, _ERROR_KINDS.get(cls, "invalid"))


def _transform(t):
    if t is not None and not isinstance(t, Transform):
        raise TypeError(f"display must be an imaging.Transform or None, not {type(t).__name__}")
    return t._h if t is not None else None


def _thumbnailer(t):
    if t is not None and not isinstance(t, Thumbnailer):
        raise TypeError(f"thumbnailer must be a browse.Thumbnailer or None, not {type(t).__name__}")
    return t._handle if t is not None else None


def _c_event(e):
    """A `ui.UiEvent` as the C structure the dialogs read."""
    if not isinstance(e, _ui.UiEvent):
        raise TypeError(f"event must be a ui.UiEvent, not {type(e).__name__}")
    c = _ui._CUiEvent()
    c.widget = e.widget
    c.kind = _ui.EVENT_KINDS.index(e.kind) if e.kind in _ui.EVENT_KINDS else 0xFFFF_FFFF
    data = next((v for v in (e.key, e.anim, e.command, e.result, e.column) if v is not None), 0)
    c.data = int(data)
    c.ascending = int(e.index) if e.index is not None else int(bool(e.ascending))
    if e.parent is not None:
        c.parent, c.has_parent = int(e.parent), 1
    return c


class _Handle:
    _free = None

    def close(self):
        """Frees the native object now (also done when the object is collected). Later calls raise."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            type(self)._free(h)

    def __del__(self):
        self.close()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    @property
    def _handle(self):
        if not getattr(self, "_h", None):
            raise ImagingError(f"this {type(self).__name__} was closed", "invalid")
        return self._h


# ------------------------------------------------------------------ folders


class Folder(_Handle):
    """A folder listed, in order, and watched: `Folder(path, watch=0.5, filter="images", sort="date")`. Options
    (keywords): `filter` (``"openable"``, the default; ``"images"``, ``"documents"``, ``"all"``, or extensions as
    ``"png,jpg"``), `hidden`, `max_entries`, `sort` (one of `SORT_KEYS`), `descending`, `folders_first`. `watch` is
    how often, in seconds, the folder is read again on a worker thread (0: only when `refresh` asks); `poll` takes
    in what it found. Fails when the folder cannot be read. Its entries: ``len(f)``, ``f[i]``, ``iter(f)``."""

    _free = staticmethod(lambda h: _L.bk_img_folder_free(h))

    def __init__(self, path, watch=0.0, **options):
        p, o = _path(path, "folder path"), _opts(options)
        if isinstance(watch, bool) or not isinstance(watch, (int, float)) or not 0 <= watch < 1e9:
            raise ValueError(f"watch is seconds, 0 or more, not {watch!r}")
        h = c_void_p()
        _check(_L.bk_img_folder_open(p, len(p), o, _len(o), int(watch * 1000), ctypes.byref(h)))
        self._h = h.value

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_img_folder_count(self._handle, ctypes.byref(n)))
        return n.value

    def __getitem__(self, index):
        n = len(self)
        if isinstance(index, slice):
            return [self[i] for i in range(*index.indices(n))]
        if index < 0:
            index += n
        if not 0 <= index < n:
            raise IndexError("folder index out of range")
        c = _CEntry()
        _check(_L.bk_img_folder_entry(self._handle, index, ctypes.byref(c)))
        name = _str(_out(_L.bk_img_folder_name, self._handle, c.key))
        mod = c.modified_sec + c.modified_nsec / 1e9 if c.has_modified else None
        return Entry(c.key, name, _ENTRY_KINDS[c.kind], c.size, mod, bool(c.link), bool(c.hidden), bool(c.error))

    def __iter__(self):
        return iter(self[:])

    @property
    def path(self):
        """The folder's path."""
        return _str(_out(_L.bk_img_folder_path, self._handle))

    def index_of(self, key):
        """Where the entry with `key` is in the order, or None."""
        i = c_size_t()
        return i.value if _check(_L.bk_img_folder_index_of(self._handle, _key(key), ctypes.byref(i))) else None

    def path_of(self, key):
        """The full path of the entry with `key`."""
        return _str(_out(_L.bk_img_folder_path_of, self._handle, _key(key)))

    def sort(self, key="name", descending=False, folders_first=True):
        """Sorts again by one of `SORT_KEYS`."""
        if key not in SORT_KEYS:
            raise ValueError(f"key must be one of {', '.join(SORT_KEYS)}, not {key!r}")
        _check(_L.bk_img_folder_sort(self._handle, SORT_KEYS.index(key), int(bool(descending)),
                                     int(bool(folders_first))))

    def set_dims(self, key, width, height):
        """Gives an entry's picture size (from `Infos`), for sorting by ``"dimensions"``; sorts again."""
        _check(_L.bk_img_folder_set_dims(self._handle, _key(key), width, height))

    def _changes(self, fn):
        c = _CChanges()
        _check(fn(self._handle, ctypes.byref(c)))
        out = []
        for which, n in enumerate((c.added, c.removed, c.changed)):
            keys = (c_uint64 * max(n, 1))()
            got = c_size_t()
            _check(_L.bk_img_folder_changed_keys(self._handle, which, keys, n, ctypes.byref(got)))
            out.append(tuple(keys[:n]))
        return Changes(*out)

    def poll(self):
        """Takes in what watching found since the last poll, sorted again: the `Changes`."""
        return self._changes(_L.bk_img_folder_poll)

    def refresh(self):
        """Reads the folder now and takes in what changed: the `Changes`."""
        return self._changes(_L.bk_img_folder_refresh)

    @property
    def error(self):
        """Why the folder cannot be read now (watching found it so), or None."""
        n = c_size_t()
        if not _check(_L.bk_img_folder_error(self._handle, None, 0, ctypes.byref(n))):
            return None
        return _out(_L.bk_img_folder_error, self._handle).decode("utf-8", "replace")

    @property
    def truncated(self):
        """Whether the folder holds more entries than `max_entries` lists."""
        return bool(_check(_L.bk_img_folder_truncated(self._handle)))


# ------------------------------------------------------------------ file details


def file_info(path):
    """What a file is (`FileInfo`), from its first bytes."""
    p, c = _path(path), _CInfo()
    _check(_L.bk_img_file_info(p, len(p), ctypes.byref(c)))
    return _info(c)


class Infos(_Handle):
    """File details read on worker threads (`threads` 0: one per core, at most 4): `request` them under keys,
    `poll` the answers."""

    _free = staticmethod(lambda h: _L.bk_img_infos_free(h))

    def __init__(self, threads=0):
        h = c_void_p()
        _check(_L.bk_img_infos_new(threads, ctypes.byref(h)))
        self._h = h.value

    def request(self, key, path, priority="visible"):
        """Asks for a file's details under `key` (`priority` one of `PRIORITIES`)."""
        p = _path(path)
        _check(_L.bk_img_infos_request(self._handle, _key(key), p, len(p), _prio(priority)))

    def cancel(self, key=None):
        """Drops a key's request (None: every request and answer not yet polled)."""
        _check(_L.bk_img_infos_cancel(self._handle, 0 if key is None else _key(key), int(key is None)))

    def poll(self):
        """The next answer: ``(key, FileInfo)``, ``(key, error)`` with an `imaging.ImagingError`, or None."""
        k, c, st = c_uint64(), _CInfo(), c_int32()
        if not _check(_L.bk_img_infos_poll(self._handle, ctypes.byref(k), ctypes.byref(c), ctypes.byref(st))):
            return None
        if st.value < 0:
            return k.value, _error(st.value, _out(_L.bk_img_infos_error, self._handle).decode("utf-8", "replace"))
        return k.value, _info(c)

    @property
    def pending(self):
        """Requests waiting or being read."""
        n = c_size_t()
        _check(_L.bk_img_infos_pending(self._handle, ctypes.byref(n)))
        return n.value

    def wait(self, timeout=1.0):
        """Waits up to `timeout` seconds (at most 60) for an answer: whether one can be polled."""
        return bool(_check(_L.bk_img_infos_wait(self._handle, int(max(0.0, min(timeout, 60.0)) * 1000))))


# ------------------------------------------------------------------ thumbnails


def thumbnail(path, side, **options):
    """A file's thumbnail at `side` physical pixels, made now (no caches): ``(Raster, ThumbInfo)``, the raster 8-bit
    sRGB RGBA. Options as `Thumbnailer`'s (only how thumbnails are made counts)."""
    p, o, h, c = _path(path), _opts(options), c_void_p(), _CThumb()
    _check(_L.bk_img_thumbnail(p, len(p), side, o, _len(o), ctypes.byref(h), ctypes.byref(c)))
    return Raster._adopt(h.value), _thumb(c)


def folder_thumbnail(path, side, **options):
    """A folder's thumbnail (up to four of its pictures in a drawn folder): ``(Raster, ThumbInfo)``."""
    p, o, h, c = _path(path, "folder path"), _opts(options), c_void_p(), _CThumb()
    _check(_L.bk_img_folder_thumbnail(p, len(p), side, o, _len(o), ctypes.byref(h), ctypes.byref(c)))
    return Raster._adopt(h.value), _thumb(c)


class Thumbnailer(_Handle):
    """Thumbnails made on worker threads, with a memory cache and a disk cache. Options (keywords): `threads`,
    `memory_bytes`, `disk` (a folder; ``""`` for none; left out: the system's usual place), `disk_bytes`,
    `disk_min_file`, `embedded` (``"never"``, ``"if_large_enough"``, ``"always"``), `max_file_bytes`,
    `max_pixels`, `flatten_documents`. One can be shared with `FileDialog` and `Browser`: each polls only its
    own."""

    _free = staticmethod(lambda h: _L.bk_img_thumbnailer_free(h))

    def __init__(self, **options):
        o, h = _opts(options), c_void_p()
        _check(_L.bk_img_thumbnailer_new(o, _len(o), ctypes.byref(h)))
        self._h = h.value

    def request(self, key, path, side, priority="visible", folder=False):
        """Asks for a file's thumbnail (`folder`: a folder's) at `side` physical pixels under `key`."""
        p = _path(path)
        _check(_L.bk_img_thumbnailer_request(self._handle, _key(key), p, len(p), side, _prio(priority),
                                             int(bool(folder))))

    def cancel(self, key=None):
        """Drops a key's request (None: every request and answer not yet polled)."""
        _check(_L.bk_img_thumbnailer_cancel(self._handle, 0 if key is None else _key(key), int(key is None)))

    def poll(self):
        """The next answer: ``(key, Raster, ThumbInfo)``, ``(key, error, None)`` with an `imaging.ImagingError`, or
        None."""
        k, h, c, st = c_uint64(), c_void_p(), _CThumb(), c_int32()
        if not _check(_L.bk_img_thumbnailer_poll(self._handle, ctypes.byref(k), ctypes.byref(h), ctypes.byref(c),
                                                 ctypes.byref(st))):
            return None
        if st.value < 0:
            msg = _out(_L.bk_img_thumbnailer_error, self._handle).decode("utf-8", "replace")
            return k.value, _error(st.value, msg), None
        return k.value, Raster._adopt(h.value), _thumb(c)

    def wait(self, timeout=1.0):
        """Waits up to `timeout` seconds (at most 60) for an answer: whether one can perhaps be polled."""
        return bool(_check(_L.bk_img_thumbnailer_wait(self._handle, int(max(0.0, min(timeout, 60.0)) * 1000))))

    @property
    def usage(self):
        """``(pending, thumbnails, bytes)``: requests waiting or being made, and the memory cache's size."""
        p, n, b = c_size_t(), c_size_t(), c_size_t()
        _check(_L.bk_img_thumbnailer_usage(self._handle, ctypes.byref(p), ctypes.byref(n), ctypes.byref(b)))
        return p.value, n.value, b.value

    def forget(self, path):
        """Drops a picture's thumbnails from memory and disk (it changed)."""
        p = _path(path)
        _check(_L.bk_img_thumbnailer_forget(self._handle, p, len(p)))


class DiskCache(_Handle):
    """A thumbnail disk cache in `folder` (made private to its owner on Unix) of at most `max_bytes`. A picture's
    thumbnail is kept in a file named by the MD5 of its path, a 0 byte and the size bucket (`file_for`)."""

    _free = staticmethod(lambda h: _L.bk_img_disk_cache_free(h))

    def __init__(self, folder, max_bytes=256 * 1024 * 1024):
        p, h = _path(folder, "folder"), c_void_p()
        _check(_L.bk_img_disk_cache_new(p, len(p), max_bytes, ctypes.byref(h)))
        self._h = h.value

    @staticmethod
    def default_dir():
        """The system's usual place for thumbnails, or None."""
        n = c_size_t()
        if not _check(_L.bk_img_disk_cache_default_dir(None, 0, ctypes.byref(n))):
            return None
        return _str(_out(_L.bk_img_disk_cache_default_dir))

    def file_for(self, path, bucket):
        """The file a picture's thumbnail at `bucket` is kept in."""
        p = _path(path)
        return _str(_out(_L.bk_img_disk_cache_file_for, self._handle, p, len(p), bucket))

    def get(self, path, bucket):
        """A picture's kept thumbnail at `bucket` (a `Raster`) when it was kept at the file's size and date now,
        else None."""
        p, h = _path(path), c_void_p()
        return Raster._adopt(h.value) if _check(_L.bk_img_disk_cache_get(self._handle, p, len(p), bucket,
                                                                         ctypes.byref(h))) else None

    def put(self, path, bucket, raster):
        """Keeps a picture's thumbnail (an 8-bit RGBA `Raster`) at `bucket`, stamped with the file's size and
        date."""
        if not isinstance(raster, Raster):
            raise TypeError(f"raster must be an imaging.Raster, not {type(raster).__name__}")
        p = _path(path)
        _check(_L.bk_img_disk_cache_put(self._handle, p, len(p), bucket, raster._handle))

    def remove(self, path=None):
        """Drops a picture's kept thumbnails (None: all of them)."""
        p = None if path is None else _path(path)
        _check(_L.bk_img_disk_cache_remove(self._handle, p, _len(p)))

    @property
    def usage(self):
        """``(files, bytes)``."""
        n, b = c_size_t(), c_uint64()
        _check(_L.bk_img_disk_cache_usage(self._handle, ctypes.byref(n), ctypes.byref(b)))
        return n.value, b.value

    def prune(self):
        """Drops entries whose pictures are gone, leftover temporary files, then the least recently used down to
        90% of the budget: `Pruned`."""
        c = _CPruned()
        _check(_L.bk_img_disk_cache_prune(self._handle, ctypes.byref(c)))
        return Pruned(c.old, c.gone, c.temporary, c.files, c.bytes)


# ------------------------------------------------------------------ places and dates


def places():
    """The system's places that exist now: a list of `Place`."""
    return [Place(p["name"], p["path"], p["kind"]) for p in _json.loads(_out(_L.bk_img_places, guess=4096))]


def format_time(seconds, utc_offset=0):
    """A time (seconds from 1970) as ``YYYY-MM-DD HH:MM``, `utc_offset` seconds from UTC, or with None in the system's
    time zone (the offset in force there at that time)."""
    s = int(seconds // 1)
    ns = min(int(round((seconds - s) * 1e9)), 999_999_999)
    return _out(_L.bk_img_format_time, s, ns, UTC_LOCAL if utc_offset is None else int(utc_offset)).decode()


# ------------------------------------------------------------------ the dialogs and the panel


def _bparts(c):
    return BrowserParts(*[tuple(getattr(c, n)) if n == "details" else getattr(c, n) for n in _BROWSER_PARTS])


class _OnUi(_Handle):
    def _ui(self, ui):
        if ui is not self._owner:
            raise ImagingError(f"this {type(self).__name__} was made on another Ui", "invalid")
        return ui._handle

    def _call(self, fn, *args):
        return _check(fn(self._handle, self._owner._handle, *args))

    def state(self):
        """The state to keep between runs (a dict: `folder`, `view`, `sort`, `descending`, `folders_first`,
        `hidden`, `panes`, `thumbnail_size`; defaults left out)."""
        return _json.loads(_out(self._state_fn, self._handle, self._owner._handle))

    def set_state(self, state):
        """Shows a state again (from `state`); its folder when it can be read (an error, the rest kept, when not)."""
        t = _text(state)
        self._call(self._set_state_fn, t, len(t))

    def go(self, path):
        """Goes into a folder (relative to the one shown; ``~`` for home)."""
        p = _path(path, "folder path")
        self._call(self._go_fn, p, len(p))

    def update(self):
        """Takes in what the workers and the folder's watcher found (call it each frame): whether something
        changed."""
        return bool(self._call(self._update_fn))

    @property
    def busy(self):
        """Whether workers still owe answers."""
        return bool(self._call(self._busy_fn))

    @property
    def folder(self):
        """The folder shown."""
        return _str(_out(self._folder_fn, self._handle))

    @property
    def user_places(self):
        """The bookmarks and recent folders as the user left them (a dict: `bookmarks`, `recent`, `max_recent`)."""
        return _json.loads(_out(self._places_fn, self._handle))


class FileDialog(_OnUi):
    """An open or save dialog on a `ui.Ui`: `FileDialog(ui, mode="save", name="untitled", browser={...})`. Options
    (keywords, as the dialog's option text): `mode` (``"open"`` or ``"save"``), `title`, `browser` (a dict of
    `Browser` options), `filters` (open: a list of ``{"name", "filter"}``), `formats` (save: a list of formats as
    text), `name` (save: the name to start with) and `size` (``[width, height]``). `thumbnailer` shares a
    `Thumbnailer` (None: its own, memory only); `display` shows thumbnails through an `imaging.Transform`.

    `open()` it, give it every event (`handle`: a `DialogResult` when the user is done, else None) and call
    `update()` each frame."""

    _free = staticmethod(lambda h: _L.bk_img_file_dialog_free(h))
    _state_fn, _set_state_fn = _L.bk_img_file_dialog_state, _L.bk_img_file_dialog_set_state
    _go_fn, _update_fn, _busy_fn = _L.bk_img_file_dialog_go, _L.bk_img_file_dialog_update, _L.bk_img_file_dialog_busy
    _folder_fn, _places_fn = _L.bk_img_file_dialog_folder, _L.bk_img_file_dialog_user_places

    def __init__(self, ui, thumbnailer=None, display=None, **options):
        if not isinstance(ui, _ui.Ui):
            raise TypeError(f"ui must be a ui.Ui, not {type(ui).__name__}")
        o, h = _opts(options), c_void_p()
        _check(_L.bk_img_file_dialog_new(ui._handle, o, _len(o), _thumbnailer(thumbnailer), _transform(display),
                                         ctypes.byref(h)))
        self._h, self._owner = h.value, ui

    def open(self):
        """Opens the dialog (at the folder it was left in; the start folder the first time)."""
        self._call(_L.bk_img_file_dialog_open)

    def dismiss(self):
        """Closes the dialog from code (nothing is given back)."""
        self._call(_L.bk_img_file_dialog_close)

    @property
    def is_open(self):
        """Whether the dialog is open."""
        return bool(self._call(_L.bk_img_file_dialog_is_open))

    def handle(self, event):
        """Handles one of the `ui.UiEvent`s: a `DialogResult` when the user is done (the dialog is closed), else
        None."""
        c = _c_event(event)
        if not self._call(_L.bk_img_file_dialog_handle, ctypes.byref(c)):
            return None
        n = c_size_t()
        kind = _check(_L.bk_img_file_dialog_result(self._handle, ctypes.byref(n)))
        paths = [_str(_out(_L.bk_img_file_dialog_result_path, self._handle, i)) for i in range(n.value)]
        fmt = None
        if kind == 2:
            fmt = _json.loads(_out(_L.bk_img_file_dialog_result_format, self._handle))
        return DialogResult(("", "opened", "saved", "cancelled")[kind], paths, fmt)

    def take_drag(self):
        """The files and folders the user has begun to drag out of the dialog since last asked (0.36; mostly []): ask
        after `handle`, and give them to `Window.drag_files` while the button is held. The dialog stays open."""
        n = c_size_t()
        self._call(_L.bk_img_file_dialog_take_drag, ctypes.byref(n))
        return [_str(_out(_L.bk_img_file_dialog_drag_path, self._handle, i)) for i in range(n.value)]

    def refresh(self):
        """Reads the folder again now (as F5 does)."""
        self._call(_L.bk_img_file_dialog_refresh)

    @property
    def parts(self):
        """The dialog's widgets: `DialogParts`."""
        c = _CDialogParts()
        _check(_L.bk_img_file_dialog_parts(self._handle, ctypes.byref(c)))
        return DialogParts(*[getattr(c, n) or None for n in _DIALOG_PARTS], _bparts(c.browser))

    def overlay(self, which):
        """A dialog open above this one (``"options"``, ``"confirm"``, ``"name"`` or the ``"completions"`` menu):
        its widget id, or None."""
        names = ("options", "confirm", "name", "completions")
        if which not in names:
            raise ValueError(f"which must be one of {', '.join(names)}, not {which!r}")
        w = c_uint32()
        return w.value if _check(_L.bk_img_file_dialog_overlay(self._handle, names.index(which),
                                                               ctypes.byref(w))) else None

    @property
    def choice(self):
        """The chosen format (save) or filter (open), as an index into the options' list; settable."""
        n = c_size_t()
        _check(_L.bk_img_file_dialog_choice(self._handle, ctypes.byref(n)))
        return n.value

    @choice.setter
    def choice(self, index):
        self._call(_L.bk_img_file_dialog_set_choice, index)


class Browser(_OnUi):
    """The browser as a panel filling `parent` on a `ui.Ui`: `Browser(ui, parent, view="grid")`. Options
    (keywords): `folder`, `root` (a folder it keeps to: going above it, or a place or path outside it, is refused,
    so folders are made and renamed only inside it), `view` (``"list"`` or ``"grid"``), `sort`, `descending`,
    `folders_first`, `hidden`,
    `filter`, `multiple`, `places` (``{"bookmarks", "recent", "max_recent"}``), `system_places` (a list of
    ``{"name", "path", "kind"}``; left out: the system's), `utc_offset` (seconds; left out: the system's time zone), `thumbnail_size`, `watch_ms`.
    `thumbnailer` and `display` as `FileDialog`'s. Give it every event (`handle`: a `BrowserEvent` or None) and
    call `update()` each frame."""

    _free = staticmethod(lambda h: _L.bk_img_browser_free(h))
    _state_fn, _set_state_fn = _L.bk_img_browser_state, _L.bk_img_browser_set_state
    _go_fn, _update_fn, _busy_fn = _L.bk_img_browser_go, _L.bk_img_browser_update, _L.bk_img_browser_busy
    _folder_fn, _places_fn = _L.bk_img_browser_folder, _L.bk_img_browser_user_places

    def __init__(self, ui, parent, thumbnailer=None, display=None, **options):
        if not isinstance(ui, _ui.Ui):
            raise TypeError(f"ui must be a ui.Ui, not {type(ui).__name__}")
        o, h = _opts(options), c_void_p()
        _check(_L.bk_img_browser_new(ui._handle, _ui._id(parent), o, _len(o), _thumbnailer(thumbnailer),
                                     _transform(display), ctypes.byref(h)))
        self._h, self._owner = h.value, ui

    def handle(self, event):
        """Handles one of the `ui.UiEvent`s: a `BrowserEvent` when one happened, else None."""
        c = _c_event(event)
        kind = self._call(_L.bk_img_browser_handle, ctypes.byref(c))
        if not kind:
            return None
        n = c_size_t()
        _check(_L.bk_img_browser_event_path(self._handle, 0, ctypes.byref(n), None, 0, None))
        paths = [_str(_out(lambda *a, i=i: _L.bk_img_browser_event_path(self._handle, i, None, *a)))
                 for i in range(n.value)]
        return BrowserEvent(("", "activated", "selected", "folder_changed", "drag_out")[kind], paths)

    @property
    def parts(self):
        """The browser's widgets: `BrowserParts`."""
        c = _CBrowserParts()
        _check(_L.bk_img_browser_parts(self._handle, ctypes.byref(c)))
        return _bparts(c)

    def new_folder(self):
        """Asks for a new folder's name in a dialog above (as Ctrl+Shift+N)."""
        self._call(_L.bk_img_browser_ask_name, 0)

    def rename(self):
        """Asks for a new name for the entry under the cursor (as F2)."""
        self._call(_L.bk_img_browser_ask_name, 1)

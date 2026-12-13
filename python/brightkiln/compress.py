"""Compression and zip archives: DEFLATE in its raw, zlib and gzip wrappers, CRC-32 and Adler-32, and zip archives
read and written (stored and deflated entries, ZIP64, UTF-8 names). A thin layer over the C API (``bk_deflate``,
``bk_zip_*``), with the Rust library's bytes.

    from brightkiln import compress

    z = compress.deflate(b"hello hello hello", "zlib")
    assert compress.inflate(z) == b"hello hello hello"

    w = compress.ZipWriter()
    w.add("mimetype", b"image/openraster", method="stored")
    w.add("data/notes.txt", "héllo".encode())
    archive = w.finish()

    r = compress.ZipReader(archive)                 # bytes, or a path
    for e in r.entries:
        print(e.name, e.size, e.method)
    print(r.read("data/notes.txt"))
    path = compress.safe_path(r.entries[1].name)    # "data/notes.txt", or ValueError for "../x"

Damaged or hostile archives raise `CompressError` (a ``ValueError`` with ``kind`` and ``offset``): a bad CRC, a
cut file, entries that share bytes, more than the limits allow. Entries of other methods and encrypted ones are
listed; reading them raises `CompressError` of kind ``"unsupported"``, and `ZipWriter.add_raw` copies them as
they are.
"""
import ctypes
import json as _json
import os as _os
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_char_p, c_int32, c_int64, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p

from . import BrightkilnError, _L, _last_error
from ._control import Cancelled, _ctl
from ._paths import fspath as _fspath

_P, _S, _B = c_void_p, c_size_t, c_char_p
_PP, _PS, _PB = POINTER(c_void_p), POINTER(c_size_t), POINTER(POINTER(c_uint8))


class _Archive(Structure):
    _fields_ = [("count", c_size_t), ("zip64", c_uint8), ("prefix_len", c_uint64), ("comment", c_void_p),
                ("comment_len", c_size_t)]


class _Entry(Structure):
    _fields_ = [("name", c_void_p), ("name_len", c_size_t), ("raw_name", c_void_p), ("raw_name_len", c_size_t),
                ("method", c_uint32), ("flags", c_uint32), ("version_made_by", c_uint32),
                ("version_needed", c_uint32), ("dos_date", c_uint32), ("dos_time", c_uint32),
                ("has_modified", c_uint8), ("modified", c_int64), ("crc32", c_uint32),
                ("compressed_size", c_uint64), ("size", c_uint64), ("offset", c_uint64),
                ("internal_attributes", c_uint32), ("external_attributes", c_uint32),
                ("local_extra", c_void_p), ("local_extra_len", c_size_t), ("central_extra", c_void_p),
                ("central_extra_len", c_size_t), ("comment", c_void_p), ("comment_len", c_size_t),
                ("is_dir", c_uint8), ("encrypted", c_uint8), ("zip64", c_uint8)]


_sig = {
    "bk_deflate": (c_int32, [_P, _S, c_uint32, c_uint32, _PB, _PS]),
    "bk_inflate": (c_int32, [_P, _S, c_uint32, c_uint64, _PB, _PS]),
    "bk_deflate_ctl": (c_int32, [_P, _S, c_uint32, c_uint32, _P, _PB, _PS]),
    "bk_inflate_ctl": (c_int32, [_P, _S, c_uint32, c_uint64, _P, _PB, _PS]),
    "bk_crc32": (c_uint32, [c_uint32, _P, _S]),
    "bk_adler32": (c_uint32, [c_uint32, _P, _S]),
    "bk_compress_error": (c_int32, [POINTER(c_uint32), POINTER(c_uint64)]),
    "bk_zip_reader_from_bytes": (c_int32, [_P, _S, _B, _S, _PP]),
    "bk_zip_reader_open": (c_int32, [_B, _S, _B, _S, _PP]),
    "bk_zip_reader_open_ctl": (c_int32, [_B, _S, _B, _S, _P, _PP]),
    "bk_zip_reader_info": (c_int32, [_P, POINTER(_Archive)]),
    "bk_zip_reader_entry": (c_int32, [_P, _S, POINTER(_Entry)]),
    "bk_zip_reader_find": (c_int32, [_P, _B, _S, _PS]),
    "bk_zip_reader_read": (c_int32, [_P, _S, _PB, _PS]),
    "bk_zip_reader_read_ctl": (c_int32, [_P, _S, _P, _PB, _PS]),
    "bk_zip_reader_raw": (c_int32, [_P, _S, _PB, _PS]),
    "bk_zip_reader_free": (c_int32, [_P]),
    "bk_zip_reader_live_handles": (c_size_t, []),
    "bk_zip_writer_new": (c_int32, [_PP]),
    "bk_zip_writer_add": (c_int32, [_P, _B, _S, _P, _S, _B, _S]),
    "bk_zip_writer_add_ctl": (c_int32, [_P, _B, _S, _P, _S, _B, _S, _P]),
    "bk_zip_writer_add_dir": (c_int32, [_P, _B, _S, _B, _S]),
    "bk_zip_writer_add_raw": (c_int32, [_P, _P, _S, _B, _S]),
    "bk_zip_writer_set_comment": (c_int32, [_P, _P, _S]),
    "bk_zip_writer_finish": (c_int32, [_P, _PB, _PS]),
    "bk_zip_writer_save": (c_int32, [_P, _B, _S]),
    "bk_zip_writer_save_ctl": (c_int32, [_P, _B, _S, _P]),
    "bk_zip_writer_free": (c_int32, [_P]),
    "bk_zip_writer_live_handles": (c_size_t, []),
    "bk_zip_safe_path": (c_int32, [_B, _S, c_void_p, _S, _PS]),
}
for _n, (_r, _a) in _sig.items():
    _f = getattr(_L, _n)
    _f.restype, _f.argtypes = _r, _a

_FORMATS = {"raw": 1, "zlib": 2, "gzip": 3, "auto": 4}
_KINDS = {1: "format", 2: "checksum", 3: "truncated", 4: "limit", 5: "dictionary", 6: "invalid", 7: "io",
          8: "unsupported", 9: "text", 10: "cancelled"}
_METHODS = {0: "stored", 8: "deflated"}


class CompressError(BrightkilnError, ValueError):
    """Compressed data or an archive that cannot be read (or written as asked): ``kind`` is ``"format"``,
    ``"checksum"``, ``"truncated"``, ``"limit"``, ``"dictionary"`` or ``"unsupported"``; ``offset`` the byte where
    the problem was found."""

    def __init__(self, message, kind, offset):
        super().__init__(message)
        self.kind = kind
        self.offset = offset


def _check(code):
    if code >= 0:
        return code
    k, off = c_uint32(), c_uint64()
    has = _L.bk_compress_error(ctypes.byref(k), ctypes.byref(off)) == 0
    msg = _last_error()
    kind = _KINDS.get(k.value) if has else None
    if kind == "cancelled" or code == -12:
        raise Cancelled(msg or "cancelled")
    if kind in ("invalid", "text") or (kind is None and code == -4):
        raise ValueError(msg)
    if kind == "io" or code == -9:
        raise OSError(msg)
    if kind is not None:
        raise CompressError(msg, kind, off.value)
    raise BrightkilnError(f"brightkiln: error {code}: {msg}")


def _buffer(data, name="data"):
    if isinstance(data, bytes):
        return ctypes.cast(c_char_p(data), c_void_p), len(data), data
    try:
        m = memoryview(data)
    except TypeError:
        raise TypeError(f"{name} must be bytes-like, not {type(data).__name__}") from None
    b = m.tobytes()
    return ctypes.cast(c_char_p(b), c_void_p), len(b), b


def _take(p, n):
    try:
        return ctypes.string_at(p, n.value) if n.value else b""
    finally:
        _L.bk_buffer_free(p, n.value)


def _utf8(s, what):
    if not isinstance(s, str):
        raise TypeError(f"{what} must be a str, not {type(s).__name__}")
    return s.encode("utf-8")


def _format(format, inflating):
    if format not in _FORMATS or (format == "auto" and not inflating):
        names = ", ".join(repr(f) for f in _FORMATS if inflating or f != "auto")
        raise ValueError(f"format must be one of {names}, not {format!r}")
    return _FORMATS[format]


def crc32(data, crc=0):
    """The CRC-32 of `data`, continuing from `crc` (0 to start), as ``zlib.crc32``."""
    p, n, keep = _buffer(data)
    v = _L.bk_crc32(crc & 0xFFFFFFFF, p, n)
    del keep
    return v


def adler32(data, adler=1):
    """The Adler-32 of `data`, continuing from `adler` (1 to start), as ``zlib.adler32``."""
    p, n, keep = _buffer(data)
    v = _L.bk_adler32(adler & 0xFFFFFFFF, p, n)
    del keep
    return v


def deflate(data, format="zlib", level=6, control=None):
    """`data` compressed: ``format`` ``"raw"``, ``"zlib"`` or ``"gzip"``, ``level`` 0 (stored) to 9. With a
    `brightkiln.Control`, setting its cancel flag (from any thread) stops the call with `brightkiln.Cancelled`."""
    f = _format(format, False)
    if isinstance(level, bool) or not isinstance(level, int) or not 0 <= level <= 9:
        raise ValueError(f"level must be 0 to 9, not {level!r}")
    p, n, keep = _buffer(data)
    out, ln = POINTER(c_uint8)(), c_size_t()
    _check(_L.bk_deflate_ctl(p, n, f, level, _ctl(control), ctypes.byref(out), ctypes.byref(ln)))
    del keep
    return _take(out, ln)


def inflate(data, format="auto", max_output=None, control=None):
    """`data` decompressed: ``format`` ``"raw"``, ``"zlib"``, ``"gzip"`` or ``"auto"`` (gzip or zlib from the first
    byte); at most ``max_output`` bytes (default 1 GiB) or a `CompressError` of kind ``"limit"``. ``control`` as
    `deflate`'s."""
    f = _format(format, True)
    if max_output is not None and (isinstance(max_output, bool) or not isinstance(max_output, int)
                                   or max_output < 1):
        raise ValueError("max_output must be a positive int")
    p, n, keep = _buffer(data)
    out, ln = POINTER(c_uint8)(), c_size_t()
    _check(_L.bk_inflate_ctl(p, n, f, max_output or 0, _ctl(control), ctypes.byref(out), ctypes.byref(ln)))
    del keep
    return _take(out, ln)


def safe_path(name):
    """An entry's name as a relative path (parts joined by ``/``, empty and ``.`` parts dropped) that stays inside
    the folder it is extracted to; ``ValueError`` for ``..``, absolute paths, drive letters, backslashes and
    control characters."""
    b = _utf8(name, "name")
    n = c_size_t()
    buf = ctypes.create_string_buffer(len(b) + 1)
    _check(_L.bk_zip_safe_path(b, len(b), buf, len(buf), ctypes.byref(n)))
    return buf.raw[:n.value].decode("utf-8")


ZipEntry = _namedtuple("ZipEntry", "name raw_name method flags version_made_by version_needed time modified crc32 "
                       "compressed_size size offset internal_attributes external_attributes local_extra "
                       "central_extra comment is_dir encrypted zip64")
ZipEntry.__doc__ = """One entry of an archive: ``name`` (decoded) and ``raw_name`` (bytes as stored), ``method``
(``"stored"``, ``"deflated"`` or the number of another method), ``flags``, the version fields, ``time`` (the DOS time as
``(year, month, day, hour, minute, second)``), ``modified`` (the extended timestamp in seconds since 1970, or None),
``crc32``, ``compressed_size``, ``size``, ``offset``, the attributes, the raw extra fields (bytes), ``comment``,
and ``is_dir``, ``encrypted``, ``zip64``."""


def _dos(date, time):
    return (1980 + (date >> 9), (date >> 5) & 15, date & 31, time >> 11, (time >> 5) & 63, (time & 31) * 2)


def _entry(e):
    def b(p, n):
        return ctypes.string_at(p, n) if n else b""
    return ZipEntry(b(e.name, e.name_len).decode("utf-8"), b(e.raw_name, e.raw_name_len),
                    _METHODS.get(e.method, e.method), e.flags, e.version_made_by, e.version_needed,
                    _dos(e.dos_date, e.dos_time), e.modified if e.has_modified else None, e.crc32,
                    e.compressed_size, e.size, e.offset, e.internal_attributes, e.external_attributes,
                    b(e.local_extra, e.local_extra_len), b(e.central_extra, e.central_extra_len),
                    b(e.comment, e.comment_len).decode("utf-8"), bool(e.is_dir), bool(e.encrypted),
                    bool(e.zip64))


def _limits(max_entries, max_entry_size, max_total):
    o = {k: v for k, v in (("max_entries", max_entries), ("max_entry_size", max_entry_size),
                           ("max_total", max_total)) if v is not None}
    return _json.dumps(o).encode("utf-8") if o else b""


class ZipReader:
    """An archive open for reading, from bytes (copied) or a path (its entries read from the file when asked for).

    ``entries`` lists every `ZipEntry` in the central directory's order; ``comment`` is the archive's comment
    (bytes), ``zip64`` whether it has ZIP64 end records, ``prefix_len`` how many bytes come before it. Limits:
    ``max_entries`` (default 65 536), ``max_entry_size`` (default 1 GiB) and ``max_total`` (all reads together,
    default 4 GiB). Use it as a context manager, or call `close`, to let go of the file at once. Opened from a
    path, a `brightkiln.Control` given as ``control`` can cancel listing the entries (`brightkiln.Cancelled`)."""

    def __init__(self, source, max_entries=None, max_entry_size=None, max_total=None, control=None):
        t = _limits(max_entries, max_entry_size, max_total)
        h = c_void_p()
        if isinstance(source, (str, _os.PathLike)):
            b = _fspath(source)
            _check(_L.bk_zip_reader_open_ctl(b, len(b), t, len(t), _ctl(control), ctypes.byref(h)))
        elif control is not None:
            raise TypeError("control is for an archive opened from a path (bytes are listed at once)")
        else:
            p, n, keep = _buffer(source, "source")
            _check(_L.bk_zip_reader_from_bytes(p, n, t, len(t), ctypes.byref(h)))
            del keep
        self._h = h.value
        a = _Archive()
        _check(_L.bk_zip_reader_info(self._h, ctypes.byref(a)))
        self.comment = ctypes.string_at(a.comment, a.comment_len) if a.comment_len else b""
        self.zip64 = bool(a.zip64)
        self.prefix_len = a.prefix_len
        self.entries = []
        e = _Entry()
        for i in range(a.count):
            _check(_L.bk_zip_reader_entry(self._h, i, ctypes.byref(e)))
            self.entries.append(_entry(e))

    def close(self):
        """Frees the archive (and closes its file); later calls raise."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            _L.bk_zip_reader_free(h)

    __del__ = close

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __len__(self):
        return len(self.entries)

    def __iter__(self):
        return iter(self.entries)

    def names(self):
        """The entries' names."""
        return [e.name for e in self.entries]

    def index(self, name):
        """The index of the last entry named `name`, or None."""
        b = _utf8(name, "name")
        i = c_size_t()
        return i.value if _check(_L.bk_zip_reader_find(self._live(), b, len(b), ctypes.byref(i))) == 1 else None

    def _live(self):
        if not self._h:
            raise ValueError("the archive is closed")
        return self._h

    def _at(self, which):
        if isinstance(which, str):
            i = self.index(which)
            if i is None:
                raise KeyError(which)
            return i
        if isinstance(which, bool) or not isinstance(which, int):
            raise TypeError("an entry is a name or an index")
        if not 0 <= which < len(self.entries):
            raise IndexError(f"no entry {which} (there are {len(self.entries)})")
        return which

    def read(self, which, control=None):
        """An entry's data (by name or index), inflated and checked. With a `brightkiln.Control`, setting its
        cancel flag stops the call with `brightkiln.Cancelled` (the archive stays usable)."""
        out, ln = POINTER(c_uint8)(), c_size_t()
        _check(_L.bk_zip_reader_read_ctl(self._live(), self._at(which), _ctl(control), ctypes.byref(out),
                                         ctypes.byref(ln)))
        return _take(out, ln)

    def raw(self, which):
        """An entry's data as stored (compressed, perhaps encrypted)."""
        out, ln = POINTER(c_uint8)(), c_size_t()
        _check(_L.bk_zip_reader_raw(self._live(), self._at(which), ctypes.byref(out), ctypes.byref(ln)))
        return _take(out, ln)


def _entry_text(method, level, zip64, time, modified, attributes, comment):
    o = {}
    if method not in ("stored", "deflated"):
        raise ValueError(f"method must be 'stored' or 'deflated', not {method!r}")
    if method != "deflated":
        o["method"] = method
    if level != 6:
        o["level"] = level
    if zip64 != "auto":
        o["zip64"] = zip64
    if time is not None:
        o["time"] = list(time)
    if modified is not None:
        o["modified"] = modified
    if attributes is not None:
        o["attributes"] = attributes
    if comment:
        o["comment"] = comment
    return _json.dumps(o).encode("utf-8") if o else b""


class ZipWriter:
    """Writes an archive in memory: add entries, then `finish` gives its bytes (or `save` writes it to a file).

    Names must be unique; they are stored as UTF-8. Entry options: ``method`` (``"deflated"``, the default, or
    ``"stored"``), ``level`` (0 to 9, default 6), ``zip64`` (``"auto"`` or ``"always"``), ``time`` (``(year,
    month, day, hour, minute, second)``, default 1980-01-01), ``modified`` (seconds since 1970, for an extended
    timestamp), ``attributes`` (the external attributes) and ``comment``. The bytes are the Rust writer's."""

    def __init__(self):
        h = c_void_p()
        _check(_L.bk_zip_writer_new(ctypes.byref(h)))
        self._h = h.value

    def _free(self):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _L.bk_zip_writer_free(h)

    __del__ = _free

    def _live(self):
        if not self._h:
            raise ValueError("the archive is finished")
        return self._h

    def add(self, name, data, method="deflated", level=6, zip64="auto", time=None, modified=None,
            attributes=None, comment="", control=None):
        """Adds an entry holding `data`. With a `brightkiln.Control`, setting its cancel flag stops compressing
        with `brightkiln.Cancelled`, and nothing is added (the writer goes on)."""
        b = _utf8(name, "name")
        t = _entry_text(method, level, zip64, time, modified, attributes, comment)
        p, n, keep = _buffer(data)
        _check(_L.bk_zip_writer_add_ctl(self._live(), b, len(b), p, n, t, len(t), _ctl(control)))
        del keep

    def add_dir(self, name, zip64="auto", time=None, modified=None, attributes=None, comment=""):
        """Adds a directory (``/`` is added to the name when missing), stored with no data; options as `add`'s."""
        b = _utf8(name, "name")
        t = _entry_text("deflated", 6, zip64, time, modified, attributes, comment)
        _check(_L.bk_zip_writer_add_dir(self._live(), b, len(b), t, len(t)))

    def add_raw(self, reader, which, name=None):
        """Copies an entry of `reader` (by name or index) without recompressing it, everything about it kept;
        with `name`, renamed."""
        i = reader._at(which)
        b = _utf8(name, "name") if name is not None else b""
        _check(_L.bk_zip_writer_add_raw(self._live(), reader._live(), i, b, len(b)))

    def set_comment(self, comment):
        """Sets the archive's comment (bytes or str, at most 65 535 bytes)."""
        if isinstance(comment, str):
            comment = comment.encode("utf-8")
        p, n, keep = _buffer(comment, "comment")
        _check(_L.bk_zip_writer_set_comment(self._live(), p, n))
        del keep

    def finish(self):
        """Ends the archive and gives its bytes; the writer can take nothing more."""
        out, ln = POINTER(c_uint8)(), c_size_t()
        _check(_L.bk_zip_writer_finish(self._live(), ctypes.byref(out), ctypes.byref(ln)))
        self._free()
        return _take(out, ln)

    def save(self, path, control=None):
        """Ends the archive and writes it at `path` (beside it first, then renamed onto it). With a
        `brightkiln.Control` already cancelled, `brightkiln.Cancelled` and the writer is as it was; cancelled while
        the archive is being ended, nothing is written and the writer can take nothing more."""
        b = _fspath(path)
        _check(_L.bk_zip_writer_save_ctl(self._live(), b, len(b), _ctl(control)))
        self._free()


def _live_handles():
    return _L.bk_zip_reader_live_handles(), _L.bk_zip_writer_live_handles()

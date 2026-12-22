"""What brightkiln asks the operating system itself (0.36): the local time zone, and when a
folder changes.

    from brightkiln import platform

    here = platform.TimeZone.local()
    here.name                                  # 'Europe/Paris' ('' when the system gives none)
    here.at(1_782_907_200)                     # LocalTime(year=2026, month=7, day=1, hour=14, ...)

A thin layer over the C API's ``bk_time_zone_*`` and ``bk_folder_watch_*`` (Rust's ``brightkiln::platform``).
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_char_p, c_int32, c_int64, c_size_t, c_uint32, c_uint64, c_void_p

from . import _L, BrightkilnError, _kinded
from ._paths import fspath as _fspath, fsstr as _fsstr

__all__ = ["PlatformError", "InvalidError", "TimeZone", "LocalTime", "FolderWatch", "UTC_LOCAL"]

UTC_LOCAL = -2 ** 31
"""C's ``BK_UTC_LOCAL``: the `utc_offset` that means the system's time zone (Python's options take None)."""

LocalTime = _namedtuple("LocalTime", "year month day hour minute second weekday utc_offset dst")
"""A time as a clock in some zone shows it: `weekday` is 0 (Sunday) to 6, `utc_offset` the offset from UTC in force
then in seconds (east positive), `dst` whether daylight saving time was in force."""


class PlatformError(BrightkilnError):
    """A `platform` call that failed: its `kind` (``"decode"``, ``"io"``, ``"invalid"``, ...) and `code`, the C
    status."""

    code = 0
    kind = "error"


class InvalidError(PlatformError, ValueError):
    """A `platform` call given a value or text that is not one (a `PlatformError` and a `ValueError`)."""


class _CLocalTime(Structure):
    _fields_ = [("year", c_int64)] + [(n, c_uint32) for n in ("month", "day", "hour", "minute", "second", "weekday")] \
        + [("utc_offset", c_int32), ("dst", c_uint32)]


_PP, _PS = POINTER(c_void_p), POINTER(c_size_t)
for _n, _r, _a in (
    ("bk_time_zone_local", c_int32, [_PP]),
    ("bk_time_zone_named", c_int32, [c_char_p, c_size_t, _PP]),
    ("bk_time_zone_from_posix", c_int32, [c_char_p, c_size_t, _PP]),
    ("bk_time_zone_from_tzif", c_int32, [c_char_p, c_size_t, c_char_p, c_size_t, _PP]),
    ("bk_time_zone_fixed", c_int32, [c_int32, _PP]),
    ("bk_time_zone_free", c_int32, [c_void_p]),
    ("bk_time_zone_live_handles", c_size_t, []),
    ("bk_time_zone_name", c_int32, [c_void_p, c_void_p, c_size_t, _PS]),
    ("bk_time_zone_at", c_int32, [c_void_p, c_int64, POINTER(_CLocalTime)]),
    ("bk_folder_watch_new", c_int32, [c_char_p, c_size_t, _PP]),
    ("bk_folder_watch_free", c_int32, [c_void_p]),
    ("bk_folder_watch_live_handles", c_size_t, []),
    ("bk_folder_watch_changed", c_int32, [c_void_p]),
    ("bk_folder_watch_wait", c_int32, [c_void_p, c_uint64]),
    ("bk_folder_watch_is_live", c_int32, [c_void_p]),
    ("bk_time_zone_abbreviation", c_int32, [c_void_p, c_int64, c_void_p, c_size_t, _PS]),
):
    _f = getattr(_L, _n)
    _f.restype, _f.argtypes = _r, _a


def _check(code):
    if code != 0:
        raise _kinded(InvalidError if code in (-4, -5) else PlatformError, code)


def _bytes(s, what):
    if not isinstance(s, str):
        raise TypeError(f"{what} must be a str, not {type(s).__name__}")
    return s.encode("utf-8")


def _text(call):
    n = c_size_t()
    _check(call(None, 0, ctypes.byref(n)))
    buf = ctypes.create_string_buffer(max(n.value, 1))
    _check(call(buf, n.value, ctypes.byref(n)))
    return buf.raw[:n.value].decode("utf-8", "replace")


class TimeZone:
    """A time zone: which offset from UTC is in force when, daylight saving time and changes of the past included.
    Made by `local`, `named`, `from_posix`, `from_tzif`, `fixed` or `utc`. Times are seconds from 1970 (a float is
    rounded down)."""

    def __init__(self, _make=None):
        self._h = None
        if _make is None:
            raise TypeError("make a TimeZone with TimeZone.local(), .named(), .from_posix(), .from_tzif(), .fixed() "
                            "or .utc()")
        out = c_void_p()
        _check(_make(ctypes.byref(out)))
        self._h = out.value

    def __del__(self, _free=_L.bk_time_zone_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @classmethod
    def local(cls):
        """The system's zone as it is now: on macOS and Linux what the ``TZ`` variable says, else
        ``/etc/localtime``; on Windows the one in its settings; UTC when none can be read."""
        return cls(_L.bk_time_zone_local)

    @classmethod
    def named(cls, name):
        """A zone of the system's by its name: on macOS and Linux the time zone database's (``"Europe/Paris"``), on
        Windows its own (``"W. Europe Standard Time"``). `PlatformError` when there is none."""
        b = _bytes(name, "a zone's name")
        return cls(lambda out: _L.bk_time_zone_named(b, len(b), out))

    @classmethod
    def from_posix(cls, text):
        """A zone from the POSIX ``TZ`` text, such as ``"CET-1CEST,M3.5.0,M10.5.0/3"`` (an offset there counts west
        of Greenwich)."""
        b = _bytes(text, "a TZ text")
        return cls(lambda out: _L.bk_time_zone_from_posix(b, len(b), out))

    @classmethod
    def from_tzif(cls, data, name=""):
        """A zone from a time zone file's bytes (TZif, RFC 9636), under a name of your choice."""
        d, b = bytes(data), _bytes(name, "a zone's name")
        return cls(lambda out: _L.bk_time_zone_from_tzif(b, len(b), d, len(d), out))

    @classmethod
    def fixed(cls, utc_offset):
        """A zone with one offset from UTC at all times, in seconds (east positive, within 26 hours)."""
        if isinstance(utc_offset, bool) or not isinstance(utc_offset, int):
            raise TypeError("utc_offset must be an int (seconds)")
        if not -2 ** 31 <= utc_offset < 2 ** 31:
            raise ValueError("a UTC offset is within 26 hours")
        return cls(lambda out: _L.bk_time_zone_fixed(utc_offset, out))

    @classmethod
    def utc(cls):
        """UTC."""
        return cls.named("UTC")

    @property
    def name(self):
        """``"Europe/Paris"``; ``""`` when the system gives its zone without a name."""
        return _text(lambda *a: _L.bk_time_zone_name(self._h, *a))

    def at(self, seconds):
        """The `LocalTime` a clock there shows at a time (seconds from 1970)."""
        t = _CLocalTime()
        _check(_L.bk_time_zone_at(self._h, _seconds(seconds), ctypes.byref(t)))
        return LocalTime(*(getattr(t, n) for n in LocalTime._fields[:-1]), bool(t.dst))

    def offset_at(self, seconds):
        """The offset from UTC in force at a time, in seconds (east positive)."""
        return self.at(seconds).utc_offset

    def abbreviation_at(self, seconds):
        """The zone's short name at a time: ``"CET"`` or ``"CEST"``; ``"+01"`` where it has no letters."""
        s = _seconds(seconds)
        return _text(lambda *a: _L.bk_time_zone_abbreviation(self._h, s, *a))

    def __repr__(self):
        return f"<TimeZone {self.name!r}>"


def _seconds(t):
    s = int(t // 1)
    if not -2 ** 63 <= s < 2 ** 63:
        raise ValueError("a time in seconds must fit in 64 bits")
    return s


class FolderWatch:
    """Watches one folder through the system (FSEvents, inotify, ``ReadDirectoryChangesW``): whether anything directly
    inside it was added, removed, renamed or written since last asked. It says that, not what: read the folder again
    to know (`browse.Folder` does all of it). Changes made by other computers on a network drive may never be told.
    `PlatformError` when the folder cannot be watched. `close` it, or use it in a ``with``."""

    def __init__(self, path):
        self._h = None
        b, out = _fspath(path), c_void_p()
        _check(_L.bk_folder_watch_new(b, len(b), ctypes.byref(out)))
        self._h, self._path = out.value, _fsstr(b)

    def close(self, _free=_L.bk_folder_watch_free):
        """Stops watching. Safe to call twice."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    __del__ = close

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    @property
    def path(self):
        """The folder watched."""
        return self._path

    def _ask(self, fn, *a):
        n = fn(self._h, *a)
        _check(min(n, 0))
        return bool(n)

    def changed(self):
        """Whether something changed since this or `wait` last said so."""
        return self._ask(_L.bk_folder_watch_changed)

    def wait(self, seconds):
        """Waits until something changes, at most `seconds`: whether it did. Other Python threads run meanwhile."""
        if not 0 <= seconds < 2 ** 50:
            raise ValueError("a wait is a number of seconds from 0")
        return self._ask(_L.bk_folder_watch_wait, int(seconds * 1000))

    @property
    def is_live(self):
        """Whether the watch goes on: not once the folder itself is removed, renamed or unmounted."""
        return self._ask(_L.bk_folder_watch_is_live)

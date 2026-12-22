"""The image editor app (0.34): `run` opens it in a window, `run_script` drives it with no window from an app script
(lines naming commands, keys, pointer events on named widgets or canvas points, typed text, dialog answers and
screenshots; see the editor guide).

    from brightkiln import editor
    editor.run(settings="~/.config/my-editor")          # a window, until Quit

    report = editor.run_script(open("demo.txt").read(), out="out")
    print(report.lines, report.screenshots)
"""

import ctypes
import json as _json
import os
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_char_p, c_float, c_int32, c_size_t, c_uint32

from . import _L
from .imaging import _check

__all__ = ["run", "run_script", "ScriptReport", "PLATFORMS", "SCRIPT_HEADER"]

PLATFORMS = ("native", "mac", "other")
"""Whose shortcuts the app follows: the platform built for, the Mac's (Cmd), or the others' (Ctrl)."""

SCRIPT_HEADER = "brightkiln editor script 1"
"""The first line of every app script."""

ScriptReport = _namedtuple("ScriptReport", "lines screenshots quit")
ScriptReport.__doc__ = """What `run_script` did: `lines` run (comments and blank lines not counted), the number of
`screenshots` written, and whether the app finished quitting (`quit`)."""


class _Options(Structure):
    _fields_ = [("struct_size", c_size_t), ("settings", c_char_p), ("settings_len", c_size_t),
                ("threads", c_uint32), ("platform", c_uint32), ("width", c_uint32), ("height", c_uint32),
                ("scale", c_float), ("out", c_char_p), ("out_len", c_size_t), ("base", c_char_p),
                ("base_len", c_size_t), ("files_root", c_char_p), ("files_root_len", c_size_t),
                ("thumbnail_cache", c_char_p), ("thumbnail_cache_len", c_size_t), ("utc_offset", c_int32),
                ("places", c_char_p), ("places_len", c_size_t)]


class _Report(Structure):
    _fields_ = [("lines", c_size_t), ("screenshots", c_size_t), ("quit", c_int32)]


for _n, _a in {
    "bk_editor_options_defaults": [POINTER(_Options)],
    "bk_editor_run_script": [c_char_p, c_size_t, POINTER(_Options), POINTER(_Report)],
    "bk_editor_run": [POINTER(_Options), POINTER(c_char_p), POINTER(c_size_t), c_size_t],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


def _path(p, what):
    if p is None:
        return None
    if not isinstance(p, (str, bytes, os.PathLike)):
        raise TypeError(f"{what} must be a path (str, bytes or path-like), not {type(p).__name__}")
    return os.fsencode(os.path.expanduser(os.fspath(p)))


def _places(places):
    """A list of `browse.Place` (or (name, path, kind) triples) as the JSON C reads; None stays None."""
    if places is None:
        return None
    if isinstance(places, (str, bytes)):
        raise TypeError("places must be a list of browse.Place")
    out = []
    for p in places:
        try:
            name, path, kind = p
        except (TypeError, ValueError):
            raise TypeError(f"a place must be a browse.Place (name, path, kind), not {p!r}") from None
        if not isinstance(name, str) or not isinstance(kind, str):
            raise TypeError("a place's name and kind must be str")
        out.append({"name": name, "path": os.fsdecode(os.fspath(path)), "kind": kind})
    return _json.dumps(out).encode("utf-8")


def _options(settings, threads, platform, width=1280, height=800, scale=1.0, out=None, base=None, files_root=None,
             thumbnail_cache=None, utc_offset=None, places=None):
    if platform not in PLATFORMS:
        raise ValueError(f"platform must be one of {PLATFORMS}, not {platform!r}")
    if not isinstance(threads, int) or threads < 0:
        raise ValueError("threads must be an int from 0")
    o = _Options()
    _check(_L.bk_editor_options_defaults(ctypes.byref(o)))
    keep = []
    for name, value in (("settings", settings), ("out", out), ("base", base), ("files_root", files_root),
                        ("thumbnail_cache", thumbnail_cache)):
        b = _path(value, name)
        if b is not None:
            keep.append(b)
            setattr(o, name, b)
            setattr(o, f"{name}_len", len(b))
    o.threads, o.platform = threads, PLATFORMS.index(platform)
    o.width, o.height, o.scale = int(width), int(height), float(scale)
    if utc_offset is not None:  # (left out: C's default, the system's time zone)
        if isinstance(utc_offset, bool) or not isinstance(utc_offset, int):
            raise TypeError("utc_offset must be an int (seconds) or None")
        if abs(utc_offset) > 26 * 3600:
            raise ValueError("a UTC offset is within 26 hours (93600 seconds)")
        o.utc_offset = utc_offset
    pl = _places(places)
    if pl is not None:
        keep.append(pl)
        o.places, o.places_len = pl, len(pl)
    return o, keep


def run(settings=None, open=(), threads=0, platform="native", *, files_root=None, thumbnail_cache=None, utc_offset=None,
        places=None):
    """Opens the editor in a window and runs it until it quits (the close button is Quit; unsaved documents are
    asked about first), then writes its settings into the `settings` folder (None: nothing is kept). `open` lists
    files to open at start. `files_root` keeps the file dialogs to one folder (None: anywhere), `thumbnail_cache`
    is a folder for the thumbnails' disk cache (None: memory only), `utc_offset` (seconds) dates the dialogs' files
    (None: the system's time zone)
    and `places` (a list of `browse.Place`; None: the system's) are the places the dialogs show. Must be called on
    the main thread. Raises `ImagingError` when this build has no window support or the window cannot be
    opened."""
    o, keep = _options(settings, threads, platform, files_root=files_root, thumbnail_cache=thumbnail_cache,
                       utc_offset=utc_offset, places=places)
    paths = [_path(p, "a file to open") for p in open]
    arr = (c_char_p * max(len(paths), 1))(*paths)
    lens = (c_size_t * max(len(paths), 1))(*[len(p) for p in paths])
    _check(_L.bk_editor_run(ctypes.byref(o), arr, lens, len(paths)))
    del keep


def run_script(script, out, settings=None, base=None, width=1280, height=800, scale=1.0, threads=0,
               platform="other", *, files_root=None, thumbnail_cache=None, utc_offset=None, places=None):
    """Runs an app `script` (a str starting with `SCRIPT_HEADER`) with no window: screenshots (PNG, from the
    software renderer), files answered to file dialogs and the settings folder (``settings`` inside `out` unless
    given) go into the folder `out` (made if missing); ``open`` paths are relative to `base` (None: the current
    folder). The window is `width` x `height` physical pixels at `scale`. Shortcuts follow `platform` (``"other"``:
    Ctrl, the same on every machine). `files_root`, `thumbnail_cache`, `utc_offset` and `places` as `run`'s, but
    dates are UTC unless `utc_offset` is given, so that a script draws the same everywhere.
    Returns a `ScriptReport`; an error names the line."""
    if not isinstance(script, str):
        raise TypeError(f"script must be a str, not {type(script).__name__}")
    o, keep = _options(settings, threads, platform, width, height, scale, out, base, files_root, thumbnail_cache,
                       utc_offset, places)
    b = script.encode("utf-8")
    r = _Report()
    _check(_L.bk_editor_run_script(b, len(b), ctypes.byref(o), ctypes.byref(r)))
    del keep
    return ScriptReport(r.lines, r.screenshots, bool(r.quit))



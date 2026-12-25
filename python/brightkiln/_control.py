"""One control for long calls: `Control` (threads and a cancel flag) and `Cancelled`, at the package root.

Imaging calls take a control for its threads and its cancel flag; the long data, compress, zip and ECS calls take
one for its cancel flag (they run on one thread). `imaging.Control` is this class.
"""

import ctypes
from ctypes import POINTER, c_int32, c_size_t, c_void_p

from . import BrightkilnError, _L, _last_error

for _n, _a in {
    "bk_control_new": [POINTER(c_void_p)],
    "bk_control_free": [c_void_p],
    "bk_control_set_threads": [c_void_p, c_size_t],
    "bk_control_threads": [c_void_p, POINTER(c_size_t)],
    "bk_control_cancel": [c_void_p],
    "bk_control_reset": [c_void_p],
    "bk_control_cancelled": [c_void_p],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
_L.bk_control_live_handles.restype, _L.bk_control_live_handles.argtypes = c_size_t, []
del _n, _a, _fn

_CANCELLED = -12


class Cancelled(BrightkilnError):
    """A long call was cancelled through its `Control`. Imaging calls raise `imaging.Cancelled`, which is one too."""


def _check(code):
    if code >= 0:
        return code
    raise BrightkilnError(f"brightkiln: control call failed (code {code}): {_last_error()}")


def _check_cancel(code):
    """Raises `Cancelled` for a cancelled call's status (other codes are returned for the caller to check)."""
    if code == _CANCELLED:
        raise Cancelled(_last_error() or "cancelled")
    return code


class Control:
    """The settings of long calls, safe to share between threads: `threads` (0, the default: one per core) and a
    cancel flag that any thread may set with `cancel`. Calls given a cancelled control raise `Cancelled` until
    `reset`. Imaging calls use both; the data, compress, zip and ECS calls that take ``control=`` use the cancel
    flag only (they run on one thread)."""

    def __init__(self, threads=0):
        h = c_void_p()
        _check(_L.bk_control_new(ctypes.byref(h)))
        self._h = h.value
        self.threads = threads

    def __del__(self, _free=_L.bk_control_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @property
    def threads(self):
        """Threads used by calls given this control (0: one per core). Results never depend on it."""
        n = c_size_t()
        _check(_L.bk_control_threads(self._h, ctypes.byref(n)))
        return n.value

    @threads.setter
    def threads(self, n):
        if isinstance(n, bool) or not isinstance(n, int):
            raise TypeError(f"threads must be an int, not {type(n).__name__}")
        if not 0 <= n < 2**32:
            raise ValueError(f"threads must be in 0..2**32-1, not {n}")
        _check(_L.bk_control_set_threads(self._h, n))

    def cancel(self):
        """Sets the cancel flag."""
        _check(_L.bk_control_cancel(self._h))

    def reset(self):
        """Clears the cancel flag."""
        _check(_L.bk_control_reset(self._h))

    @property
    def cancelled(self):
        """Whether the cancel flag is set."""
        return bool(_check(_L.bk_control_cancelled(self._h)))

    @property
    def progress(self):
        """The counts of the latest imaging batch run given this control (`imaging.Progress`: total, finished,
        done, skipped, failed, in_flight, bytes_in_flight)."""
        from . import imaging

        return imaging._control_progress(self)


def _ctl(control):
    """The handle of `control` (None for none)."""
    if control is None:
        return None
    if not isinstance(control, Control):
        raise TypeError(f"control must be a brightkiln.Control, not {type(control).__name__}")
    return control._h

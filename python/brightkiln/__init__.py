"""Python wrapper over the brightkiln Rust core (ctypes; no compile step beyond cargo).

Design rules: every argument is validated in Python *before* it reaches C (ctypes silently
wraps out-of-range ints), every status code becomes an exception, and surfaces owned by the
display are invalidated when the display closes so a stale handle can never be dereferenced.
"""
import ctypes
import enum as _enum
import os
import sys
import time as _time
import weakref as _weakref
from collections import abc as _abc
from collections import namedtuple as _namedtuple
from ctypes import POINTER, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint32, c_void_p

__version__ = "0.40.0"


def _load():
    name = {"win32": "brightkiln.dll", "darwin": "libbrightkiln.dylib"}.get(sys.platform, "libbrightkiln.so")
    here = os.path.dirname(__file__)
    for p in (
        os.environ.get("BRIGHTKILN_LIB", ""),
        os.path.join(here, name),
        os.path.join(here, "..", "..", "target", "release", name),
    ):
        if p and os.path.exists(p):
            return ctypes.CDLL(p)
    raise OSError(f"could not find {name}; run `cargo build --release`")


_L = _load()
_P = c_void_p
_sig = {
    "bk_version": (c_uint32, []),
    "bk_last_error_message": (c_size_t, [c_void_p, c_size_t]),
    "bk_display_set_size": (c_int32, [_P, c_uint32, c_uint32]),
    "bk_surface_new": (c_int32, [c_uint32, c_uint32, POINTER(_P)]),
    "bk_surface_free": (c_int32, [_P]),
    "bk_surface_live_handles": (c_size_t, []),
    "bk_surface_from_rgba": (c_int32, [c_uint32, c_uint32, c_char_p, c_size_t, POINTER(_P)]),
    "bk_surface_load": (c_int32, [c_char_p, c_size_t, POINTER(_P)]),
    "bk_surface_encode_png": (c_int32, [_P, POINTER(POINTER(c_uint8)), POINTER(c_size_t)]),
    "bk_buffer_free": (c_int32, [POINTER(c_uint8), c_size_t]),
    "bk_buffer_live_handles": (c_size_t, []),
    "bk_surface_width": (c_uint32, [_P]),
    "bk_surface_resize": (c_int32, [_P, c_uint32, c_uint32]),
    "bk_surface_height": (c_uint32, [_P]),
    "bk_surface_pixels": (POINTER(c_uint8), [_P]),
    "bk_surface_fill": (c_int32, [_P, c_uint32]),
    "bk_surface_set_pixel": (c_int32, [_P, c_int32, c_int32, c_uint32]),
    "bk_surface_get_pixel": (c_int32, [_P, c_int32, c_int32, POINTER(c_uint32)]),
    "bk_draw_rect": (c_int32, [_P] + [c_int32] * 4 + [c_uint32]),
    "bk_draw_rect_outline": (c_int32, [_P] + [c_int32] * 5 + [c_uint32]),
    "bk_draw_line": (c_int32, [_P] + [c_int32] * 4 + [c_uint32]),
    "bk_draw_line_thick": (c_int32, [_P] + [c_int32] * 4 + [c_float, c_uint32]),
    "bk_draw_circle": (c_int32, [_P] + [c_int32] * 3 + [c_uint32]),
    "bk_draw_circle_outline": (c_int32, [_P] + [c_int32] * 3 + [c_uint32]),
    "bk_draw_polygon": (c_int32, [_P, POINTER(c_int32), c_size_t, c_uint32]),
    "bk_draw_smooth_polygon": (c_int32, [_P, POINTER(c_float), c_size_t, c_uint32]),
    "bk_draw_smooth_line": (c_int32, [_P, POINTER(c_float), c_size_t, c_int32, c_float, c_uint32]),
    "bk_draw_smooth_ellipse": (c_int32, [_P, c_float, c_float, c_float, c_float, c_uint32]),
    "bk_blit": (c_int32, [_P, _P, c_int32, c_int32]),
    "bk_surface_blit_ex": (c_int32, [_P, _P, c_float, c_float, c_void_p]),
    "bk_surface_set_clip": (c_int32, [_P, c_int32, c_int32, c_int32, c_int32]),
    "bk_surface_reset_clip": (c_int32, [_P]),
    "bk_surface_clip": (c_int32, [_P] + [POINTER(c_int32)] * 4),
    "bk_font_load": (c_int32, [c_char_p, c_size_t, POINTER(_P)]),
    "bk_font_free": (c_int32, [_P]),
    "bk_font_live_handles": (c_size_t, []),
    "bk_font_builtin": (c_int32, [POINTER(_P)]),
    "bk_font_builtin_data": (c_void_p, [POINTER(c_size_t)]),
    "bk_font_draw": (c_int32, [_P, _P, c_char_p, c_size_t, c_int32, c_int32, c_float, c_uint32]),
    "bk_font_measure": (c_int32, [_P, c_char_p, c_size_t, c_float, POINTER(c_int32), POINTER(c_int32)]),
    "bk_sprite_sheet_init": (c_int32, [c_void_p] + [c_uint32] * 6),
    "bk_sprite_sheet_frame": (c_int32, [c_void_p, c_uint32] + [POINTER(c_int32)] * 4),
    "bk_animation_new": (c_int32, [POINTER(c_uint32), POINTER(ctypes.c_double), c_size_t, c_uint32, POINTER(_P)]),
    "bk_animation_free": (c_int32, [_P]),
    "bk_animation_live_handles": (c_size_t, []),
    "bk_animation_update": (c_int32, [_P, ctypes.c_double]),
    "bk_animation_set_time": (c_int32, [_P, ctypes.c_double]),
    "bk_animation_time": (c_int32, [_P, POINTER(ctypes.c_double)]),
    "bk_animation_frame": (c_int32, [_P, POINTER(c_uint32)]),
    "bk_animation_step": (c_int32, [_P, POINTER(c_size_t)]),
    "bk_animation_finished": (c_int32, [_P]),
    "bk_display_open": (c_int32, [c_uint32, c_uint32, c_char_p, POINTER(_P)]),
    "bk_display_close": (c_int32, [_P]),
    "bk_display_live_handles": (c_size_t, []),
    "bk_display_surface": (c_int32, [_P, POINTER(_P)]),
    "bk_display_flip": (c_int32, [_P]),
    "bk_display_set_title": (c_int32, [_P, c_char_p]),
    "bk_display_poll": (c_int32, [_P, _P]),
}
for _n, (_r, _a) in _sig.items():
    try:
        _f = getattr(_L, _n)
    except AttributeError:  # library built without the "window" feature
        if _n.startswith("bk_display_"):
            continue
        raise
    _f.restype, _f.argtypes = _r, _a

_ERRORS = {
    -1: "null handle",
    -2: "internal panic",
    -3: "display error",
    -4: "invalid argument",
    -5: "decode error",
    -6: "gpu error",
    -7: "not a live handle",
    -8: "sound device error",
    -9: "file error",
    -10: "not supported",
    -11: "limit exceeded",
    -12: "cancelled",
}
_I32_MIN, _I32_MAX = -(2**31), 2**31 - 1


class BrightkilnError(RuntimeError):
    """Raised when the native library reports a failure."""


# The kind of each C status, as `WindowError.kind`, `InputError.kind` and `audio.AudioError.kind` give it.
_KINDS = {
    -1: "null", -2: "panic", -3: "display", -4: "invalid", -5: "decode", -6: "gpu", -7: "handle", -8: "device",
    -9: "io", -10: "unsupported", -11: "limit", -12: "cancelled",
}


def _kinded(cls, code, names=None):
    """An exception of class `cls` for C status `code`, with the library's message, `code` and `kind`."""
    e = cls(f"brightkiln: {(names or _ERRORS).get(code, 'error')} (code {code}): {_last_error()}")
    e.code, e.kind = code, _KINDS.get(code, "error")
    return e


class WindowError(BrightkilnError):
    """A window call failed (0.36; was `BrightkilnError` itself, which this is one of): `kind` says how
    (``"display"`` for the window system, ``"invalid"`` for an argument, ``"limit"``, ...) and `code` is the C
    status. Opening a window that cannot be opened raises one too."""

    code = 0
    kind = "error"


class InputError(BrightkilnError):
    """An `actions` or `gamepad` call failed (0.36): `kind` (``"invalid"``, ``"unsupported"`` for a pad that cannot
    rumble, ...) and `code`, the C status. An invalid argument raises `InvalidInputError`, which is a `ValueError`
    too, as before."""

    code = 0
    kind = "error"


class InvalidInputError(InputError, ValueError):
    """An `actions` or `gamepad` call given an invalid argument or text (`InputError` and `ValueError`)."""


def _check_window(code):
    """`_check` for the window calls: a `WindowError`."""
    if code != 0:
        raise _kinded(WindowError, code)


def _last_error():
    """The native library's message for the most recent failure on this thread ('' if none)."""
    n = _L.bk_last_error_message(None, 0)
    if not n:
        return ""
    buf = ctypes.create_string_buffer(n)
    _L.bk_last_error_message(buf, n)
    return buf.raw[:n].decode("utf-8", "replace")


def _check(code):
    if code != 0:
        msg = f"brightkiln: {_ERRORS.get(code, 'error')} (code {code})"
        detail = _last_error() if code in (-3, -4, -6, -7, -8, -9) else ""
        raise BrightkilnError(f"{msg}: {detail}" if detail else msg)


from ._control import Cancelled, Control  # noqa: E402  (needs _L, BrightkilnError and _last_error above)


def _made(fn, *args):
    """Calls a C constructor that gives its handle through a last `out_*` pointer: `(status, handle or None)`."""
    out = c_void_p()
    code = fn(*args, ctypes.byref(out))
    return code, (out.value if code == 0 else None)


def _text_out(call):
    """Text from a C call `call(buf, cap, out_len) -> status` (no terminator), as raw bytes."""
    n = c_size_t()
    _check(call(None, 0, ctypes.byref(n)))
    if not n.value:
        return b""
    buf = ctypes.create_string_buffer(n.value)
    _check(call(buf, n.value, ctypes.byref(n)))
    return buf.raw[:n.value]


def _list_out(call, ctype):
    """A list from a C call `call(arr, cap, out_count) -> status`, as a ctypes array."""
    n = c_size_t()
    _check(call(None, 0, ctypes.byref(n)))
    buf = (ctype * max(n.value, 1))()
    _check(call(buf, n.value, ctypes.byref(n)))
    return buf[:n.value]


def _i(v, name="value"):
    """Validate a coordinate/length as a C int32 (accepts ints and integral-ish floats)."""
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, got {type(v).__name__}")
    if isinstance(v, float):
        if v != v or v in (float("inf"), float("-inf")):
            raise ValueError(f"{name} must be finite")
        v = int(v)
    if not _I32_MIN <= v <= _I32_MAX:
        raise OverflowError(f"{name}={v} does not fit in a 32-bit integer")
    return v


def _size(size):
    try:
        w, h = size
    except (TypeError, ValueError):
        raise TypeError("size must be a (width, height) pair") from None
    for n, v in (("width", w), ("height", h)):
        if isinstance(v, bool) or not isinstance(v, int) or not 0 <= v <= 2**32 - 1:
            raise ValueError(f"{n} must be an integer in 0..2^32-1")
    return w, h


def _rgba(c):
    """Accept (r, g, b) or (r, g, b, a) with ints 0..255."""
    try:
        parts = tuple(c)
    except TypeError:
        raise TypeError("color must be a (r, g, b[, a]) sequence") from None
    if len(parts) not in (3, 4):
        raise ValueError("color must have 3 or 4 components")
    for v in parts:
        if isinstance(v, bool) or not isinstance(v, int) or not 0 <= v <= 255:
            raise ValueError(f"color components must be ints in 0..255, got {v!r}")
    r, g, b, *a = parts
    return (r << 24) | (g << 16) | (b << 8) | (a[0] if a else 255)


def _pt(p, name="point"):
    try:
        x, y = p
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be an (x, y) pair") from None
    return _i(x, name), _i(y, name)


class _CBlitOptions(ctypes.Structure):
    """Mirrors BkBlitOptions in brightkiln.h."""

    _fields_ = [
        ("area_x", c_int32),
        ("area_y", c_int32),
        ("area_w", c_int32),
        ("area_h", c_int32),
        ("pivot_x", c_float),
        ("pivot_y", c_float),
        ("scale_x", c_float),
        ("scale_y", c_float),
        ("angle", c_float),
        ("flags", c_uint32),
        ("alpha", c_uint8),
        ("tint", c_uint32),
        ("blend", c_uint32),
    ]


_BLIT_FLIP_X, _BLIT_FLIP_Y, _BLIT_AREA, _BLIT_TINT = 1, 2, 4, 8
_BLENDS = {"alpha": 0, "add": 1}


def _blend(v):
    """'alpha' or 'add' as the C BK_BLEND_* value."""
    try:
        return _BLENDS[v]
    except (KeyError, TypeError):
        raise ValueError(f"blend must be 'alpha' or 'add', got {v!r}") from None


def _f(v, name):
    """A finite number, as a float."""
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, got {type(v).__name__}")
    v = float(v)
    if v != v or v in (float("inf"), float("-inf")):
        raise ValueError(f"{name} must be finite")
    return v


def _pair(v, name, conv):
    try:
        a, b = v
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be a pair") from None
    return conv(a, name), conv(b, name)


def _rect4(r, name="rect"):
    try:
        x, y, w, h = r
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be an (x, y, width, height) sequence") from None
    return _i(x, name), _i(y, name), _i(w, name), _i(h, name)


def _blit_args(src_size, dest, area, scale, angle, flip, pivot, alpha, tint=None, blend=None):
    """Validate blit's keywords; returns (x, y, options) for bk_*_blit_ex."""
    x, y = _pair(dest, "dest", _f)
    o = _CBlitOptions(scale_x=1.0, scale_y=1.0, alpha=255, tint=0xFFFFFFFF)
    if tint is not None:
        o.tint = _rgba(tint)
        o.flags |= _BLIT_TINT
    if blend is not None:
        o.blend = _blend(blend)
    if area is not None:
        o.area_x, o.area_y, o.area_w, o.area_h = _rect4(area, "area")
        o.flags |= _BLIT_AREA
    if scale is not None:
        sx, sy = (_f(scale, "scale"),) * 2 if isinstance(scale, (int, float)) else _pair(scale, "scale", _f)
        if sx <= 0 or sy <= 0:
            raise ValueError("scale must be positive (use flip= to mirror)")
        o.scale_x, o.scale_y = sx, sy
    if angle is not None:
        o.angle = _f(angle, "angle")
    if flip is not None:
        fx, fy = _pair(flip, "flip", lambda v, n: v)
        if not (isinstance(fx, bool) and isinstance(fy, bool)):
            raise TypeError("flip must be a (flip_x, flip_y) pair of bools")
        o.flags |= (_BLIT_FLIP_X if fx else 0) | (_BLIT_FLIP_Y if fy else 0)
    if alpha is not None:
        if isinstance(alpha, bool) or not isinstance(alpha, int) or not 0 <= alpha <= 255:
            raise ValueError(f"alpha must be an int in 0..255, got {alpha!r}")
        o.alpha = alpha
    if isinstance(pivot, str):
        if pivot != "center":
            raise ValueError("pivot must be an (x, y) pair or 'center'")
        w, h = src_size
        if area is not None:  # the shown part is the area cut to the image
            w = max(0, min(o.area_x + max(o.area_w, 0), w) - max(o.area_x, 0))
            h = max(0, min(o.area_y + max(o.area_h, 0), h) - max(o.area_y, 0))
        o.pivot_x, o.pivot_y = w / 2, h / 2
    elif pivot is not None:
        o.pivot_x, o.pivot_y = _pair(pivot, "pivot", _f)
    return x, y, o


_L.bk_blit_options_init.argtypes = [POINTER(_CBlitOptions)]
_L.bk_blit_options_init.restype = c_int32
_L.bk_blit_options_from_text.argtypes = [c_char_p, c_size_t, POINTER(_CBlitOptions)]
_L.bk_blit_options_from_text.restype = c_int32
_L.bk_blit_options_to_text.argtypes = [POINTER(_CBlitOptions), c_char_p, c_size_t, POINTER(c_size_t)]
_L.bk_blit_options_to_text.restype = c_int32


class _Options(_abc.Mapping):
    """Options a call takes as keywords, kept as one object that reads and writes the C API's option text: pass
    them with ``**options``. As a mapping it holds the keywords that differ from C's defaults (and the ones a call
    needs), so ``**options`` passes only those. Attributes hold every keyword; `__init__` takes them by name."""

    _names = ()  # the keywords, in order
    _always = ()  # keywords passed even at their default
    _what = "options"

    def __init__(self, **kw):
        unknown = [k for k in kw if k not in self._names]
        if unknown:
            raise TypeError(f"unknown {self._what} keyword {unknown[0]!r} (known: {', '.join(self._names)})")
        self._set(self._from_c(self._default_c(kw)))
        for k, v in kw.items():
            setattr(self, k, v)
        self._c()  # check them now (ValueError / TypeError)

    def _set(self, values):
        for k, v in values.items():
            setattr(self, k, v)

    @classmethod
    def from_text(cls, text):
        """Options read from the C API's option text (one JSON object; keys left out keep their defaults).
        Raises ValueError (with the reason) for text that is wrong."""
        if not isinstance(text, str):
            raise TypeError(f"text must be a str, not {type(text).__name__}")
        b = text.encode("utf-8")
        o = cls._ctype()
        if cls._from_text_fn()(b, len(b), ctypes.byref(o)) != 0:
            raise ValueError(_last_error())
        return cls(**cls._from_c(o))

    def to_text(self):
        """The options as the C API's option text: one line of JSON, defaults left out."""
        o = self._c()
        fn = self._to_text_fn()
        n = c_size_t()
        if fn(ctypes.byref(o), None, 0, ctypes.byref(n)) != 0:
            raise ValueError(_last_error())
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(fn(ctypes.byref(o), buf, n.value, ctypes.byref(n)))
        return buf.raw[:n.value].decode("utf-8")

    def _all(self):
        return {k: getattr(self, k) for k in self._names}

    def _keys(self):
        d = self._from_c(self._default_c(self._all()))
        return [k for k in self._names if k in self._always or getattr(self, k) != d[k]]

    def __getitem__(self, k):
        if k in self._keys():
            return getattr(self, k)
        raise KeyError(k)

    def __iter__(self):
        return iter(self._keys())

    def __len__(self):
        return len(self._keys())

    def __eq__(self, o):
        return type(o) is type(self) and o._all() == self._all()

    __hash__ = None

    def __repr__(self):
        return f"{type(self).__name__}({', '.join(f'{k}={getattr(self, k)!r}' for k in self._keys())})"


class BlitOptions(_Options):
    """`Surface.blit`'s (and `gpu.Canvas.blit`'s) keywords as one object, for settings files:
    ``BlitOptions.from_text('{"scale": [2, 2], "blend": "add"}')``, then ``surface.blit(img, dest, **options)``.
    Attributes: `area` (None: the whole image), `scale`, `angle`, `flip`, `pivot`, `alpha`, `tint` (None: none) and
    `blend`, with the C API's defaults (`bk_blit_options_init`). The text is C's (`bk_blit_options_from_text`):
    `area`, `pivot`, `scale`, `angle`, `flip_x`, `flip_y`, `alpha`, `tint` (``[r, g, b, a]``) and `blend`."""

    _names = ("area", "scale", "angle", "flip", "pivot", "alpha", "tint", "blend")
    _what = "blit"
    _ctype = _CBlitOptions

    @staticmethod
    def _from_text_fn():
        return _L.bk_blit_options_from_text

    @staticmethod
    def _to_text_fn():
        return _L.bk_blit_options_to_text

    @staticmethod
    def _default_c(kw):
        o = _CBlitOptions()
        _check(_L.bk_blit_options_init(ctypes.byref(o)))
        return o

    @staticmethod
    def _from_c(o):
        area = (o.area_x, o.area_y, o.area_w, o.area_h) if o.flags & _BLIT_AREA else None
        t = o.tint
        tint = ((t >> 24) & 255, (t >> 16) & 255, (t >> 8) & 255, t & 255) if o.flags & _BLIT_TINT else None
        return {"area": area, "scale": (o.scale_x, o.scale_y), "angle": o.angle,
                "flip": (bool(o.flags & _BLIT_FLIP_X), bool(o.flags & _BLIT_FLIP_Y)), "pivot": (o.pivot_x, o.pivot_y),
                "alpha": o.alpha, "tint": tint, "blend": {v: k for k, v in _BLENDS.items()}.get(o.blend, "alpha")}

    def _c(self):
        if isinstance(self.pivot, str):
            raise ValueError("BlitOptions takes the pivot as an (x, y) pair ('center' depends on the image)")
        return _blit_args((0, 0), (0, 0), self.area, self.scale, self.angle, self.flip, self.pivot, self.alpha,
                          self.tint, self.blend)[2]


def _clip_out(fn, handle):
    x, y, w, h = c_int32(), c_int32(), c_int32(), c_int32()
    _check(fn(handle, ctypes.byref(x), ctypes.byref(y), ctypes.byref(w), ctypes.byref(h)))
    return (x.value, y.value, w.value, h.value)


class Surface:
    """A block of RGBA8 pixels. `Surface((w, h))` allocates; use `image.load` for files."""

    def __init__(self, size):
        w, h = _size(size)
        self._owned = True
        code, self._h = _made(_L.bk_surface_new, w, h)
        if code:
            raise MemoryError(f"cannot allocate a {w}x{h} surface (limit is 2**28 pixels)")

    @classmethod
    def _adopt(cls, handle):
        self = cls.__new__(cls)
        self._h, self._owned = handle, True
        return self

    @classmethod
    def _borrow(cls, handle):
        """Wrap a surface owned elsewhere (the display); never freed by us."""
        self = cls.__new__(cls)
        self._h, self._owned = handle, False
        return self

    def __del__(self, _free=_L.bk_surface_free):
        h, self._h = getattr(self, "_h", None), None
        if h and getattr(self, "_owned", False):
            _free(h)

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("surface is closed (its display was closed)")
        return self._h

    # Primitive hooks. `draw.*` validates its arguments, then calls these; gpu.Canvas has the same set.
    def _rect(self, x, y, w, h, c):
        _check(_L.bk_draw_rect(self._handle, x, y, w, h, c))

    def _rect_outline(self, x, y, w, h, t, c):
        _check(_L.bk_draw_rect_outline(self._handle, x, y, w, h, t, c))

    def _line(self, x0, y0, x1, y1, c):
        _check(_L.bk_draw_line(self._handle, x0, y0, x1, y1, c))

    def _line_thick(self, x0, y0, x1, y1, width, c):
        _check(_L.bk_draw_line_thick(self._handle, x0, y0, x1, y1, float(width), c))

    def _circle(self, cx, cy, r, c):
        _check(_L.bk_draw_circle(self._handle, cx, cy, r, c))

    def _circle_outline(self, cx, cy, r, c):
        _check(_L.bk_draw_circle_outline(self._handle, cx, cy, r, c))

    def _polygon(self, flat, n, c):
        _check(_L.bk_draw_polygon(self._handle, flat, n, c))

    def _smooth_polygon(self, flat, n, c):
        _check(_L.bk_draw_smooth_polygon(self._handle, flat, n, c))

    def _smooth_line(self, flat, n, closed, width, c):
        _check(_L.bk_draw_smooth_line(self._handle, flat, n, closed, width, c))

    def _smooth_ellipse(self, x, y, w, h, c):
        _check(_L.bk_draw_smooth_ellipse(self._handle, x, y, w, h, c))

    def _font_draw(self, font, text, x, y, px, c):
        _check(_L.bk_font_draw(font._h, self._handle, text, len(text), x, y, px, c))

    def get_size(self):
        """(width, height) in pixels."""
        return (_L.bk_surface_width(self._handle), _L.bk_surface_height(self._handle))

    def resize(self, size):
        """Change the size in place, keeping the pixels that still fit (top-left aligned); new pixels are
        transparent and the clip is reset to the whole surface. Raises ValueError if the size is too large. A window
        whose surface follows its size (`display.set_follow`) resizes its surface itself."""
        w, h = _size(size)
        code = _L.bk_surface_resize(self._handle, w, h)
        if code == -4:
            raise ValueError("surface too large")
        _check(code)

    def get_width(self):
        """Width in pixels."""
        return self.get_size()[0]

    def get_height(self):
        """Height in pixels."""
        return self.get_size()[1]

    def fill(self, color):
        """Set every pixel (inside the clip, if any) to `color`, replacing what was there (alpha included)."""
        _check(_L.bk_surface_fill(self._handle, _rgba(color)))

    def blit(self, src, dest=(0, 0), area=None, *, scale=None, angle=None, flip=None, pivot=None, alpha=None, tint=None,
             blend=None):
        """Draw `src` (a Surface) onto this one with its top-left corner at `dest`, blending its alpha over what is there. Anything outside the surface or its clip is left out. A surface cannot be blitted onto itself; use `copy()` first.

        With any of the keywords, `dest` may be fractional and the image is transformed (nearest-pixel
        sampling, the same pixels on a GPU `Canvas`): `area` (x, y, width, height) draws only that part of it;
        `pivot` is the point of the drawn part, in its pixels, placed at `dest` and turned about (default its top-left
        corner; `'center'` for the middle); `scale` is a number or an (x, y) pair (scales outside 1/1024..1024 draw
        nothing); `angle` turns it that many degrees clockwise; `flip` is a (flip_x, flip_y) pair of bools; `alpha`
        (0..255) fades it; `tint` (r, g, b[, a]) multiplies every pixel, alpha included (white leaves it unchanged);
        `blend` is 'alpha' (the default) or 'add' (colour times alpha added to what is there, for glows)."""
        if not isinstance(src, Surface):
            raise TypeError("src must be a Surface")
        if src._handle == self._handle:
            raise ValueError("cannot blit a surface onto itself; use copy() first")
        if all(v is None for v in (area, scale, angle, flip, pivot, alpha, tint, blend)):
            x, y = _pt(dest, "dest")
            _check(_L.bk_blit(self._handle, src._handle, x, y))
            return
        x, y, o = _blit_args(src.get_size(), dest, area, scale, angle, flip, pivot, alpha, tint, blend)
        _check(_L.bk_surface_blit_ex(self._handle, src._handle, x, y, ctypes.byref(o)))

    def draw_tiles(self, layer, tileset, camera):
        """Draw the cells of `layer` (a `tiles.TileLayer`) that `camera` (a `camera.Camera`) can see, from `tileset`
        (a `tiles.TileSet` made from a Surface), inside the camera's viewport and this surface's clip. Each frame is
        stretched to fill its cell, with no seams; a hidden layer draws nothing."""
        from . import tiles

        tiles._draw(self, layer, tileset, camera)

    def draw_particles(self, particles, style=None, camera=None):
        """Draw `particles` (a `particles.Emitter`, a `particles.ParticleSet` or a list of `particles.Particle`) in
        order, oldest first, in `style` (a `particles.Style`; solid squares by default), seen through `camera` (a
        `camera.Camera`: world coordinates, drawing kept inside its viewport) or, without one, at their positions as
        pixels. Clipped to this surface's clip."""
        from . import particles as _particles

        _particles._draw(self, particles, style, camera)

    def set_clip(self, rect=None):
        """Limit all drawing on this surface (fill, draw.*, blits, text) to `rect` (x, y, width, height), cut to the surface; `None` removes the limit. Reading pixels is not limited."""
        if rect is None:
            _check(_L.bk_surface_reset_clip(self._handle))
        else:
            _check(_L.bk_surface_set_clip(self._handle, *_rect4(rect)))

    def get_clip(self):
        """The clip rectangle as (x, y, width, height): the whole surface when there is none."""
        return _clip_out(_L.bk_surface_clip, self._handle)

    def copy(self):
        """A new Surface with the same size and pixels."""
        out = Surface(self.get_size())
        out.blit(self)
        return out

    def get_at(self, pos):
        """The (r, g, b, a) of the pixel at `pos`. Raises IndexError if it is outside the surface."""
        x, y = _pt(pos, "pos")
        out = c_uint32()
        code = _L.bk_surface_get_pixel(self._handle, x, y, ctypes.byref(out))
        if code == -4:
            raise IndexError("pixel position out of range")
        _check(code)
        v = out.value
        return ((v >> 24) & 255, (v >> 16) & 255, (v >> 8) & 255, v & 255)

    def set_at(self, pos, color):
        """Draw one pixel, blending `color`'s alpha over it. Positions outside the surface are ignored."""
        x, y = _pt(pos, "pos")
        _check(_L.bk_surface_set_pixel(self._handle, x, y, _rgba(color)))

    def to_bytes(self):
        """The pixels as raw RGBA bytes, row by row from the top-left (width * height * 4 bytes)."""
        w, h = self.get_size()
        n = w * h * 4
        return ctypes.string_at(_L.bk_surface_pixels(self._handle), n) if n else b""


def _floats(points):
    """Points as C takes them, and how many."""
    pts = [(float(x), float(y)) for x, y in points]
    return (c_float * (2 * len(pts)))(*[v for p in pts for v in p]), len(pts)


def _target(t):
    if not hasattr(t, "_polygon"):
        raise TypeError("draw target must be a Surface or a gpu.Canvas")
    return t


class draw:
    """Drawing functions. `width=0` fills; `width>0` draws an outline/stroke.

    The target can be a software `Surface` or a `gpu.Canvas`; the same calls work on both."""

    @staticmethod
    def rect(surf, color, rect, width=0):
        """Draw a rectangle `(x, y, width, height)`. `width=0` fills it; `width>0` draws an outline that many pixels thick, inside the rectangle."""
        t = _target(surf)
        x, y, w, h = (_i(v, "rect") for v in rect)
        c, wd = _rgba(color), _i(width, "width")
        if wd == 0:
            t._rect(x, y, w, h, c)
        elif wd > 0:
            t._rect_outline(x, y, w, h, wd, c)
        else:
            raise ValueError("width must be >= 0")

    @staticmethod
    def line(surf, color, a, b, width=1):
        """Draw a line from `a` to `b`. A `width` of 1 or less gives a one-pixel line; larger gives a thick line. Parts outside the target are clipped."""
        t = _target(surf)
        (x0, y0), (x1, y1) = _pt(a, "a"), _pt(b, "b")
        if not isinstance(width, (int, float)) or isinstance(width, bool) or width != width or width < 0:
            raise ValueError("width must be a non-negative number")
        if width <= 1:
            t._line(x0, y0, x1, y1, _rgba(color))
        else:
            t._line_thick(x0, y0, x1, y1, width, _rgba(color))

    @staticmethod
    def circle(surf, color, center, radius, width=0):
        """Draw a circle with the given centre and radius. `width=0` fills it; `width>0` draws a ring that many pixels thick, inside the radius."""
        t = _target(surf)
        cx, cy = _pt(center, "center")
        r, wd = _i(radius, "radius"), _i(width, "width")
        if wd == 0:
            t._circle(cx, cy, r, _rgba(color))
        elif wd > 0:  # ring: concentric outlines (exact for width 1)
            for k in range(min(wd, max(r, 1))):
                t._circle_outline(cx, cy, r - k, _rgba(color))
        else:
            raise ValueError("width must be >= 0")

    @staticmethod
    def polygon(surf, color, points, width=0):
        """Fill the polygon with vertices `points` (even-odd rule, so concave and self-intersecting shapes work); `width>0` draws its outline instead."""
        t = _target(surf)
        pts = [_pt(p, "points") for p in points]
        wd = _i(width, "width")
        if wd < 0:
            raise ValueError("width must be >= 0")
        if wd == 0:
            flat = (c_int32 * (2 * len(pts)))(*[v for p in pts for v in p])
            t._polygon(flat, len(pts), _rgba(color))
        else:
            for i, a in enumerate(pts):
                draw.line(t, color, a, pts[(i + 1) % len(pts)], wd)

    @staticmethod
    def smooth_polygon(surf, color, points):
        """Fill the shape with the corners `points`, pairs of numbers that may lie between pixels, with smooth edges. Parts that overlap are filled once, holes only where the
        corners go around them the other way (the nonzero rule)."""
        t = _target(surf)
        flat, n = _floats(points)
        t._smooth_polygon(flat, n, _rgba(color))

    @staticmethod
    def smooth_line(surf, color, points, width=1.0, closed=False):
        """Draw a line through `points`, pairs of numbers that may lie between pixels, with smooth edges and round ends and corners; `closed` joins the last point to the
        first. `width` is up to 4,096 pixels."""
        t = _target(surf)
        flat, n = _floats(points)
        t._smooth_line(flat, n, bool(closed), width, _rgba(color))

    @staticmethod
    def smooth_ellipse(surf, color, rect):
        """Fill the ellipse in the rectangle ``(x, y, width, height)``, numbers that may lie between pixels, with smooth edges."""
        x, y, w, h = rect
        _target(surf)._smooth_ellipse(x, y, w, h, _rgba(color))


class image:
    @staticmethod
    def frombytes(data, size):
        """Build a Surface from raw RGBA bytes (len must be w*h*4)."""
        w, h = _size(size)
        data = bytes(data)
        code, handle = _made(_L.bk_surface_from_rgba, w, h, data, len(data))
        if code:
            raise ValueError("data length does not match size, or size too large")
        return Surface._adopt(handle)

    @staticmethod
    def loads(data):
        """Decode PNG or JPEG bytes into a Surface. Raises ValueError if they cannot be decoded."""
        data = bytes(data)
        code, handle = _made(_L.bk_surface_load, data, len(data))
        if code:
            raise ValueError("could not decode image (unsupported, corrupt, or too large)")
        return Surface._adopt(handle)

    @staticmethod
    def load(path):
        """Load a PNG or JPEG file as a Surface. Raises ValueError if it cannot be decoded."""
        with open(path, "rb") as f:
            return image.loads(f.read())

    @staticmethod
    def dumps(surf):
        """Encode as PNG bytes."""
        buf, n = POINTER(c_uint8)(), c_size_t()
        _check(_L.bk_surface_encode_png(surf._handle, ctypes.byref(buf), ctypes.byref(n)))
        try:
            return ctypes.string_at(buf, n.value)
        finally:
            _L.bk_buffer_free(buf, n.value)

    @staticmethod
    def save(surf, path):
        """Save a Surface as a PNG file."""
        data = image.dumps(surf)
        with open(path, "wb") as f:
            f.write(data)


class Font:
    """A TrueType/OpenType font. `Font(path)`, `Font(data=bytes)` or `Font.builtin()`; sizes are in pixels."""

    def __init__(self, path=None, *, data=None):
        if (path is None) == (data is None):
            raise TypeError("pass exactly one of path or data=")
        if data is None:
            with open(path, "rb") as f:
                data = f.read()
        data = bytes(data)
        code, self._h = _made(_L.bk_font_load, data, len(data))
        if code:
            raise ValueError("not a valid font file")

    @classmethod
    def builtin(cls):
        """brightkiln's built-in font, bk_sans (ASCII, Latin-1, Latin Extended-A, Greek, Cyrillic and common symbols): a fresh copy."""
        font = cls.__new__(cls)
        code, font._h = _made(_L.bk_font_builtin)
        if code:
            raise MemoryError("the built-in font could not be made")
        return font

    @staticmethod
    def builtin_data():
        """The built-in font's TrueType file as bytes (save it as a .ttf, or load it with `Font(data=...)`)."""
        n = c_size_t()
        p = _L.bk_font_builtin_data(ctypes.byref(n))
        return ctypes.string_at(p, n.value)

    def __del__(self, _free=_L.bk_font_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @staticmethod
    def _px(size):
        if isinstance(size, bool) or not isinstance(size, (int, float)) or not 1 <= size <= 512:
            raise ValueError("size must be a number in 1..512 pixels")
        return float(size)

    def size(self, text, size):
        """(width, height) in pixels of `text` at `size`."""
        t = text.encode()
        w, h = c_int32(), c_int32()
        _check(_L.bk_font_measure(self._h, t, len(t), self._px(size), ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    def draw(self, surf, text, pos, size, color=(255, 255, 255)):
        """Draw text on a Surface or a gpu.Canvas; both get the same glyphs at the same pixels."""
        hook = getattr(surf, "_font_draw", None)
        if hook is None:
            raise TypeError("draw target must be a Surface or a gpu.Canvas")
        t, (x, y) = text.encode(), _pt(pos, "pos")
        hook(self, t, x, y, self._px(size), _rgba(color))

    def render(self, text, size, color=(255, 255, 255)):
        """Render `text` onto a new transparent Surface just large enough to hold it."""
        w, h = self.size(text, size)
        surf = Surface((max(w, 1), max(h, 1)))
        self.draw(surf, text, (0, 0), size, color)
        return surf


# ------------------------------------------------------------ events / keys
(QUIT, KEYDOWN, KEYUP, MOUSEMOTION, MOUSEBUTTONDOWN, MOUSEBUTTONUP, VIDEORESIZE, MOUSEWHEEL, MOUSEENTER, MOUSELEAVE,
 FOCUSGAINED, FOCUSLOST, TEXTINPUT, DROPFILE) = range(1, 15)
TIMER = 15  # made by the library itself (see Scheduler), not by the window system
# Files dragged over a window (one event per file as the drag comes in), and a drag that left or was given up.
DROPHOVER, DROPCANCEL, DRAGEND = 16, 17, 18

# Modifier keys, as bits of `Event.mods` and the result of `key.get_mods()`. SUPER is the Command key on macOS
# and the Windows key elsewhere.
KMOD_NONE, KMOD_SHIFT, KMOD_CTRL, KMOD_ALT, KMOD_SUPER = 0, 1, 2, 4, 8

# Mouse buttons, as `Event.button` reports them.
BUTTON_LEFT, BUTTON_MIDDLE, BUTTON_RIGHT, BUTTON_BACK, BUTTON_FORWARD = 1, 2, 3, 4, 5

class _Mode(_enum.IntEnum):
    """A mode: equal to C's number (so the old constants and numbers still compare equal), with the word the
    option text writes as its `str` and `word`."""

    @property
    def word(self):
        """The mode's word, as the option text writes it (``"borderless"``)."""
        return self.name.lower()

    def __str__(self):
        return self.word

    @classmethod
    def _arg(cls, v, name):
        """C's number for a member, a number or a word (numbers C does not know are left for C to refuse)."""
        if isinstance(v, str):
            for m in cls:
                if m.word == v:
                    return int(m)
            raise ValueError(f"unknown {name} {v!r}: one of {', '.join(m.word for m in cls)}")
        if isinstance(v, bool) or not isinstance(v, int):
            raise TypeError(f"{name} must be a word ({', '.join(m.word for m in cls)}) or an int")
        if not 0 <= v <= 2**32 - 1:
            raise ValueError(f"{name} must be in 0..{2**32 - 1}")
        return int(v)

    @classmethod
    def _out(cls, v):
        """The member for C's number (an int C gave that Python does not know stays an int)."""
        try:
            return cls(v)
        except ValueError:
            return v


class CursorGrab(_Mode):
    """How `mouse.set_grab` holds the cursor: ``"none"``, ``"confined"`` (it cannot leave the window) or
    ``"locked"`` (it stays put and you read `Event.rel`). `set_grab` takes the word, the member, the number, or a
    bool."""

    NONE = 0
    CONFINED = 1
    LOCKED = 2


GRAB_NONE, GRAB_CONFINED, GRAB_LOCKED = CursorGrab


class CursorShape(_Mode):
    """A mouse cursor's shape, for `set_cursor` on a window (or `mouse.set_cursor`), `ui.Ui.set_widget_cursor` and
    what `ui.Ui.cursor()` reports: ``"arrow"``, ``"text"``, ``"hand"``, ``"crosshair"``, ``"wait"``,
    ``"resize_ew"``, ``"resize_ns"``, ``"resize_nwse"``, ``"resize_nesw"``, ``"move"``, ``"not_allowed"``,
    ``"grab"`` or ``"grabbing"``; ``"auto"`` only takes a UI widget's own cursor away (`ui.Ui.set_widget_cursor`).
    Calls take the word, the member or the number; getters give the member, equal to the number."""

    ARROW = 0
    TEXT = 1
    HAND = 2
    CROSSHAIR = 3
    WAIT = 4
    RESIZE_EW = 5
    RESIZE_NS = 6
    RESIZE_NWSE = 7
    RESIZE_NESW = 8
    MOVE = 9
    NOT_ALLOWED = 10
    GRAB = 11
    GRABBING = 12
    AUTO = 255


# The same shapes as constants.
(CURSOR_ARROW, CURSOR_TEXT, CURSOR_HAND, CURSOR_CROSSHAIR, CURSOR_WAIT, CURSOR_RESIZE_EW, CURSOR_RESIZE_NS,
 CURSOR_RESIZE_NWSE, CURSOR_RESIZE_NESW, CURSOR_MOVE, CURSOR_NOT_ALLOWED, CURSOR_GRAB, CURSOR_GRABBING,
 CURSOR_AUTO) = CursorShape


def _cursor_shape(shape, auto=False):
    """C's number for a cursor shape (a word, a member or a number); `CURSOR_AUTO` only where `auto` allows it."""
    if isinstance(shape, bool) or not isinstance(shape, (int, str)):
        raise TypeError(f"the cursor shape must be a word or a CURSOR_ constant, not {type(shape).__name__}")
    if isinstance(shape, str):
        shape = CursorShape._arg(shape, "cursor shape")
    if shape == CURSOR_AUTO and not auto:
        raise ValueError("CURSOR_AUTO is only for ui.Ui.set_widget_cursor")
    if shape != CURSOR_AUTO and not 0 <= shape <= CURSOR_GRABBING:
        raise ValueError("the cursor shape must be a word or a CURSOR_ constant (0 to 12)")
    return int(shape)


# Scroll distances reported in pixels (touchpads) are divided by this to express them in lines.
WHEEL_PIXELS_PER_LINE = 20.0

from .keys import *  # noqa: E402,F401,F403 - the K_* constants and KEY_NAMES, generated from the library's key table
from .keys import KEY_NAMES  # noqa: E402


class _CEvent(ctypes.Structure):
    _fields_ = [
        ("kind", c_uint32), ("a", c_int32), ("b", c_int32), ("c", c_int32), ("d", c_int32), ("mods", c_uint32),
        ("fx", ctypes.c_float), ("fy", ctypes.c_float), ("text", ctypes.c_char * 512), ("window", c_uint32),
    ]


class _CPointer(ctypes.Structure):
    _fields_ = [
        ("x", c_int32), ("y", c_int32), ("buttons", c_uint32), ("mods", c_uint32),
        ("focused", ctypes.c_bool), ("inside", ctypes.c_bool),
    ]


# Input state and control functions exist once for each kind of window (software and GPU).
_INPUT_SIGS = {
    "key_down": (c_int32, [c_void_p, c_int32]),
    "pressed_keys": (c_int32, [c_void_p, POINTER(c_int32), ctypes.c_size_t, POINTER(c_size_t)]),
    "pointer_state": (c_int32, [c_void_p, POINTER(_CPointer)]),
    "set_key_repeat": (c_int32, [c_void_p, c_int32]),
    "set_cursor_visible": (c_int32, [c_void_p, c_int32]),
    "set_cursor_grab": (c_int32, [c_void_p, c_uint32]),
    "set_cursor": (c_int32, [c_void_p, c_uint32]),
    "cursor": (c_uint32, [c_void_p]),
    "drop_path": (c_int32, [c_void_p, c_uint32, c_void_p, ctypes.c_size_t, POINTER(c_size_t)]),
}
for _prefix in ("bk_display_", "bk_gpu_window_"):
    for _name, (_res, _args) in _INPUT_SIGS.items():
        _fn = getattr(_L, _prefix + _name, None)
        if _fn is not None:
            _fn.restype, _fn.argtypes = _res, _args

# The open windows, oldest first, as (function prefix, handle getter, owner): opening a window registers it,
# closing it forgets it. The `key` and `mouse` functions talk to the main window: `display` while it is open,
# else the oldest window still open.
_windows = []


def _register_window(prefix, get_handle, owner):
    _forget_window(owner)
    _windows.append((prefix, get_handle, owner))


def _forget_window(owner):
    if _windows is None:  # the interpreter is shutting down
        return
    _windows[:] = [w for w in _windows if w[2] is not owner]


def _input_target():
    live = [w for w in _windows if w[1]()]
    live.sort(key=lambda w: w[2] is not display)  # stable: display first, then the oldest
    if not live:
        raise RuntimeError("no window is open: call display.set_mode() or open a Window first")
    return live[0][0], live[0][1]()


def _pointer():
    prefix, handle = _input_target()
    state = _CPointer()
    _check(getattr(_L, prefix + "pointer_state")(handle, ctypes.byref(state)))
    return state


_EVENT_CB = ctypes.CFUNCTYPE(c_int32, c_void_p, POINTER(_CEvent))
_FRAME_CB = ctypes.CFUNCTYPE(c_int32, c_void_p, c_void_p)
_RELEASE_CB = ctypes.CFUNCTYPE(None, c_void_p)


class _CFrameFn(ctypes.Structure):
    _fields_ = [("user", c_void_p), ("frame", _FRAME_CB), ("release", _RELEASE_CB)]


# Frame callbacks handed to the library (`set_on_frame`), by token, until it releases them: ctypes must not free a
# callback the library still holds. Released tokens are forgotten at the next safe point (never inside a call).
_frame_keep = {}
_frame_released = []
_frame_next = [1]
# The error lists of the run() loops running now (innermost last): frame callbacks put their exceptions there.
_run_errors = []


def _on_release(user):
    _frame_released.append(user)


_RELEASE = _RELEASE_CB(_on_release)  # one for every callback, alive for the whole program


def _flush_released():
    while _frame_released:
        _frame_keep.pop(_frame_released.pop(), None)


for _n in ("bk_display_set_on_frame", "bk_gpu_window_set_on_frame"):
    if hasattr(_L, _n):
        getattr(_L, _n).restype = c_int32
        getattr(_L, _n).argtypes = [c_void_p, POINTER(_CFrameFn)]
for _n in ("bk_display_has_on_frame", "bk_gpu_window_has_on_frame"):
    if hasattr(_L, _n):
        getattr(_L, _n).restype = c_int32
        getattr(_L, _n).argtypes = [c_void_p]
if hasattr(_L, "bk_display_run"):
    _L.bk_display_run.restype = c_int32
    _L.bk_display_run.argtypes = [c_void_p, _EVENT_CB, _FRAME_CB, c_void_p, c_uint32]


class Event:
    """An input event from `event.get()` (or a gpu.Window's `events()`).

    `type` says what happened; the other attributes are filled in for the types they belong to and are None
    otherwise. See the reference for which type has which."""

    __slots__ = ("type", "key", "pos", "button", "size", "mods", "text", "rel", "wheel", "precise", "repeat", "scancode", "path", "timer",
                 "window_size", "scale", "window", "index", "taken")

    def __init__(self, type, **kw):
        self.type = type
        for k in self.__slots__[1:]:
            setattr(self, k, kw.get(k))

    def __repr__(self):
        d = {k: getattr(self, k) for k in self.__slots__[1:] if getattr(self, k) is not None}
        return f"<Event {self.type} {d}>"


def _convert(e):
    ev = _convert_kind(e)
    ev.window = int(e.window)  # the id of the window it belongs to (`Window.id`)
    return ev


def _drop_path(e):
    """A dropped or hovered file's full path (a `str`, as `os.fsdecode` gives it): fetched from its window as the
    system's bytes; the event's text (UTF-8, cut to fit) when the window no longer keeps it."""
    raw = bytes(e.text).split(b"\0", 1)[0]
    if e.c > 0:
        for prefix, get_handle, owner in list(_windows):
            h = get_handle()
            if h and owner.id == e.window:
                fn = getattr(_L, prefix + "drop_path")
                try:
                    return os.fsdecode(_text_out(lambda buf, cap, n: fn(h, e.c, buf, cap, n)))
                except BrightkilnError:
                    break  # no longer kept
                break
    return raw.decode("utf-8", "replace")


def _convert_kind(e):
    t, mods = e.kind, e.mods
    if t in (KEYDOWN, KEYUP):
        return Event(t, key=e.a, scancode=e.b if e.b >= 0 else None, repeat=bool(e.c), text=e.text.decode("utf-8", "replace"), mods=mods)
    if t == MOUSEMOTION:
        return Event(t, pos=(e.a, e.b), rel=(e.c, e.d), mods=mods)
    if t in (MOUSEBUTTONDOWN, MOUSEBUTTONUP):
        return Event(t, button=e.a, pos=(e.b, e.c), mods=mods)
    if t == MOUSEWHEEL:
        return Event(t, wheel=(e.fx, e.fy), precise=bool(e.c), pos=(e.a, e.b), mods=mods)
    if t in (MOUSEENTER, MOUSELEAVE):
        return Event(t, pos=(e.a, e.b), mods=mods)
    if t == TEXTINPUT:
        return Event(t, text=e.text.decode("utf-8", "replace"), mods=mods)
    if t in (DROPFILE, DROPHOVER):
        return Event(t, path=_drop_path(e), index=e.a, mods=mods)
    if t == DRAGEND:
        return Event(t, taken=bool(e.a), mods=mods)
    if t == VIDEORESIZE:
        return Event(t, size=(e.a, e.b), window_size=(e.c, e.d), scale=float(e.fx), mods=mods)
    return Event(t, mods=mods)


def _run_loop(native_run, handle, target, on_frame, on_event, fps, window=None):
    """Shared by `display.run` and `gpu.Window.run`: adapt Python callbacks to the native main loop.

    A callback that returns False stops the loop. An exception in a callback (frame callbacks of other windows
    included) stops it too and is re-raised here, once the window system has been left cleanly. Closing `window`
    from a callback stops the loop and closes it afterwards. With no `on_event`, the loop stops when `window` is
    closed, and another window that is closed is closed for good."""
    if isinstance(fps, bool) or not isinstance(fps, int) or fps < 0:
        raise ValueError("fps must be an integer >= 0 (0 means as fast as the display allows)")
    if not callable(on_frame):
        raise TypeError("on_frame must be callable")
    if on_event is not None and not callable(on_event):
        raise TypeError("on_event must be callable or None")
    errors = []

    def go_on(keep):
        return 0 if not keep or (window is not None and window._close_requested) else 1

    def default_event(e):
        if e.type != QUIT:
            return True
        if window is None or e.window == window.id:
            return False
        for _p, _g, owner in list(_windows):
            if owner is not window and owner.id == e.window:
                owner.close()
        return True

    def on_native_event(_user, raw):
        try:
            e = _convert(raw.contents)
            if on_event is None:
                return go_on(default_event(e))
            return go_on(on_event(e) is not False)
        except BaseException as exc:  # noqa: BLE001 - must not unwind into native code
            errors.append(exc)
            return 0

    def on_native_frame(_user, _window):
        try:
            timer.update()  # once per frame, before your drawing
            for e in timer.take_events():
                if on_event is not None and on_event(e) is False:
                    return 0
            return go_on(on_frame(target) is not False)
        except BaseException as exc:  # noqa: BLE001
            errors.append(exc)
            return 0

    ev_cb, fr_cb = _EVENT_CB(on_native_event), _FRAME_CB(on_native_frame)  # kept alive for the whole call
    _run_errors.append(errors)
    if window is not None:
        window._in_run, window._close_requested = True, False
    try:
        code = native_run(handle, ev_cb, fr_cb, None, fps)
    finally:
        _run_errors.remove(errors)
        if window is not None:
            window._in_run = False
            if window._close_requested:
                window._close_requested = False
                window.close()
        _flush_released()
    if errors:
        raise errors[0]
    _check_window(code)


class _CWindowOptions(ctypes.Structure):
    _fields_ = [
        ("width", c_uint32), ("height", c_uint32), ("surface", c_uint32), ("high_dpi", c_int32), ("resizable", c_int32),
        ("min_width", c_uint32), ("min_height", c_uint32), ("max_width", c_uint32), ("max_height", c_uint32),
        ("window_mode", c_uint32), ("vsync", c_uint32),
    ]


class _CVideoMode(ctypes.Structure):
    _fields_ = [("width", c_uint32), ("height", c_uint32), ("bit_depth", c_uint32), ("refresh_millihertz", c_uint32)]


class _CMonitorInfo(ctypes.Structure):
    _fields_ = [("x", c_int32), ("y", c_int32), ("width", c_uint32), ("height", c_uint32),
                ("refresh_millihertz", c_uint32), ("scale", ctypes.c_double)]


class WindowMode(_Mode):
    """A window's mode (`display.set_mode`'s and `gpu.Window`'s `window_mode`, `set_window_mode`,
    `get_window_mode`): ``"windowed"``, ``"borderless"`` (fullscreen at the monitor's own video mode),
    ``"maximized"`` or ``"exclusive"`` (fullscreen at a chosen video mode). Calls take the word, the member or the
    number; getters give the member, equal to the number."""

    WINDOWED = 0
    BORDERLESS = 1
    MAXIMIZED = 2
    EXCLUSIVE = 3


class VsyncMode(_Mode):
    """How a GPU window presents frames (`vsync`, `gpu.Window.set_vsync`): ``"fifo"``, ``"mailbox"`` or
    ``"immediate"``. Calls take the word, the member or the number; getters give the member, equal to the
    number."""

    FIFO = 0
    MAILBOX = 1
    IMMEDIATE = 2


WINDOWED, BORDERLESS, MAXIMIZED, EXCLUSIVE = WindowMode

VideoMode = _namedtuple("VideoMode", "size bit_depth refresh_millihertz")
VideoMode.__doc__ = """One of a monitor's video modes, for exclusive fullscreen: `size` (width, height) in screen pixels,
`bit_depth` in bits per pixel and `refresh_millihertz` in thousandths of a hertz (59940 is 59.94 Hz)."""
Monitor = _namedtuple("Monitor", "name position size refresh_millihertz scale")
Monitor.__doc__ = """A monitor: its `name` ("" if the system gives none), `position` (x, y) on the desktop and `size`
(width, height) in screen pixels, its current `refresh_millihertz` (0 if unknown) and its `scale` factor."""


_DISPLAY_SIGS = {
    "bk_display_open_ex": (c_int32, [POINTER(_CWindowOptions), ctypes.c_char_p, ctypes.c_size_t, POINTER(_P)]),
    "bk_display_surface_mode": (c_int32, [_P]),
    "bk_display_high_dpi": (c_int32, [_P]),
    "bk_display_set_surface_mode": (c_int32, [_P, c_uint32, c_int32]),
    "bk_display_scale_factor": (c_int32, [_P, POINTER(ctypes.c_double)]),
    "bk_display_window_size": (c_int32, [_P, POINTER(c_uint32), POINTER(c_uint32)]),
    "bk_display_set_resizable": (c_int32, [_P, c_int32]),
    "bk_display_set_min_size": (c_int32, [_P, c_uint32, c_uint32]),
    "bk_display_set_max_size": (c_int32, [_P, c_uint32, c_uint32]),
}
for _dp in ("bk_display_", "bk_gpu_window_"):
    _DISPLAY_SIGS.update({
        _dp + "window_mode": (c_int32, [_P]),
        _dp + "set_window_mode": (c_int32, [_P, c_uint32, c_int32, POINTER(_CVideoMode)]),
        _dp + "window_mode_changing": (c_int32, [_P]),
        _dp + "monitor_count": (c_int32, [_P]),
        _dp + "current_monitor": (c_int32, [_P, POINTER(c_uint32)]),
        _dp + "monitor_info": (c_int32, [_P, c_uint32, POINTER(_CMonitorInfo)]),
        _dp + "monitor_profile": (c_int32, [_P, c_uint32, POINTER(POINTER(c_uint8)), POINTER(c_size_t)]),
        _dp + "drag_files": (c_int32, [_P, POINTER(ctypes.c_char_p), POINTER(c_size_t), c_size_t]),
        _dp + "pixel_profile": (c_int32, [_P, POINTER(ctypes.c_void_p)]),
        _dp + "monitor_name": (c_int32, [_P, c_uint32, ctypes.c_void_p, ctypes.c_size_t, POINTER(c_size_t)]),
        _dp + "video_modes": (c_int32, [_P, c_uint32, POINTER(_CVideoMode), ctypes.c_size_t, POINTER(c_size_t)]),
    })
for _dn in ("surface_mode", "high_dpi", "set_surface_mode", "scale_factor", "window_size", "set_resizable",
            "set_min_size", "set_max_size"):
    _DISPLAY_SIGS["bk_gpu_window_" + _dn] = _DISPLAY_SIGS["bk_display_" + _dn]
_DISPLAY_SIGS["bk_gpu_window_open_ex"] = _DISPLAY_SIGS["bk_display_open_ex"]
_DISPLAY_SIGS["bk_gpu_window_open_shared"] = (
    c_int32, [POINTER(_CWindowOptions), ctypes.c_char_p, ctypes.c_size_t, _P, POINTER(_P)])
_DISPLAY_SIGS["bk_display_window_id"] = _DISPLAY_SIGS["bk_gpu_window_id"] = (c_uint32, [_P])
for _dn, (_dr, _da) in _DISPLAY_SIGS.items():
    _dfn = getattr(_L, _dn, None)
    if _dfn is not None:
        _dfn.restype, _dfn.argtypes = _dr, _da


def _flag(v, name):
    if not isinstance(v, bool):
        raise TypeError(f"{name} must be True or False")
    return v


def _limit(size):
    """A window size limit: None for none, else (width, height) where 0 on a side means no limit there."""
    return (0, 0) if size is None else _size(size)


def _check_limits(lo, hi):
    if (hi[0] and lo[0] > hi[0]) or (hi[1] and lo[1] > hi[1]):
        raise ValueError("the minimum size is larger than the maximum size")


_ERR_INVALID = -4


def _choice(v, name, top):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int")
    if not 0 <= v <= top:
        raise ValueError(f"{name} must be in 0..{top}")
    return v


_L.bk_window_options.argtypes = [c_uint32, c_uint32]
_L.bk_window_options.restype = _CWindowOptions
_L.bk_window_options_check.argtypes = [POINTER(_CWindowOptions)]
_L.bk_window_options_check.restype = c_int32
_L.bk_window_options_from_text.argtypes = [c_char_p, c_size_t, POINTER(_CWindowOptions)]
_L.bk_window_options_from_text.restype = c_int32
_L.bk_window_options_to_text.argtypes = [POINTER(_CWindowOptions), c_char_p, c_size_t, POINTER(c_size_t)]
_L.bk_window_options_to_text.restype = c_int32
# The window keywords' defaults are C's (`bk_window_options`).
_WD = _L.bk_window_options(1, 1)
_DEF_FOLLOW, _DEF_HIGH_DPI, _DEF_RESIZABLE = _WD.surface == 1, _WD.high_dpi == 1, _WD.resizable == 1
_DEF_WINDOW_MODE, _DEF_VSYNC = WindowMode(_WD.window_mode), VsyncMode(_WD.vsync)


def _window_options(size, follow, high_dpi, resizable, min_size, max_size, window_mode, vsync=_DEF_VSYNC):
    """The C window options for `display.set_mode` / `gpu.Window`, checked by C (`bk_window_options_check`:
    ValueError with its reason) after Python's type checks (TypeError)."""
    w, h = _size(size)
    opts = _L.bk_window_options(w, h)
    opts.surface = 1 if _flag(follow, "follow") else 0
    opts.high_dpi, opts.resizable = int(_flag(high_dpi, "high_dpi")), int(_flag(resizable, "resizable"))
    lo, hi = _limit(min_size), _limit(max_size)
    (opts.min_width, opts.min_height), (opts.max_width, opts.max_height) = lo, hi
    opts.window_mode = WindowMode._arg(window_mode, "window_mode")
    opts.vsync = VsyncMode._arg(vsync, "vsync")
    if _L.bk_window_options_check(ctypes.byref(opts)) != 0:
        raise ValueError(_last_error())
    return opts, lo, hi


class WindowOptions(_Options):
    """The window keywords of `display.set_mode`, `Window` and `gpu.Window` as one object, for settings files:
    ``WindowOptions.from_text('{"width": 800, "height": 450, "surface": "follow"}')``, then
    ``display.set_mode(caption="game", **options)``. Attributes: `size` (needed), `follow`, `high_dpi`,
    `resizable`, `min_size`, `max_size` (None: no limit), `window_mode` and `vsync`, with the C API's defaults
    (`bk_window_options`). The text is C's (`bk_window_options_from_text`): `width` and `height`, then `surface`
    (``"fixed"``, ``"follow"``), `high_dpi`, `resizable`, `min_width`, `min_height`, `max_width`, `max_height`,
    `window_mode` (``"windowed"``, ``"borderless"``, ``"maximized"``) and `vsync` (``"fifo"``, ``"mailbox"``,
    ``"immediate"``). The attributes take those words, the numbers or `WindowMode` / `VsyncMode` members, and
    give the members (equal to the numbers; their `str` is the word)."""

    _names = ("size", "follow", "high_dpi", "resizable", "min_size", "max_size", "window_mode", "vsync")
    _always = ("size",)
    _what = "window"
    _ctype = _CWindowOptions

    def __init__(self, size, **kw):
        super().__init__(size=size, **kw)

    def __setattr__(self, k, v):
        # Modes are kept as members, whether given as words, members or numbers.
        if k == "window_mode":
            v = WindowMode._out(WindowMode._arg(v, k))
        elif k == "vsync":
            v = VsyncMode._out(VsyncMode._arg(v, k))
        super().__setattr__(k, v)

    @staticmethod
    def _from_text_fn():
        return _L.bk_window_options_from_text

    @staticmethod
    def _to_text_fn():
        return _L.bk_window_options_to_text

    @staticmethod
    def _default_c(kw):
        w, h = _size(kw.get("size", (1, 1)))
        return _L.bk_window_options(w, h)

    @staticmethod
    def _from_c(o):
        lim = lambda a, b: None if (a, b) == (0, 0) else (a, b)  # noqa: E731
        return {"size": (o.width, o.height), "follow": o.surface == 1, "high_dpi": o.high_dpi == 1,
                "resizable": o.resizable == 1, "min_size": lim(o.min_width, o.min_height),
                "max_size": lim(o.max_width, o.max_height), "window_mode": WindowMode._out(o.window_mode),
                "vsync": VsyncMode._out(o.vsync)}

    def _c(self):
        return _window_options(self.size, self.follow, self.high_dpi, self.resizable, self.min_size, self.max_size,
                               self.window_mode, self.vsync)[0]


class _WindowControls:
    """Size, high-DPI, mode and monitor calls shared by `display` and `gpu.Window` (`_pfx` names the C calls)."""

    _pfx = "bk_display_"

    def _c(self, name):
        return getattr(_L, self._pfx + name)

    @property
    def id(self):
        """The window's id: the `window` attribute of its events (from 1, never reused while the program runs;
        software and GPU windows share the numbering); 0 while it is not open."""
        h = getattr(self, "_h", None)
        if not h:
            return 0
        fn = _L.bk_display_window_id if self._pfx == "bk_display_" else _L.bk_gpu_window_id
        return int(fn(h))

    _in_run = _close_requested = False

    def set_on_frame(self, on_frame):
        """Have every `run()` loop draw this window too, whichever window runs it: when a frame is due,
        `on_frame(surface)` (a `gpu.Window` passes its canvas) is called and the loop presents the result; return
        False to stop the loop (an exception stops it too and is raised from `run()`). The window's events then go
        to the loop's `on_event` (their `window` is this window's id) instead of `events()`. A hidden, minimised
        or covered window is not drawn meanwhile, so keep game logic in the main frame callback. With no
        `on_event`, closing this window closes it. `None` takes the callback away. Outside a loop nothing
        changes: poll and flip the window as usual. The window keeps `on_frame` until it is replaced, taken away
        or the window closes."""
        if on_frame is not None and not callable(on_frame):
            raise TypeError("on_frame must be callable or None")
        h = self._need()
        _flush_released()
        native_set = self._c("set_on_frame")
        if on_frame is None:
            _check_window(native_set(h, None))
            return
        target = self._frame_target()

        def native(_user, _window):
            try:
                return 0 if on_frame(target) is False else 1
            except BaseException as exc:  # noqa: BLE001 - must not unwind into native code
                if _run_errors:
                    _run_errors[-1].append(exc)
                return 0

        token, cb = _frame_next[0], _FRAME_CB(native)
        _frame_next[0] += 1
        _frame_keep[token] = cb
        code = native_set(h, ctypes.byref(_CFrameFn(token, cb, _RELEASE)))
        if code < 0:
            _frame_keep.pop(token, None)
            _check_window(code)

    def has_on_frame(self):
        """True while the window has a frame callback (`set_on_frame`); False once it is closed."""
        h = getattr(self, "_h", None)
        return bool(h) and bool(self._c("has_on_frame")(h))

    def _pointer_state(self):
        state = _CPointer()
        _check_window(self._c("pointer_state")(self._need(), ctypes.byref(state)))
        return state

    def has_focus(self):
        """True while the window has the keyboard focus (as of the last event you were given)."""
        return bool(self._pointer_state().focused)

    def is_key_down(self, code):
        """True while the key with this code (a `K_` constant) is held in this window (as of its last event)."""
        r = self._c("key_down")(self._need(), int(code))
        if r < 0:
            _check_window(r)
        return r == 1

    def get_pressed_keys(self):
        """A frozenset of the codes of the keys held in this window (as of its last event)."""
        fn, h = self._c("pressed_keys"), self._need()
        return frozenset(_list_out(lambda buf, cap, n: fn(h, buf, cap, n), c_int32))

    def get_mouse_pos(self):
        """The pointer's `(x, y)` in this window's surface (or canvas) coordinates, as of its last event."""
        p = self._pointer_state()
        return (p.x, p.y)

    def get_mouse_buttons(self, num_buttons=3):
        """A tuple of booleans, one per mouse button from the left, True while held in this window."""
        buttons = self._pointer_state().buttons
        return tuple(bool(buttons >> i & 1) for i in range(num_buttons))

    def mouse_in_window(self):
        """True while the pointer is over this window."""
        return bool(self._pointer_state().inside)

    def set_cursor(self, shape):
        """Show the cursor as `shape` (a word such as ``"hand"``, or a `CURSOR_` constant) while it is over this window, for example
        `win.set_cursor(ui.cursor())` once a frame. Cheap to call every frame (the window system is asked only when
        the shape changes); a hidden cursor keeps its shape for when it shows again."""
        shape = _cursor_shape(shape)
        _check_window(self._c("set_cursor")(self._need(), shape))

    def get_cursor(self):
        """The cursor shape set for this window (`CURSOR_ARROW` until `set_cursor`)."""
        return CursorShape._out(int(self._c("cursor")(self._need())))

    def get_follow(self):
        """True if the drawing surface (a GPU window's canvas) follows the window's size (see `set_follow`)."""
        m = self._c("surface_mode")(self._need())
        if m < 0:
            _check_window(m)
        return m == 1

    def set_follow(self, follow, high_dpi=True):
        """Make the drawing surface (a GPU window's canvas) follow the window's size (True) or keep its size and
        be scaled to fit (False). Following resizes it at once (in screen pixels with `high_dpi`, else logical
        pixels; the top-left pixels are kept) and queues a `VIDEORESIZE` event with its size; turning it off keeps
        the current size. The Surface or Canvas object stays the same."""
        h = self._need()
        _check_window(self._c("set_surface_mode")(h, 1 if _flag(follow, "follow") else 0, int(_flag(high_dpi, "high_dpi"))))

    def get_scale(self):
        """The window's scale factor: screen pixels per logical pixel (2.0 on most high-DPI screens). A UI drawn
        on a following high-DPI surface looks right at this scale (`Ui.scale`)."""
        v = ctypes.c_double()
        _check_window(self._c("scale_factor")(self._need(), ctypes.byref(v)))
        return v.value

    def get_window_size(self):
        """The window's size in screen pixels, (width, height)."""
        w, h = c_uint32(), c_uint32()
        _check_window(self._c("window_size")(self._need(), ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    def set_resizable(self, resizable):
        """Let the user resize the window (True) or not."""
        h = self._need()
        _check_window(self._c("set_resizable")(h, int(_flag(resizable, "resizable"))))

    def set_min_size(self, size):
        """The smallest size the user can make the window, in logical pixels (None, or 0 on a side, for no limit).
        Raises ValueError if it is larger than the maximum."""
        h = self._need()
        lo = _limit(size)
        _check_limits(lo, self._max)
        _check_window(self._c("set_min_size")(h, *lo))
        self._min = lo

    def set_max_size(self, size):
        """The largest size the user can make the window, in logical pixels (None, or 0 on a side, for no limit).
        Raises ValueError if it is smaller than the minimum."""
        h = self._need()
        hi = _limit(size)
        _check_limits(self._min, hi)
        _check_window(self._c("set_max_size")(h, *hi))
        self._max = hi

    def get_window_mode(self):
        """The window's mode now, a `WindowMode` (``WindowMode.BORDERLESS``: equal to `BORDERLESS`, its `str`
        ``"borderless"``), as the system reports it (the user may have changed it)."""
        m = self._c("window_mode")(self._need())
        if m < 0:
            _check_window(m)
        return WindowMode._out(m)

    def set_window_mode(self, mode, monitor=None, video_mode=None):
        """Change the window's mode: ``"windowed"``, ``"borderless"`` (fullscreen at the monitor's own video
        mode), ``"maximized"`` or ``"exclusive"`` (fullscreen at `video_mode`, one of `list_modes(monitor)`), as the
        word, a `WindowMode` or its number (`WINDOWED`, ...). `monitor` is a
        monitor number from `get_monitors()` (None: the window's own). Raises ValueError for an unknown mode,
        monitor or video mode. A `VIDEORESIZE` event follows once the window's size has changed. A change asked for
        while an earlier one is still under way waits until the window has settled (`is_mode_changing`)."""
        h = self._need()
        mode = WindowMode._arg(mode, "mode")
        _choice(mode, "mode", EXCLUSIVE)
        mon = -1 if monitor is None else _choice(monitor, "monitor", 2**31 - 1)
        vm = None
        if video_mode is not None:
            if not isinstance(video_mode, VideoMode):
                raise TypeError("video_mode must be a VideoMode from list_modes()")
            (w, ht), depth, rate = video_mode
            vm = ctypes.byref(_CVideoMode(*_size((w, ht)), int(depth), int(rate)))
        elif mode == EXCLUSIVE:
            raise ValueError("exclusive fullscreen needs a video mode")
        r = self._c("set_window_mode")(h, mode, mon, vm)
        if r == _ERR_INVALID:
            raise ValueError(_last_error())
        _check_window(r)

    def is_mode_changing(self):
        """True while a mode change from `set_window_mode` is still under way or waiting for an earlier one to finish
        (the window ends in the mode asked for last); False once it is done, and for a closed window."""
        h = getattr(self, "_h", None)
        return bool(h) and bool(self._c("window_mode_changing")(h))

    def get_monitors(self):
        """The monitors as a list of `Monitor`, numbered by their place in it (the order the system lists them)."""
        h, out = self._need(), []
        n = self._c("monitor_count")(h)
        if n < 0:
            _check_window(n)
        for i in range(n):
            info = _CMonitorInfo()
            if self._c("monitor_info")(h, i, ctypes.byref(info)) != 0:
                continue  # unplugged since counting
            try:
                name = _text_out(lambda buf, cap, n, i=i: self._c("monitor_name")(h, i, buf, cap, n)).decode(
                    "utf-8", "replace")
            except BrightkilnError:
                continue  # unplugged since counting
            out.append(Monitor(name, (info.x, info.y), (info.width, info.height), info.refresh_millihertz,
                               info.scale))
        return out

    def drag_files(self, paths):
        """Drags files (a list of paths) out of the window to another program: call it while the left button is held,
        when a press on what stands for them becomes a drag. The program they are dropped on is offered a copy, never
        to move them. `MOUSEBUTTONUP` and `DRAGEND` (its `taken`: whether a program took them) tell the end; on
        Windows the call returns only then, on macOS and X11 at once. `WindowError` with the button up (kind
        ``"invalid"``), for a file that is not there (``"io"``) and on Wayland (``"unsupported"``)."""
        if isinstance(paths, (str, bytes)) or hasattr(paths, "__fspath__"):
            raise TypeError("drag_files takes a list of paths")
        from ._paths import fspath
        b = [fspath(p) for p in paths]
        n = len(b)
        arr, lens = (ctypes.c_char_p * max(n, 1))(*b), (c_size_t * max(n, 1))(*[len(p) for p in b])
        _check_window(self._c("drag_files")(self._need(), arr, lens, n))

    def get_monitor_profile(self, monitor=None):
        """Monitor `monitor`'s colour profile as the system keeps it (None: the window's own monitor): its ICC bytes
        (`imaging.Profile.parse` reads them), or None when the system has none."""
        i = self.get_current_monitor() if monitor is None else _choice(monitor, "monitor", 2**31 - 1)
        if i is None:
            return None
        p, n = POINTER(c_uint8)(), c_size_t()
        _check_window(self._c("monitor_profile")(self._need(), i, ctypes.byref(p), ctypes.byref(n)))
        if not p:
            return None
        try:
            return ctypes.string_at(p, n.value)
        finally:
            _L.bk_buffer_free(p, n)

    def get_pixel_profile(self):
        """The `imaging.Profile` this window's pixels are shown in: convert colours to it, or give it to a canvas view
        (`imaging.View.display_profile`), and they look right on the screen the window is on. sRGB for a software
        window on macOS, where the system matches its pixels to the screen itself; else the monitor's. None when the
        system has none (take it as sRGB). `WindowError` (kind ``"unsupported"``) when it is one brightkiln cannot
        convert to. It changes with the window's monitor: ask now and then."""
        from .imaging import Profile
        p = c_void_p()
        _check_window(self._c("pixel_profile")(self._need(), ctypes.byref(p)))
        return Profile._adopt(p.value) if p.value else None

    def get_current_monitor(self):
        """The number of the monitor the window is on (its place in `get_monitors()`), or None if the system does
        not say."""
        v = c_uint32()
        r = self._c("current_monitor")(self._need(), ctypes.byref(v))
        if r == _ERR_INVALID:
            return None
        _check_window(r)
        return v.value

    def list_modes(self, monitor=None):
        """Monitor `monitor`'s video modes for exclusive fullscreen, as a list of `VideoMode`, largest first (then
        highest refresh rate). `monitor` None means the window's own monitor (or the first); [] if there are none
        or no such monitor."""
        h = self._need()
        if monitor is None:
            monitor = self.get_current_monitor() or 0
        i = _choice(monitor, "monitor", 2**31 - 1)
        fn, count = self._c("video_modes"), c_size_t()
        if fn(h, i, None, 0, ctypes.byref(count)) == _ERR_INVALID:
            return []  # no such monitor
        modes = _list_out(lambda buf, cap, n: fn(h, i, buf, cap, n), _CVideoMode)
        return [VideoMode((m.width, m.height), m.bit_depth, m.refresh_millihertz) for m in modes]


_display_close = getattr(_L, "bk_display_close", None)


class Window(_WindowControls):
    """A window showing a software Surface (the GPU twin is `gpu.Window`). Open it on the main thread; any number
    can be open at once. `display` is one too: the main window, opened with `display.set_mode`.

    The keywords are those of `display.set_mode`. Each window has its own events (`events()`; polling any window
    fetches the events of every open window, so none are lost), its own key and pointer state, its own surface
    (`surface`) and its own `flip()`. Its close button gives a `QUIT` event for that window only. Close it with
    `close()` or a ``with`` block."""

    _pfx = "bk_display_"

    def __init__(self, size, caption="brightkiln", *, follow=_DEF_FOLLOW, high_dpi=_DEF_HIGH_DPI,
                 resizable=_DEF_RESIZABLE, min_size=None, max_size=None, window_mode=_DEF_WINDOW_MODE, vsync=_DEF_VSYNC):
        self._h = self.surface = None
        self._min = self._max = (0, 0)
        self._open(size, caption, follow, high_dpi, resizable, min_size, max_size, window_mode, vsync)

    def _open(self, size, caption, follow, high_dpi, resizable, min_size, max_size, window_mode, vsync=_DEF_VSYNC):
        opts, lo, hi = _window_options(size, follow, high_dpi, resizable, min_size, max_size, window_mode, vsync)
        if not hasattr(_L, "bk_display_open_ex"):
            raise RuntimeError("this build of libbrightkiln has no window support")
        title = str(caption).encode()
        code, h = _made(_L.bk_display_open_ex, ctypes.byref(opts), title, len(title))
        if code:
            raise _window_open_error()
        self._h, (self._min, self._max) = h, (lo, hi)
        code, s = _made(_L.bk_display_surface, h)
        _check_window(code)
        self.surface = Surface._borrow(s)
        _register_window("bk_display_", lambda ref=_weakref.ref(self): getattr(ref(), "_h", None), self)
        return self.surface

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        self.close()

    def _frame_target(self):
        return self.surface

    def close(self, _close=_display_close, _forget=_forget_window):
        """Close the window. Its surface becomes unusable. Closing it from a callback of its own `run()` loop
        stops that loop; the window closes when `run()` returns."""
        if self._in_run:
            self._close_requested = True
            return
        surf = getattr(self, "surface", None)
        if surf is not None:
            surf._h = None  # invalidate: the native framebuffer dies with the window
        h, self._h, self.surface = getattr(self, "_h", None), None, None
        _forget(self)
        if h and _close:
            _close(h)

    def _need(self):
        if not self._h:
            raise RuntimeError("the window is closed")
        return self._h

    def get_surface(self):
        """The window's drawing surface (None once it is closed)."""
        return self.surface

    def events(self):
        """This window's pending input events, as a list of `Event` (each with `window` set to this window's id).
        When its queue is empty, the window system is checked once, which also queues other windows' events."""
        out, raw, h = [], _CEvent(), self._need()
        while _L.bk_display_poll(h, ctypes.byref(raw)) == 1:
            out.append(_convert(raw))
        timer.update()  # timers that are due run here, on your thread
        out.extend(timer.take_events())
        return out

    def set_size(self, size):
        """Ask for the window to be resized (logical pixels). The window system may decline. A fixed surface
        keeps its size and is scaled to fit; a following one takes the new size (see `set_follow`)."""
        w, h = _size(size)
        _check_window(_L.bk_display_set_size(self._need(), w, h))

    def run(self, on_frame, on_event=None, fps=60):
        """Run a callback-driven main loop instead of polling.

        `on_frame(surface)` is called whenever a frame is due: draw on `surface`; the loop presents it. Return
        False to stop. `on_event(event)` gets input events; return False to stop (by default the loop stops
        when the window is closed). `fps=0` runs as fast as possible. Frames keep coming while the window is
        being resized, which polling cannot do on macOS. Call from the main thread (`flip()` does nothing
        inside the loop). Windows with a frame callback (`set_on_frame`) are drawn by the loop too and their
        events come to `on_event` (check `event.window`; by default closing one closes it); other windows' events
        wait in their queues (their `events()` returns them). Windows can be opened and closed from the
        callbacks."""
        if not hasattr(_L, "bk_display_run"):
            raise RuntimeError("this build of libbrightkiln has no window support")
        _run_loop(_L.bk_display_run, self._need(), self.surface, on_frame, on_event, fps, window=self)

    def flip(self):
        """Show what you have drawn on the window's surface. Call it once per frame (not needed inside `run()`)."""
        _check_window(_L.bk_display_flip(self._need()))

    update = flip

    def set_caption(self, title):
        """Change the window's title."""
        _check_window(_L.bk_display_set_title(self._need(), str(title).encode()))


def _window_open_error():
    msg = _last_error()
    base = "could not open a window (is a display available?)"
    e = WindowError(f"{base}: {msg}" if msg else base)
    e.kind = "display"
    return e


class _Display(Window):
    """The main software window (`display`): opened with `set_mode`, closed with `quit`."""

    def __init__(self):  # noqa: D107 - not opened until set_mode
        self._h = self.surface = None
        self._min = self._max = (0, 0)

    def set_mode(self, size, caption="brightkiln", *, follow=_DEF_FOLLOW, high_dpi=_DEF_HIGH_DPI,
                 resizable=_DEF_RESIZABLE, min_size=None, max_size=None, window_mode=_DEF_WINDOW_MODE, vsync=_DEF_VSYNC):
        """Open the main window, of `size` (logical pixels), and return its drawing Surface. Calling it again
        replaces it (more windows at once: `Window`).

        By default the surface has the window's opening size and is scaled to fill the window. With `follow=True`
        it takes the window's size instead, whenever the window is resized (a `VIDEORESIZE` event says so):
        in screen pixels with `high_dpi=True` (sharp on high-DPI screens), else in logical pixels. `resizable`
        says whether the user may resize the window; `min_size` / `max_size` limit how far (logical pixels, None
        or 0 on a side for no limit). `window_mode` opens it ``"windowed"``, ``"borderless"`` or ``"maximized"``
        (or `WINDOWED`, `BORDERLESS`, `MAXIMIZED`; exclusive
        fullscreen is chosen once it is open: `set_window_mode`). `vsync` is taken for `gpu.Window`'s sake and checked;
        the software window paces by frame rate. The keywords' defaults are C's (`bk_window_options`), and a
        `WindowOptions` passes them all at once (``**options``). Raises ValueError for a bad size, limits or mode,
        RuntimeError if no window can be opened."""
        _window_options(size, follow, high_dpi, resizable, min_size, max_size, window_mode, vsync)  # check first
        self.quit()
        return self._open(size, caption, follow, high_dpi, resizable, min_size, max_size, window_mode, vsync)

    def _need(self):
        if not self._h:
            raise RuntimeError("call display.set_mode() first")
        return self._h

    def quit(self):
        """Close the window. Its surface becomes unusable."""
        self.close()

    def __del__(self):
        pass  # the module's window lives as long as the program (or until quit)


display = _Display()


class event:
    @staticmethod
    def get():
        """Drain and return the main window's (`display`'s) pending events; another `Window` has its own
        `events()`. Due timers' events are added at the end."""
        out, raw, h = [], _CEvent(), display._need()
        while _L.bk_display_poll(h, ctypes.byref(raw)) == 1:
            out.append(_convert(raw))
        timer.update()  # timers that are due run here, on your thread
        out.extend(timer.take_events())
        return out


class key:
    """Keyboard state. It reflects the events you have been given, so call `event.get()` (or run a `run()`
    loop) every frame; it describes the main window: `display` while it is open, else the oldest open window
    (each window also answers for itself: `Window.is_key_down`)."""

    _by_name = None

    @staticmethod
    def is_down(code):
        """True while the key with this code (a `K_` constant) is held."""
        prefix, handle = _input_target()
        r = getattr(_L, prefix + "key_down")(handle, int(code))
        if r < 0:
            _check(r)
        return r == 1

    @staticmethod
    def get_pressed():
        """A frozenset of the codes of the keys now held."""
        prefix, handle = _input_target()
        fn = getattr(_L, prefix + "pressed_keys")
        return frozenset(_list_out(lambda buf, cap, n: fn(handle, buf, cap, n), c_int32))

    @staticmethod
    def get_mods():
        """The modifier keys now held, as a bit mask of `KMOD_SHIFT`, `KMOD_CTRL`, `KMOD_ALT` and `KMOD_SUPER`."""
        return int(_pointer().mods)

    @staticmethod
    def set_repeat(enabled):
        """Deliver the operating system's auto-repeat for a held key as repeated KEYDOWN events (with
        `repeat` True). Off by default. `TEXTINPUT` events always repeat."""
        prefix, handle = _input_target()
        _check(getattr(_L, prefix + "set_key_repeat")(handle, 1 if enabled else 0))

    @staticmethod
    def name(code):
        """A human-readable name for a key code, such as 'space' or 'left shift'. Unknown codes give
        'unknown key (code)'."""
        return KEY_NAMES.get(code, f"unknown key ({code})")

    @staticmethod
    def code(name):
        """The key code for a name as `key.name` gives it ('left shift') or a constant's name ('K_LSHIFT'),
        ignoring case. Raises ValueError for an unknown name."""
        if key._by_name is None:
            key._by_name = {n.lower(): c for c, n in KEY_NAMES.items()}
            key._by_name.update({n.lower(): v for n, v in globals().items() if n.startswith("K_") and isinstance(v, int)})
        try:
            return key._by_name[str(name).strip().lower()]
        except KeyError:
            raise ValueError(f"unknown key name {name!r}") from None


class mouse:
    """Mouse state and cursor control. State reflects the events you have been given, so call `event.get()`
    (or run a `run()` loop) every frame; it describes the main window: `display` while it is open, else the oldest
    open window (each window also answers for itself: `Window.get_mouse_pos`). Positions are in the
    coordinates of the window's surface (or canvas), however the window is scaled."""

    @staticmethod
    def get_pos():
        """The pointer's `(x, y)` as of the last event you were given."""
        p = _pointer()
        return (p.x, p.y)

    @staticmethod
    def get_pressed(num_buttons=3):
        """A tuple of booleans, one per button from the left (`BUTTON_LEFT`, `BUTTON_MIDDLE`, `BUTTON_RIGHT` by
        default): True while held."""
        buttons = _pointer().buttons
        return tuple(bool(buttons >> i & 1) for i in range(num_buttons))

    @staticmethod
    def is_down(button):
        """True while this mouse button (1 left, 2 middle, 3 right, 4 back, 5 forward) is held."""
        if isinstance(button, bool) or not isinstance(button, int) or not 1 <= button <= 32:
            raise ValueError("button must be an integer from 1 to 32")
        return bool(_pointer().buttons >> (button - 1) & 1)

    @staticmethod
    def in_window():
        """True while the pointer is over the window."""
        return bool(_pointer().inside)

    @staticmethod
    def set_visible(visible):
        """Show or hide the mouse cursor while it is over the window."""
        prefix, handle = _input_target()
        _check(getattr(_L, prefix + "set_cursor_visible")(handle, 1 if visible else 0))

    @staticmethod
    def set_cursor(shape):
        """Show the cursor as `shape` (a word such as ``"hand"``, or a `CURSOR_` constant) while it is over the window. Cheap to call every
        frame; a hidden cursor keeps its shape for when it shows again."""
        shape = _cursor_shape(shape)
        prefix, handle = _input_target()
        _check(getattr(_L, prefix + "set_cursor")(handle, shape))

    @staticmethod
    def get_cursor():
        """The cursor shape set for the window (`CURSOR_ARROW` until `set_cursor`)."""
        prefix, handle = _input_target()
        return CursorShape._out(int(getattr(_L, prefix + "cursor")(handle)))

    @staticmethod
    def set_grab(mode):
        """Grab the cursor: ``"none"`` (`GRAB_NONE`, or False), ``"confined"`` (`GRAB_CONFINED`, or True: it cannot
        leave the window) or ``"locked"`` (`GRAB_LOCKED`: it stays put and you read `Event.rel`). Not every platform
        supports every mode; an unsupported one raises BrightkilnError."""
        mode = CursorGrab._arg(mode, "mode") if isinstance(mode, str) else int(mode)
        if mode not in (GRAB_NONE, GRAB_CONFINED, GRAB_LOCKED):
            raise ValueError("mode must be GRAB_NONE, GRAB_CONFINED or GRAB_LOCKED")
        prefix, handle = _input_target()
        _check(getattr(_L, prefix + "set_cursor_grab")(handle, mode))


# ------------------------------------------------------------ timers
for _name, _res, _args in (
    ("bk_timers_new", c_int32, [c_int32, POINTER(c_void_p)]),
    ("bk_timers_free", c_int32, [c_void_p]),
    ("bk_timers_live_handles", ctypes.c_size_t, []),
    ("bk_timers_add", c_int32, [c_void_p, ctypes.c_uint64, ctypes.c_uint64, POINTER(c_uint32)]),
    ("bk_timers_cancel", c_int32, [c_void_p, c_uint32]),
    ("bk_timers_is_active", c_int32, [c_void_p, c_uint32]),
    ("bk_timers_poll", ctypes.c_size_t, [c_void_p, POINTER(c_uint32), ctypes.c_size_t]),
    ("bk_timers_next_due", ctypes.c_int64, [c_void_p]),
    ("bk_timers_now", ctypes.c_uint64, [c_void_p]),
    ("bk_timers_advance", c_int32, [c_void_p, ctypes.c_uint64]),
    ("bk_timers_count", ctypes.c_size_t, [c_void_p]),
    ("bk_timers_clear", c_int32, [c_void_p]),
):
    _fn = getattr(_L, _name)
    _fn.restype, _fn.argtypes = _res, _args

_U64_MAX = 2**64 - 1


def _milliseconds(ms, what, minimum):
    if isinstance(ms, bool) or not isinstance(ms, (int, float)):
        raise TypeError(f"{what} must be a number of milliseconds")
    if ms != ms or ms in (float("inf"), float("-inf")):
        raise ValueError(f"{what} must be a finite number of milliseconds")
    if ms < minimum:
        raise ValueError(f"{what} must be at least {minimum} ms")
    return min(int(ms), _U64_MAX)


class Timer:
    """A timer made by `Scheduler.after` or `Scheduler.every`. Keep it if you may want to cancel it.

    `interval` is the delay in milliseconds (for a repeating timer, the time between ticks); `repeating` says
    which kind it is; `callback` is the function it calls (None if it posts `TIMER` events instead)."""

    __slots__ = ("_sched", "_id", "callback", "interval", "repeating")

    def __init__(self, sched, timer_id, interval, repeating, callback):
        self._sched, self._id, self.interval, self.repeating, self.callback = sched, timer_id, interval, repeating, callback

    @property
    def active(self):
        """True while the timer is still going to fire (a one-shot timer is not active once it has fired)."""
        return self._sched._is_active(self._id)

    def cancel(self):
        """Stop the timer. Returns True if it was still active. Safe to call from inside any callback."""
        return self._sched._cancel(self._id)

    def __repr__(self):
        kind = "every" if self.repeating else "after"
        return f"<Timer {kind} {self.interval} ms {'active' if self.active else 'done'}>"


class Scheduler:
    """Runs functions, or posts events, after a delay or at a steady rhythm.

    Timers do not run by themselves in the background. They run when you call `update()`, which the default
    scheduler `bk.timer` is given automatically by `event.get()`, `gpu.Window.events()` and every frame of a `run()`
    loop. So a timer's function runs on your own thread, between your own frames, and never needs locking. Its
    precision is that of your loop: a 60 fps loop checks about every 16 ms.

    `Scheduler(manual=True)` makes a scheduler whose clock only moves when you call `advance(ms)`: for tests and
    for simulations that should run at any speed."""

    def __init__(self, manual=False):
        code, self._h = _made(_L.bk_timers_new, 1 if manual else 0)
        if code:
            raise MemoryError("could not create a timer scheduler")
        self._manual = bool(manual)
        self._timers = {}  # id -> Timer, for the timers that are active
        self._events = []  # TIMER events waiting to be taken

    def __del__(self, _free=_L.bk_timers_free):
        h, self._h = getattr(self, "_h", None), None
        if h and _free:
            _free(h)

    def __len__(self):
        return int(_L.bk_timers_count(self._h))

    def _add(self, delay, repeat, callback, interval, repeating):
        if callback is not None and not callable(callback):
            raise TypeError("callback must be callable, or None to receive TIMER events instead")
        out = c_uint32()
        _check(_L.bk_timers_add(self._h, delay, repeat, ctypes.byref(out)))
        t = Timer(self, out.value, interval, repeating, callback)
        self._timers[out.value] = t
        return t

    def after(self, ms, callback=None):
        """Call `callback()` once, `ms` milliseconds from now, and return the Timer. With no callback, a `TIMER`
        event (its `timer` attribute is this Timer) is delivered to your event handling instead."""
        ms = _milliseconds(ms, "ms", 0)
        return self._add(ms, 0, callback, ms, False)

    def every(self, ms, callback=None):
        """Call `callback()` every `ms` milliseconds (at least 1), starting `ms` from now, and return the Timer.
        If the program falls behind, a late tick happens once and the ticks it missed are skipped, so the rhythm
        stays steady and there is never a burst to catch up. With no callback, `TIMER` events are delivered
        instead (at most one is waiting for each timer)."""
        ms = _milliseconds(ms, "ms", 1)
        return self._add(ms, ms, callback, ms, True)

    def update(self):
        """Run every timer that is due, and return how many fired. Timers made by those callbacks wait for the
        next call. If callbacks raise, all the due callbacks still run, and then the first exception is raised."""
        due, buf = [], (c_uint32 * 64)()
        while True:  # collect first, so a callback that makes a timer cannot keep this loop going
            n = _L.bk_timers_poll(self._h, buf, 64)
            due.extend(buf[:n])
            if n < 64:
                break
        fired, errors = 0, []
        for timer_id in due:
            t = self._timers.get(timer_id)
            if t is None:  # cancelled by an earlier callback in this batch
                continue
            if not t.repeating:
                del self._timers[timer_id]
            fired += 1
            if t.callback is not None:
                try:
                    t.callback()
                except BaseException as exc:  # noqa: BLE001 - every due callback still runs
                    errors.append(exc)
            elif not any(e.timer is t for e in self._events):
                self._events.append(Event(TIMER, timer=t))
        if errors:
            raise errors[0]
        return fired

    def take_events(self):
        """The `TIMER` events of callback-less timers that have fired since you last took them."""
        out, self._events = self._events, []
        return out

    def cancel_all(self):
        """Cancel every timer."""
        _check(_L.bk_timers_clear(self._h))
        self._timers.clear()
        self._events.clear()

    def advance(self, ms):
        """Move a manual scheduler's clock forward by `ms`. Raises BrightkilnError for a real-time scheduler."""
        _check(_L.bk_timers_advance(self._h, _milliseconds(ms, "ms", 0)))

    def now(self):
        """The scheduler's clock, in milliseconds."""
        return int(_L.bk_timers_now(self._h))

    def next_due(self):
        """Milliseconds until the next timer is due (0 if one is due now), or None if there are no timers."""
        ms = _L.bk_timers_next_due(self._h)
        return None if ms < 0 else int(ms)

    def _is_active(self, timer_id):
        return _L.bk_timers_is_active(self._h, timer_id) == 1

    def _cancel(self, timer_id):
        was = _L.bk_timers_cancel(self._h, timer_id) == 1
        self._timers.pop(timer_id, None)
        self._events[:] = [e for e in self._events if e.timer._id != timer_id]
        return was


timer = Scheduler()  # the default scheduler: event.get() and run() loops keep it going


class Clock:
    def __init__(self):
        self._last = _time.perf_counter()
        self._dt = 0.0

    def tick(self, fps=0):
        """Sleep to cap the frame rate; returns ms since the previous tick."""
        now = _time.perf_counter()
        if fps:
            remaining = 1.0 / fps - (now - self._last)
            if remaining > 0:
                _time.sleep(remaining)
                now = _time.perf_counter()
        self._dt = now - self._last
        self._last = now
        return int(self._dt * 1000)

    def get_fps(self):
        """Frames per second implied by the last two ticks (0 before the second tick)."""
        return 1.0 / self._dt if self._dt else 0.0


class _CSpriteSheet(ctypes.Structure):
    _fields_ = [(n, c_uint32) for n in ("frame_w", "frame_h", "margin", "spacing", "columns", "rows")]


class SpriteSheet:
    """A grid of equal frames on an image, numbered left to right, then top to bottom, from 0.

    `image` is a Surface, a gpu.Image or a (width, height) pair; `frame_size` is (width, height); `margin` is the
    gap round the edges of the image and `spacing` the gap between frames, in pixels. Only whole frames count.
    ``sheet[i]`` is frame i's (x, y, width, height), ready for ``blit(..., area=sheet[i])``; negative numbers count
    from the end, and ``len(sheet)`` is the number of frames."""

    def __init__(self, image, frame_size, margin=0, spacing=0):
        iw, ih = _size(image if isinstance(image, (tuple, list)) else image.get_size())
        fw, fh = _size(frame_size)
        for n, v in (("margin", margin), ("spacing", spacing)):
            if isinstance(v, bool) or not isinstance(v, int) or not 0 <= v <= 2**32 - 1:
                raise ValueError(f"{n} must be an integer in 0..2^32-1")
        m, sp = margin, spacing
        self._c = _CSpriteSheet()
        _check(_L.bk_sprite_sheet_init(ctypes.byref(self._c), iw, ih, fw, fh, m, sp))

    @property
    def columns(self):
        """Frames across the sheet."""
        return self._c.columns

    @property
    def rows(self):
        """Frames down the sheet."""
        return self._c.rows

    @property
    def frame_size(self):
        """(width, height) of each frame."""
        return (self._c.frame_w, self._c.frame_h)

    def __len__(self):
        return self._c.columns * self._c.rows

    def __getitem__(self, index):
        if isinstance(index, bool) or not isinstance(index, int):
            raise TypeError("a frame number must be an integer")
        n = len(self)
        if not -n <= index < n:
            raise IndexError(f"frame {index} is not on the sheet ({n} frames)")
        return _clip_out(lambda h, *out: _L.bk_sprite_sheet_frame(h, index % n, *out), ctypes.byref(self._c))

    def __iter__(self):
        return (self[i] for i in range(len(self)))

    def __repr__(self):
        return f"SpriteSheet({self.columns}x{self.rows} frames of {self._c.frame_w}x{self._c.frame_h})"


_PLAYBACK = {"loop": 0, "once": 1, "pingpong": 2}


class Animation:
    """A sequence of frame numbers (usually SpriteSheet frames), each shown for its own time.

    `frames` is a list of frame numbers (or a SpriteSheet, for all of its frames in order); `frame_time` is the
    seconds each is shown, or a list with one time per frame; `mode` is ``"loop"``, ``"once"`` (stop on the last
    frame) or ``"pingpong"`` (back and forth). Call ``update(dt)`` each frame with the seconds that passed, then
    draw ``sheet[anim.frame]``. Time is kept in whole microseconds, so the same updates always give the same frames."""

    def __init__(self, frames, frame_time=0.1, mode="loop"):
        frames = list(range(len(frames))) if isinstance(frames, SpriteSheet) else list(frames)
        if not frames:
            raise ValueError("an animation needs at least one frame")
        for f in frames:
            if isinstance(f, bool) or not isinstance(f, int) or not 0 <= f <= 2**32 - 1:
                raise ValueError(f"frame numbers must be integers in 0..2^32-1, got {f!r}")
        times = list(frame_time) if isinstance(frame_time, (list, tuple)) else [frame_time] * len(frames)
        if len(times) != len(frames):
            raise ValueError(f"{len(frames)} frames but {len(times)} frame times")
        times = [_f(t, "frame_time") for t in times]
        if mode not in _PLAYBACK:
            raise ValueError(f"mode must be one of {sorted(_PLAYBACK)}, got {mode!r}")
        n = len(frames)
        self.mode = mode
        code, self._h = _made(_L.bk_animation_new, (c_uint32 * n)(*frames), (ctypes.c_double * n)(*times), n,
                              _PLAYBACK[mode])
        if code:
            raise ValueError(f"bad animation: {_last_error()}")

    def __del__(self, _free=_L.bk_animation_free):
        h, self._h = getattr(self, "_h", None), None
        if h and _free:
            _free(h)

    def update(self, dt):
        """Let `dt` seconds pass (negative or non-finite times are ignored); returns the frame to show now."""
        if isinstance(dt, bool) or not isinstance(dt, (int, float)):
            raise TypeError(f"dt must be a number, got {type(dt).__name__}")
        _check(_L.bk_animation_update(self._h, float(dt)))
        return self.frame

    def restart(self):
        """Go back to the start."""
        _check(_L.bk_animation_set_time(self._h, 0.0))

    @property
    def frame(self):
        """The frame number to show now."""
        v = c_uint32()
        _check(_L.bk_animation_frame(self._h, ctypes.byref(v)))
        return v.value

    @property
    def step(self):
        """Which step of the sequence is showing (0 is the first)."""
        v = c_size_t()
        _check(_L.bk_animation_step(self._h, ctypes.byref(v)))
        return v.value

    @property
    def time(self):
        """Seconds since the start; set it to jump."""
        v = ctypes.c_double()
        _check(_L.bk_animation_time(self._h, ctypes.byref(v)))
        return v.value

    @time.setter
    def time(self, seconds):
        _check(_L.bk_animation_set_time(self._h, _f(seconds, "time")))

    @property
    def finished(self):
        """True once a "once" animation has played to the end; never for the others."""
        return bool(_L.bk_animation_finished(self._h))


from . import gpu  # noqa: E402  (needs the helpers above)

if hasattr(_L, "bk_mixer_new"):  # a library built without the "audio" feature has no sound
    from . import audio  # noqa: E402
from . import gamepad  # noqa: E402
from . import actions  # noqa: E402

__all__ = [
    "Surface", "Font", "BrightkilnError", "WindowError", "InputError", "InvalidInputError", "Control", "Cancelled", "SpriteSheet", "Animation", "draw", "image", "gpu", "audio", "gamepad", "actions", "display", "event", "Event", "Clock", "key", "mouse",
    "Scheduler", "Timer", "timer", "TIMER",
    "QUIT", "KEYDOWN", "KEYUP", "MOUSEMOTION", "MOUSEBUTTONDOWN", "MOUSEBUTTONUP", "VIDEORESIZE", "MOUSEWHEEL",
    "MOUSEENTER", "MOUSELEAVE", "FOCUSGAINED", "FOCUSLOST", "TEXTINPUT", "DROPFILE",
    "DROPHOVER", "DROPCANCEL", "DRAGEND",
    "CURSOR_ARROW", "CURSOR_TEXT", "CURSOR_HAND", "CURSOR_CROSSHAIR", "CURSOR_WAIT", "CURSOR_RESIZE_EW",
    "CURSOR_RESIZE_NS", "CURSOR_RESIZE_NWSE", "CURSOR_RESIZE_NESW", "CURSOR_MOVE", "CURSOR_NOT_ALLOWED", "CURSOR_GRAB", "CURSOR_GRABBING", "CURSOR_AUTO",
    "KMOD_NONE", "KMOD_SHIFT", "KMOD_CTRL", "KMOD_ALT", "KMOD_SUPER",
    "BUTTON_LEFT", "BUTTON_MIDDLE", "BUTTON_RIGHT", "BUTTON_BACK", "BUTTON_FORWARD",
    "GRAB_NONE", "GRAB_CONFINED", "GRAB_LOCKED", "WHEEL_PIXELS_PER_LINE", "KEY_NAMES",
    "WindowMode", "VsyncMode", "CursorShape", "CursorGrab",
    "WINDOWED", "BORDERLESS", "MAXIMIZED", "EXCLUSIVE", "VideoMode", "Monitor", "BlitOptions", "WindowOptions",
]
from . import collide  # noqa: E402
from . import camera  # noqa: E402
from . import tiles  # noqa: E402
from . import ui  # noqa: E402

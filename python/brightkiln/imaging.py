"""Imaging: rasters in any pixel format, their metadata, and every codec brightkiln has (PNG, JPEG, WebP, TIFF, GIF,
BMP, QOI and the PNM family), with the same results byte for byte as the Rust library. A layer over the C imaging
API (``bk_img_*``).

    from brightkiln import imaging

    pic = imaging.open("photo.jpg")                          # upright, as its EXIF orientation says
    print(pic.raster.size, pic.format, pic.meta.density)
    small = imaging.encode(pic.raster, "webp", lossy={"quality": 80}, meta=pic.meta)
    imaging.save("photo.png", pic.raster, compression="small")

    r = imaging.Raster.new(64, 48, imaging.RGBA8)
    r.fill((1.0, 0.5, 0.0, 1.0))
    with r.edit() as a:                                      # a numpy copy, written back at the end
        a[10:20, :, 3] = 128

Options are keyword arguments named as the keys of brightkiln's option text, the schema batch documents use
(``quality=90``, ``limits={"max_width": 4096}``, ``lossy={"quality": 75}``); a key or value the library refuses
raises `brightkiln.data.DataError` with its line, column and path. Other failures raise `ImagingError`
(`LimitError`, `FormatError`, `ImagingIOError`, `InvalidError`, `Cancelled`).

Pixels: a raster is stored as shared tiles (copying one is cheap), so its pixels are never one block of memory.
`Raster.to_numpy`, `Raster.tobytes` and `Raster.edit` give copies in memory Python owns, and `Raster.from_numpy`
and `Raster.from_bytes` copy in; 16-bit and float samples are in the machine's byte order. numpy is needed only by
the numpy methods.
"""
import ctypes
import json as _json
import os as _os
from collections import namedtuple as _namedtuple
from contextlib import contextmanager as _contextmanager
from ctypes import POINTER, Structure, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint16, c_uint32, c_uint64
from ctypes import c_void_p

from . import BrightkilnError, Surface, _L, _last_error
from .data import DataError, _err_text

__all__ = [
    "PixelFormat", "GREY8", "GREY16", "RGB8", "RGBA8", "RGBA16", "RGBA_F32", "Format", "Raster", "Meta", "Control",
    "Decoded", "ImagingWarning", "Probe", "decode", "open", "encode", "save", "probe", "default_options",
    "normalize_options", "ImagingError", "LimitError", "FormatError", "ImagingIOError", "InvalidError", "Cancelled",
]

# ------------------------------------------------------------------ the C side


class _PixFmt(Structure):
    _fields_ = [("mode", c_uint32), ("depth", c_uint32), ("space", c_uint32)]


class _Rect(Structure):
    _fields_ = [("x", c_uint32), ("y", c_uint32), ("w", c_uint32), ("h", c_uint32)]


class _Decoded(Structure):
    _fields_ = [("raster", c_void_p), ("meta", c_void_p), ("format", c_uint32)]


class _Probe(Structure):
    _fields_ = [("format", c_uint32), ("width", c_uint32), ("height", c_uint32), ("bytes_per_pixel", c_uint32),
                ("animated", c_uint8), ("has_frames", c_uint8), ("frames", c_uint32)]


class _Timestamp(Structure):
    _fields_ = [("year", c_uint16), ("month", c_uint8), ("day", c_uint8), ("hour", c_uint8), ("minute", c_uint8),
                ("second", c_uint8)]


class _Fields(Structure):
    _fields_ = [("orientation", c_uint32), ("has_gamma", c_uint8), ("gamma", c_uint32),
                ("has_chromaticities", c_uint8), ("chromaticities", c_uint32 * 8), ("has_srgb_intent", c_uint8),
                ("srgb_intent", c_uint32), ("has_density", c_uint8), ("density_x", c_uint32),
                ("density_y", c_uint32), ("density_unit", c_uint32), ("has_modified", c_uint8),
                ("modified", _Timestamp), ("has_significant_bits", c_uint8), ("significant_bits", c_uint8 * 4),
                ("background_kind", c_uint32), ("background", c_uint16 * 3)]


_P, _S, _U, _B = c_void_p, c_size_t, c_uint32, c_char_p
_PS, _PU, _PP = POINTER(c_size_t), POINTER(c_uint32), POINTER(c_void_p)
_F, _R = POINTER(_PixFmt), POINTER(_Rect)
_sig = {
    "bk_img_error": [_PU, POINTER(c_uint8), POINTER(c_uint64)],
    "bk_img_warning": [_S, _PU, POINTER(c_uint8), POINTER(c_uint64), _P, _S, _PS],
    "bk_img_options_default": [_U, _U, _P, _S, _PS],
    "bk_img_options_normalize": [_U, _B, _S, _P, _S, _PS],
    "bk_img_format_detect": [_B, _S, _PU],
    "bk_img_format_from_extension": [_B, _S, _PU],
    "bk_img_format_name": [_U, _P, _S, _PS],
    "bk_img_format_key": [_U, _P, _S, _PS],
    "bk_img_format_extension": [_U, _P, _S, _PS],
    "bk_img_format_can_decode": [_U],
    "bk_img_format_can_encode": [_U],
    "bk_img_format_can_animate": [_U],
    "bk_img_control_new": [_PP],
    "bk_img_control_free": [_P],
    "bk_img_control_set_threads": [_P, _S],
    "bk_img_control_threads": [_P, _PS],
    "bk_img_control_cancel": [_P],
    "bk_img_control_reset": [_P],
    "bk_img_control_cancelled": [_P],
    "bk_img_raster_new": [_U, _U, _F, _PP],
    "bk_img_raster_from_bytes": [_U, _U, _F, _P, _S, _S, _PP],
    "bk_img_raster_clone": [_P, _PP],
    "bk_img_raster_free": [_P],
    "bk_img_raster_info": [_P, _PU, _PU, _F],
    "bk_img_raster_byte_size": [_P, POINTER(c_uint64)],
    "bk_img_raster_read": [_P, _R, _F, _P, _S, _S],
    "bk_img_raster_write": [_P, _R, _F, _P, _S, _S],
    "bk_img_raster_get_pixel": [_P, _U, _U, POINTER(c_float)],
    "bk_img_raster_set_pixel": [_P, _U, _U, POINTER(c_float)],
    "bk_img_raster_fill": [_P, POINTER(c_float)],
    "bk_img_raster_palette": [_P, _P, _S, _PS],
    "bk_img_raster_set_palette": [_P, _B, _S],
    "bk_img_raster_convert": [_P, _F, _B, _S, _P, _PP],
    "bk_img_raster_equal": [_P, _P],
    "bk_img_raster_from_surface": [_P, _PP],
    "bk_img_raster_to_surface": [_P, _B, _S, _PP],
    "bk_img_meta_new": [_PP],
    "bk_img_meta_clone": [_P, _PP],
    "bk_img_meta_free": [_P],
    "bk_img_meta_equal": [_P, _P],
    "bk_img_meta_fields": [_P, POINTER(_Fields)],
    "bk_img_meta_set_fields": [_P, POINTER(_Fields)],
    "bk_img_meta_icc": [_P, _P, _S, _PS, _P, _S, _PS],
    "bk_img_meta_set_icc": [_P, _B, _S, _B, _S],
    "bk_img_meta_exif": [_P, _P, _S, _PS],
    "bk_img_meta_set_exif": [_P, _B, _S],
    "bk_img_decode": [_B, _S, _B, _S, _P, POINTER(_Decoded)],
    "bk_img_open": [_B, _S, _B, _S, _P, POINTER(_Decoded)],
    "bk_img_encode": [_P, _P, _B, _S, _P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_save": [_B, _S, _P, _P, _B, _S, _P],
    "bk_img_probe": [_B, _S, POINTER(_Probe)],
}
for _n, _a in _sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
for _n in ("bk_img_warning_count", "bk_img_raster_live_handles", "bk_img_meta_live_handles",
           "bk_img_control_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []

# ------------------------------------------------------------------ errors

_KIND_NAMES = {1: "limit", 2: "format", 3: "io", 4: "invalid", 5: "cancelled"}
_TEXT_KIND = 6
_CODE_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -5: "decode error",
               -7: "not a live handle", -9: "file error", -11: "limit exceeded", -12: "cancelled"}


class ImagingError(BrightkilnError):
    """An imaging call failed. `kind` is ``"limit"``, ``"format"``, ``"io"``, ``"invalid"`` or ``"cancelled"``,
    `message` says why (with ``at byte N`` when it names a place in a file) and `offset` is that byte, or None."""

    def __init__(self, message, kind="invalid", offset=None):
        super().__init__(message)
        self.message, self.kind, self.offset = message, kind, offset


class LimitError(ImagingError):
    """A size or memory limit was exceeded (an image larger than the limits given, say)."""


class FormatError(ImagingError):
    """A file is malformed or uses something brightkiln does not support."""


class ImagingIOError(ImagingError, OSError):
    """Reading or writing a file failed."""


class InvalidError(ImagingError, ValueError):
    """The arguments do not fit (a rectangle outside the image, a raster a format cannot hold, ...)."""


class Cancelled(ImagingError):
    """The work was cancelled through a `Control`."""


_CLASSES = {"limit": LimitError, "format": FormatError, "io": ImagingIOError, "invalid": InvalidError,
            "cancelled": Cancelled}


def _check(code):
    if code >= 0:
        return code
    kind, has, off = c_uint32(), c_uint8(), c_uint64()
    _L.bk_img_error(ctypes.byref(kind), ctypes.byref(has), ctypes.byref(off))
    msg = _last_error()
    if kind.value == _TEXT_KIND:
        line, col, offset = c_uint32(), c_uint32(), c_uint64()
        _L.bk_data_error_position(ctypes.byref(line), ctypes.byref(col), ctypes.byref(offset))
        raise DataError(_err_text(_L.bk_data_error_text), line.value, col.value, offset.value,
                        _err_text(_L.bk_data_error_path))
    name = _KIND_NAMES.get(kind.value)
    if name:
        raise _CLASSES[name](msg, name, off.value if has.value else None)
    raise BrightkilnError(f"brightkiln: {_CODE_NAMES.get(code, 'error')} (code {code}): {msg}")


def _out(fn, *args, guess=256):
    """Calls a (buf, cap, &len) function, growing the buffer until the whole result fits."""
    n = c_size_t()
    cap = guess
    while True:
        buf = ctypes.create_string_buffer(max(cap, 1))
        _check(fn(*args, buf, cap, ctypes.byref(n)))
        if n.value <= cap:
            return buf.raw[:n.value]
        cap = n.value


def _uint(v, name, bits=32):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not 0 <= v < 2**bits:
        raise ValueError(f"{name} must be in 0..2**{bits}-1, not {v}")
    return v


def _text(options):
    """Option text from keyword arguments: JSON with the keys as given (tuples become arrays)."""
    try:
        return _json.dumps(options, allow_nan=False).encode("utf-8")
    except TypeError as e:
        raise TypeError(f"options must be JSON values (numbers, strings, bools, lists and dicts): {e}") from None
    except ValueError as e:
        raise ValueError(f"options must be finite numbers: {e}") from None


def _buffer(data, name="data"):
    """(pointer, length, keep-alive) of a bytes-like object, without copying where ctypes allows."""
    if isinstance(data, bytes):
        return ctypes.cast(c_char_p(data), c_void_p), len(data), data
    try:
        import numpy as _np
    except ImportError:
        _np = None
    if _np is not None and isinstance(data, _np.ndarray):
        a = _np.ascontiguousarray(data)
        return c_void_p(a.ctypes.data), a.nbytes, a
    try:
        m = memoryview(data)
    except TypeError:
        raise TypeError(f"{name} must be bytes-like, not {type(data).__name__}") from None
    if not m.contiguous:
        m = memoryview(m.tobytes())
    m = m.cast("B")
    if m.readonly:
        b = m.tobytes()
        return ctypes.cast(c_char_p(b), c_void_p), len(b), b
    arr = (ctypes.c_char * len(m)).from_buffer(m)
    return ctypes.cast(arr, c_void_p), len(m), (m, arr)


# ------------------------------------------------------------------ pixel formats

_MODES = ("grey", "grey_alpha", "rgb", "rgba", "indexed", "cmyk")
_CHANNELS = (1, 2, 3, 4, 1, 4)
_DEPTHS = ("u8", "u16", "f32")
_DEPTH_BYTES = (1, 2, 4)
_SPACES = ("srgb", "linear")


class PixelFormat(_namedtuple("PixelFormat", "mode depth space")):
    """A pixel layout: `mode` (``"grey"``, ``"grey_alpha"``, ``"rgb"``, ``"rgba"``, ``"indexed"``, ``"cmyk"``),
    `depth` (``"u8"``, ``"u16"``, ``"f32"``) and `space` (``"srgb"`` or ``"linear"``; by default sRGB for 8 and 16
    bits, linear for floats). Indexed pixels are 8-bit. `GREY8`, `RGBA8`, `RGBA_F32` and the others are presets."""

    __slots__ = ()

    def __new__(cls, mode, depth="u8", space=None):
        if mode not in _MODES:
            raise ValueError(f"unknown pixel mode {mode!r} (expected one of {', '.join(_MODES)})")
        if depth not in _DEPTHS:
            raise ValueError(f"unknown sample depth {depth!r} (expected u8, u16 or f32)")
        if space is None:
            space = "linear" if depth == "f32" else "srgb"
        if space not in _SPACES:
            raise ValueError(f"unknown colour space {space!r} (expected srgb or linear)")
        if mode == "indexed" and depth != "u8":
            raise ValueError("indexed pixels use 8-bit depth")
        return super().__new__(cls, mode, depth, space)

    @property
    def channels(self):
        """Samples per pixel (1 for indexed)."""
        return _CHANNELS[_MODES.index(self.mode)]

    @property
    def bytes_per_pixel(self):
        """Bytes per pixel."""
        return self.channels * _DEPTH_BYTES[_DEPTHS.index(self.depth)]

    def _c(self):
        return _PixFmt(_MODES.index(self.mode), _DEPTHS.index(self.depth), _SPACES.index(self.space))

    @classmethod
    def _from_c(cls, f):
        return cls(_MODES[f.mode], _DEPTHS[f.depth], _SPACES[f.space])


GREY8 = PixelFormat("grey", "u8")
GREY16 = PixelFormat("grey", "u16")
RGB8 = PixelFormat("rgb", "u8")
RGBA8 = PixelFormat("rgba", "u8")
RGBA16 = PixelFormat("rgba", "u16")
RGBA_F32 = PixelFormat("rgba", "f32")


def _fmt(f, name="format"):
    if isinstance(f, PixelFormat):
        return f
    raise TypeError(f"{name} must be a PixelFormat (such as imaging.RGBA8), not {type(f).__name__}")


# ------------------------------------------------------------------ formats


class Format:
    """A file format: `Format.PNG`, `Format.JPEG`, ... `name` is its name (``"PNG"``), `key` its option text key
    (``"png"``), `extension` its usual file name extension (``"png"``, ``"jpg"``)."""

    _all = []

    def __init__(self, number):
        self.number = number
        self.name = _out(_L.bk_img_format_name, number).decode()
        self.key = _out(_L.bk_img_format_key, number).decode()
        self.extension = _out(_L.bk_img_format_extension, number).decode()

    def __repr__(self):
        return f"Format.{self.key.upper()}"

    def __str__(self):
        return self.key

    @property
    def can_decode(self):
        """Whether brightkiln reads this format."""
        return bool(_check(_L.bk_img_format_can_decode(self.number)))

    @property
    def can_encode(self):
        """Whether brightkiln writes this format."""
        return bool(_check(_L.bk_img_format_can_encode(self.number)))

    @property
    def can_animate(self):
        """Whether the format holds animations."""
        return bool(_check(_L.bk_img_format_can_animate(self.number)))

    @classmethod
    def all(cls):
        """Every format, in a fixed order."""
        return list(cls._all)

    @classmethod
    def detect(cls, data):
        """The format of a file from its first bytes (16 are enough), or None."""
        p, n, keep = _buffer(data)
        f = c_uint32()
        found = _check(_L.bk_img_format_detect(ctypes.cast(p, c_char_p), n, ctypes.byref(f)))
        return cls._all[f.value - 1] if found else None

    @classmethod
    def from_extension(cls, ext):
        """The format a file name extension stands for (``"png"``, ``".JPG"``; any case), or None."""
        b = str(ext).lstrip(".").encode("utf-8")
        f = c_uint32()
        found = _check(_L.bk_img_format_from_extension(b, len(b), ctypes.byref(f)))
        return cls._all[f.value - 1] if found else None

    @classmethod
    def get(cls, f):
        """A `Format` from itself, its key or name (``"png"``, ``"PNG"``)."""
        if isinstance(f, Format):
            return f
        if isinstance(f, str):
            for g in cls._all:
                if f.lower() == g.key:
                    return g
            raise ValueError(f"unknown image format {f!r} (expected one of {', '.join(g.key for g in cls._all)})")
        raise TypeError(f"format must be a Format or its key, not {type(f).__name__}")


for _i in range(1, 9):
    Format._all.append(Format(_i))
for _f in Format._all:
    setattr(Format, _f.key.upper(), _f)

# ------------------------------------------------------------------ controls


class Control:
    """The settings of long calls, safe to share between threads: `threads` (0, the default: one per core) and a
    cancel flag that any thread may set with `cancel`. Calls given a cancelled control raise `Cancelled` until
    `reset`."""

    def __init__(self, threads=0):
        h = c_void_p()
        _check(_L.bk_img_control_new(ctypes.byref(h)))
        self._h = h.value
        self.threads = threads

    def __del__(self):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _L.bk_img_control_free(h)

    @property
    def threads(self):
        """Threads used by calls given this control (0: one per core). Results never depend on it."""
        n = c_size_t()
        _check(_L.bk_img_control_threads(self._h, ctypes.byref(n)))
        return n.value

    @threads.setter
    def threads(self, n):
        _check(_L.bk_img_control_set_threads(self._h, _uint(n, "threads", 32)))

    def cancel(self):
        """Sets the cancel flag."""
        _check(_L.bk_img_control_cancel(self._h))

    def reset(self):
        """Clears the cancel flag."""
        _check(_L.bk_img_control_reset(self._h))

    @property
    def cancelled(self):
        """Whether the cancel flag is set."""
        return bool(_check(_L.bk_img_control_cancelled(self._h)))


def _ctl(control):
    if control is None:
        return None
    if not isinstance(control, Control):
        raise TypeError(f"control must be an imaging.Control, not {type(control).__name__}")
    return control._h


# ------------------------------------------------------------------ rasters


def _color(c, name="color"):
    try:
        parts = [float(v) for v in c]
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be a (r, g, b[, a]) sequence of numbers") from None
    if len(parts) == 3:
        parts.append(1.0)
    if len(parts) != 4:
        raise ValueError(f"{name} must have 3 or 4 components")
    return (c_float * 4)(*parts)


def _rect(rect, size):
    if rect is None:
        return None, size
    try:
        x, y, w, h = rect
    except (TypeError, ValueError):
        raise TypeError("rect must be an (x, y, width, height) tuple") from None
    r = _Rect(_uint(x, "x"), _uint(y, "y"), _uint(w, "width"), _uint(h, "height"))
    return r, (w, h)


def _numpy():
    try:
        import numpy
    except ImportError:
        raise ImportError("this needs numpy (pip install numpy)") from None
    return numpy


_DTYPES = {"u8": "u1", "u16": "=u2", "f32": "=f4"}


class Raster:
    """An image in any `PixelFormat`. Make one with `Raster.new`, `Raster.from_bytes`, `Raster.from_numpy` or
    `Raster.from_surface`, or get one from `decode` / `open`. Copies (`copy`) are cheap: they share their tiles until
    one is changed. Two rasters are equal when their size, format, palette and every pixel byte are."""

    def __init__(self, *args, **kwargs):
        raise TypeError("make a Raster with Raster.new, from_bytes, from_numpy or from_surface")

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    def __del__(self):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _L.bk_img_raster_free(h)

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("the raster is closed")
        return self._h

    def close(self):
        """Frees the raster now (it is freed when collected otherwise)."""
        h, self._h = self._h, None
        if h:
            _L.bk_img_raster_free(h)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    @classmethod
    def new(cls, width, height, format=RGBA8):
        """A raster of `width` x `height` pixels, all zero (transparent black, or index 0)."""
        h = c_void_p()
        f = _fmt(format)._c()
        _check(_L.bk_img_raster_new(_uint(width, "width"), _uint(height, "height"), ctypes.byref(f), ctypes.byref(h)))
        return cls._adopt(h.value)

    @classmethod
    def from_bytes(cls, width, height, format, data, stride=0):
        """A raster from pixels in `format`: row `i` starts at byte ``i * stride`` of `data` (0: rows packed one
        after another). Any bytes-like object (bytes, bytearray, memoryview, a numpy array) is read in place."""
        f = _fmt(format)._c()
        p, n, keep = _buffer(data)
        h = c_void_p()
        _check(_L.bk_img_raster_from_bytes(_uint(width, "width"), _uint(height, "height"), ctypes.byref(f), p, n,
                                           _uint(stride, "stride", 64), ctypes.byref(h)))
        del keep
        return cls._adopt(h.value)

    @classmethod
    def from_numpy(cls, array, mode=None, space=None):
        """A raster from a numpy array of shape (height, width) or (height, width, channels) and dtype uint8,
        uint16 or float32. The mode follows the channels (1 grey, 2 grey_alpha, 3 rgb, 4 rgba); give `mode` for
        ``"cmyk"`` or ``"indexed"``, and `space` for other than the depth's usual one."""
        np = _numpy()
        a = np.asarray(array)
        depth = {np.dtype("u1"): "u8", np.dtype("=u2"): "u16", np.dtype("=f4"): "f32"}.get(a.dtype.newbyteorder("="))
        if depth is None:
            raise TypeError(f"the array's dtype must be uint8, uint16 or float32, not {a.dtype}")
        if a.ndim == 2:
            a = a[:, :, None]
        if a.ndim != 3:
            raise ValueError(f"the array must have 2 or 3 dimensions, not {a.ndim}")
        c = a.shape[2]
        if mode is None:
            if c not in (1, 2, 3, 4):
                raise ValueError(f"cannot tell the mode of {c} channels: give mode=")
            mode = ("grey", "grey_alpha", "rgb", "rgba")[c - 1]
        f = PixelFormat(mode, depth, space)
        if f.channels != c:
            raise ValueError(f"mode {mode!r} has {f.channels} channels, the array {c}")
        a = np.ascontiguousarray(a, dtype=_DTYPES[depth])
        return cls.from_bytes(a.shape[1], a.shape[0], f, a)

    @classmethod
    def from_surface(cls, surface):
        """A raster holding a copy of a `brightkiln.Surface` (8-bit sRGB RGBA)."""
        if not isinstance(surface, Surface):
            raise TypeError(f"surface must be a brightkiln.Surface, not {type(surface).__name__}")
        h = c_void_p()
        _check(_L.bk_img_raster_from_surface(surface._handle, ctypes.byref(h)))
        return cls._adopt(h.value)

    def _info(self):
        w, h, f = c_uint32(), c_uint32(), _PixFmt()
        _check(_L.bk_img_raster_info(self._handle, ctypes.byref(w), ctypes.byref(h), ctypes.byref(f)))
        return w.value, h.value, PixelFormat._from_c(f)

    @property
    def width(self):
        """Width in pixels."""
        return self._info()[0]

    @property
    def height(self):
        """Height in pixels."""
        return self._info()[1]

    @property
    def size(self):
        """(width, height)."""
        w, h, _ = self._info()
        return w, h

    @property
    def format(self):
        """The `PixelFormat`."""
        return self._info()[2]

    @property
    def byte_size(self):
        """The bytes the pixels take, packed in the raster's own format."""
        n = c_uint64()
        _check(_L.bk_img_raster_byte_size(self._handle, ctypes.byref(n)))
        return n.value

    def __repr__(self):
        if not self._h:
            return "<imaging.Raster closed>"
        w, h, f = self._info()
        return f"<imaging.Raster {w}x{h} {f.mode} {f.depth} {f.space}>"

    def __eq__(self, other):
        if not isinstance(other, Raster):
            return NotImplemented
        return bool(_check(_L.bk_img_raster_equal(self._handle, other._handle)))

    __hash__ = None

    def copy(self):
        """A copy (cheap: tiles are shared until one is changed)."""
        h = c_void_p()
        _check(_L.bk_img_raster_clone(self._handle, ctypes.byref(h)))
        return Raster._adopt(h.value)

    def tobytes(self, format=None, rect=None):
        """The pixels of `rect` (``(x, y, width, height)``; default all), rows packed, in `format` (default the
        raster's own), converted with the default conversion options."""
        w, h, own = self._info()
        f = _fmt(format) if format is not None else own
        r, (rw, rh) = _rect(rect, (w, h))
        n = rw * rh * f.bytes_per_pixel
        buf = ctypes.create_string_buffer(max(n, 1))
        cf = f._c()
        _check(_L.bk_img_raster_read(self._handle, ctypes.byref(r) if r else None, ctypes.byref(cf), buf, n, 0))
        return buf.raw[:n]

    def write(self, data, format=None, rect=None, stride=0):
        """Copies pixels in `format` (default the raster's own) into `rect` (default all): row `i` starts at byte
        ``i * stride`` of `data` (0: packed). Colours written to an indexed raster take the nearest palette entry."""
        w, h, own = self._info()
        f = _fmt(format) if format is not None else own
        r, _ = _rect(rect, (w, h))
        p, n, keep = _buffer(data)
        cf = f._c()
        _check(_L.bk_img_raster_write(self._handle, ctypes.byref(r) if r else None, ctypes.byref(cf), p, n,
                                      _uint(stride, "stride", 64)))
        del keep

    def to_numpy(self, format=None, rect=None):
        """A numpy array (a copy) of `rect` (default all) in `format` (default the raster's own): shape (height,
        width) for one channel, else (height, width, channels); dtype uint8, uint16 or float32."""
        np = _numpy()
        w, h, own = self._info()
        f = _fmt(format) if format is not None else own
        _, (rw, rh) = _rect(rect, (w, h))
        shape = (rh, rw) if f.channels == 1 else (rh, rw, f.channels)
        a = np.empty(shape, dtype=_DTYPES[f.depth])
        r, _ = _rect(rect, (w, h))
        cf = f._c()
        _check(_L.bk_img_raster_read(self._handle, ctypes.byref(r) if r else None, ctypes.byref(cf),
                                     c_void_p(a.ctypes.data), a.nbytes, 0))
        return a

    @_contextmanager
    def edit(self, format=None, rect=None):
        """``with raster.edit() as a:`` gives a numpy copy of `rect` (default all) in `format` (default the
        raster's own) and writes it back when the block ends without an exception."""
        a = self.to_numpy(format, rect)
        yield a
        self.write(a, format, rect)

    def __getitem__(self, xy):
        x, y = xy
        px = (c_float * 4)()
        _check(_L.bk_img_raster_get_pixel(self._handle, _uint(x, "x"), _uint(y, "y"), px))
        return tuple(px)

    def __setitem__(self, xy, color):
        x, y = xy
        _check(_L.bk_img_raster_set_pixel(self._handle, _uint(x, "x"), _uint(y, "y"), _color(color)))

    def get_pixel(self, x, y):
        """One pixel as normalized RGBA floats (0 to 1 for 8 and 16 bits; grey copied to red, green and blue; alpha
        1 where there is none; an indexed pixel's palette colour). Also ``raster[x, y]``."""
        return self[x, y]

    def set_pixel(self, x, y, color):
        """Sets one pixel from normalized RGB or RGBA (grey rasters take Rec. 709 luma, indexed ones the nearest
        palette entry). Also ``raster[x, y] = color``."""
        self[x, y] = color

    def fill(self, color):
        """Sets every pixel to one normalized RGB or RGBA colour."""
        _check(_L.bk_img_raster_fill(self._handle, _color(color)))

    @property
    def palette(self):
        """The palette: a list of (r, g, b, a) byte tuples (empty unless indexed). Set it to a list of up to 256."""
        n = c_size_t()
        _check(_L.bk_img_raster_palette(self._handle, None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(max(n.value * 4, 1))
        _check(_L.bk_img_raster_palette(self._handle, buf, n.value, ctypes.byref(n)))
        raw = buf.raw[:n.value * 4]
        return [tuple(raw[i:i + 4]) for i in range(0, len(raw), 4)]

    @palette.setter
    def palette(self, colors):
        flat = bytearray()
        for c in colors:
            c = tuple(c)
            if len(c) == 3:
                c += (255,)
            if len(c) != 4 or any(isinstance(v, bool) or not isinstance(v, int) or not 0 <= v <= 255 for v in c):
                raise ValueError(f"palette colours are (r, g, b[, a]) of ints 0..255, not {c!r}")
            flat += bytes(c)
        _check(_L.bk_img_raster_set_palette(self._handle, bytes(flat), len(flat) // 4))

    def convert(self, format, control=None, **options):
        """A copy in `format`, converted with the convert step's options (``background=(r, g, b, a)``,
        ``luma_weights``, ``luma_linear``, ``palette=[[r, g, b, a], ...]``, ``dither={"ordered": {"size": 4}}``)."""
        f = _fmt(format)._c()
        t = _text(options) if options else b""
        h = c_void_p()
        _check(_L.bk_img_raster_convert(self._handle, ctypes.byref(f), t, len(t), _ctl(control), ctypes.byref(h)))
        return Raster._adopt(h.value)

    def to_surface(self, **options):
        """A `brightkiln.Surface` of the raster converted to 8-bit sRGB RGBA (conversion options as `convert`)."""
        t = _text(options) if options else b""
        h = c_void_p()
        _check(_L.bk_img_raster_to_surface(self._handle, t, len(t), ctypes.byref(h)))
        return Surface._adopt(h.value)


# ------------------------------------------------------------------ metadata

_INTENTS = ("perceptual", "relative", "saturation", "absolute")
_UNITS = ("unknown", "meter", "inch")
_BACKGROUNDS = (None, "index", "grey", "rgb")


class Meta:
    """An image's metadata. `Meta()` is empty. Each field is a property that reads and writes the library's copy:
    `orientation` (EXIF 1 to 8), `gamma` (times 100 000, or None), `chromaticities` (white, red, green and blue x,
    y as 8 ints times 100 000, or None), `srgb_intent` (``"perceptual"``, ``"relative"``, ``"saturation"``,
    ``"absolute"`` or None), `density` (``(x, y, unit)`` with unit ``"unknown"``, ``"meter"`` or ``"inch"``, or
    None), `modified` (``(year, month, day, hour, minute, second)`` in UTC, or None), `significant_bits` (4 ints,
    or None), `background` (``("index", i)``, ``("grey", g)``, ``("rgb", (r, g, b))`` or None), `icc` (``(name,
    bytes)`` or None) and `exif` (bytes or None)."""

    def __init__(self):
        h = c_void_p()
        _check(_L.bk_img_meta_new(ctypes.byref(h)))
        self._h = h.value

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    def __del__(self):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _L.bk_img_meta_free(h)

    def copy(self):
        """A copy."""
        h = c_void_p()
        _check(_L.bk_img_meta_clone(self._h, ctypes.byref(h)))
        return Meta._adopt(h.value)

    def __eq__(self, other):
        if not isinstance(other, Meta):
            return NotImplemented
        return bool(_check(_L.bk_img_meta_equal(self._h, other._h)))

    __hash__ = None

    def _get(self):
        f = _Fields()
        _check(_L.bk_img_meta_fields(self._h, ctypes.byref(f)))
        return f

    def _set(self, change):
        f = self._get()
        change(f)
        _check(_L.bk_img_meta_set_fields(self._h, ctypes.byref(f)))

    def __repr__(self):
        parts = [f"orientation={self.orientation}"]
        for k in ("gamma", "chromaticities", "srgb_intent", "density", "modified", "significant_bits", "background"):
            v = getattr(self, k)
            if v is not None:
                parts.append(f"{k}={v!r}")
        if self.icc is not None:
            parts.append(f"icc=({self.icc[0]!r}, {len(self.icc[1])} bytes)")
        if self.exif is not None:
            parts.append(f"exif={len(self.exif)} bytes")
        return f"<imaging.Meta {' '.join(parts)}>"

    @property
    def orientation(self):
        """The EXIF orientation, 1 (normal) to 8."""
        return self._get().orientation

    @orientation.setter
    def orientation(self, v):
        v = _uint(v, "orientation")
        self._set(lambda f: setattr(f, "orientation", v))

    @property
    def gamma(self):
        """Gamma times 100 000 (PNG's gAMA), or None."""
        f = self._get()
        return f.gamma if f.has_gamma else None

    @gamma.setter
    def gamma(self, v):
        g = 0 if v is None else _uint(v, "gamma")

        def change(f):
            f.has_gamma, f.gamma = int(v is not None), g
        self._set(change)

    @property
    def chromaticities(self):
        """White, red, green and blue points as (wx, wy, rx, ry, gx, gy, bx, by), each times 100 000, or None."""
        f = self._get()
        return tuple(f.chromaticities) if f.has_chromaticities else None

    @chromaticities.setter
    def chromaticities(self, v):
        vals = [0] * 8 if v is None else [_uint(x, "chromaticity") for x in v]
        if len(vals) != 8:
            raise ValueError("chromaticities are 8 numbers: white, red, green and blue x and y")

        def change(f):
            f.has_chromaticities = int(v is not None)
            f.chromaticities[:] = vals
        self._set(change)

    @property
    def srgb_intent(self):
        """The sRGB rendering intent, or None."""
        f = self._get()
        return _INTENTS[f.srgb_intent] if f.has_srgb_intent else None

    @srgb_intent.setter
    def srgb_intent(self, v):
        if v is not None and v not in _INTENTS:
            raise ValueError(f"unknown rendering intent {v!r} (expected one of {', '.join(_INTENTS)})")

        def change(f):
            f.has_srgb_intent, f.srgb_intent = int(v is not None), 0 if v is None else _INTENTS.index(v)
        self._set(change)

    @property
    def density(self):
        """(x, y, unit): pixels per unit, the unit ``"unknown"`` (aspect only), ``"meter"`` or ``"inch"``; or None."""
        f = self._get()
        return (f.density_x, f.density_y, _UNITS[f.density_unit]) if f.has_density else None

    @density.setter
    def density(self, v):
        if v is None:
            x = y = u = 0
        else:
            x, y, unit = v
            if unit not in _UNITS:
                raise ValueError(f"unknown density unit {unit!r} (expected unknown, meter or inch)")
            x, y, u = _uint(x, "density x"), _uint(y, "density y"), _UNITS.index(unit)

        def change(f):
            f.has_density, f.density_x, f.density_y, f.density_unit = int(v is not None), x, y, u
        self._set(change)

    @property
    def modified(self):
        """When the image was last changed, (year, month, day, hour, minute, second) in UTC, or None."""
        f = self._get()
        t = f.modified
        return (t.year, t.month, t.day, t.hour, t.minute, t.second) if f.has_modified else None

    @modified.setter
    def modified(self, v):
        if v is None:
            vals = (0, 0, 0, 0, 0, 0)
        else:
            vals = tuple(v)
            if len(vals) != 6:
                raise ValueError("modified is (year, month, day, hour, minute, second)")
            _uint(vals[0], "year", 16)
            for n, x in zip(("month", "day", "hour", "minute", "second"), vals[1:]):
                _uint(x, n, 8)

        def change(f):
            f.has_modified = int(v is not None)
            f.modified = _Timestamp(*vals)
        self._set(change)

    @property
    def significant_bits(self):
        """Significant bits per channel (PNG's sBIT), 4 ints, or None."""
        f = self._get()
        return tuple(f.significant_bits) if f.has_significant_bits else None

    @significant_bits.setter
    def significant_bits(self, v):
        vals = [0] * 4 if v is None else [_uint(x, "significant bits", 8) for x in v]
        if len(vals) != 4:
            raise ValueError("significant_bits are 4 numbers")

        def change(f):
            f.has_significant_bits = int(v is not None)
            f.significant_bits[:] = vals
        self._set(change)

    @property
    def background(self):
        """The background colour: ("index", i), ("grey", g), ("rgb", (r, g, b)), or None."""
        f = self._get()
        kind = _BACKGROUNDS[f.background_kind]
        if kind is None:
            return None
        return (kind, tuple(f.background)) if kind == "rgb" else (kind, f.background[0])

    @background.setter
    def background(self, v):
        if v is None:
            kind, vals = 0, (0, 0, 0)
        else:
            name, value = v
            if name not in _BACKGROUNDS[1:]:
                raise ValueError(f"unknown background kind {name!r} (expected index, grey or rgb)")
            kind = _BACKGROUNDS.index(name)
            vals = tuple(value) if name == "rgb" else (value, 0, 0)
            if len(vals) != 3:
                raise ValueError("an rgb background is (r, g, b)")
            vals = tuple(_uint(x, "background", 16) for x in vals)

        def change(f):
            f.background_kind = kind
            f.background[:] = vals
        self._set(change)

    @property
    def icc(self):
        """The ICC profile as (name, bytes), or None."""
        nl, dl = c_size_t(), c_size_t()
        if not _check(_L.bk_img_meta_icc(self._h, None, 0, ctypes.byref(nl), None, 0, ctypes.byref(dl))):
            return None
        name = ctypes.create_string_buffer(max(nl.value, 1))
        data = ctypes.create_string_buffer(max(dl.value, 1))
        _check(_L.bk_img_meta_icc(self._h, name, nl.value, ctypes.byref(nl), data, dl.value, ctypes.byref(dl)))
        return name.raw[:nl.value].decode("utf-8", "replace"), data.raw[:dl.value]

    @icc.setter
    def icc(self, v):
        if v is None:
            _check(_L.bk_img_meta_set_icc(self._h, None, 0, None, 0))
            return
        name, data = v
        n = str(name).encode("utf-8")
        d = bytes(data)
        _check(_L.bk_img_meta_set_icc(self._h, n, len(n), d if d else b"\0", len(d)))

    @property
    def exif(self):
        """The raw EXIF block (TIFF header first), or None."""
        n = c_size_t()
        if not _check(_L.bk_img_meta_exif(self._h, None, 0, ctypes.byref(n))):
            return None
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(_L.bk_img_meta_exif(self._h, buf, n.value, ctypes.byref(n)))
        return buf.raw[:n.value]

    @exif.setter
    def exif(self, v):
        if v is None:
            _check(_L.bk_img_meta_set_exif(self._h, None, 0))
            return
        d = bytes(v)
        _check(_L.bk_img_meta_set_exif(self._h, d if d else b"\0", len(d)))


def _meta(m):
    if m is None:
        return None
    if not isinstance(m, Meta):
        raise TypeError(f"meta must be an imaging.Meta, not {type(m).__name__}")
    return m._h


# ------------------------------------------------------------------ files

Decoded = _namedtuple("Decoded", "raster meta format warnings")
Decoded.__doc__ = """What `decode` and `open` give: the `Raster`, its `Meta`, the file's `Format` and a list of
`ImagingWarning` (recoverable damage, data cut short with ``allow_partial=True``, ...)."""
ImagingWarning = _namedtuple("ImagingWarning", "kind message offset")
ImagingWarning.__doc__ = """A decoding warning: `kind` (as `ImagingError.kind`), `message` and the byte `offset` or None."""
Probe = _namedtuple("Probe", "format width height bytes_per_pixel animated frames")
Probe.__doc__ = """What `probe` finds in a file's header: the `Format`, size, bytes per pixel of the decoded image (an
upper bound), whether it is animated and the frame count when the header gives it (else None)."""


def _decoded(out):
    warnings = []
    for i in range(_L.bk_img_warning_count()):
        k, has, off = c_uint32(), c_uint8(), c_uint64()
        n = c_size_t()
        _check(_L.bk_img_warning(i, ctypes.byref(k), ctypes.byref(has), ctypes.byref(off), None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(_L.bk_img_warning(i, ctypes.byref(k), ctypes.byref(has), ctypes.byref(off), buf, n.value,
                                 ctypes.byref(n)))
        warnings.append(ImagingWarning(_KIND_NAMES.get(k.value, "invalid"), buf.raw[:n.value].decode("utf-8", "replace"),
                                off.value if has.value else None))
    return Decoded(Raster._adopt(out.raster), Meta._adopt(out.meta), Format._all[out.format - 1], warnings)


def decode(data, control=None, **options):
    """Decodes a file's bytes into a `Decoded`. Options: the keys of a batch document's ``open`` options
    (``limits={"max_width": ...}``, ``keep_metadata``, ``strict``, ``allow_partial``, ``expand_palette``,
    ``max_file_bytes``, ``page``) and ``apply_orientation`` (default True: turned upright)."""
    p, n, keep = _buffer(data)
    t = _text(options) if options else b""
    out = _Decoded()
    _check(_L.bk_img_decode(ctypes.cast(p, c_char_p), n, t, len(t), _ctl(control), ctypes.byref(out)))
    del keep
    return _decoded(out)


def open(path, control=None, **options):  # noqa: A001 - mirrors the Rust imaging::open
    """Reads and decodes the file at `path` (options as `decode`)."""
    b = _os.fsdecode(path).encode("utf-8")
    t = _text(options) if options else b""
    out = _Decoded()
    _check(_L.bk_img_open(b, len(b), t, len(t), _ctl(control), ctypes.byref(out)))
    return _decoded(out)


def _encode_text(format, options):
    key = format.lower() if isinstance(format, str) and format.lower() == "pfm" else Format.get(format).key
    if not options and key in ("qoi", "pnm", "pfm"):
        return _text(key)
    return _text({key: options})


def encode(raster, format, meta=None, control=None, **options):
    """Encodes `raster` (and `meta`, if given) as `format` (a `Format` or its key: ``"png"``, ``"jpeg"``,
    ``"webp"``, ...; also ``"pfm"``) and returns the bytes. Options are that format's keys in brightkiln's option
    text (``quality=90``, ``progressive=True`` for JPEG; ``lossy={"quality": 75}`` for WebP; ...)."""
    if not isinstance(raster, Raster):
        raise TypeError(f"raster must be an imaging.Raster, not {type(raster).__name__}")
    t = _encode_text(format, options)
    d, n = POINTER(c_uint8)(), c_size_t()
    _check(_L.bk_img_encode(raster._handle, _meta(meta), t, len(t), _ctl(control), ctypes.byref(d), ctypes.byref(n)))
    try:
        return ctypes.string_at(d, n.value)
    finally:
        _L.bk_buffer_free(d, n.value)


def save(path, raster, meta=None, format=None, control=None, **options):
    """Encodes as `encode` and writes the file at `path`; with no `format` and no options, the format and its
    defaults come from the path's extension (with options but no format, the extension names the format)."""
    if not isinstance(raster, Raster):
        raise TypeError(f"raster must be an imaging.Raster, not {type(raster).__name__}")
    p = _os.fsdecode(path)
    if format is None and options:
        format = Format.from_extension(_os.path.splitext(p)[1])
        if format is None:
            raise ValueError(f"cannot tell the format of {p!r} from its extension: give format=")
    t = _encode_text(format, options) if format is not None else b""
    b = p.encode("utf-8")
    _check(_L.bk_img_save(b, len(b), raster._handle, _meta(meta), t, len(t), _ctl(control)))


def probe(data):
    """Reads a file's header without decoding it (a `Probe`)."""
    p, n, keep = _buffer(data)
    out = _Probe()
    _check(_L.bk_img_probe(ctypes.cast(p, c_char_p), n, ctypes.byref(out)))
    del keep
    return Probe(Format._all[out.format - 1], out.width, out.height, out.bytes_per_pixel, bool(out.animated),
                 out.frames if out.has_frames else None)


_OPTION_KINDS = {"open": 0, "encode": 1, "convert": 2}


def default_options(kind, format=None):
    """The default options of `kind` (``"open"``, ``"encode"`` or ``"convert"``) as text; for ``"encode"``, the
    defaults of `format`."""
    k = _OPTION_KINDS.get(kind)
    if k is None:
        raise ValueError(f"unknown option kind {kind!r} (expected open, encode or convert)")
    f = Format.get(format).number if format is not None else 0
    if k == 1 and format is None:
        raise ValueError("encoding options need a format")
    return _out(_L.bk_img_options_default, k, f).decode()


def normalize_options(kind, text):
    """Option text of `kind` read and written back in its normal form (one line, defaults left out); a dict is
    written as text first."""
    k = _OPTION_KINDS.get(kind)
    if k is None:
        raise ValueError(f"unknown option kind {kind!r} (expected open, encode or convert)")
    t = text.encode("utf-8") if isinstance(text, str) else _text(text)
    return _out(_L.bk_img_options_normalize, k, t, len(t)).decode()

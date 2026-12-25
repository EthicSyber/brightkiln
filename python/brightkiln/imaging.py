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
from ._control import Cancelled as _RootCancelled, Control as _Control, _ctl
from ._paths import fsopt as _fsopt, fspath as _fspath, fsstr as _fsstr
from .data import DataError, _err_text

__all__ = [
    "PixelFormat", "GREY8", "GREY16", "RGB8", "RGBA8", "RGBA16", "RGBA_F32", "Format", "Raster", "Meta", "Control",
    "Decoded", "ImagingWarning", "Probe", "decode", "open", "encode", "save", "probe", "default_options",
    "normalize_options", "ImagingError", "LimitError", "FormatError", "ImagingIOError", "InvalidError", "Cancelled",
    "Animation", "Frame", "DecodedAnimation", "decode_animated", "open_animated", "encode_animated", "save_animated",
    "TiffPage", "tiff_pages", "encode_pages", "TextEntry", "Chunk", "Segment", "INDEXED8", "step_names",
    "normalize_step", "Projective",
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


class _AnimInfo(Structure):
    _fields_ = [("width", c_uint32), ("height", c_uint32), ("frames", c_uint32), ("plays", c_uint32),
                ("has_background", c_uint8), ("background", c_uint8 * 4), ("has_still", c_uint8)]


class _Frame(Structure):
    _fields_ = [("x", c_uint32), ("y", c_uint32), ("delay_num", c_uint32), ("delay_den", c_uint32),
                ("dispose", c_uint32), ("blend", c_uint32)]


class _DecodedAnim(Structure):
    _fields_ = [("anim", c_void_p), ("format", c_uint32)]


class _TiffPage(Structure):
    _fields_ = [("ifd_offset", c_uint64), ("width", c_uint32), ("height", c_uint32),
                ("bits_per_sample", c_uint16), ("samples_per_pixel", c_uint16), ("sample_format", c_uint16),
                ("photometric", c_uint16), ("compression", c_uint16), ("predictor", c_uint16), ("planar", c_uint8),
                ("big_endian", c_uint8), ("big_tiff", c_uint8), ("tiled", c_uint8), ("rows_per_strip", c_uint32),
                ("tile_width", c_uint32), ("tile_height", c_uint32), ("subfile_type", c_uint32),
                ("has_page_number", c_uint8), ("page_number", c_uint16), ("page_count", c_uint16)]


class _Page(Structure):
    _fields_ = [("raster", c_void_p), ("meta", c_void_p)]


class _Text(Structure):
    _fields_ = [("key", c_char_p), ("key_len", c_size_t), ("value", c_char_p), ("value_len", c_size_t),
                ("language", c_char_p), ("language_len", c_size_t), ("translated_key", c_char_p),
                ("translated_key_len", c_size_t), ("kind", c_uint32), ("compressed", c_uint8)]


class _Chunk(Structure):
    _fields_ = [("name", c_uint8 * 4), ("place", c_uint32), ("data", c_char_p), ("len", c_size_t)]


class _Segment(Structure):
    _fields_ = [("marker", c_uint8), ("data", c_char_p), ("len", c_size_t)]


class _Image(Structure):
    _fields_ = [("raster", c_void_p), ("meta", c_void_p)]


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
    "bk_img_meta_update_fields": [_P, POINTER(_Fields), _U],
    "bk_img_meta_set_texts": [_P, POINTER(_Text), _S],
    "bk_img_meta_set_chunks": [_P, POINTER(_Chunk), _S],
    "bk_img_meta_set_segments": [_P, POINTER(_Segment), _S],
    "bk_img_meta_icc": [_P, _P, _S, _PS, _P, _S, _PS],
    "bk_img_meta_set_icc": [_P, _B, _S, _B, _S],
    "bk_img_meta_exif": [_P, _P, _S, _PS],
    "bk_img_meta_set_exif": [_P, _B, _S],
    "bk_img_decode": [_B, _S, _B, _S, _P, POINTER(_Decoded)],
    "bk_img_open": [_B, _S, _B, _S, _P, POINTER(_Decoded)],
    "bk_img_encode": [_P, _P, _B, _S, _P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_save": [_B, _S, _P, _P, _B, _S, _P],
    "bk_img_probe": [_B, _S, POINTER(_Probe)],
    "bk_img_anim_new": [_U, _U, _PP],
    "bk_img_anim_from_raster": [_P, _P, _PP],
    "bk_img_anim_from_canvases": [POINTER(c_void_p), POINTER(_Frame), _S, c_uint8, _PP],
    "bk_img_anim_clone": [_P, _PP],
    "bk_img_anim_free": [_P],
    "bk_img_anim_equal": [_P, _P],
    "bk_img_anim_info": [_P, POINTER(_AnimInfo)],
    "bk_img_anim_set_info": [_P, POINTER(_AnimInfo)],
    "bk_img_anim_update_info": [_P, POINTER(_AnimInfo), _U],
    "bk_img_anim_frame": [_P, _S, POINTER(_Frame), _PP],
    "bk_img_anim_set_frame": [_P, _S, POINTER(_Frame), _P],
    "bk_img_anim_insert_frame": [_P, _S, POINTER(_Frame), _P],
    "bk_img_anim_remove_frame": [_P, _S],
    "bk_img_anim_still": [_P, _PP],
    "bk_img_anim_set_still": [_P, _P],
    "bk_img_anim_meta": [_P, _PP],
    "bk_img_anim_set_meta": [_P, _P],
    "bk_img_anim_validate": [_P],
    "bk_img_anim_compose": [_P, _S, _B, _S, _P, _PP],
    "bk_img_anim_canvases": [_P, _B, _S, _P, POINTER(c_void_p), _S, _PS],
    "bk_img_decode_animated": [_B, _S, _B, _S, _P, POINTER(_DecodedAnim)],
    "bk_img_open_animated": [_B, _S, _B, _S, _P, POINTER(_DecodedAnim)],
    "bk_img_encode_animated": [_P, _B, _S, _P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_save_animated": [_B, _S, _P, _B, _S, _P],
    "bk_img_tiff_pages": [_B, _S, POINTER(_TiffPage), _S, _PS],
    "bk_img_tiff_encode_pages": [POINTER(_Page), _S, _B, _S, _P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_meta_text_count": [_P, _PS],
    "bk_img_meta_text": [_P, _S, _U, _P, _S, _PS],
    "bk_img_meta_text_info": [_P, _S, _PU, POINTER(c_uint8)],
    "bk_img_meta_insert_text": [_P, _S, POINTER(_Text)],
    "bk_img_meta_remove_text": [_P, _S],
    "bk_img_meta_find_text": [_P, _B, _S, _PS],
    "bk_img_meta_chunk_count": [_P, _PS],
    "bk_img_meta_chunk": [_P, _S, _P, _PU, _P, _S, _PS],
    "bk_img_meta_insert_chunk": [_P, _S, _B, _U, _B, _S],
    "bk_img_meta_remove_chunk": [_P, _S],
    "bk_img_meta_segment_count": [_P, _PS],
    "bk_img_meta_segment": [_P, _S, POINTER(c_uint8), _P, _S, _PS],
    "bk_img_meta_insert_segment": [_P, _S, c_uint8, _B, _S],
    "bk_img_meta_remove_segment": [_P, _S],
    "bk_img_sources_new": [_PP],
    "bk_img_sources_free": [_P],
    "bk_img_sources_add_image": [_P, _B, _S, _P],
    "bk_img_sources_add_bytes": [_P, _B, _S, _B, _S],
    "bk_img_sources_count": [_P, _PS],
    "bk_img_sources_clear": [_P],
    "bk_img_step_name": [_S, _P, _S, _PS],
    "bk_img_step_normalize": [_B, _S, _P, _P, _S, _PS],
    "bk_img_apply": [_P, _P, _B, _S, _P, _P, POINTER(_Image)],
    "bk_img_orient": [_P, _U, _PP],
    "bk_img_auto_orient": [_P, _P, POINTER(_Image)],
}
for _n, _a in _sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
for _n in ("bk_img_warning_count", "bk_img_raster_live_handles", "bk_img_meta_live_handles",
           "bk_control_live_handles", "bk_img_anim_live_handles", "bk_img_sources_live_handles",
           "bk_img_step_count"):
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


class Cancelled(ImagingError, _RootCancelled):
    """The work was cancelled through a `Control` (also a `brightkiln.Cancelled`)."""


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


def _json_value(v):
    """Objects that stand for a JSON value in option text (a colour `Profile` as ``{"icc": base64}``, a path-like
    object as its str)."""
    if hasattr(v, "__fspath__"):
        return _os.fsdecode(v)
    to = getattr(v, "_json", None)
    if to is None:
        raise TypeError(f"{type(v).__name__} is not a JSON value")
    return to()


def _text(options):
    """Option text from keyword arguments: JSON with the keys as given (tuples become arrays)."""
    try:
        return _json.dumps(options, allow_nan=False, default=_json_value).encode("utf-8")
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


for _i in range(1, 10):
    Format._all.append(Format(_i))
for _f in Format._all:
    setattr(Format, _f.key.upper(), _f)

# ------------------------------------------------------------------ controls


Control = _Control  # the package root's `brightkiln.Control`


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

    def __del__(self, _free=_L.bk_img_raster_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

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

    def __del__(self, _free=_L.bk_img_meta_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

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

    def _set(self, change, which):
        # Only the group `which` (a BK_IMG_META_SET_* bit) is written, in one locked call: setting two properties
        # from two threads at once cannot lose either.
        f = _Fields()
        change(f)
        _check(_L.bk_img_meta_update_fields(self._h, ctypes.byref(f), which))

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
        self._set(lambda f: setattr(f, "orientation", v), 1)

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
        self._set(change, 2)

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
        self._set(change, 4)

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
        self._set(change, 8)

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
        self._set(change, 16)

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
        self._set(change, 32)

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
        self._set(change, 64)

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
        self._set(change, 128)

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

    # -------------------------------------------------------------- entries

    @property
    def text(self):
        """The text entries in file order, as a list of `TextEntry` (a copy: set the property, or use `add_text`
        and `remove_text`, to change them). XMP is the entry ``"XML:com.adobe.xmp"``."""
        n = c_size_t()
        _check(_L.bk_img_meta_text_count(self._h, ctypes.byref(n)))
        out = []
        for i in range(n.value):
            parts = [_out(_L.bk_img_meta_text, self._h, i, p).decode("utf-8") for p in range(4)]
            kind, comp = c_uint32(), c_uint8()
            _check(_L.bk_img_meta_text_info(self._h, i, ctypes.byref(kind), ctypes.byref(comp)))
            out.append(TextEntry(parts[0], parts[1], parts[2], parts[3], ("latin1", "utf8")[kind.value],
                                 bool(comp.value)))
        return out

    @text.setter
    def text(self, entries):
        entries = [e if isinstance(e, TextEntry) else TextEntry(*e) for e in entries]
        for e in entries:
            e._c()
        made = [e._c() for e in entries]
        arr = (_Text * max(len(made), 1))(*[c for c, _ in made])
        _check(_L.bk_img_meta_set_texts(self._h, arr, len(made)))  # one locked call: every entry or none

    def add_text(self, key, value, language="", translated_key="", kind=None, compressed=False, index=None):
        """Adds a text entry (at the end, or before entry `index`). `kind` is ``"latin1"`` or ``"utf8"``; by
        default Latin-1 when every character fits, else UTF-8 (UTF-8 always when a language or translated key is
        given)."""
        if kind is None:
            fits = all(ord(ch) < 256 for ch in key + value)
            kind = "latin1" if fits and not language and not translated_key else "utf8"
        e = TextEntry(key, value, language, translated_key, kind, compressed)
        c, keep = e._c()
        if index is None:
            n = c_size_t()
            _check(_L.bk_img_meta_text_count(self._h, ctypes.byref(n)))
            index = n.value
        _check(_L.bk_img_meta_insert_text(self._h, _uint(index, "index", 64), ctypes.byref(c)))

    def remove_text(self, index):
        """Removes text entry `index`."""
        _check(_L.bk_img_meta_remove_text(self._h, _uint(index, "index", 64)))

    def find_text(self, key):
        """The index of the first text entry with this key, or None."""
        b = str(key).encode("utf-8")
        i = c_size_t()
        return i.value if _check(_L.bk_img_meta_find_text(self._h, b, len(b), ctypes.byref(i))) else None

    @property
    def png_chunks(self):
        """Raw PNG chunks the decoder did not know, in file order, as a list of `Chunk` (a copy; set the property
        to change them)."""
        n = c_size_t()
        _check(_L.bk_img_meta_chunk_count(self._h, ctypes.byref(n)))
        out = []
        for i in range(n.value):
            name = ctypes.create_string_buffer(4)
            place = c_uint32()
            data = _out(_L.bk_img_meta_chunk, self._h, i, name, ctypes.byref(place))
            out.append(Chunk(name.raw.decode("ascii"), data, _PLACES[place.value]))
        return out

    @png_chunks.setter
    def png_chunks(self, chunks):
        chunks = [c if isinstance(c, Chunk) else Chunk(*c) for c in chunks]
        for c in chunks:
            if c.place not in _PLACES:
                raise ValueError(f"unknown chunk place {c.place!r} (expected one of {', '.join(_PLACES)})")
            if len(str(c.name)) != 4:
                raise ValueError(f"a chunk name is four letters, not {c.name!r}")
        datas = [bytes(c.data) for c in chunks]
        arr = (_Chunk * max(len(chunks), 1))()
        for a, c, d in zip(arr, chunks, datas):
            a.name[:] = list(str(c.name).encode("ascii", "replace"))
            a.place, a.data, a.len = _PLACES.index(c.place), d, len(d)
        _check(_L.bk_img_meta_set_chunks(self._h, arr, len(chunks)))  # one locked call: every chunk or none

    @property
    def jpeg_segments(self):
        """Raw JPEG application segments (APP0 to APP15) the decoder did not know, in file order, as a list of
        `Segment` (a copy; set the property to change them)."""
        n = c_size_t()
        _check(_L.bk_img_meta_segment_count(self._h, ctypes.byref(n)))
        out = []
        for i in range(n.value):
            marker = c_uint8()
            data = _out(_L.bk_img_meta_segment, self._h, i, ctypes.byref(marker))
            out.append(Segment(marker.value, data))
        return out

    @jpeg_segments.setter
    def jpeg_segments(self, segments):
        segments = [x if isinstance(x, Segment) else Segment(*x) for x in segments]
        for x in segments:
            _uint(x.marker, "marker", 8)
        datas = [bytes(x.data) for x in segments]
        arr = (_Segment * max(len(segments), 1))()
        for a, x, d in zip(arr, segments, datas):
            a.marker, a.data, a.len = x.marker, d, len(d)
        _check(_L.bk_img_meta_set_segments(self._h, arr, len(segments)))  # one locked call


class TextEntry(_namedtuple("TextEntry", "key value language translated_key kind compressed")):
    """A text entry: `key`, `value`, `language` and `translated_key` (UTF-8 entries; empty when none), `kind`
    (``"latin1"`` or ``"utf8"``) and `compressed`."""

    __slots__ = ()

    def __new__(cls, key, value, language="", translated_key="", kind="latin1", compressed=False):
        return super().__new__(cls, key, value, language, translated_key, kind, compressed)

    def _c(self):
        if self.kind not in ("latin1", "utf8"):
            raise ValueError(f"unknown text kind {self.kind!r} (expected latin1 or utf8)")
        parts = [str(p).encode("utf-8") for p in (self.key, self.value, self.language, self.translated_key)]
        c = _Text(parts[0], len(parts[0]), parts[1], len(parts[1]), parts[2], len(parts[2]), parts[3],
                  len(parts[3]), ("latin1", "utf8").index(self.kind), int(bool(self.compressed)))
        return c, parts


_PLACES = ("before_plte", "before_idat", "after_idat")
Chunk = _namedtuple("Chunk", "name data place")
Chunk.__doc__ = """A raw PNG chunk: its four-letter `name`, `data` bytes and `place` (``"before_plte"``,
``"before_idat"`` or ``"after_idat"``)."""
Segment = _namedtuple("Segment", "marker data")
Segment.__doc__ = """A raw JPEG application segment: its `marker`'s second byte (0xE0 to 0xEF) and `data`."""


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
ImagingWarning.__doc__ = """A decoding warning: `kind` (as `ImagingError.kind`), `message` and the byte `offset`, or
None."""
Probe = _namedtuple("Probe", "format width height bytes_per_pixel animated frames")
Probe.__doc__ = """What `probe` finds in a file's header: the `Format`, size, bytes per pixel of the decoded image (an
upper bound), whether it is animated and the frame count when the header gives it (else None)."""


def _decoded(out):
    return Decoded(Raster._adopt(out.raster), Meta._adopt(out.meta), Format._all[out.format - 1],
                   _decoded_warnings())


def _decoded_warnings():
    warnings = []
    for i in range(_L.bk_img_warning_count()):
        k, has, off = c_uint32(), c_uint8(), c_uint64()
        n = c_size_t()
        _check(_L.bk_img_warning(i, ctypes.byref(k), ctypes.byref(has), ctypes.byref(off), None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(_L.bk_img_warning(i, ctypes.byref(k), ctypes.byref(has), ctypes.byref(off), buf, n.value,
                                 ctypes.byref(n)))
        msg = buf.raw[:n.value].decode("utf-8", "replace")
        warnings.append(ImagingWarning(_KIND_NAMES.get(k.value, "invalid"), msg, off.value if has.value else None))
    return warnings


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
    b = _fspath(path)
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
    b = _fspath(path)
    _check(_L.bk_img_save(b, len(b), raster._handle, _meta(meta), t, len(t), _ctl(control)))


def probe(data):
    """Reads a file's header without decoding it (a `Probe`)."""
    p, n, keep = _buffer(data)
    out = _Probe()
    _check(_L.bk_img_probe(ctypes.cast(p, c_char_p), n, ctypes.byref(out)))
    del keep
    return Probe(Format._all[out.format - 1], out.width, out.height, out.bytes_per_pixel, bool(out.animated),
                 out.frames if out.has_frames else None)


_OPTION_KINDS = {"open": 0, "encode": 1, "convert": 2, "compose": 3, "blend": 4, "composite": 5, "histogram": 6,
                 "edges": 7, "auto_levels": 8, "quantize": 9}


def default_options(kind, format=None):
    """The default options of `kind` (``"open"``, ``"encode"``, ``"convert"``, ``"compose"``, ``"blend"``,
    ``"composite"``, ``"histogram"``, ``"edges"``, ``"auto_levels"`` or ``"quantize"``) as text; for ``"encode"``, the
    defaults of `format`."""
    k = _OPTION_KINDS.get(kind)
    if k is None:
        raise ValueError(f"unknown option kind {kind!r} (expected {', '.join(_OPTION_KINDS)})")
    f = Format.get(format).number if format is not None else 0
    if k == 1 and format is None:
        raise ValueError("encoding options need a format")
    return _out(_L.bk_img_options_default, k, f).decode()


def normalize_options(kind, text):
    """Option text of `kind` read and written back in its normal form (one line, defaults left out); a dict is
    written as text first."""
    k = _OPTION_KINDS.get(kind)
    if k is None:
        raise ValueError(f"unknown option kind {kind!r} (expected {', '.join(_OPTION_KINDS)})")
    t = text.encode("utf-8") if isinstance(text, str) else _text(text)
    return _out(_L.bk_img_options_normalize, k, t, len(t)).decode()


# ------------------------------------------------------------------ animations

_DISPOSE = ("none", "background", "previous")
_BLEND = ("source", "over")


class Frame(_namedtuple("Frame", "raster x y delay dispose blend")):
    """One frame of an `Animation`: its `raster`, its place on the canvas (`x`, `y`), its `delay` as ``(num,
    den)`` seconds (den 0 means 100; ``(1, 10)`` is 100 ms), `dispose` (``"none"``, ``"background"`` or
    ``"previous"``: what happens to its rectangle after it is shown) and `blend` (``"source"``: replace the pixels,
    or ``"over"``: draw over them). `Frame(raster, delay_ms=40)` gives the delay in milliseconds."""

    __slots__ = ()

    def __new__(cls, raster, x=0, y=0, delay=(1, 10), dispose="none", blend="source", delay_ms=None):
        if delay_ms is not None:
            delay = (_uint(delay_ms, "delay_ms"), 1000)
        return super().__new__(cls, raster, x, y, tuple(delay), dispose, blend)

    def _c(self):
        if not isinstance(self.raster, Raster):
            raise TypeError(f"a frame's raster must be an imaging.Raster, not {type(self.raster).__name__}")
        if self.dispose not in _DISPOSE:
            raise ValueError(f"unknown disposal {self.dispose!r} (expected none, background or previous)")
        if self.blend not in _BLEND:
            raise ValueError(f"unknown blending {self.blend!r} (expected source or over)")
        try:
            num, den = self.delay
        except (TypeError, ValueError):
            raise TypeError("a delay is (num, den) seconds") from None
        return _Frame(_uint(self.x, "x"), _uint(self.y, "y"), _uint(num, "delay num"), _uint(den, "delay den"),
                      _DISPOSE.index(self.dispose), _BLEND.index(self.blend))


class Animation:
    """An animation: a canvas (`width` x `height`), frames (`Frame`: ``len(anim)``, ``anim[i]``, ``anim[i] =
    frame``, ``del anim[i]``, `append`, `insert`, iteration), `plays` (0: forever), a suggested `background`
    (RGBA bytes or None), an optional `still` image for readers that do not animate, and `meta`. Frames are
    copies: change one by setting it back. `compose` and `canvases` draw the frames onto the canvas.

        anim = imaging.Animation(64, 64)
        anim.append(imaging.Frame(red, delay_ms=100))
        anim.append(imaging.Frame(dot, x=10, y=10, delay_ms=100, dispose="background"))
        imaging.save_animated("dot.gif", anim)
    """

    def __init__(self, width, height):
        h = c_void_p()
        _check(_L.bk_img_anim_new(_uint(width, "width"), _uint(height, "height"), ctypes.byref(h)))
        self._h = h.value

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    def __del__(self, _free=_L.bk_img_anim_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @classmethod
    def from_raster(cls, raster, meta=None):
        """An animation of one frame: `raster` filling the canvas, played once, with `meta`."""
        if not isinstance(raster, Raster):
            raise TypeError(f"raster must be an imaging.Raster, not {type(raster).__name__}")
        h = c_void_p()
        _check(_L.bk_img_anim_from_raster(raster._handle, _meta(meta), ctypes.byref(h)))
        return cls._adopt(h.value)

    @classmethod
    def from_canvases(cls, pictures, delays, crop=False):
        """An animation from whole pictures of one size and format, each shown for its delay (``(num, den)``
        seconds, or milliseconds as an int). With `crop`, each frame after the first keeps only the rectangle that
        changed."""
        pictures, delays = list(pictures), list(delays)
        if len(pictures) != len(delays):
            raise ValueError(f"{len(pictures)} pictures and {len(delays)} delays")
        for p in pictures:
            if not isinstance(p, Raster):
                raise TypeError(f"pictures must be imaging.Raster, not {type(p).__name__}")
        n = len(pictures)
        hs = (c_void_p * max(n, 1))(*[p._handle for p in pictures])
        fs = (_Frame * max(n, 1))()
        for i, d in enumerate(delays):
            num, den = (d, 1000) if isinstance(d, int) else d
            fs[i].delay_num, fs[i].delay_den = _uint(num, "delay num"), _uint(den, "delay den")
        h = c_void_p()
        _check(_L.bk_img_anim_from_canvases(hs, fs, n, int(bool(crop)), ctypes.byref(h)))
        return cls._adopt(h.value)

    def copy(self):
        """A copy (cheap: frames share their tiles)."""
        h = c_void_p()
        _check(_L.bk_img_anim_clone(self._h, ctypes.byref(h)))
        return Animation._adopt(h.value)

    def __eq__(self, other):
        if not isinstance(other, Animation):
            return NotImplemented
        return bool(_check(_L.bk_img_anim_equal(self._h, other._h)))

    __hash__ = None

    def _info(self):
        i = _AnimInfo()
        _check(_L.bk_img_anim_info(self._h, ctypes.byref(i)))
        return i

    def _set(self, change, which):
        # Only the field `which` (a BK_IMG_ANIM_SET_* bit) is written, in one locked call.
        i = _AnimInfo()
        change(i)
        _check(_L.bk_img_anim_update_info(self._h, ctypes.byref(i), which))

    def __repr__(self):
        i = self._info()
        return f"<imaging.Animation {i.width}x{i.height} {i.frames} frames plays={i.plays}>"

    @property
    def width(self):
        """The canvas width."""
        return self._info().width

    @width.setter
    def width(self, v):
        v = _uint(v, "width")
        self._set(lambda i: setattr(i, "width", v), 1)

    @property
    def height(self):
        """The canvas height."""
        return self._info().height

    @height.setter
    def height(self, v):
        v = _uint(v, "height")
        self._set(lambda i: setattr(i, "height", v), 2)

    @property
    def size(self):
        """(width, height) of the canvas."""
        i = self._info()
        return i.width, i.height

    @property
    def plays(self):
        """How many times it plays (0: forever)."""
        return self._info().plays

    @plays.setter
    def plays(self, v):
        v = _uint(v, "plays")
        self._set(lambda i: setattr(i, "plays", v), 4)

    @property
    def background(self):
        """A background colour the file suggests, (r, g, b, a) bytes, or None."""
        i = self._info()
        return tuple(i.background) if i.has_background else None

    @background.setter
    def background(self, v):
        vals = (0, 0, 0, 0) if v is None else tuple(_uint(x, "background", 8) for x in v)
        if len(vals) != 4:
            raise ValueError("a background is (r, g, b, a)")

        def change(i):
            i.has_background = int(v is not None)
            i.background[:] = vals
        self._set(change, 8)

    @property
    def still(self):
        """A still image for readers that do not animate (APNG), or None."""
        h = c_void_p()
        return Raster._adopt(h.value) if _check(_L.bk_img_anim_still(self._h, ctypes.byref(h))) else None

    @still.setter
    def still(self, r):
        if r is not None and not isinstance(r, Raster):
            raise TypeError(f"still must be an imaging.Raster or None, not {type(r).__name__}")
        _check(_L.bk_img_anim_set_still(self._h, r._handle if r is not None else None))

    @property
    def meta(self):
        """A copy of the animation's `Meta` (set it to change it)."""
        h = c_void_p()
        _check(_L.bk_img_anim_meta(self._h, ctypes.byref(h)))
        return Meta._adopt(h.value)

    @meta.setter
    def meta(self, m):
        _check(_L.bk_img_anim_set_meta(self._h, _meta(m)))

    def __len__(self):
        return self._info().frames

    def _index(self, i, insert=False):
        n = len(self)
        if isinstance(i, bool) or not isinstance(i, int):
            raise TypeError(f"frame indices are ints, not {type(i).__name__}")
        if i < 0:
            i += n
        if not (0 <= i <= n if insert else 0 <= i < n):
            raise IndexError(f"no frame {i} (there are {n})")
        return i

    def __getitem__(self, i):
        f = _Frame()
        h = c_void_p()
        _check(_L.bk_img_anim_frame(self._h, self._index(i), ctypes.byref(f), ctypes.byref(h)))
        return Frame(Raster._adopt(h.value), f.x, f.y, (f.delay_num, f.delay_den), _DISPOSE[f.dispose],
                     _BLEND[f.blend])

    def __setitem__(self, i, frame):
        frame = frame if isinstance(frame, Frame) else Frame(*frame)
        c = frame._c()
        _check(_L.bk_img_anim_set_frame(self._h, self._index(i), ctypes.byref(c), frame.raster._handle))

    def __delitem__(self, i):
        _check(_L.bk_img_anim_remove_frame(self._h, self._index(i)))

    def __iter__(self):
        for i in range(len(self)):
            yield self[i]

    def insert(self, i, frame):
        """Inserts a `Frame` before frame `i` (``len(anim)`` appends)."""
        frame = frame if isinstance(frame, Frame) else Frame(*frame)
        c = frame._c()
        _check(_L.bk_img_anim_insert_frame(self._h, self._index(i, insert=True), ctypes.byref(c),
                                           frame.raster._handle))

    def append(self, frame):
        """Adds a `Frame` at the end."""
        self.insert(len(self), frame)

    def validate(self):
        """Raises `InvalidError` (or `LimitError`) when the animation cannot be composed or written (a canvas
        without pixels, no frames, a frame that does not fit)."""
        _check(_L.bk_img_anim_validate(self._h))

    def compose(self, index, control=None, **options):
        """The canvas after frame `index` is drawn (a new `Raster`). Options: ``format`` (``{"mode": "rgba",
        "depth": "u8"}``, the default, or ``"u16"``), ``background`` (``"transparent"`` or ``"file_colour"``),
        ``over`` (``"exact"`` or ``"libwebp"``). For every canvas, `canvases` is quicker."""
        t = _text(options) if options else b""
        h = c_void_p()
        _check(_L.bk_img_anim_compose(self._h, self._index(index), t, len(t), _ctl(control), ctypes.byref(h)))
        return Raster._adopt(h.value)

    def canvases(self, control=None, **options):
        """Every canvas, one per frame in order, as a list of `Raster` (options as `compose`)."""
        t = _text(options) if options else b""
        n = len(self)
        arr = (c_void_p * max(n, 1))()
        count = c_size_t()
        _check(_L.bk_img_anim_canvases(self._h, t, len(t), _ctl(control), arr, n, ctypes.byref(count)))
        return [Raster._adopt(arr[i]) for i in range(count.value)]


DecodedAnimation = _namedtuple("DecodedAnimation", "animation format warnings")
DecodedAnimation.__doc__ = """What `decode_animated` and `open_animated` give: the `Animation` (one frame for a still
file), the file's `Format` and a list of `ImagingWarning`."""


def _decoded_anim(out):
    warnings = _decoded_warnings()
    return DecodedAnimation(Animation._adopt(out.anim), Format._all[out.format - 1], warnings)


def decode_animated(data, control=None, **options):
    """Decodes a file's bytes as an `Animation` (GIF, APNG and WebP animate; other files give one frame); options
    as `decode`."""
    p, n, keep = _buffer(data)
    t = _text(options) if options else b""
    out = _DecodedAnim()
    _check(_L.bk_img_decode_animated(ctypes.cast(p, c_char_p), n, t, len(t), _ctl(control), ctypes.byref(out)))
    del keep
    return _decoded_anim(out)


def open_animated(path, control=None, **options):
    """Reads and decodes the file at `path` as `decode_animated`."""
    b = _fspath(path)
    t = _text(options) if options else b""
    out = _DecodedAnim()
    _check(_L.bk_img_open_animated(b, len(b), t, len(t), _ctl(control), ctypes.byref(out)))
    return _decoded_anim(out)


def encode_animated(anim, format, control=None, **options):
    """Encodes an `Animation` as `format` (``"gif"``, ``"png"`` for APNG, ``"webp"``; other formats take a single
    frame) with that format's options, and returns the bytes."""
    if not isinstance(anim, Animation):
        raise TypeError(f"anim must be an imaging.Animation, not {type(anim).__name__}")
    t = _encode_text(format, options)
    d, n = POINTER(c_uint8)(), c_size_t()
    _check(_L.bk_img_encode_animated(anim._h, t, len(t), _ctl(control), ctypes.byref(d), ctypes.byref(n)))
    try:
        return ctypes.string_at(d, n.value)
    finally:
        _L.bk_buffer_free(d, n.value)


def save_animated(path, anim, format=None, control=None, **options):
    """Encodes as `encode_animated` and writes the file at `path` (the format from the extension when not given)."""
    if not isinstance(anim, Animation):
        raise TypeError(f"anim must be an imaging.Animation, not {type(anim).__name__}")
    p = _os.fsdecode(path)
    if format is None and options:
        format = Format.from_extension(_os.path.splitext(p)[1])
        if format is None:
            raise ValueError(f"cannot tell the format of {p!r} from its extension: give format=")
    t = _encode_text(format, options) if format is not None else b""
    b = _fspath(path)
    _check(_L.bk_img_save_animated(b, len(b), anim._h, t, len(t), _ctl(control)))


# ------------------------------------------------------------------ TIFF pages

TiffPage = _namedtuple("TiffPage", "ifd_offset width height bits_per_sample samples_per_pixel sample_format "
                       "photometric compression predictor planar big_endian big_tiff tiled rows_per_strip "
                       "tile_width tile_height subfile_type page_number page_count")
TiffPage.__doc__ = """A page of a TIFF file as `tiff_pages` lists it; `sample_format`, `photometric`, `compression` and
`predictor` are the TIFF tag values; `page_number` and `page_count` are None without a PageNumber tag."""


def tiff_pages(data):
    """The pages of a TIFF file, in order, as a list of `TiffPage`. Decode page `i` with ``decode(data,
    page=i)``."""
    p, n, keep = _buffer(data)
    count = c_size_t()
    src = ctypes.cast(p, c_char_p)
    _check(_L.bk_img_tiff_pages(src, n, None, 0, ctypes.byref(count)))
    arr = (_TiffPage * max(count.value, 1))()
    _check(_L.bk_img_tiff_pages(src, n, arr, count.value, ctypes.byref(count)))
    del keep
    out = []
    for c in arr[:count.value]:
        num = (c.page_number, c.page_count) if c.has_page_number else (None, None)
        out.append(TiffPage(c.ifd_offset, c.width, c.height, c.bits_per_sample, c.samples_per_pixel,
                            c.sample_format, c.photometric, c.compression, c.predictor, bool(c.planar),
                            bool(c.big_endian), bool(c.big_tiff), bool(c.tiled), c.rows_per_strip, c.tile_width,
                            c.tile_height, c.subfile_type, *num))
    return out


def encode_pages(pages, control=None, **options):
    """Encodes several pages into one TIFF file: `pages` is a list of `Raster` or ``(raster, meta)`` pairs;
    options are TIFF's (``compression="lzw"``, ...)."""
    items = []
    for pg in pages:
        r, m = (pg, None) if isinstance(pg, Raster) else pg
        if not isinstance(r, Raster):
            raise TypeError(f"pages are imaging.Raster or (raster, meta), not {type(r).__name__}")
        items.append((r, m))
    arr = (_Page * max(len(items), 1))(*[_Page(r._handle, _meta(m)) for r, m in items])
    t = _text({"tiff": options})
    d, n = POINTER(c_uint8)(), c_size_t()
    _check(_L.bk_img_tiff_encode_pages(arr, len(items), t, len(t), _ctl(control), ctypes.byref(d), ctypes.byref(n)))
    try:
        return ctypes.string_at(d, n.value)
    finally:
        _L.bk_buffer_free(d, n.value)


# ------------------------------------------------------------------ operations

INDEXED8 = PixelFormat("indexed", "u8")

# Every step name, in the library's order (bk_img_step_name; the tests check it). Each becomes a Raster method
# taking the step's keys as keyword arguments, except these: `convert` is Raster.convert already (the same
# operation), and `meta` changes only metadata (use Raster.apply with meta=).
_STEPS = (
    "auto_orient", "orient", "rotate", "crop", "pad", "pad_to", "resize", "gaussian_blur", "box_blur", "sharpen",
    "unsharp_mask", "convolve", "median", "morphology", "add_noise", "detect_edges", "brightness_contrast",
    "exposure", "gamma", "levels", "curves", "invert", "posterize", "threshold", "hsl", "vibrance", "color_balance",
    "white_balance", "greyscale", "channel_mixer", "auto_levels", "auto_contrast", "equalize", "set_alpha",
    "multiply_alpha", "overlay", "convert", "quantize", "transform", "resize_by", "crop_subpixel", "alpha_to_grey",
    "alpha_from_grey", "meta", "project", "convert_profile",
)
_NO_METHOD = ("convert", "meta")


class _Pictures:
    """The pictures (rasters) and data (bytes) in a step's options, given to the library as named sources: each
    Raster or bytes value anywhere in the options becomes a name (``"@0"``, ``"@1"``, ...)."""

    def __init__(self):
        self._h = None
        self._n = 0

    def _name(self):
        if self._h is None:
            h = c_void_p()
            _check(_L.bk_img_sources_new(ctypes.byref(h)))
            self._h = h.value
        name = f"@{self._n}".encode()
        self._n += 1
        return name

    def walk(self, v):
        if isinstance(v, Raster):
            name = self._name()
            _check(_L.bk_img_sources_add_image(self._h, name, len(name), v._handle))
            return name.decode()
        if isinstance(v, (bytes, bytearray, memoryview)):
            name, b = self._name(), bytes(v)
            _check(_L.bk_img_sources_add_bytes(self._h, name, len(name), b, len(b)))
            return name.decode()
        if isinstance(v, dict):
            return {k: self.walk(x) for k, x in v.items()}
        if isinstance(v, (list, tuple)):
            return [self.walk(x) for x in v]
        if isinstance(v, Projective):
            return list(v.matrix)
        if hasattr(v, "_json"):
            return v._json()
        return v

    @property
    def handle(self):
        return self._h

    def close(self):
        h, self._h = self._h, None
        if h:
            _L.bk_img_sources_free(h)


def _step_text(step, pics):
    if isinstance(step, str):
        return step.encode("utf-8")
    if isinstance(step, bytes):
        return step
    if not isinstance(step, dict) or len(step) != 1:
        raise TypeError("a step is a dict with one key, the step's name ({\"invert\": {}}), or its JSON text")
    return _text(pics.walk(step))


def _apply(raster, step, meta, control):
    if meta is not None and not isinstance(meta, Meta):
        raise TypeError(f"meta must be an imaging.Meta, not {type(meta).__name__}")
    pics = _Pictures()
    try:
        t = _step_text(step, pics)
        out = _Image()
        _check(_L.bk_img_apply(raster._handle, meta._h if meta is not None else None, t, len(t), pics.handle,
                               _ctl(control), ctypes.byref(out)))
    finally:
        pics.close()
    r, m = Raster._adopt(out.raster), Meta._adopt(out.meta)
    return (r, m) if meta is not None else r


def _raster_apply(self, step, meta=None, control=None):
    """Applies one step: `step` is a dict with one key, the step's name, holding its options as the pipeline
    document writes them (``{"resize": {"long_edge": 1200, "only_shrink": True}}``), or that JSON text. Rasters
    and bytes anywhere in the options are the step's pictures and data (an overlay's ``image``, a mask's
    ``image``, ``alpha_from_grey``'s ``grey``, ``set_icc``'s ``file``). Gives a new Raster, or ``(Raster, Meta)``
    when `meta` is given (only ``auto_orient`` and ``meta`` change it); `control` gives the threads and a cancel
    flag checked while the step runs. Option errors raise `brightkiln.data.DataError`; the step's own errors its
    `ImagingError`."""
    return _apply(self, step, meta, control)


def _raster_index(self, palette, dither="none", control=None):
    """An indexed copy mapped onto `palette` (a list of (r, g, b[, a]) byte tuples, at most 256; nearest colour,
    first on a tie), with `dither` (``"none"``, ``{"ordered": {"size": 4}}``, ``{"diffusion": {"kernel":
    "floyd_steinberg", "serpentine": True}}``): the convert step to `INDEXED8`."""
    pal = [list(c) + [255] if len(c) == 3 else list(c) for c in (tuple(c) for c in palette)]
    return self.convert(INDEXED8, control=control, palette=pal, dither=dither)


def _raster_dither(self, format, dither, control=None, **options):
    """A copy in `format` with `dither` where precision shrinks (``{"ordered": {"size": 8}}``, ``{"diffusion":
    {"kernel": "atkinson", "serpentine": False}}``): the convert step with that dither."""
    return self.convert(format, control=control, dither=dither, **options)


def _step_method(name):
    def method(self, meta=None, control=None, **options):
        return _apply(self, {name: options}, meta, control)

    method.__name__ = name
    method.__qualname__ = f"Raster.{name}"
    method.__doc__ = (f"The ``{name}`` step with its keys as keyword arguments (as the pipeline document writes "
                      f"them; Rasters and bytes are its pictures and data): a new Raster, or ``(Raster, Meta)`` "
                      f"when `meta` is given. See `Raster.apply`.")
    return method


Raster.apply = _raster_apply
Raster.index = _raster_index
Raster.dither = _raster_dither
for _n in _STEPS:
    if _n not in _NO_METHOD:
        setattr(Raster, _n, _step_method(_n))


def step_names():
    """Every step name the library knows, in its order (``"auto_orient"``, ``"orient"``, ...)."""
    return tuple(_out(_L.bk_img_step_name, i, guess=32).decode() for i in range(_L.bk_img_step_count()))


def normalize_step(step):
    """A step (a dict or JSON text) read and written back in its normal form: one line, values equal to their
    defaults left out (pictures given as Rasters come back as their names, ``"@0"``, ...)."""
    pics = _Pictures()
    try:
        t = _step_text(step, pics)
        return _out(_L.bk_img_step_normalize, t, len(t), pics.handle).decode()
    finally:
        pics.close()


# ------------------------------------------------------------------ projective maps (0.34)

_D = ctypes.c_double
_PD = POINTER(ctypes.c_double)
for _n, _a in {
    "bk_img_projective_from_affine": [_PD, _PD],
    "bk_img_projective_quad": [_PD, _PD, _PD],
    "bk_img_projective_then": [_PD, _PD, _PD],
    "bk_img_projective_inverse": [_PD, _PD],
    "bk_img_projective_apply": [_PD, _D, _D, _PD],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


def _doubles(values, n, what):
    v = [float(x) for x in values]
    if len(v) != n:
        raise ValueError(f"{what} is {n} numbers, not {len(v)}")
    return (_D * n)(*v)


class Projective:
    """A projective map (a perspective) from source to output coordinates, as nine numbers ``(a, b, c, d, e, f, g,
    h, i)`` row by row: x' = (a·x + b·y + c) / w, y' = (d·x + e·y + f) / w, w = g·x + h·y + i. Points are mapped
    only where w > 0 (in front of the horizon). Immutable; the identity by default. Images go through one with
    `Raster.project` (the ``project`` step); layers with `Document.transform_layer`."""

    __slots__ = ("_m",)

    def __init__(self, matrix=(1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0)):
        self._m = tuple(_doubles(matrix, 9, "a projective map"))

    @property
    def matrix(self):
        """The nine numbers, row by row."""
        return self._m

    @classmethod
    def from_affine(cls, a, b, c, d, e, f):
        """The affine map x' = a·x + b·y + c, y' = d·x + e·y + f."""
        out = (_D * 9)()
        _check(_L.bk_img_projective_from_affine(_doubles((a, b, c, d, e, f), 6, "an affine map"), out))
        return cls(out)

    @classmethod
    def quad(cls, rect, corners):
        """The map taking the rectangle `rect` ``(x, y, width, height)`` onto the quad `corners`: four ``(x, y)``
        points its top-left, top-right, bottom-right and bottom-left corners go to (affine exactly for a
        parallelogram). Raises for a rectangle without area, three corners on a line and quads that fold over."""
        pts = [float(v) for p in corners for v in p]
        out = (_D * 9)()
        _check(_L.bk_img_projective_quad(_doubles(rect, 4, "a rectangle"), _doubles(pts, 8, "four corners"), out))
        return cls(out)

    def then(self, other):
        """This map followed by `other`."""
        out = (_D * 9)()
        _check(_L.bk_img_projective_then(_doubles(self._m, 9, ""), _doubles(other.matrix, 9, ""), out))
        return Projective(out)

    def inverse(self):
        """The map undoing this one; raises for a singular map."""
        out = (_D * 9)()
        _check(_L.bk_img_projective_inverse(_doubles(self._m, 9, ""), out))
        return Projective(out)

    def apply(self, x, y):
        """Where the map takes ``(x, y)``; raises behind the horizon."""
        out = (_D * 2)()
        _check(_L.bk_img_projective_apply(_doubles(self._m, 9, ""), float(x), float(y), out))
        return (out[0], out[1])

    def __eq__(self, other):
        return isinstance(other, Projective) and self._m == other._m

    def __hash__(self):
        return hash(self._m)

    def __repr__(self):
        return f"Projective({list(self._m)!r})"


# ------------------------------------------------------------------ two images and data out

class _HistInfo(Structure):
    _fields_ = [("depth", c_uint32), ("bins", c_size_t), ("channels", c_uint32), ("has_luma", c_uint8),
                ("range", c_float * 2), ("pixels", c_uint64)]


class _ChannelCounts(Structure):
    _fields_ = [("below", c_uint64), ("above", c_uint64), ("nan", c_uint64), ("total", c_uint64)]


_HIST_LUMA = 0xFFFFFFFF
_sig2 = {
    "bk_img_blend": [_P, _P, _B, _S, _P, _PP],
    "bk_img_composite": [_P, _P, _B, _S, _P, _P, _PP],
    "bk_img_histogram": [_P, _B, _S, _P, _PP],
    "bk_img_histogram_free": [_P],
    "bk_img_histogram_info": [_P, POINTER(_HistInfo)],
    "bk_img_histogram_bins": [_P, _U, POINTER(c_uint64), _S, _PS],
    "bk_img_histogram_channel": [_P, _U, POINTER(_ChannelCounts)],
    "bk_img_auto_levels_settings": [_P, _B, _S, _P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_auto_contrast_settings": [_P, _B, _S, _P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_edges": [_P, _B, _S, _P, _PP, _PP],
    "bk_img_quantize": [POINTER(c_void_p), _S, _B, _S, _P, _P, _PS],
    "bk_img_uniform_palette": [c_uint8, c_uint8, c_uint8, _P, _PS],
    "bk_img_grey_palette": [_U, _P, _PS],
}
for _n, _a in _sig2.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
_L.bk_img_histogram_live_handles.restype, _L.bk_img_histogram_live_handles.argtypes = c_size_t, []


def _raster_arg(r, name):
    if not isinstance(r, Raster):
        raise TypeError(f"{name} must be an imaging.Raster, not {type(r).__name__}")
    return r._handle


def blend(dst, src, mode="normal", control=None, **options):
    """`src` blended over `dst` (the same size) with `mode` (``"normal"``, ``"multiply"``, ``"screen"``, ...; the
    overlay step's blend modes), and ``light`` / ``dither`` keyword arguments: a new Raster."""
    t = _text(dict(mode=mode, **options))
    h = c_void_p()
    _check(_L.bk_img_blend(_raster_arg(dst, "dst"), _raster_arg(src, "src"), t, len(t), _ctl(control),
                           ctypes.byref(h)))
    return Raster._adopt(h.value)


def composite(dst, src, mask=None, control=None, **options):
    """`src` composited onto `dst` (any sizes) with the overlay step's compositing keys as keyword arguments
    (``x``, ``y``, ``op="over"``, ``blend="normal"``, ``opacity``, ``luma_weights``, ``light``, ``dither``); `mask`
    is a Raster (coverage from it, placed at the source's offset) or a dict ``{"image": raster, "offset": (x, y),
    "channel": "alpha"}``. A new Raster the destination's size."""
    if mask is not None:
        options["mask"] = {"image": mask} if isinstance(mask, Raster) else mask
    pics = _Pictures()
    try:
        t = _text(pics.walk(options))
        h = c_void_p()
        _check(_L.bk_img_composite(_raster_arg(dst, "dst"), _raster_arg(src, "src"), t, len(t), pics.handle,
                                   _ctl(control), ctypes.byref(h)))
    finally:
        pics.close()
    return Raster._adopt(h.value)


ChannelCounts = _namedtuple("ChannelCounts", "bins below above nan total")
ChannelCounts.__doc__ = """One channel's counts: `bins` (a list, or a numpy uint64 array), the float values `below`
and `above` the range, the NaNs, and the `total`."""


class Histogram(_namedtuple("Histogram", "depth range pixels channels luma")):
    """A histogram (`histogram`): the `depth` counted at (``"u8"``, ``"u16"``, ``"f32"``), the float `range`, the
    `pixels` counted, one `ChannelCounts` per stored channel in `channels`, and `luma` (or None)."""

    __slots__ = ()


def histogram(raster, numpy=None, control=None, **options):
    """Counts `raster`'s stored values (keyword arguments ``bins=4096`` and ``range=(0, 1)`` for float images,
    ``skip_transparent``, ``luma``): a `Histogram`. Bins are numpy arrays when `numpy` is true, or by default when
    numpy can be imported; else lists."""
    if numpy is None:
        try:
            import numpy as np
        except ImportError:
            np = None
    else:
        np = _numpy() if numpy else None
    t = _text(options)
    h = c_void_p()
    _check(_L.bk_img_histogram(_raster_arg(raster, "raster"), t, len(t), _ctl(control), ctypes.byref(h)))
    try:
        info = _HistInfo()
        _check(_L.bk_img_histogram_info(h, ctypes.byref(info)))

        def one(ch):
            arr = (c_uint64 * max(info.bins, 1))()
            n = c_size_t()
            _check(_L.bk_img_histogram_bins(h, ch, arr, info.bins, ctypes.byref(n)))
            cc = _ChannelCounts()
            _check(_L.bk_img_histogram_channel(h, ch, ctypes.byref(cc)))
            bins = np.ctypeslib.as_array(arr)[:n.value].copy() if np is not None else list(arr[:n.value])
            return ChannelCounts(bins, cc.below, cc.above, cc.nan, cc.total)

        chans = [one(i) for i in range(info.channels)]
        luma = one(_HIST_LUMA) if info.has_luma else None
        return Histogram(_DEPTHS[info.depth], (info.range[0], info.range[1]), info.pixels, chans, luma)
    finally:
        _L.bk_img_histogram_free(h)


def _settings(fn, raster, control, options):
    t = _text(options)
    d, n = POINTER(c_uint8)(), c_size_t()
    _check(fn(_raster_arg(raster, "raster"), t, len(t), _ctl(control), ctypes.byref(d), ctypes.byref(n)))
    try:
        return _json.loads(ctypes.string_at(d, n.value).decode("utf-8"))
    finally:
        _L.bk_buffer_free(d, n.value)


def auto_levels_settings(raster, control=None, **options):
    """The levels the auto_levels step would apply to `raster` (keyword arguments ``clip``, ``light``,
    ``dither``), as a levels step (``{"levels": {...}}``) for `Raster.apply`."""
    return _settings(_L.bk_img_auto_levels_settings, raster, control, options)


def auto_contrast_settings(raster, control=None, **options):
    """As `auto_levels_settings`, for the auto_contrast step (one master range for every colour channel)."""
    return _settings(_L.bk_img_auto_contrast_settings, raster, control, options)


def edges(raster, control=None, **options):
    """Edge detection with the detect_edges step's keyword arguments (``operator``, ``scale``, ``direction``,
    ``edge``, ``light``, ``dither``): ``(magnitude, direction)``, `direction` a grey float Raster of radians when
    ``direction=True``, else None."""
    t = _text(options)
    m, d = c_void_p(), c_void_p()
    _check(_L.bk_img_edges(_raster_arg(raster, "raster"), t, len(t), _ctl(control), ctypes.byref(m),
                           ctypes.byref(d)))
    return Raster._adopt(m.value), (Raster._adopt(d.value) if d.value else None)


def _palette(fn, *args):
    buf = ctypes.create_string_buffer(1024)
    n = c_size_t()
    _check(fn(*args, buf, ctypes.byref(n)))
    raw = buf.raw[:n.value * 4]
    return [tuple(raw[i:i + 4]) for i in range(0, len(raw), 4)]


def quantize(rasters, control=None, **options):
    """One palette (a list of (r, g, b, a) byte tuples) for a Raster or a list of them together, with the
    quantize step's keyword arguments (``colors=256``, ``refine=3``, ``reserve=[...]``)."""
    rs = [rasters] if isinstance(rasters, Raster) else list(rasters)
    arr = (c_void_p * max(len(rs), 1))(*[_raster_arg(r, "rasters") for r in rs])
    t = _text(options)
    return _palette(_L.bk_img_quantize, arr, len(rs), t, len(t), _ctl(control))


def uniform_palette(r, g, b):
    """`r` x `g` x `b` evenly spaced opaque colours (at most 256), red changing slowest."""
    return _palette(_L.bk_img_uniform_palette, _uint(r, "r", 8), _uint(g, "g", 8), _uint(b, "b", 8))


def grey_palette(n):
    """`n` (1 to 256) evenly spaced opaque greys from black to white (one grey is black)."""
    return _palette(_L.bk_img_grey_palette, _uint(n, "n"))


__all__ += ["blend", "composite", "histogram", "Histogram", "ChannelCounts", "auto_levels_settings",
            "auto_contrast_settings", "edges", "quantize", "uniform_palette", "grey_palette"]


# ------------------------------------------------------------------ pipelines and batch runs

class _CustomStep(Structure):
    _fields_ = [("run", c_void_p), ("release", c_void_p), ("user", c_void_p)]


class _Item(Structure):
    _fields_ = [("index", c_size_t), ("status", c_uint32), ("skip", c_uint32), ("error_kind", c_uint32),
                ("format", c_uint32), ("step", ctypes.c_int64), ("frame", ctypes.c_int64), ("outputs", c_size_t),
                ("warnings", c_size_t), ("name", c_void_p), ("name_len", c_size_t), ("error", c_void_p),
                ("error_len", c_size_t)]


class _Output(Structure):
    _fields_ = [("format", c_uint32), ("width", c_uint32), ("height", c_uint32), ("frame", ctypes.c_int64),
                ("size", c_uint64), ("has_bytes", c_uint8), ("name", c_void_p), ("name_len", c_size_t),
                ("path", c_void_p), ("path_len", c_size_t)]


class _Totals(Structure):
    _fields_ = [("items", c_size_t), ("done", c_size_t), ("planned", c_size_t), ("processed", c_size_t),
                ("skipped", c_size_t), ("failed", c_size_t), ("not_run", c_size_t), ("outputs", c_size_t),
                ("bytes", c_uint64), ("warnings", c_size_t), ("run_warnings", c_size_t), ("ignored", c_size_t),
                ("cancelled", c_uint8), ("has_error", c_uint8), ("error_kind", c_uint32)]


class _Progress(Structure):
    _fields_ = [("total", c_size_t), ("finished", c_size_t), ("done", c_size_t), ("skipped", c_size_t),
                ("failed", c_size_t), ("in_flight", c_size_t), ("bytes_in_flight", c_uint64)]


_RUN_FN = ctypes.CFUNCTYPE(c_int32, c_void_p, c_void_p, c_void_p, POINTER(_Image))
_RELEASE_FN = ctypes.CFUNCTYPE(None, c_void_p)
_ON_ITEM_FN = ctypes.CFUNCTYPE(c_int32, c_void_p, POINTER(_Item))
_PB = POINTER(POINTER(c_uint8))
_sig3 = {
    "bk_img_set_error": [_U, _B, _S],
    "bk_img_pipeline_new": [_PP],
    "bk_img_pipeline_from_text": [_B, _S, _B, _S, _P, _PP],
    "bk_img_pipeline_load": [_B, _S, _P, _PP],
    "bk_img_pipeline_to_text": [_P, _B, _S, _PB, _PS],
    "bk_img_pipeline_save": [_P, _B, _S],
    "bk_img_pipeline_clone": [_P, _PP],
    "bk_img_pipeline_free": [_P],
    "bk_img_pipeline_step_count": [_P, _PS],
    "bk_img_pipeline_step_name": [_P, _S, _P, _S, _PS],
    "bk_img_pipeline_step_text": [_P, _S, _PB, _PS],
    "bk_img_pipeline_insert_step": [_P, _S, _B, _S, _P],
    "bk_img_pipeline_insert_custom": [_P, _S, _B, _S, POINTER(_CustomStep)],
    "bk_img_pipeline_remove_step": [_P, _S],
    "bk_img_pipeline_apply": [_P, _P, _P, _B, _S, _P, POINTER(_Image)],
    "bk_img_pipeline_apply_animated": [_P, _P, _B, _S, _P, _PP],
    "bk_img_batch_new": [_P, _PP],
    "bk_img_batch_from_text": [_B, _S, _B, _S, _P, _PP],
    "bk_img_batch_load": [_B, _S, _P, _PP],
    "bk_img_batch_to_text": [_P, _B, _S, _PB, _PS],
    "bk_img_batch_save": [_P, _B, _S],
    "bk_img_batch_clone": [_P, _PP],
    "bk_img_batch_free": [_P],
    "bk_img_batch_pipeline": [_P, _PP],
    "bk_img_batch_set_pipeline": [_P, _P],
    "bk_img_batch_input_count": [_P, _PS],
    "bk_img_batch_add_input": [_P, _B, _S, _B, _S],
    "bk_img_batch_add_input_bytes": [_P, _B, _S, _B, _S],
    "bk_img_batch_add_input_raster": [_P, _B, _S, _P, _P],
    "bk_img_batch_add_input_anim": [_P, _B, _S, _P],
    "bk_img_batch_clear_inputs": [_P],
    "bk_img_batch_set_output": [_P, _B, _S, _B, _S],
    "bk_img_batch_set_settings": [_P, _B, _S],
    "bk_img_batch_settings": [_P, _P, _S, _PS],
    "bk_img_batch_run": [_P, _B, _S, _P, _ON_ITEM_FN, _P, _PP],
    "bk_img_report_free": [_P],
    "bk_img_report_totals": [_P, POINTER(_Totals)],
    "bk_img_report_error": [_P, _P, _S, _PS],
    "bk_img_report_warning": [_P, _S, _P, _S, _PS],
    "bk_img_report_summary": [_P, _P, _S, _PS],
    "bk_img_report_item_count": [_P, _PS],
    "bk_img_report_item": [_P, _S, POINTER(_Item)],
    "bk_img_report_item_path": [_P, _S, _P, _S, _PS],
    "bk_img_report_item_warning": [_P, _S, _S, _P, _S, _PS],
    "bk_img_report_item_output": [_P, _S, _S, POINTER(_Output)],
    "bk_img_report_take_output_bytes": [_P, _S, _S, _PB, _PS],
    "bk_img_report_to_text": [_P, _B, _S, _PB, _PS],
    "bk_img_report_save": [_P, _B, _S],
    "bk_control_progress": [_P, POINTER(_Progress)],
}
for _n, _a in _sig3.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
for _n in ("bk_img_pipeline_live_handles", "bk_img_batch_live_handles", "bk_img_report_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []


def _bytes_out(fn, *args):
    d, n = POINTER(c_uint8)(), c_size_t()
    _check(fn(*args, ctypes.byref(d), ctypes.byref(n)))
    try:
        return ctypes.string_at(d, n.value)
    finally:
        _L.bk_buffer_free(d, n.value)


def _str_arg(s, name):
    if isinstance(s, _os.PathLike):
        s = _os.fspath(s)
    if not isinstance(s, str):
        raise TypeError(f"{name} must be a str or path, not {type(s).__name__}")
    return s.encode("utf-8")


def _pictures(pictures):
    """A sources handle holding `pictures` (a dict of name to Raster or bytes), or None."""
    if not pictures:
        return None
    p = _Pictures()
    for name, v in pictures.items():
        n = _str_arg(name, "picture name")
        if isinstance(v, Raster):
            p._name()
            _check(_L.bk_img_sources_add_image(p._h, n, len(n), v._handle))
        elif isinstance(v, (bytes, bytearray, memoryview)):
            p._name()
            b = bytes(v)
            _check(_L.bk_img_sources_add_bytes(p._h, n, len(n), b, len(b)))
        else:
            raise TypeError(f"picture {name!r} must be a Raster or bytes, not {type(v).__name__}")
    return p


def _apply_text(options):
    return _text(options) if options else b""


_ERROR_KINDS = {"limit": 1, "format": 2, "io": 3, "invalid": 4, "cancelled": 5}
# The library's own step objects, kept alive while the library holds the step (it calls release when it lets go).
_HELD = {}
_HELD_NEXT = [1]


def _custom(fn, name):
    """A BkImgCustomStep calling `fn(raster, meta)` (on the library's threads, holding the GIL)."""
    key = _HELD_NEXT[0]
    _HELD_NEXT[0] += 1

    def run(user, r, m, out):
        try:
            rh, mh = c_void_p(), c_void_p()
            _check(_L.bk_img_raster_clone(r, ctypes.byref(rh)))
            _check(_L.bk_img_meta_clone(m, ctypes.byref(mh)))
            got = fn(Raster._adopt(rh.value), Meta._adopt(mh.value))
            if got is None:
                return 0
            if isinstance(got, Raster):
                raster, meta = got, None
            elif isinstance(got, tuple) and len(got) == 2 and isinstance(got[0], Raster) and isinstance(got[1], Meta):
                raster, meta = got
            else:
                raise TypeError(f"custom step {name!r} must return a Raster, (Raster, Meta) or None, "
                                f"not {type(got).__name__}")
            h = c_void_p()
            _check(_L.bk_img_raster_clone(raster._handle, ctypes.byref(h)))
            out.contents.raster = h.value
            if meta is not None:
                h = c_void_p()
                _check(_L.bk_img_meta_clone(meta._h, ctypes.byref(h)))
                out.contents.meta = h.value
            return 0
        except BaseException as e:  # noqa: BLE001 - every failure becomes the step's error
            kind = _ERROR_KINDS.get(getattr(e, "kind", None), 4) if isinstance(e, ImagingError) else 4
            msg = (str(e) if isinstance(e, ImagingError) else f"{type(e).__name__}: {e}").encode("utf-8")
            _L.bk_img_set_error(kind, msg, len(msg))
            return -4

    def release(user):
        _HELD.pop(key, None)

    run_cb, release_cb = _RUN_FN(run), _RELEASE_FN(release)
    _HELD[key] = (run_cb, release_cb, fn)
    return _CustomStep(ctypes.cast(run_cb, c_void_p), ctypes.cast(release_cb, c_void_p), None)


class Pipeline:
    """Steps applied in order: `Pipeline()` is empty, `Pipeline([{"resize": {"long_edge": 1200}}, ...])` holds
    steps given as dicts (or their JSON text), Rasters and bytes in them being their pictures and data. Build it
    with `append`, `then`, `insert` and `custom` (a step of Python code), read it with `from_text` / `load`, write it
    with `to_text` / `save`, and run it with `apply` / `apply_animated`."""

    def __init__(self, steps=()):
        h = c_void_p()
        _check(_L.bk_img_pipeline_new(ctypes.byref(h)))
        self._h = h.value
        for st in steps:
            self.append(st)

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    def __del__(self, _free=_L.bk_img_pipeline_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @classmethod
    def from_text(cls, text, base="", pictures=None):
        """A pipeline read from a `brightkiln_pipeline` document's JSON text, relative paths joined to `base`;
        `pictures` (a dict of name to Raster or bytes) are taken for the names the steps give before files are
        read."""
        t = text.encode("utf-8") if isinstance(text, str) else bytes(text)
        b = _fsopt(base, "base")
        src = _pictures(pictures)
        h = c_void_p()
        try:
            _check(_L.bk_img_pipeline_from_text(t, len(t), b, len(b), src.handle if src else None, ctypes.byref(h)))
        finally:
            if src:
                src.close()
        return cls._adopt(h.value)

    @classmethod
    def load(cls, path, pictures=None):
        """A pipeline read from a file (JSON or the binary form), relative paths taken from its folder."""
        p = _fspath(path)
        src = _pictures(pictures)
        h = c_void_p()
        try:
            _check(_L.bk_img_pipeline_load(p, len(p), src.handle if src else None, ctypes.byref(h)))
        finally:
            if src:
                src.close()
        return cls._adopt(h.value)

    def to_text(self, base=""):
        """The `brightkiln_pipeline` document as JSON text, paths inside `base` relative to it (pictures given as
        Rasters are written as their names, ``"@0"``, ...). Custom steps have no text form."""
        b = _fsopt(base, "base")
        return _bytes_out(_L.bk_img_pipeline_to_text, self._h, b, len(b)).decode("utf-8")

    def save(self, path):
        """Writes `to_text` to a file, paths relative to its folder."""
        p = _fspath(path)
        _check(_L.bk_img_pipeline_save(self._h, p, len(p)))

    def copy(self):
        """A copy (custom steps shared)."""
        h = c_void_p()
        _check(_L.bk_img_pipeline_clone(self._h, ctypes.byref(h)))
        return Pipeline._adopt(h.value)

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_img_pipeline_step_count(self._h, ctypes.byref(n)))
        return n.value

    def names(self):
        """Every step's name (a custom step's own name), in order."""
        return [_out(_L.bk_img_pipeline_step_name, self._h, i, guess=32).decode() for i in range(len(self))]

    def __getitem__(self, i):
        """Step `i` as a dict (a custom step has none: an error)."""
        n = len(self)
        if not -n <= i < n:
            raise IndexError(f"the pipeline has {n} steps")
        return _json.loads(_bytes_out(_L.bk_img_pipeline_step_text, self._h, i % n))

    def insert(self, i, step):
        """Inserts a step (a dict or JSON text) before step `i`."""
        pics = _Pictures()
        try:
            t = _step_text(step, pics)
            _check(_L.bk_img_pipeline_insert_step(self._h, _uint(i, "index", 64), t, len(t), pics.handle))
        finally:
            pics.close()

    def append(self, step):
        """Adds a step (a dict or JSON text) at the end."""
        self.insert(len(self), step)
        return self

    def then(self, name, **options):
        """Adds the step `name` with keyword arguments as its keys; gives the pipeline, to chain."""
        return self.append({name: options})

    def custom(self, fn, name="custom", index=None):
        """Adds a step of Python code: ``fn(raster, meta)`` returns a Raster, ``(Raster, Meta)`` or None (keep the
        image). A batch run may call it on several threads (each call holds the GIL, so calls run one at a time);
        an exception becomes the step's error. It has no text form."""
        if not callable(fn):
            raise TypeError("fn must be callable")
        n = _str_arg(name, "name")
        st = _custom(fn, name)
        _check(_L.bk_img_pipeline_insert_custom(self._h, len(self) if index is None else _uint(index, "index", 64),
                                                n, len(n), ctypes.byref(st)))
        return self

    def __delitem__(self, i):
        n = len(self)
        if not -n <= i < n:
            raise IndexError(f"the pipeline has {n} steps")
        _check(_L.bk_img_pipeline_remove_step(self._h, i % n))

    def apply(self, raster, meta=None, control=None, **options):
        """Runs every step on `raster` (and `meta`): a new Raster, or ``(Raster, Meta)`` when `meta` is given.
        Keyword arguments are the apply options (``limits``, ``compose``)."""
        if meta is not None and not isinstance(meta, Meta):
            raise TypeError(f"meta must be an imaging.Meta, not {type(meta).__name__}")
        t = _apply_text(options)
        out = _Image()
        _check(_L.bk_img_pipeline_apply(self._h, _raster_arg(raster, "raster"),
                                        meta._h if meta is not None else None, t, len(t), _ctl(control),
                                        ctypes.byref(out)))
        r, m = Raster._adopt(out.raster), Meta._adopt(out.meta)
        return (r, m) if meta is not None else r

    def apply_animated(self, anim, control=None, **options):
        """Runs every step on an animation's composed canvases and rebuilds its frames: a new `Animation`."""
        if not isinstance(anim, Animation):
            raise TypeError(f"anim must be an imaging.Animation, not {type(anim).__name__}")
        t = _apply_text(options)
        h = c_void_p()
        _check(_L.bk_img_pipeline_apply_animated(self._h, anim._h, t, len(t), _ctl(control), ctypes.byref(h)))
        return Animation._adopt(h.value)


_STATUS = ("done", "planned", "processed", "skipped", "failed", "not_run")
_SKIP = (None, "exists", "up_to_date")


def _text_at(p, n):
    return ctypes.string_at(p, n).decode("utf-8", "replace") if p else None


def _path_at(p, n):
    return _fsstr(ctypes.string_at(p, n)) if p else None


Item = _namedtuple("Item", "index name status skip error error_kind format step frame outputs warnings path")
Item.__doc__ = """One item of a batch run: `index`, `name`, `status` (``"done"``, ``"planned"``, ``"processed"``,
``"skipped"``, ``"failed"``, ``"not_run"``), `skip` (``"exists"``, ``"up_to_date"`` or None), `error` and `error_kind`
(None unless failed), the input's `format` (a `Format` or None), the failing `step` and `frame` (or None), `outputs`
(a list of `Output`; in an `on_item` call, their number), `warnings` (a list of texts; in an `on_item` call, their
number) and the input's `path` (or None)."""

Output = _namedtuple("Output", "name path format width height frame size data")
Output.__doc__ = """One output of an item: file `name` and `path` (or None), `format`, `width`, `height`, `frame`
(or None), `size` in bytes, and `data` (the bytes of a memory output, else None)."""

Totals = _namedtuple("Totals", "items done planned processed skipped failed not_run outputs bytes warnings ignored")
Totals.__doc__ = """A batch run's counts (`Report.totals`): `items`, then how many were `done`, `planned` and
`processed` (dry runs), `skipped`, `failed` and `not_run`, the `outputs` written and their `bytes`, the
`warnings`, and the files a folder input `ignored` (not selected)."""
Progress = _namedtuple("Progress", "total finished done skipped failed in_flight bytes_in_flight")
Progress.__doc__ = """A running batch's counts (`Control.progress`): items in the run (`total`), whose result is
final (`finished`: `done`, `skipped` or `failed`), being worked on (`in_flight`) and their memory estimate in bytes
(`bytes_in_flight`)."""


def _item(it, outputs, warnings, path):
    kind = _KIND_NAMES.get(it.error_kind)
    return Item(it.index, _text_at(it.name, it.name_len) or "", _STATUS[it.status], _SKIP[it.skip],
                _text_at(it.error, it.error_len), kind, Format._all[it.format - 1] if it.format else None,
                None if it.step < 0 else it.step, None if it.frame < 0 else it.frame, outputs, warnings, path)


class Report:
    """What a batch run did: `items` (a list of `Item`), `totals`, `summary`, `cancelled`, `error` (why the run
    could not start, or None), `warnings` (the run's own), `to_text` and `save` (a `brightkiln_report` document).
    Memory outputs' bytes are in each `Output.data`."""

    def __init__(self, *args, **kwargs):
        raise TypeError("a Report comes from Batch.run")

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        t = _Totals()
        _check(_L.bk_img_report_totals(handle, ctypes.byref(t)))
        self.totals = Totals(t.items, t.done, t.planned, t.processed, t.skipped, t.failed, t.not_run, t.outputs,
                             t.bytes, t.warnings, t.ignored)
        self.cancelled = bool(t.cancelled)
        self.error = _out(_L.bk_img_report_error, handle).decode() if t.has_error else None
        self.error_kind = _KIND_NAMES.get(t.error_kind)
        self.warnings = [_out(_L.bk_img_report_warning, handle, i).decode() for i in range(t.run_warnings)]
        self.summary = _out(_L.bk_img_report_summary, handle).decode()
        n = c_size_t()
        _check(_L.bk_img_report_item_count(handle, ctypes.byref(n)))
        items = []
        for i in range(n.value):
            it = _Item()
            _check(_L.bk_img_report_item(handle, i, ctypes.byref(it)))
            outs = []
            for k in range(it.outputs):
                o = _Output()
                _check(_L.bk_img_report_item_output(handle, i, k, ctypes.byref(o)))
                data = _bytes_out(_L.bk_img_report_take_output_bytes, handle, i, k) if o.has_bytes else None
                outs.append(Output(_text_at(o.name, o.name_len), _path_at(o.path, o.path_len),
                                   Format._all[o.format - 1], o.width, o.height, None if o.frame < 0 else o.frame,
                                   o.size, data))
            ws = [_out(_L.bk_img_report_item_warning, handle, i, w).decode() for w in range(it.warnings)]
            path = _fsstr(_out(_L.bk_img_report_item_path, handle, i)) or None
            items.append(_item(it, outs, ws, path))
        self.items = items
        return self

    def __del__(self, _free=_L.bk_img_report_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    def __repr__(self):
        return f"<imaging.Report {self.summary}>"

    def to_text(self, base=""):
        """The `brightkiln_report` document as JSON text, paths inside `base` relative to it."""
        b = _fsopt(base, "base")
        return _bytes_out(_L.bk_img_report_to_text, self._h, b, len(b)).decode("utf-8")

    def save(self, path):
        """Writes `to_text` to a file, paths relative to its folder."""
        p = _fspath(path)
        _check(_L.bk_img_report_save(self._h, p, len(p)))


class Batch:
    """A batch job: inputs, a `Pipeline` and where the results go. ``Batch(pipeline, output="memory")`` starts
    one (`output` is ``"memory"`` or the batch document's output, ``{"folder": {"path": "out", "template":
    "{stem}.webp"}}``); `from_text` / `load` read a `brightkiln_batch` document; `add_input` adds files, folders,
    bytes, rasters and animations; `run` runs it."""

    def __init__(self, pipeline=None, output="memory", inputs=(), base=""):
        if pipeline is not None and not isinstance(pipeline, Pipeline):
            pipeline = Pipeline(pipeline)
        h = c_void_p()
        _check(_L.bk_img_batch_new(pipeline._h if pipeline is not None else None, ctypes.byref(h)))
        self._h = h.value
        self.set_output(output, base)
        for i in inputs:
            self.add_input(i, base=base)

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    def __del__(self, _free=_L.bk_img_batch_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @classmethod
    def from_text(cls, text, base="", pictures=None):
        """A batch read from a `brightkiln_batch` document's JSON text (as `Pipeline.from_text`)."""
        t = text.encode("utf-8") if isinstance(text, str) else bytes(text)
        b = _fsopt(base, "base")
        src = _pictures(pictures)
        h = c_void_p()
        try:
            _check(_L.bk_img_batch_from_text(t, len(t), b, len(b), src.handle if src else None, ctypes.byref(h)))
        finally:
            if src:
                src.close()
        return cls._adopt(h.value)

    @classmethod
    def load(cls, path, pictures=None):
        """A batch read from a file, relative paths taken from its folder."""
        p = _fspath(path)
        src = _pictures(pictures)
        h = c_void_p()
        try:
            _check(_L.bk_img_batch_load(p, len(p), src.handle if src else None, ctypes.byref(h)))
        finally:
            if src:
                src.close()
        return cls._adopt(h.value)

    def to_text(self, base=""):
        """The `brightkiln_batch` document as JSON text (inputs in memory have none: an error)."""
        b = _fsopt(base, "base")
        return _bytes_out(_L.bk_img_batch_to_text, self._h, b, len(b)).decode("utf-8")

    def save(self, path):
        """Writes `to_text` to a file, paths relative to its folder."""
        p = _fspath(path)
        _check(_L.bk_img_batch_save(self._h, p, len(p)))

    def copy(self):
        """A copy."""
        h = c_void_p()
        _check(_L.bk_img_batch_clone(self._h, ctypes.byref(h)))
        return Batch._adopt(h.value)

    @property
    def pipeline(self):
        """A copy of the batch's pipeline; set it to a `Pipeline` (or a list of steps)."""
        h = c_void_p()
        _check(_L.bk_img_batch_pipeline(self._h, ctypes.byref(h)))
        return Pipeline._adopt(h.value)

    @pipeline.setter
    def pipeline(self, p):
        if not isinstance(p, Pipeline):
            p = Pipeline(p)
        _check(_L.bk_img_batch_set_pipeline(self._h, p._h))

    @property
    def input_count(self):
        """How many inputs the batch has (a folder is one)."""
        n = c_size_t()
        _check(_L.bk_img_batch_input_count(self._h, ctypes.byref(n)))
        return n.value

    def add_input(self, source, name=None, meta=None, base=""):
        """Adds an input: a path (str or path-like: a file), a dict as the batch document writes inputs
        (``{"folder": {"path": "in"}}``), bytes (a file's contents, `name` needed), a `Raster` (with `meta`, `name`
        needed) or an `Animation` (`name` needed). Relative paths are joined to `base`."""
        b = _fsopt(base, "base")
        if isinstance(source, (str, _os.PathLike)):
            source = {"file": _os.fspath(source)}
        if isinstance(source, dict):
            t = _text(source)
            _check(_L.bk_img_batch_add_input(self._h, t, len(t), b, len(b)))
            return
        if name is None:
            raise TypeError("an input in memory needs a name (what the output template sees)")
        n = _str_arg(name, "name")
        if isinstance(source, Raster):
            if meta is not None and not isinstance(meta, Meta):
                raise TypeError(f"meta must be an imaging.Meta, not {type(meta).__name__}")
            _check(_L.bk_img_batch_add_input_raster(self._h, n, len(n), source._handle,
                                                    meta._h if meta is not None else None))
        elif isinstance(source, Animation):
            _check(_L.bk_img_batch_add_input_anim(self._h, n, len(n), source._h))
        elif isinstance(source, (bytes, bytearray, memoryview)):
            d = bytes(source)
            _check(_L.bk_img_batch_add_input_bytes(self._h, n, len(n), d, len(d)))
        else:
            raise TypeError(f"an input is a path, a dict, bytes, a Raster or an Animation, not {type(source).__name__}")

    def clear_inputs(self):
        """Removes every input."""
        _check(_L.bk_img_batch_clear_inputs(self._h))

    def set_output(self, output, base=""):
        """Sets where the results go: ``"memory"`` or ``{"folder": {...}}`` (relative paths joined to `base`)."""
        t = _text(output)
        b = _fsopt(base, "base")
        _check(_L.bk_img_batch_set_output(self._h, t, len(t), b, len(b)))

    @property
    def settings(self):
        """The batch's settings as the batch document writes them, every key included: a dict of
        ``output_format``, ``existing``, ``animation_in``, ``animation_out`` and ``open``."""
        return _json.loads(_out(_L.bk_img_batch_settings, self._h).decode("utf-8"))

    def set_settings(self, **settings):
        """Sets any of the settings (keywords ``output_format``, ``existing``, ``animation_in``,
        ``animation_out``, ``open``, with the batch document's values: ``output_format={"fixed": {"webp": {}}}``,
        ``existing="skip"``); the others keep theirs. One call, checked whole: nothing changes when a value is
        refused (ValueError), and threads setting different keys at once never lose one."""
        t = _text(settings)
        _check(_L.bk_img_batch_set_settings(self._h, t, len(t)))

    def _setting(name, doc):  # noqa: N805 - builds the properties below
        return property(lambda self: self.settings[name], lambda self, v: self.set_settings(**{name: v}), None, doc)

    output_format = _setting("output_format", """Which format to write, as the batch document writes it:
        ``{"fixed": {"webp": {}}}``, ``{"same_as_input": {...}}`` or ``{"by_input": {...}}``.""")
    existing = _setting("existing", """What to do about existing files: ``"error"`` (the default), ``"skip"``,
        ``"replace"`` or ``"skip_up_to_date"``.""")
    animation_in = _setting("animation_in", """How animated inputs are read: ``"keep"`` (the default) or
        ``"first_frame"``.""")
    animation_out = _setting("animation_out", """What happens to animations written to a format that cannot hold
        them: ``"first_frame"`` (the default), ``"error"`` or ``"frames"``.""")
    open = _setting("open", """How files are read (``limits``, ``keep_metadata``, ``strict``, ``allow_partial``,
        ``expand_palette``, ``max_file_bytes``, ``page``), as a dict of the non-default keys.""")
    del _setting

    def run(self, control=None, on_item=None, **options):
        """Runs the batch: a `Report`. Keyword arguments are the run options (``in_flight``,
        ``max_in_flight_bytes``, ``stop_on_error``, ``dry_run``); `control` gives the threads, the cancel flag and
        the progress counts (`Control.progress`). `on_item(item)` is called with each `Item`, in item order, on
        this thread; a true return cancels the run, and an exception cancels it and is raised again when it has
        stopped (with the report as its ``report``)."""
        t = _apply_text(options)
        raised = []
        cb = None
        if on_item is not None:
            def call(user, p):
                if raised:
                    return 1
                it = p.contents
                try:
                    return 1 if on_item(_item(it, it.outputs, it.warnings, None)) else 0
                except BaseException as e:  # noqa: BLE001 - raised again after the run
                    raised.append(e)
                    return 1
            cb = _ON_ITEM_FN(call)
        h = c_void_p()
        _check(_L.bk_img_batch_run(self._h, t, len(t), _ctl(control), cb if cb is not None else _ON_ITEM_FN(),
                                   None, ctypes.byref(h)))
        report = Report._adopt(h.value)
        if raised:
            raised[0].report = report
            raise raised[0]
        return report


def _control_progress(self):
    """The counts of the latest batch run given this control (`Progress`: total, finished, done, skipped, failed,
    in_flight, bytes_in_flight)."""
    p = _Progress()
    _check(_L.bk_control_progress(self._h, ctypes.byref(p)))
    return Progress(p.total, p.finished, p.done, p.skipped, p.failed, p.in_flight, p.bytes_in_flight)


__all__ += ["Pipeline", "Batch", "Report", "Item", "Output", "Totals", "Progress"]

# Layered documents (0.34): in their own file, imported here.
from ._imaging_doc import (BLEND_MODES, Document, FilterPreview, HistoryInfo, HistoryStep, Layer,  # noqa: E402
                           LayerFile, LayerMask, LiveStroke, LoadedDocument, OraFile, PsdFile, Renderer, Script,
                           load_document, open_document, read_preview, View, RenderCache, CacheStats,
                           VIEW_DEFAULTS, CACHE_DEFAULT_BUDGET, Tools, ToolEvent, TOOLS, TOOL_CURSORS,
                           TOOL_EVENT_KINDS, RULER_UNITS, RulerMark, TransformNumbers, TextFontInfo,
                           TextLayoutInfo)

__all__ += ["Document", "Layer", "LayerMask", "Renderer", "BLEND_MODES", "LayerFile", "LoadedDocument",
            "OraFile", "PsdFile", "load_document", "open_document", "read_preview", "HistoryInfo", "HistoryStep", "Script",
            "LiveStroke", "FilterPreview", "View", "RenderCache", "CacheStats", "VIEW_DEFAULTS", "Tools", "ToolEvent",
            "TOOLS", "TOOL_CURSORS", "TOOL_EVENT_KINDS", "RULER_UNITS", "RulerMark", "TransformNumbers",
            "CACHE_DEFAULT_BUDGET", "TextFontInfo", "TextLayoutInfo"]

# Colour management (0.34): in its own file, imported here.
from ._imaging_color import (Curve, Profile, ProfileHeader, Transform, profile_header, SRGB_PRIMARIES,  # noqa: E402
                             DISPLAY_P3_PRIMARIES)

__all__ += ["Curve", "Profile", "ProfileHeader", "Transform", "profile_header", "SRGB_PRIMARIES",
            "DISPLAY_P3_PRIMARIES"]

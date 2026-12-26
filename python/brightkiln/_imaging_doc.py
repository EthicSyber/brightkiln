"""Layered documents: `imaging.Document`, `imaging.Layer`, `imaging.LayerMask`, `imaging.Renderer`,
`imaging.Script`, `imaging.View` and `imaging.RenderCache` (the C API's `bk_img_doc_*`, `bk_img_renderer_*`,
`bk_img_script_*`, `bk_img_view_*` and `bk_img_cache_*`; Rust's `brightkiln::imaging::doc`). Imported into
`brightkiln.imaging`."""
import ctypes
import json as _json
import os as _os
from collections import namedtuple as _namedtuple
from contextlib import contextmanager as _contextmanager
from ctypes import POINTER, Structure, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p

from . import _L, CursorShape as _CursorShape, text as _textmod
from ._paths import fsopt as _fsopt, fspath as _fspath
from .data import DataError
from .imaging import (ImagingError, GREY8, RGBA8, Format, Meta, Pipeline, Projective, Raster, _buffer, _bytes_out, _check, _ctl,
                      _decoded_warnings, _doubles, _encode_text, _fmt, _meta, _out, _PixFmt, _Rect, _rect, _text,
                      _uint)

_P, _S, _U, _B = c_void_p, c_size_t, c_uint32, c_char_p
_PS, _PU, _PP, _PQ = POINTER(c_size_t), POINTER(c_uint32), POINTER(c_void_p), POINTER(c_uint64)


_COMBINES = {"replace": 0, "add": 1, "subtract": 2, "intersect": 3}


def _combine(c):
    v = _COMBINES.get(c)
    if v is None:
        raise ValueError(f"combine is \"replace\", \"add\", \"subtract\" or \"intersect\", not {c!r}")
    return v


def _points(points):
    flat = []
    for p in points:
        x, y = p
        flat += [float(x), float(y)]
    return (c_float * len(flat))(*flat), len(flat) // 2


_BRUSH_KEYS = ("size", "hardness", "opacity", "flow", "spacing", "size_pressure", "opacity_pressure")


def _stroke_points(points):
    """Points as ``x, y, pressure`` floats: ``(x, y)`` (full pressure) or ``(x, y, pressure)`` each."""
    flat = []
    for p in points:
        if len(p) == 2:
            flat += [float(p[0]), float(p[1]), 1.0]
        elif len(p) == 3:
            flat += [float(p[0]), float(p[1]), float(p[2])]
        else:
            raise ValueError("a stroke's point is (x, y) or (x, y, pressure)")
    return (c_float * len(flat))(*flat), len(flat) // 3


def _stroke_settings(tool, mask, brush, color=None, blend="normal", source=None, offset=(0, 0)):
    """A stroke's option text and checks of the brush's keys."""
    for k in brush:
        if k not in _BRUSH_KEYS:
            raise TypeError(f"unknown brush setting {k!r} (expected one of {', '.join(_BRUSH_KEYS)})")
    o = {"mask": bool(mask), "tool": tool, "brush": {k: float(v) for k, v in brush.items()}}
    if tool == "brush":
        o["color"] = [float(c) for c in (color if color is not None else (0, 0, 0, 1))]
        o["blend"] = blend
    elif tool == "clone":
        dx, dy = offset
        o.update({"layer": _layer_id(source), "dx": int(dx), "dy": int(dy), "blend": blend})
    elif tool != "eraser":
        raise ValueError(f"a stroke's tool is \"brush\", \"eraser\" or \"clone\", not {tool!r}")
    return _text(o)


class LiveStroke:
    """A stroke being painted (`Document.live_stroke`): `add` points, then `end` (one step) or `cancel`."""

    def __init__(self, doc):
        self._doc = doc
        self.live = True

    def add(self, points):
        """Adds points (``(x, y)`` or ``(x, y, pressure)``) and paints them at once."""
        a, n = _stroke_points(points)
        _check(_L.bk_img_doc_stroke_add(self._doc._handle, a, n))

    def end(self):
        """Ends the stroke: one step (none when it changed nothing)."""
        if self.live:
            self.live = False
            _check(_L.bk_img_doc_stroke_end(self._doc._handle))

    def cancel(self):
        """Ends the stroke leaving the layer as it was."""
        if self.live:
            self.live = False
            _check(_L.bk_img_doc_stroke_cancel(self._doc._handle))


def _layer_id(layer):
    """A layer's id: 0 for None, a `Layer`'s own, or a number."""
    if layer is None:
        return 0
    i = getattr(layer, "id", layer)
    if not isinstance(i, int) or i < 0:
        raise TypeError("a layer is an imaging.Layer, its id or None")
    return i


class _NewLayer(Structure):
    _fields_ = [("parent", c_uint64), ("index", c_size_t), ("name", c_char_p), ("name_len", c_size_t)]


class _LayerInfo(Structure):
    _fields_ = [("kind", c_uint32), ("visible", c_uint8), ("locked", c_uint8), ("clip", c_uint8),
                ("pass_through", c_uint8), ("blend", c_uint32), ("opacity", c_float), ("x", c_int32),
                ("y", c_int32), ("width", c_uint32), ("height", c_uint32), ("children", c_size_t),
                ("has_mask", c_uint8)]


class _MaskInfo(Structure):
    _fields_ = [("x", c_int32), ("y", c_int32), ("reveal_outside", c_uint8), ("enabled", c_uint8)]


class _HistLimits(Structure):
    _fields_ = [("max_bytes", c_uint64), ("max_steps", c_size_t)]


class _HistInfo(Structure):
    _fields_ = [("on", c_uint8), ("in_step", c_uint8), ("undo_steps", c_size_t), ("redo_steps", c_size_t),
                ("bytes", c_uint64), ("max_bytes", c_uint64), ("max_steps", c_size_t), ("oversize", c_uint64)]


_N, _I, _M = POINTER(_NewLayer), POINTER(_LayerInfo), POINTER(_MaskInfo)
_sig = {
    "bk_img_doc_new": [_U, _U, _U, _PP],
    "bk_img_doc_clone": [_P, _PP],
    "bk_img_doc_free": [_P],
    "bk_img_doc_equal": [_P, _P],
    "bk_img_doc_info": [_P, _PU, _PU, _PU],
    "bk_img_doc_set_depth": [_P, _U],
    "bk_img_doc_meta": [_P, _PP],
    "bk_img_doc_set_meta": [_P, _P],
    "bk_img_doc_layer_count": [_P, c_uint64, _PS],
    "bk_img_doc_layer_at": [_P, c_uint64, _S, _PQ],
    "bk_img_doc_layer_location": [_P, c_uint64, _PQ, _PS],
    "bk_img_doc_ids": [_P, _PQ, _S, _PS],
    "bk_img_doc_add_pixels": [_P, _N, _P, c_int32, c_int32, _PQ],
    "bk_img_doc_add_group": [_P, _N, c_uint8, _PQ],
    "bk_img_doc_add_adjustment": [_P, _N, _B, _S, _PQ],
    "bk_img_doc_remove": [_P, c_uint64],
    "bk_img_doc_move": [_P, c_uint64, c_uint64, _S],
    "bk_img_doc_duplicate": [_P, c_uint64, _PQ],
    "bk_img_doc_layer_info": [_P, c_uint64, _I],
    "bk_img_doc_layer_set_info": [_P, c_uint64, _I],
    "bk_img_doc_layer_update": [_P, c_uint64, _I, _U],
    "bk_img_doc_layer_name": [_P, c_uint64, _P, _S, _PS],
    "bk_img_doc_layer_set_name": [_P, c_uint64, _B, _S],
    "bk_img_doc_layer_pixels": [_P, c_uint64, _PP],
    "bk_img_doc_layer_set_pixels": [_P, c_uint64, _P],
    "bk_img_doc_layer_write": [_P, c_uint64, POINTER(_Rect), POINTER(_PixFmt), _P, _S, _S],
    "bk_img_doc_layer_step": [_P, c_uint64, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_doc_layer_set_step": [_P, c_uint64, _B, _S],
    "bk_img_doc_layer_mask": [_P, c_uint64, _M, _PP],
    "bk_img_doc_layer_set_mask": [_P, c_uint64, _M, _P],
    "bk_img_doc_layer_remove_mask": [_P, c_uint64],
    "bk_img_doc_layer_write_mask": [_P, c_uint64, POINTER(_Rect), POINTER(_PixFmt), _P, _S, _S],
    "bk_img_doc_history_on": [_P, POINTER(_HistLimits)],
    "bk_img_doc_history_off": [_P],
    "bk_img_doc_history_info": [_P, POINTER(_HistInfo)],
    "bk_img_doc_history_step": [_P, _S, _P, _S, _PS, _PQ],
    "bk_img_doc_history_clear": [_P],
    "bk_img_doc_undo": [_P],
    "bk_img_doc_redo": [_P],
    "bk_img_doc_step_begin": [_P, _B, _S, _B, _S],
    "bk_img_doc_step_end": [_P],
    "bk_img_doc_step_cancel": [_P],
    "bk_img_doc_render": [_P, POINTER(_Rect), _P, _PP],
    "bk_img_doc_flatten": [_P, _P, _PP],
    "bk_img_doc_stamp": [_P, _PQ],
    "bk_img_doc_changed_since": [_P, c_uint64, POINTER(_Rect), _S, _PS],
    "bk_img_renderer_new": [_PP],
    "bk_img_renderer_free": [_P],
    "bk_img_renderer_render": [_P, _P, POINTER(_Rect), _P, _PP],
    "bk_img_renderer_clear": [_P],
    "bk_img_renderer_stats": [_P, _PQ, _PS],
}
for _n, _a in _sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a

_PD = POINTER(ctypes.c_double)
for _n, _a in {
    "bk_img_doc_content_bounds": [_P, c_uint64, _B, _S, POINTER(c_int32)],
    "bk_img_doc_translate": [_P, c_uint64, c_int32, c_int32, _B, _S],
    "bk_img_doc_transform": [_P, c_uint64, _PD, _B, _S],
    "bk_img_doc_orient_layer": [_P, c_uint64, _U, _B, _S],
    "bk_img_doc_move_selected": [_P, c_uint64, c_uint8, c_int32, c_int32],
    "bk_img_doc_transform_selected": [_P, c_uint64, c_uint8, _PD, _B, _S],
    "bk_img_doc_select_translate": [_P, c_int32, c_int32],
    "bk_img_doc_select_transform": [_P, _PD, c_uint8],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


class _TextFont(Structure):
    _fields_ = [("data", c_void_p), ("len", c_size_t), ("face", c_uint32)]


class _TextFontInfo(Structure):
    _fields_ = [("data", POINTER(c_uint8)), ("len", c_size_t), ("face", c_uint32), ("stand_in", c_uint32)]


class _TextLayoutInfo(Structure):
    _fields_ = [("offset_x", ctypes.c_double), ("offset_y", ctypes.c_double), ("shown", c_size_t),
                ("placement", ctypes.c_double * 6)]


TextFontInfo = _namedtuple("TextFontInfo", "family data face stand_in")
TextFontInfo.__doc__ = """One of a text layer's fonts (`Document.text_fonts`): its `family` name, its file's `data`, its
`face`, and `stand_in`: whether bk_sans stands in for it (a file the reader cannot read; its bytes are kept)."""
TextLayoutInfo = _namedtuple("TextLayoutInfo", "layout offset shown placement")
TextLayoutInfo.__doc__ = """A text layer laid out (`Document.text_layout_object`): its `text.Layout`, the layout's
`offset` (x, y) in text space (add it to the layout's positions), the lines `shown` and the layer's `placement`
``(a, b, c, d, e, f)``, text space to canvas."""


for _n, _a in {
    "bk_img_doc_add_text": [_P, _N, _B, _S, POINTER(_TextFont), _PQ],
    "bk_img_doc_set_text": [_P, c_uint64, _B, _S],
    "bk_img_doc_set_text_font": [_P, c_uint64, POINTER(_TextFont)],
    "bk_img_doc_text": [_P, c_uint64, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_doc_text_font": [_P, c_uint64, POINTER(POINTER(c_uint8)), _PS, POINTER(c_uint32), POINTER(c_uint8)],
    "bk_img_doc_text_layout": [_P, c_uint64, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_doc_rasterize": [_P, c_uint64],
    "bk_img_doc_add_text_font": [_P, c_uint64, _B, _S, POINTER(_TextFont)],
    "bk_img_doc_text_font_count": [_P, c_uint64, _PS],
    "bk_img_doc_text_font_at": [_P, c_uint64, _S, c_void_p, _S, _PS, POINTER(_TextFontInfo)],
    "bk_img_doc_text_layout_handle": [_P, c_uint64, POINTER(c_void_p), POINTER(_TextLayoutInfo)],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


def _font(font, face):
    """A font for the C calls: None (the built-in one), or a font file's bytes or path; with what keeps its bytes
    alive."""
    if font is None:
        return None, None
    if isinstance(font, (str, _os.PathLike)):
        with open(font, "rb") as f:
            font = f.read()
    b = bytes(font)
    buf = ctypes.create_string_buffer(b, len(b))
    return ctypes.byref(_TextFont(ctypes.cast(buf, c_void_p), len(b), int(face))), buf


def _style_css(style, what):
    if style is None:
        return None
    from .text import Style
    if isinstance(style, Style):
        return style.to_css()
    if isinstance(style, str):
        return style
    raise TypeError(f"{what} is a text.Style, CSS text or None")


def _byte_index(text, i, what):
    """A str index of `text` as a byte offset in its UTF-8."""
    if isinstance(i, bool) or not isinstance(i, int):
        raise TypeError(f"{what} must be an int")
    if not 0 <= i <= len(text):
        raise ValueError(f"{what} {i} is outside the text (0 to {len(text)})")
    return len(text[:i].encode("utf-8"))


def _char_index(text, b):
    """A byte offset in `text`'s UTF-8 as a str index."""
    return len(text.encode("utf-8")[:b].decode("utf-8", "ignore"))


def _spans_out(text, spans):
    """Spans (``(start, end, style)`` or `text.Span` values, str indices) as the settings' byte ranges."""
    out = []
    for sp in spans:
        if hasattr(sp, "start") and hasattr(sp, "style"):
            start, end, style = sp.start, sp.end, sp.style
        else:
            start, end, style = sp
        out.append({"start": _byte_index(text, start, "a span's start"), "end": _byte_index(text, end, "a span's end"),
                    "style": _style_css(style, "a span's style") or ""})
    return out


def _frame(frame):
    """A frame setting: "point", ``(width, height)`` (height None for no limit) or ``{"width": .., "height": ..}``."""
    if frame is None:
        return None
    if frame == "point":
        return "point"
    if isinstance(frame, dict):
        return {"area": dict(frame)}
    w, h = frame
    area = {"width": float(w)}
    if h is not None:
        area["height"] = float(h)
    return {"area": area}


def _text_settings(text, size, color, align, line_spacing, placement, antialias, style=None, spans=None,
                   frame=None, current_text=""):
    """A text layer's settings as the C calls read them (None: left out); span positions are str indices of `text`
    (else of `current_text`)."""
    s = {"text": text, "size": size, "line_spacing": line_spacing, "align": align, "antialias": antialias}
    s = {k: v for k, v in s.items() if v is not None}
    if color is not None:
        s["color"] = [float(c) for c in color]
    if placement is not None:
        p = [float(v) for v in placement]
        if len(p) != 6:
            raise ValueError("a placement is six numbers (a, b, c, d, e, f)")
        s["placement"] = p
    if "size" in s:
        s["size"] = float(s["size"])
    if "line_spacing" in s:
        s["line_spacing"] = float(s["line_spacing"])
    css = _style_css(style, "style")
    if css is not None:
        s["style"] = css
    if spans is not None:
        s["spans"] = _spans_out(text if text is not None else current_text, spans)
    f = _frame(frame)
    if f is not None:
        s["frame"] = f
    return s


def _matrix(projective):
    """A map's nine numbers: an `imaging.Projective` or nine numbers."""
    if isinstance(projective, Projective):
        return projective.matrix
    return tuple(projective)


class _Loaded(Structure):
    _fields_ = [("doc", c_void_p), ("kind", c_uint32), ("image_format", c_uint32)]


class _LayerFile(Structure):
    _fields_ = [("id", c_uint64), ("name", c_void_p), ("name_len", c_size_t), ("data", c_void_p), ("len", c_size_t)]


_PB = POINTER(POINTER(c_uint8))
_sig.update({
    "bk_img_doc_load": [_B, _S, _B, _S, _P, POINTER(_Loaded)],
    "bk_img_doc_open": [_B, _S, _B, _S, _P, POINTER(_Loaded)],
    "bk_img_doc_from_image": [_P, _P, _PP],
    "bk_img_doc_to_bkimage": [_P, _B, _S, _P, _PB, _PS],
    "bk_img_doc_save": [_P, _B, _S, _B, _S, _P],
    "bk_img_doc_to_ora": [_P, _B, _S, _P, _PB, _PS],
    "bk_img_doc_save_ora": [_P, _B, _S, _B, _S, _P],
    "bk_img_doc_to_psd": [_P, _B, _S, _P, _PB, _PS],
    "bk_img_doc_save_psd": [_P, _B, _S, _B, _S, _P],
    "bk_img_doc_save_as": [_P, _B, _S, _B, _S, _P],
    "bk_img_doc_read_preview": [_B, _S, _B, _S, _PP],
    "bk_img_doc_export": [_P, _B, _S, _P, _PB, _PS],
    "bk_img_doc_export_to": [_P, _B, _S, _B, _S, _P],
    "bk_img_doc_export_layers": [_P, _B, _S, _P, _PP],
    "bk_img_doc_export_layers_to": [_P, _B, _S, _B, _S, _P, _PS],
    "bk_img_doc_export_layers_to_files": [_P, _B, _S, _B, _S, _P, _PP],
    "bk_img_layer_files_path": [_P, _S, _P, _S, _PS],
    "bk_img_layer_files_count": [_P, _PS],
    "bk_img_layer_files_get": [_P, _S, POINTER(_LayerFile)],
    "bk_img_layer_files_free": [_P],
})
_sig.update({
    "bk_img_doc_record_start": [_P],
    "bk_img_doc_recording": [_P],
    "bk_img_doc_record_take": [_P, _PP],
    "bk_img_script_from_text": [_B, _S, _B, _S, _PP],
    "bk_img_script_load": [_B, _S, _PP],
    "bk_img_script_to_text": [_P, _PB, _PS],
    "bk_img_script_save": [_P, _B, _S, c_uint8],
    "bk_img_script_play": [_P, _P, _P],
    "bk_img_script_info": [_P, _PU, _PU, _PU, _PS],
    "bk_img_script_new_document": [_P, _PP],
    "bk_img_script_free": [_P],
})
_PF = POINTER(c_float)
_sig.update({
    "bk_img_doc_selection": [_P, _PP],
    "bk_img_doc_selection_stamp": [_P, _PQ],
    "bk_img_doc_set_selection": [_P, _P, _U],
    "bk_img_doc_select_rect": [_P, c_float, c_float, c_float, c_float, _U, c_uint8],
    "bk_img_doc_select_ellipse": [_P, c_float, c_float, c_float, c_float, _U, c_uint8],
    "bk_img_doc_select_polygon": [_P, _PF, _S, _U, c_uint8],
    "bk_img_doc_select_lasso": [_P, _PF, _S, _U, c_uint8],
    "bk_img_doc_select_wand": [_P, c_int32, c_int32, _B, _S, _U],
    "bk_img_doc_select_color_range": [_P, _B, _S, _U],
    "bk_img_doc_select_from_layer": [_P, c_uint64, _U, _U],
    "bk_img_doc_select_all": [_P],
    "bk_img_doc_select_none": [_P],
    "bk_img_doc_select_invert": [_P],
    "bk_img_doc_select_grow": [_P, _U],
    "bk_img_doc_select_shrink": [_P, _U],
    "bk_img_doc_select_feather": [_P, c_float],
    "bk_img_doc_select_border": [_P, _U],
    "bk_img_doc_selection_to_mask": [_P, c_uint64],
    "bk_img_doc_selection_to_alpha": [_P, c_uint64],
    "bk_img_doc_set_threads": [_P, _U],
})
_sig.update({
    "bk_img_doc_stroke": [_P, c_uint64, _B, _S, _P, _PF, _S],
    "bk_img_doc_stroke_begin": [_P, c_uint64, _B, _S, _P],
    "bk_img_doc_stroke_add": [_P, _PF, _S],
    "bk_img_doc_stroke_end": [_P],
    "bk_img_doc_stroke_cancel": [_P],
    "bk_img_doc_stroke_active": [_P],
    "bk_img_doc_pick": [_P, c_int32, c_int32, _B, _S, _PF],
    "bk_img_doc_record_start_hashed": [_P],
    "bk_img_script_has_hashes": [_P],
    "bk_img_script_drop_hashes": [_P],
    "bk_img_doc_fill": [_P, c_uint64, c_int32, c_int32, _B, _S],
    "bk_img_doc_gradient": [_P, c_uint64, _B, _S],
    "bk_img_doc_shape": [_P, c_uint64, _B, _S, _PF, _S],
})
_sig.update({
    "bk_img_doc_selection_bounds": [_P, POINTER(_Rect)],
    "bk_img_doc_crop": [_P, c_int32, c_int32, _U, _U, c_uint8],
    "bk_img_doc_crop_to_selection": [_P, c_uint8],
    "bk_img_doc_canvas_size": [_P, _U, _U, _B, _S],
    "bk_img_doc_image_size": [_P, _U, _U, _B, _S],
    "bk_img_doc_orient": [_P, _U],
    "bk_img_doc_rotate": [_P, ctypes.c_double, _B, _S],
})
for _n in _sig:
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _sig[_n]
_sig.update({
    "bk_img_doc_filter": [_P, c_uint64, c_uint8, _P],
    "bk_img_doc_preview": [_P, c_uint64, c_uint8, _P, POINTER(_Rect), _PP],
    "bk_img_preview_progress": [_P, _PQ, _PQ],
    "bk_img_preview_state": [_P, _PU],
    "bk_img_preview_cancel": [_P],
    "bk_img_preview_wait": [_P, ctypes.c_int64, _PU],
    "bk_img_preview_is_current": [_P, _P, POINTER(c_int32)],
    "bk_img_preview_render": [_P, _P, POINTER(_Rect), _P, _PP],
    "bk_img_doc_apply_preview": [_P, _P],
    "bk_img_preview_free": [_P],
})
for _n in ("bk_img_doc_filter", "bk_img_doc_preview", "bk_img_preview_progress", "bk_img_preview_state",
           "bk_img_preview_cancel", "bk_img_preview_wait", "bk_img_preview_is_current", "bk_img_preview_render",
           "bk_img_doc_apply_preview", "bk_img_preview_free"):
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _sig[_n]
for _n in ("bk_img_doc_live_handles", "bk_img_renderer_live_handles", "bk_img_layer_files_live_handles",
           "bk_img_script_live_handles", "bk_img_preview_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []

BLEND_MODES = ("normal", "multiply", "screen", "overlay", "darken", "lighten", "color_dodge", "color_burn",
               "hard_light", "soft_light", "difference", "exclusion", "add", "subtract", "divide", "hue",
               "saturation", "color", "luminosity")
_KINDS = {1: "pixels", 2: "group", 3: "adjustment", 4: "text"}
_ORIENTATIONS = {"normal": 1, "mirror_horizontal": 2, "rotate180": 3, "mirror_vertical": 4, "transpose": 5,
                 "rotate90": 6, "transverse": 7, "rotate270": 8}
_DEPTHS = {8: 0, 16: 1}


HistoryStep = _namedtuple("HistoryStep", "name bytes")
HistoryStep.__doc__ = "A step of a document's history: its name and the bytes counted for it."


class HistoryInfo(_namedtuple("HistoryInfo", "on in_step undo_steps redo_steps bytes max_bytes max_steps oversize "
                                             "steps")):
    """Where a document's history stands (`Document.history`): whether it is `on`, whether a step is open
    (`in_step`), how many steps there are to undo and to redo, the `bytes` counted for them and the limits
    (`max_bytes`, `max_steps`), how many steps were dropped because each alone held more than `max_bytes`
    (`oversize`), and the `steps` as `HistoryStep`s in the order they were made: the `undo_steps` to undo first
    (oldest first), then those to redo (the next first)."""
    __slots__ = ()

    @property
    def undo_name(self):
        """The name of the step `Document.undo` would undo (None: nothing to undo)."""
        return self.steps[self.undo_steps - 1].name if self.undo_steps else None

    @property
    def redo_name(self):
        """The name of the step `Document.redo` would redo (None: nothing to redo)."""
        return self.steps[self.undo_steps].name if self.redo_steps else None


class LayerMask(_namedtuple("LayerMask", "raster x y reveal_outside enabled")):
    """A layer's grey mask: its `Raster` (grey at the document's depth once stored; other formats are converted),
    its top-left corner `x`, `y` on the canvas, whether the layer shows outside it (`reveal_outside`, default
    False: hidden there) and whether it is `enabled` (default True)."""

    def __new__(cls, raster, x=0, y=0, reveal_outside=False, enabled=True):
        return super().__new__(cls, raster, x, y, reveal_outside, enabled)


def _step_text(step):
    if isinstance(step, str):
        return step.encode("utf-8")
    if isinstance(step, bytes):
        return step
    if not isinstance(step, dict) or len(step) != 1:
        raise TypeError("a step is a dict with one key, the step's name ({\"invert\": {}}), or its JSON text")
    return _text(step)


def _name(name):
    if not isinstance(name, str):
        raise TypeError(f"name must be a str, not {type(name).__name__}")
    return name.encode("utf-8")


def _rect_out(r):
    return (r.x, r.y, r.w, r.h)


class Document:
    """A layered image: a canvas of `width` x `height` pixels at 8 or 16 bits (`depth`), holding a stack of
    `Layer`s drawn bottom up onto a transparent canvas. Make one with `Document.new`. `layers` is the document's
    own stack (bottom first); `render` and `flatten` draw it into a `Raster` (sRGB RGBA at the document's depth).
    Copies (`copy`) are cheap: their rasters share tiles. Two documents are equal when their size, depth,
    metadata and layers (ids included) are."""

    def __init__(self, *args, **kwargs):
        raise TypeError("make a Document with Document.new(width, height, depth=8)")

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    @classmethod
    def new(cls, width, height, depth=8):
        """An empty `width` x `height` canvas, `depth` 8 or 16 bits per sample."""
        if depth not in _DEPTHS:
            raise ValueError(f"depth must be 8 or 16, not {depth!r}")
        h = c_void_p()
        _check(_L.bk_img_doc_new(_uint(width, "width"), _uint(height, "height"), _DEPTHS[depth], ctypes.byref(h)))
        return cls._adopt(h.value)

    def __del__(self, _free=_L.bk_img_doc_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("the document is closed")
        return self._h

    def close(self):
        """Frees the document now (it is freed when collected otherwise). Its `Layer` objects stop working."""
        h, self._h = self._h, None
        if h:
            _L.bk_img_doc_free(h)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def copy(self):
        """A copy (its layers keep their ids)."""
        h = c_void_p()
        _check(_L.bk_img_doc_clone(self._handle, ctypes.byref(h)))
        return Document._adopt(h.value)

    def __eq__(self, other):
        if not isinstance(other, Document):
            return NotImplemented
        return _check(_L.bk_img_doc_equal(self._handle, other._handle)) == 1

    __hash__ = None

    def _info(self):
        w, h, d = c_uint32(), c_uint32(), c_uint32()
        _check(_L.bk_img_doc_info(self._handle, ctypes.byref(w), ctypes.byref(h), ctypes.byref(d)))
        return w.value, h.value, 16 if d.value == 1 else 8

    @property
    def width(self):
        """The canvas width in pixels."""
        return self._info()[0]

    @property
    def height(self):
        """The canvas height in pixels."""
        return self._info()[1]

    @property
    def size(self):
        """``(width, height)``."""
        return self._info()[:2]

    @property
    def depth(self):
        """8 or 16 (bits per sample). Setting it converts every layer's pixels and masks."""
        return self._info()[2]

    @depth.setter
    def depth(self, depth):
        if depth not in _DEPTHS:
            raise ValueError(f"depth must be 8 or 16, not {depth!r}")
        _check(_L.bk_img_doc_set_depth(self._handle, _DEPTHS[depth]))

    @property
    def meta(self):
        """A copy of the metadata kept for export (`Meta`); set a `Meta` (or None for empty metadata)."""
        h = c_void_p()
        _check(_L.bk_img_doc_meta(self._handle, ctypes.byref(h)))
        return Meta._adopt(h.value)

    @meta.setter
    def meta(self, meta):
        if meta is not None and not isinstance(meta, Meta):
            raise TypeError(f"meta must be an imaging.Meta, not {type(meta).__name__}")
        _check(_L.bk_img_doc_set_meta(self._handle, meta._h if meta is not None else None))

    def _stack(self, parent):
        n = c_size_t()
        _check(_L.bk_img_doc_layer_count(self._handle, parent, ctypes.byref(n)))
        out = []
        for i in range(n.value):
            id_ = c_uint64()
            _check(_L.bk_img_doc_layer_at(self._handle, parent, i, ctypes.byref(id_)))
            out.append(Layer(self, id_.value))
        return out

    @property
    def layers(self):
        """The document's own layers, bottom to top."""
        return self._stack(0)

    def layer(self, id):  # noqa: A002 - the layer's id
        """The `Layer` with this id (a KeyError when there is none)."""
        if not isinstance(id, int) or id <= 0:
            raise KeyError(id)
        info = _LayerInfo()
        if _L.bk_img_doc_layer_info(self._handle, id, ctypes.byref(info)) < 0:
            raise KeyError(id)
        return Layer(self, id)

    def all_layers(self):
        """Every layer, depth first: each stack bottom up, a group before the layers in it."""
        n = c_size_t()
        _check(_L.bk_img_doc_ids(self._handle, None, 0, ctypes.byref(n)))
        ids = (c_uint64 * max(n.value, 1))()
        _check(_L.bk_img_doc_ids(self._handle, ids, n.value, ctypes.byref(n)))
        return [Layer(self, ids[i]) for i in range(n.value)]

    def _place(self, parent, index, name):
        if parent is None:
            p = 0
        elif isinstance(parent, Layer):
            p = parent._id
        else:
            raise TypeError(f"parent must be a group Layer or None, not {type(parent).__name__}")
        if index is None:
            n = c_size_t()
            _check(_L.bk_img_doc_layer_count(self._handle, p, ctypes.byref(n)))
            index = n.value
        b = _name(name)
        return _NewLayer(p, _uint(index, "index", 64), b, len(b))

    def add_pixels(self, raster, name="", x=0, y=0, parent=None, index=None):
        """Adds a layer of pixels (a copy of `raster`, converted to the document's format) with its top-left pixel
        at (`x`, `y`): at `index` (0 the bottom; None, the default, the top) of `parent`'s stack (a group
        `Layer`; None: the document's own). Returns the new `Layer`."""
        if not isinstance(raster, Raster):
            raise TypeError(f"raster must be an imaging.Raster, not {type(raster).__name__}")
        n = self._place(parent, index, name)
        id_ = c_uint64()
        _check(_L.bk_img_doc_add_pixels(self._handle, ctypes.byref(n), raster._handle, int(x), int(y),
                                        ctypes.byref(id_)))
        return Layer(self, id_.value)

    def add_group(self, name="", pass_through=False, parent=None, index=None):
        """Adds an empty group (isolated, or drawn straight onto what is below with `pass_through`)."""
        n = self._place(parent, index, name)
        id_ = c_uint64()
        _check(_L.bk_img_doc_add_group(self._handle, ctypes.byref(n), 1 if pass_through else 0, ctypes.byref(id_)))
        return Layer(self, id_.value)

    def add_adjustment(self, step, name="", parent=None, index=None):
        """Adds an adjustment layer applying a colour adjustment step to what is below it: a dict such as
        ``{"levels": {"master": {"gamma": 1.2}}}`` (a pipeline document's step) or its JSON text. The steps that
        change each pixel on its own are allowed (brightness_contrast, exposure, gamma, levels, curves, invert,
        posterize, threshold, hsl, vibrance, color_balance, white_balance, greyscale, channel_mixer), without a
        dither."""
        n = self._place(parent, index, name)
        t = _step_text(step)
        id_ = c_uint64()
        _check(_L.bk_img_doc_add_adjustment(self._handle, ctypes.byref(n), t, len(t), ctypes.byref(id_)))
        return Layer(self, id_.value)

    def render(self, rect=None, control=None):
        """A rectangle ``(x, y, width, height)`` of the canvas (None: all of it), drawn into a new `Raster`."""
        w, h, _ = self._info()
        r, _size = _rect(rect, (w, h))
        out = c_void_p()
        _check(_L.bk_img_doc_render(self._handle, ctypes.byref(r) if r is not None else None, _ctl(control),
                                    ctypes.byref(out)))
        return Raster._adopt(out.value)

    def flatten(self, control=None):
        """The whole canvas, drawn into a new `Raster`."""
        out = c_void_p()
        _check(_L.bk_img_doc_flatten(self._handle, _ctl(control), ctypes.byref(out)))
        return Raster._adopt(out.value)

    @property
    def stamp(self):
        """The stamp of the latest change (later changes, in any document, have larger stamps)."""
        s = c_uint64()
        _check(_L.bk_img_doc_stamp(self._handle, ctypes.byref(s)))
        return s.value

    def changed_since(self, stamp):
        """The canvas tiles (256 pixels square) changed after the change of `stamp`, as ``(x, y, w, h)``."""
        n = c_size_t()
        s = _uint(stamp, "stamp", 64)
        _check(_L.bk_img_doc_changed_since(self._handle, s, None, 0, ctypes.byref(n)))
        rects = (_Rect * max(n.value, 1))()
        _check(_L.bk_img_doc_changed_since(self._handle, s, rects, n.value, ctypes.byref(n)))
        return [_rect_out(rects[i]) for i in range(n.value)]

    # ---------------------------------------------------------------- history

    def history_on(self, max_bytes=1 << 30, max_steps=100):
        """Turns the history on (or, when it is on, changes its limits): from now on every change is a step of its
        own, or part of the step `step` (or `begin_step`) opened, and can be undone and redone. The oldest steps
        are dropped when the steps keep more than `max_bytes` or number more than `max_steps`."""
        lim = _HistLimits(_uint(max_bytes, "max_bytes", 64), _uint(max_steps, "max_steps", 64))
        _check(_L.bk_img_doc_history_on(self._handle, ctypes.byref(lim)))

    def history_off(self):
        """Turns the history off, dropping every step (the document stays as it is)."""
        _check(_L.bk_img_doc_history_off(self._handle))

    def clear_history(self):
        """Drops every step to undo and redo."""
        _check(_L.bk_img_doc_history_clear(self._handle))

    @property
    def history(self):
        """A `HistoryInfo`: where the history stands, with its steps."""
        i = _HistInfo()
        _check(_L.bk_img_doc_history_info(self._handle, ctypes.byref(i)))
        steps = []
        for k in range(i.undo_steps + i.redo_steps):
            b = c_uint64()
            name = _out(lambda buf, cap, n, k=k, b=b: _L.bk_img_doc_history_step(self._handle, k, buf, cap, n,
                                                                                ctypes.byref(b)))
            steps.append(HistoryStep(name.decode("utf-8"), b.value))
        return HistoryInfo(bool(i.on), bool(i.in_step), i.undo_steps, i.redo_steps, i.bytes, i.max_bytes,
                           i.max_steps, i.oversize, steps)

    def undo(self):
        """Ends the open step if there is one, then undoes the newest step: False when there was none."""
        return _check(_L.bk_img_doc_undo(self._handle)) == 1

    def redo(self):
        """Redoes the step undone last: False when there was none."""
        return _check(_L.bk_img_doc_redo(self._handle)) == 1

    def begin_step(self, name, merge=None):
        """Opens a step named `name`: the changes until `end_step` go into it (inside an open step, it only counts
        one more `end_step` to come). With a `merge` key, the newest step is continued when it has the same key
        and nothing is left to redo (a slider dragged in many changes, say)."""
        b = _name(name)
        k = _name(merge) if merge is not None else b""
        _check(_L.bk_img_doc_step_begin(self._handle, b, len(b), k or None, len(k)))

    def end_step(self):
        """Ends the open step (one per `begin_step`)."""
        _check(_L.bk_img_doc_step_end(self._handle))

    def cancel_step(self):
        """Undoes the changes of the open step and closes it."""
        _check(_L.bk_img_doc_step_cancel(self._handle))

    @_contextmanager
    def step(self, name, merge=None):
        """``with doc.step("name"):`` puts the changes in the block into one step; an exception cancels it."""
        self.begin_step(name, merge)
        try:
            yield self
        except BaseException:
            self.cancel_step()
            raise
        self.end_step()

    # ---------------------------------------------------------------- session scripts

    def start_recording(self, hashes=False):
        """Starts recording the document's changes as a `Script` (until `take_script`). The history's steps so far
        are dropped (a script undoes only its own); a recording already going starts again. With `hashes` each
        step carries a hash of the document's tiles after it, checked when the script is played (onto the
        document it was recorded from)."""
        if hashes:
            _check(_L.bk_img_doc_record_start_hashed(self._handle))
        else:
            _check(_L.bk_img_doc_record_start(self._handle))

    @property
    def recording(self):
        """Whether a recording is going."""
        return _check(_L.bk_img_doc_recording(self._handle)) == 1

    def take_script(self):
        """Stops recording and gives the `Script` (a step still open is left out)."""
        h = c_void_p()
        _check(_L.bk_img_doc_record_take(self._handle, ctypes.byref(h)))
        return Script._adopt(h.value)

    @_contextmanager
    def record(self, hashes=False):
        """``with doc.record() as rec:`` records the block's changes; ``rec.script`` is the `Script` afterwards
        (`hashes` as for `start_recording`)."""
        rec = _Recording()
        self.start_recording(hashes)
        try:
            yield rec
        finally:
            rec.script = self.take_script()

    # ---------------------------------------------------------------- selections

    @property
    def selection(self):
        """The selection: a canvas-sized grey `Raster` at the document's depth (a copy), or None when nothing is
        selected. Set a `Raster` (converted to grey) or None (deselect)."""
        h = c_void_p()
        _check(_L.bk_img_doc_selection(self._handle, ctypes.byref(h)))
        return Raster._adopt(h.value) if h.value else None

    @selection.setter
    def selection(self, mask):
        self.set_selection(mask)

    @property
    def selection_stamp(self):
        """The stamp of the selection's latest change (a selection change marks no canvas tiles)."""
        s = c_uint64()
        _check(_L.bk_img_doc_selection_stamp(self._handle, ctypes.byref(s)))
        return s.value

    def set_selection(self, mask, combine="replace"):
        """Sets the selection to a canvas-sized `Raster` mask met with the one there is by `combine` ("replace",
        "add", "subtract" or "intersect"); None deselects."""
        if mask is not None and not isinstance(mask, Raster):
            raise TypeError("a selection is an imaging.Raster or None")
        _check(_L.bk_img_doc_set_selection(self._handle, mask._handle if mask is not None else None,
                                           _combine(combine)))

    def select_rect(self, x, y, width, height, combine="replace", antialias=True):
        """Selects a rectangle (canvas pixels, any fraction), antialiased (edges by covered area) or not."""
        _check(_L.bk_img_doc_select_rect(self._handle, float(x), float(y), float(width), float(height),
                                         _combine(combine), 1 if antialias else 0))

    def select_ellipse(self, x, y, width, height, combine="replace", antialias=True):
        """Selects the ellipse filling the rectangle ``(x, y, width, height)``."""
        _check(_L.bk_img_doc_select_ellipse(self._handle, float(x), float(y), float(width), float(height),
                                            _combine(combine), 1 if antialias else 0))

    def select_polygon(self, points, combine="replace", antialias=True):
        """Selects the closed polygon through `points` (``(x, y)`` pairs; the nonzero rule)."""
        a, n = _points(points)
        _check(_L.bk_img_doc_select_polygon(self._handle, a, n, _combine(combine), 1 if antialias else 0))

    def select_lasso(self, points, combine="replace", antialias=True):
        """The lasso: `select_polygon` through the points drawn, as a step named "lasso"."""
        a, n = _points(points)
        _check(_L.bk_img_doc_select_lasso(self._handle, a, n, _combine(combine), 1 if antialias else 0))

    def select_wand(self, x, y, tolerance=32, contiguous=True, diagonal=False, layer=None, combine="replace"):
        """The magic wand at canvas pixel (`x`, `y`): the pixels whose four samples are each within `tolerance`
        (0 to 255 in 8-bit units) of its colour, joined to it (`contiguous`; through corners too with `diagonal`)
        or anywhere; colours read from `layer` (a pixel `Layer`) or, None, the merged image."""
        t = _text({"tolerance": tolerance, "contiguous": bool(contiguous), "diagonal": bool(diagonal),
                   "layer": _layer_id(layer)})
        _check(_L.bk_img_doc_select_wand(self._handle, int(x), int(y), t, len(t), _combine(combine)))

    def select_color_range(self, color, tolerance=32, softness=0, layer=None, combine="replace"):
        """Selects every pixel by how near its colour is to `color` (straight RGBA from 0 to 1): fully within
        `tolerance`, falling to nothing over `softness` beyond it (both 0 to 255)."""
        t = _text({"color": [float(c) for c in color], "tolerance": tolerance, "softness": softness,
                   "layer": _layer_id(layer)})
        _check(_L.bk_img_doc_select_color_range(self._handle, t, len(t), _combine(combine)))

    def select_from_layer(self, layer, source="alpha", combine="replace"):
        """Selects a layer's alpha ("alpha", pixel layers) or mask ("mask")."""
        src = {"alpha": 0, "mask": 1}.get(source)
        if src is None:
            raise ValueError(f"source is \"alpha\" or \"mask\", not {source!r}")
        _check(_L.bk_img_doc_select_from_layer(self._handle, _layer_id(layer), src, _combine(combine)))

    def select_all(self):
        """Selects everything."""
        _check(_L.bk_img_doc_select_all(self._handle))

    def deselect(self):
        """Deselects (tools then work on the whole canvas)."""
        _check(_L.bk_img_doc_select_none(self._handle))

    def invert_selection(self):
        """Inverts the selection (with none, selects everything)."""
        _check(_L.bk_img_doc_select_invert(self._handle))

    def grow_selection(self, radius):
        """Grows the selection by `radius` pixels (0 to 500)."""
        _check(_L.bk_img_doc_select_grow(self._handle, _uint(radius, "radius")))

    def shrink_selection(self, radius):
        """Shrinks the selection by `radius` pixels (0 to 500; the canvas's edge does not wear it away)."""
        _check(_L.bk_img_doc_select_shrink(self._handle, _uint(radius, "radius")))

    def feather_selection(self, radius):
        """Softens the selection's edges: a Gaussian blur of standard deviation ``radius / 2`` (0 to 1000)."""
        _check(_L.bk_img_doc_select_feather(self._handle, float(radius)))

    def border_selection(self, width):
        """Makes the selection a band `width` pixels wide along its edges (1 to 200)."""
        _check(_L.bk_img_doc_select_border(self._handle, _uint(width, "width")))

    def selection_to_mask(self, layer):
        """Sets `layer`'s mask to the selection (canvas-sized at the origin)."""
        _check(_L.bk_img_doc_selection_to_mask(self._handle, _layer_id(layer)))

    def selection_to_alpha(self, layer):
        """Replaces a pixel layer's alpha with the selection, its colour kept."""
        _check(_L.bk_img_doc_selection_to_alpha(self._handle, _layer_id(layer)))

    def set_threads(self, threads):
        """How many threads the selection and painting tools use (0: one per core); results never depend on it."""
        _check(_L.bk_img_doc_set_threads(self._handle, _uint(threads, "threads")))

    # ---------------------------------------------------------------- painting

    def stroke(self, layer, points, color=(0, 0, 0, 1), blend="normal", tip=None, mask=False, **brush):
        """Paints a brush stroke on `layer` (its mask with `mask`) through `points` (``(x, y)`` or ``(x, y,
        pressure)``): `color` straight RGBA 0 to 1 with a blend mode; `tip` an image tip `Raster` (its alpha, else
        its grey) or None for a round one; `brush` settings `size` (0 to 4096, default 10), `hardness`,
        `opacity`, `flow` (0 to 1, default 1), `spacing` (0.01 to 10, default 0.25), `size_pressure` and
        `opacity_pressure` (0 to 1, default 0). One step named "brush"."""
        self._stroke(layer, points, tip, _stroke_settings("brush", mask, brush, color, blend))

    def erase(self, layer, points, tip=None, mask=False, **brush):
        """Erases along `points` (alpha taken away; 0 painted on a mask), with the brush settings of `stroke`."""
        self._stroke(layer, points, tip, _stroke_settings("eraser", mask, brush))

    def clone_stamp(self, layer, points, offset, source=None, blend="normal", tip=None, mask=False, **brush):
        """The clone stamp: paints at each point the pixels at ``point + offset`` (whole pixels) of `source` (a
        pixel `Layer`, or None: the merged image) as it was before the stroke (on a mask: that mask)."""
        self._stroke(layer, points, tip, _stroke_settings("clone", mask, brush, None, blend, source, offset))

    def _stroke(self, layer, points, tip, t):
        a, n = _stroke_points(points)
        _check(_L.bk_img_doc_stroke(self._handle, _layer_id(layer), t, len(t), tip._handle if tip is not None
                                    else None, a, n))

    @_contextmanager
    def live_stroke(self, layer, tool="brush", color=(0, 0, 0, 1), blend="normal", source=None, offset=(0, 0),
                    tip=None, mask=False, **brush):
        """``with doc.live_stroke(layer, "brush", color=..., size=...) as s: s.add(points)`` paints as the points
        come; the stroke ends as one step when the block ends (cancelled when it raises), exactly as one `stroke`
        call with every point would. Every other change fails while it is live."""
        t = _stroke_settings(tool, mask, brush, color if tool == "brush" else None, blend, source, offset)
        _check(_L.bk_img_doc_stroke_begin(self._handle, _layer_id(layer), t, len(t),
                                          tip._handle if tip is not None else None))
        s = LiveStroke(self)
        try:
            yield s
        except BaseException:
            s.cancel()
            raise
        s.end()

    def fill(self, layer, x, y, color, tolerance=32, contiguous=True, diagonal=False, sample=None, opacity=1,
             blend="normal", mask=False):
        """The bucket fill from canvas pixel (`x`, `y`) of `layer` (its mask with `mask`): the pixels whose four
        samples are each within `tolerance` (0 to 255 in 8-bit units) of its colour, joined to it (`contiguous`;
        through corners too with `diagonal`) or anywhere, painted with `color` (straight RGBA 0 to 1). Colours are
        matched in `sample`: None, the layer itself; "merged", the merged image; or a pixel `Layer`. One step named
        "fill"."""
        o = {"mask": bool(mask), "color": [float(c) for c in color], "tolerance": float(tolerance),
             "contiguous": bool(contiguous), "diagonal": bool(diagonal), "opacity": float(opacity), "blend": blend}
        if sample == "merged":
            o["sample"] = "merged"
        elif sample is not None:
            o.update({"sample": "layer", "layer": _layer_id(sample)})
        t = _text(o)
        _check(_L.bk_img_doc_fill(self._handle, _layer_id(layer), int(x), int(y), t, len(t)))

    def gradient(self, layer, start, end, stops, kind="linear", spread="pad", opacity=1, blend="normal",
                 mask=False):
        """Paints a gradient on `layer` (its mask with `mask`) under the selection: "linear" from `start` to `end`
        or "radial" around `start` out to `end` (``(x, y)`` each), through `stops` (``(position, color)`` pairs,
        positions 0 to 1 in order), past its ends by `spread` ("pad", "repeat" or "reflect"). One step named
        "gradient"."""
        t = _text({"mask": bool(mask), "kind": kind, "start": [float(v) for v in start],
                   "end": [float(v) for v in end],
                   "stops": [[float(p), [float(c) for c in col]] for p, col in stops], "spread": spread,
                   "opacity": float(opacity), "blend": blend})
        _check(_L.bk_img_doc_gradient(self._handle, _layer_id(layer), t, len(t)))

    def _shape(self, layer, o, points, fill, stroke, line_width, join, miter_limit, cap, antialias, opacity, blend,
               mask):
        o.update({"mask": bool(mask), "width": float(line_width), "join": join, "cap": cap,
                  "antialias": bool(antialias), "opacity": float(opacity), "blend": blend})
        if join == "miter":
            o["miter_limit"] = float(miter_limit)
        if fill is not None:
            o["fill"] = [float(c) for c in fill]
        if stroke is not None:
            o["stroke"] = [float(c) for c in stroke]
        t = _text(o)
        a, n = _points(points) if points is not None else (None, 0)
        _check(_L.bk_img_doc_shape(self._handle, _layer_id(layer), t, len(t), a, n))

    def draw_rect(self, layer, x, y, width, height, fill=None, stroke=None, line_width=1, join="miter",
                  miter_limit=4, cap="butt", antialias=True, opacity=1, blend="normal", mask=False):
        """Draws a rectangle on `layer` (its mask with `mask`): filled with `fill` and/or stroked with `stroke`
        (straight RGBA colours; None: not), the outline `line_width` wide (0 to 4096) with `join` ("miter", with
        `miter_limit` 1 to 100; "round"; "bevel") and `cap` ("butt", "round", "square"; open lines only),
        antialiased or not. One step named "rectangle"."""
        self._shape(layer, {"shape": "rect", "x": float(x), "y": float(y), "w": float(width), "h": float(height)},
                    None, fill, stroke, line_width, join, miter_limit, cap, antialias, opacity, blend, mask)

    def draw_ellipse(self, layer, x, y, width, height, fill=None, stroke=None, line_width=1, join="miter",
                     miter_limit=4, cap="butt", antialias=True, opacity=1, blend="normal", mask=False):
        """Draws the ellipse filling the rectangle ``(x, y, width, height)``, as `draw_rect` does."""
        self._shape(layer, {"shape": "ellipse", "x": float(x), "y": float(y), "w": float(width),
                            "h": float(height)},
                    None, fill, stroke, line_width, join, miter_limit, cap, antialias, opacity, blend, mask)

    def draw_polygon(self, layer, points, fill=None, stroke=None, line_width=1, join="miter", miter_limit=4,
                     cap="butt", antialias=True, opacity=1, blend="normal", mask=False):
        """Draws the closed polygon through `points` (``(x, y)`` pairs; filled by the nonzero rule)."""
        self._shape(layer, {"shape": "polygon"}, points, fill, stroke, line_width, join, miter_limit, cap,
                    antialias, opacity, blend, mask)

    def draw_line(self, layer, points, stroke=(0, 0, 0, 1), line_width=1, join="miter", miter_limit=4, cap="butt",
                  antialias=True, opacity=1, blend="normal", mask=False):
        """Strokes the open line through `points` (``(x, y)`` pairs)."""
        self._shape(layer, {"shape": "line"}, points, None, stroke, line_width, join, miter_limit, cap, antialias,
                    opacity, blend, mask)

    @property
    def stroke_active(self):
        """Whether a stroke is live."""
        return _check(_L.bk_img_doc_stroke_active(self._handle)) == 1

    def pick(self, x, y, radius=0, layer=None):
        """The colour at canvas pixel (`x`, `y`) as straight RGBA floats 0 to 1: one pixel, or the mean of the
        square of side ``2 * radius + 1`` around it (weighted by alpha); read from `layer`'s own pixels or, None,
        the merged image."""
        t = _text({"radius": _uint(radius, "radius"), "layer": _layer_id(layer)})
        c = (c_float * 4)()
        _check(_L.bk_img_doc_pick(self._handle, int(x), int(y), t, len(t), c))
        return tuple(c)

    # ---------------------------------------------------------------- geometry

    @property
    def selection_bounds(self):
        """The smallest ``(x, y, width, height)`` holding every selected pixel, or None when nothing is."""
        r = _Rect()
        _check(_L.bk_img_doc_selection_bounds(self._handle, ctypes.byref(r)))
        return (r.x, r.y, r.w, r.h) if r.w else None

    def crop(self, x, y, width, height, delete=False):
        """Crops the canvas to the `width` x `height` rectangle at (`x`, `y`) (it may reach outside the canvas,
        which then grows there): every layer and mask moves by (-`x`, -`y`), the selection is cut to the new
        canvas. With `delete`, the parts of rasters outside the new canvas are dropped; without, they are kept
        outside it. One step named "crop"."""
        _check(_L.bk_img_doc_crop(self._handle, int(x), int(y), _uint(width, "width"), _uint(height, "height"),
                                  1 if delete else 0))

    def crop_to_selection(self, delete=False):
        """Crops the canvas to `selection_bounds` (as `crop`)."""
        _check(_L.bk_img_doc_crop_to_selection(self._handle, 1 if delete else 0))

    def canvas_size(self, width, height, anchor="centre", delete=False):
        """Makes the canvas `width` x `height`, the old canvas placed in it by `anchor` ("top_left", "top",
        "top_right", "left", "centre", "right", "bottom_left", "bottom", "bottom_right"; a middle rounded down),
        as `crop` does. One step named "canvas size"."""
        t = _text({"anchor": anchor, "delete": bool(delete)})
        _check(_L.bk_img_doc_canvas_size(self._handle, _uint(width, "width"), _uint(height, "height"), t, len(t)))

    def image_size(self, width, height, sampler="lanczos3"):
        """Resamples the document to `width` x `height`: every layer and mask scaled about the canvas's top-left
        corner with `sampler` ("nearest", "bilinear", "catmull_rom", "mitchell", "lanczos3", "box") on the stored
        values, the selection with it (bilinear). One step named "image size"."""
        t = _text({"sampler": sampler})
        _check(_L.bk_img_doc_image_size(self._handle, _uint(width, "width"), _uint(height, "height"), t, len(t)))

    def orient(self, orientation):
        """Turns and mirrors the whole document exactly: "rotate90" (clockwise), "rotate180", "rotate270",
        "mirror_horizontal", "mirror_vertical", "transpose", "transverse" (or "normal": nothing)."""
        v = _ORIENTATIONS.get(orientation)
        if v is None:
            raise ValueError(f"unknown orientation {orientation!r} (expected one of {', '.join(_ORIENTATIONS)})")
        _check(_L.bk_img_doc_orient(self._handle, v))

    def rotate(self, degrees, sampler="lanczos3"):
        """Turns the document by `degrees` clockwise about the canvas's centre, the canvas growing to fit (its new
        corners transparent); multiples of 90 are exact (`orient`). One step named "rotate canvas"."""
        t = _text({"sampler": sampler})
        _check(_L.bk_img_doc_rotate(self._handle, float(degrees), t, len(t)))

    def flip_horizontal(self):
        """Mirrors the whole document left to right (`orient("mirror_horizontal")`)."""
        self.orient("mirror_horizontal")

    def flip_vertical(self):
        """Mirrors the whole document top to bottom (`orient("mirror_vertical")`)."""
        self.orient("mirror_vertical")

    # ---------------------------------------------------------------- layer transforms

    def content_bounds(self, layer, parts="both"):
        """The smallest ``(x, y, width, height)`` holding what `parts` ("both", "content" or "mask") of `layer`
        show: pixels with alpha above 0, mask values other than the mask's outside value; None when nothing shows.
        Layer flips and turns pivot on it."""
        r = (c_int32 * 4)()
        t = _text({"parts": parts})
        _check(_L.bk_img_doc_content_bounds(self._handle, _layer_id(layer), t, len(t), r))
        return (r[0], r[1], r[2], r[3]) if r[2] else None

    def translate_layer(self, layer, dx, dy, parts="both"):
        """Moves `parts` of `layer` by (`dx`, `dy`) whole pixels: a pixel layer's pixels, a group's every layer,
        and the layer's own mask ("both", the default: masks are linked; "content"; "mask"). An adjustment moves
        only its mask. One step named "move"."""
        t = _text({"parts": parts})
        _check(_L.bk_img_doc_translate(self._handle, _layer_id(layer), int(dx), int(dy), t, len(t)))

    def transform_layer(self, layer, projective, sampler="lanczos3", parts="both"):
        """Maps `parts` of `layer` through `projective` (an `imaging.Projective`, canvas to canvas), every raster
        resampled with `sampler` into its fitted bounds (pixels with a transparent edge, masks their outside
        value). A map moving by whole pixels is `translate_layer`. One step named "free transform"."""
        t = _text({"sampler": sampler, "parts": parts})
        m = _doubles(_matrix(projective), 9, "a projective map")
        _check(_L.bk_img_doc_transform(self._handle, _layer_id(layer), m, t, len(t)))

    def orient_layer(self, layer, orientation, parts="both"):
        """Turns and mirrors `parts` of `layer` exactly, as `orient` names orientations, about the box of what it
        shows (`content_bounds`; the turned box keeps its centre, rounded down). One step named "rotate layer 90",
        "flip layer horizontal", ..."""
        v = _ORIENTATIONS.get(orientation)
        if v is None:
            raise ValueError(f"unknown orientation {orientation!r} (expected one of {', '.join(_ORIENTATIONS)})")
        t = _text({"parts": parts})
        _check(_L.bk_img_doc_orient_layer(self._handle, _layer_id(layer), v, t, len(t)))

    def flip_layer_horizontal(self, layer, parts="both"):
        """Mirrors `layer` left to right about what it shows (`orient_layer(layer, "mirror_horizontal")`)."""
        self.orient_layer(layer, "mirror_horizontal", parts)

    def flip_layer_vertical(self, layer, parts="both"):
        """Mirrors `layer` top to bottom about what it shows (`orient_layer(layer, "mirror_vertical")`)."""
        self.orient_layer(layer, "mirror_vertical", parts)

    def move_selected(self, layer, dx, dy, mask=False):
        """Moves the selected part of `layer`'s pixels (its mask with `mask`) by (`dx`, `dy`) whole pixels, the
        selection with it. One step named "move selection contents"."""
        _check(_L.bk_img_doc_move_selected(self._handle, _layer_id(layer), 1 if mask else 0, int(dx), int(dy)))

    def transform_selected(self, layer, projective, sampler="lanczos3", mask=False):
        """Lifts the selected part of `layer`'s pixels (its mask with `mask`), maps it through `projective` and
        composites it over what is left (a mask's vacated part takes its outside value), the selection mapped
        with it. One step named "transform selection contents"."""
        t = _text({"sampler": sampler})
        m = _doubles(_matrix(projective), 9, "a projective map")
        _check(_L.bk_img_doc_transform_selected(self._handle, _layer_id(layer), 1 if mask else 0, m, t, len(t)))

    def move_selection(self, dx, dy):
        """Moves the selection itself by (`dx`, `dy`) whole pixels. One step named "move selection"."""
        _check(_L.bk_img_doc_select_translate(self._handle, int(dx), int(dy)))

    def transform_selection(self, projective, nearest=False):
        """Maps the selection itself through `projective` onto the canvas, bilinearly (the nearest pixel with
        `nearest`). One step named "transform selection"."""
        m = _doubles(_matrix(projective), 9, "a projective map")
        _check(_L.bk_img_doc_select_transform(self._handle, m, 1 if nearest else 0))

    # ------------------------------------------------------------------ text layers

    def add_text(self, text="", font=None, face=0, size=None, color=None, align="left", line_spacing=None,
                 placement=None, antialias=True, name="", parent=None, index=None, style=None, spans=None,
                 frame=None):
        """Adds a text layer: `text` (lines break at "\\n"), in `font` (None: the built-in bk_sans; the bytes or the
        path of a TrueType or OpenType file, with `face` for a collection), `style` (0.35: the root style, a
        `text.Style` or CSS declarations; None for bk_sans at 32 pixels, opaque black), `spans` (0.35: ``(start,
        end, style)`` tuples or `text.Span` values in str indices, nesting), `frame` (0.35: ``"point"``, the default,
        or an area ``(width, height)``, height None for no limit: wrapped at the width, lines past the height
        hidden), `align` ("left", "centre", "right" or "justify"; point text about the origin, the top of the first
        line box), `placement` (six numbers ``(a, b, c, d, e, f)``: x' = a·x + b·y + c, y' = d·x + e·y + f, text
        space to canvas; None: the identity) and `antialias`. 0.34's `size` (pixels per em), `color` (RGBA, 0 to 1)
        and `line_spacing` (a factor of the font's line height) still set the root style when given, over `style`.
        One step named "add text"."""
        n = self._place(parent, index, name)
        t = _text(_text_settings(text, size, color, align, line_spacing, placement, antialias, style, spans, frame))
        f, _keep = _font(font, face)
        id_ = c_uint64()
        _check(_L.bk_img_doc_add_text(self._handle, ctypes.byref(n), t, len(t), f, ctypes.byref(id_)))
        return Layer(self, id_.value)

    def set_text(self, layer, text=None, size=None, color=None, align=None, line_spacing=None, placement=None,
                 antialias=None, style=None, spans=None, frame=None):
        """Changes a text layer's text and settings: those given change, the others stay (new text without `spans`
        keeps the spans where they still fit; `spans` in str indices of the new text, else of the layer's). One step
        named "edit text" (none when nothing changes)."""
        current = self.text(layer) if spans is not None and text is None else ""
        t = _text(_text_settings(text, size, color, align, line_spacing, placement, antialias, style, spans, frame,
                                 current))
        _check(_L.bk_img_doc_set_text(self._handle, _layer_id(layer), t, len(t)))

    def set_text_font(self, layer, font=None, face=0):
        """Changes a text layer's font (None: the built-in one; else the bytes or path of a font file)."""
        f, _keep = _font(font, face)
        _check(_L.bk_img_doc_set_text_font(self._handle, _layer_id(layer), f))

    def text(self, layer):
        """A text layer's text."""
        return self.text_settings(layer).get("text", "")

    def text_settings(self, layer):
        """A text layer's text and settings as a dict (``{"text": ..., "style": "font-size: 24px", "spans": [...],
        ...}``; settings at their defaults left out). Styles are CSS declarations; spans' ``start`` and ``end`` are
        str indices of the text."""
        d = self._json_out(_L.bk_img_doc_text, layer)
        t = d.get("text", "")
        for sp in d.get("spans", []):
            sp["start"], sp["end"] = _char_index(t, sp["start"]), _char_index(t, sp["end"])
        return d

    def add_text_font(self, layer, family, font, face=0):
        """Adds a font to a text layer's fonts under a family name (matched ASCII case-insensitively; several may
        share one), for its styles' ``font-family`` to name: the bytes or path of a TrueType or OpenType file, with
        `face` for a collection. One step named "edit text"."""
        if not isinstance(family, str):
            raise TypeError("family is a str")
        fam = family.encode("utf-8")
        if font is None:
            raise TypeError("font is the bytes or the path of a font file")
        f, _keep = _font(font, face)
        _check(_L.bk_img_doc_add_text_font(self._handle, _layer_id(layer), fam, len(fam), f))

    def text_fonts(self, layer):
        """A text layer's fonts (bk_sans, always there, left out), in the order added, as `TextFontInfo` values."""
        id_ = _layer_id(layer)
        n = c_size_t()
        _check(_L.bk_img_doc_text_font_count(self._handle, id_, ctypes.byref(n)))
        out = []
        for i in range(n.value):
            info, flen = _TextFontInfo(), c_size_t()
            _check(_L.bk_img_doc_text_font_at(self._handle, id_, i, None, 0, ctypes.byref(flen), ctypes.byref(info)))
            _L.bk_buffer_free(info.data, info.len)
            buf = ctypes.create_string_buffer(max(flen.value, 1))
            _check(_L.bk_img_doc_text_font_at(self._handle, id_, i, buf, flen.value, ctypes.byref(flen),
                                              ctypes.byref(info)))
            try:
                data = ctypes.string_at(info.data, info.len)
            finally:
                _L.bk_buffer_free(info.data, info.len)
            out.append(TextFontInfo(buf.raw[:flen.value].decode("utf-8"), data, info.face, bool(info.stand_in)))
        return out

    def text_layout_object(self, layer):
        """A text layer laid out as a `text.Layout` (lines, glyphs, decorations, hit testing in str indices) with where
        it goes, as a `TextLayoutInfo`."""
        from .text import Layout
        h, info = c_void_p(), _TextLayoutInfo()
        _check(_L.bk_img_doc_text_layout_handle(self._handle, _layer_id(layer), ctypes.byref(h), ctypes.byref(info)))
        return TextLayoutInfo(Layout._adopt(h.value), (info.offset_x, info.offset_y), info.shown,
                              tuple(info.placement))

    def text_font(self, layer):
        """A text layer's font: ``(bytes of its file, face, built in)``."""
        d, n, face, builtin = POINTER(c_uint8)(), c_size_t(), c_uint32(), c_uint8()
        _check(_L.bk_img_doc_text_font(self._handle, _layer_id(layer), ctypes.byref(d), ctypes.byref(n),
                                       ctypes.byref(face), ctypes.byref(builtin)))
        try:
            return ctypes.string_at(d, n.value), face.value, bool(builtin.value)
        finally:
            _L.bk_buffer_free(d, n.value)

    def text_layout(self, layer):
        """Where a text layer's lines go in text space: a dict of ``width``, ``height``, ``shown`` (the lines an
        area's height shows) and ``lines`` (each with ``start`` and ``end``, byte offsets in the text's UTF-8
        without its line break, ``top``, ``height``, ``baseline``, ``x``, ``width``, and the ``offsets`` of its
        grapheme cluster boundaries with the ``carets`` at them)."""
        return self._json_out(_L.bk_img_doc_text_layout, layer)

    def rasterize(self, layer):
        """Turns a text layer into a pixel layer of the pixels it draws. One step named "rasterize"."""
        _check(_L.bk_img_doc_rasterize(self._handle, _layer_id(layer)))

    # ---------------------------------------------------------------- filters and previews (2e)

    def filter(self, layer, steps, mask=False):
        """Applies 0.33's `steps` (a `Pipeline`, a list of steps, or one step: ``{"gaussian_blur": {"sigma":
        2}}``) to `layer`'s pixels (its mask with `mask`) inside the selection: the steps run on the layer's whole
        image, so neighbours outside the selection are read, and the result is mixed with the old pixels by the
        selection. One step named after the step ("gaussian blur"; "filter" for several); none when nothing
        changes. Steps that change the size or format or read pictures, groups' and adjustment layers' pixels, text
        layers and locked layers are refused."""
        p = _pipeline_of(steps)
        _check(_L.bk_img_doc_filter(self._handle, _layer_id(layer), 1 if mask else 0, p._h))

    def preview(self, layer, steps, mask=False, region=None):
        """Starts computing `filter(layer, steps, mask)` on a thread of its own, only the canvas tiles meeting
        `region` (``(x, y, width, height)``; None: every tile the filter changes), and gives the `FilterPreview`. A
        newer preview of this document cancels it. Fails at once for what the filter refuses."""
        p = _pipeline_of(steps)
        r, _size = _rect(region, self.size)
        out = c_void_p()
        _check(_L.bk_img_doc_preview(self._handle, _layer_id(layer), 1 if mask else 0, p._h,
                                     ctypes.byref(r) if r is not None else None, ctypes.byref(out)))
        return FilterPreview(out.value)

    def apply_preview(self, preview):
        """Makes a finished `FilterPreview` its filter's step (the same pixels as `filter`, computing only the
        tiles it lacks). Waits for it; fails for one cancelled or failed, and when the layer's pixels (or mask),
        the selection or the canvas changed since it started."""
        if not isinstance(preview, FilterPreview):
            raise TypeError(f"preview must be an imaging.FilterPreview, not {type(preview).__name__}")
        _check(_L.bk_img_doc_apply_preview(self._handle, preview._live()))

    def _json_out(self, fn, layer):
        d, n = POINTER(c_uint8)(), c_size_t()
        _check(fn(self._handle, _layer_id(layer), ctypes.byref(d), ctypes.byref(n)))
        try:
            return _json.loads(ctypes.string_at(d, n.value).decode("utf-8"))
        finally:
            _L.bk_buffer_free(d, n.value)

    # ---------------------------------------------------------------- files

    @classmethod
    def from_image(cls, raster, meta=None):
        """A document of one layer, ``Background``, holding a copy of `raster` (8 bits deep for rasters of 8 bits
        or fewer, else 16), with `meta` (a `Meta`, or None)."""
        if not isinstance(raster, Raster):
            raise TypeError(f"raster must be an imaging.Raster, not {type(raster).__name__}")
        h = c_void_p()
        _check(_L.bk_img_doc_from_image(raster._handle, _meta(meta), ctypes.byref(h)))
        return cls._adopt(h.value)

    def to_bkimage(self, control=None, **options):
        """The document as a ``.bkimage`` file (bytes): every layer, group, mask, adjustment, id and the metadata,
        read back equal by `load_document`. Options: ``preview`` (``"none"``, ``"full"`` or a thumbnail's longest
        side, default 256) and ``level`` (DEFLATE, 0 to 9, default 6)."""
        t = _text(options) if options else b""
        return _bytes_out(_L.bk_img_doc_to_bkimage, self._handle, t, len(t), _ctl(control))

    def save(self, path, control=None, **options):
        """Writes the document to `path` as a ``.bkimage`` file (options as `to_bkimage`)."""
        b = _fspath(path)
        t = _text(options) if options else b""
        _check(_L.bk_img_doc_save(self._handle, b, len(b), t, len(t), _ctl(control)))

    def to_ora(self, control=None, **options):
        """The document as an OpenRaster file: an `OraFile` with its bytes (``data``) and ``warnings``, one for each
        thing OpenRaster cannot hold, baked into pixels so the file draws as the document does (masks multiplied
        into their layers, clipped runs merged, adjustments and blend modes OpenRaster lacks merged with what is
        below them). Options: ``level`` (DEFLATE, 0 to 9, default 6)."""
        t = _text(options) if options else b""
        data = _bytes_out(_L.bk_img_doc_to_ora, self._handle, t, len(t), _ctl(control))
        return OraFile(data, _decoded_warnings())

    def save_ora(self, path, control=None, **options):
        """Writes the document to `path` as an OpenRaster file (as `to_ora`) and returns the warnings."""
        b = _fspath(path)
        t = _text(options) if options else b""
        _check(_L.bk_img_doc_save_ora(self._handle, b, len(b), t, len(t), _ctl(control)))
        return _decoded_warnings()

    def to_psd(self, control=None, **options):
        """The document as a PSD file: a `PsdFile` with its bytes (``data``) and ``warnings``, one for each thing
        PSD cannot hold (adjustments it lacks baked with what is below them, opacity rounded to 1/255, metadata it
        has no place for left out). Options: ``compression`` (``"rle"``, the default, ``"raw"`` or ``"zip"``) and
        ``grey`` (``"rgb"``, the default, ``"auto"``: greyscale when exact, or ``"grey"``)."""
        t = _text(options) if options else b""
        data = _bytes_out(_L.bk_img_doc_to_psd, self._handle, t, len(t), _ctl(control))
        return PsdFile(data, _decoded_warnings())

    def save_psd(self, path, control=None, **options):
        """Writes the document to `path` as a PSD file (as `to_psd`) and returns the warnings."""
        b = _fspath(path)
        t = _text(options) if options else b""
        _check(_L.bk_img_doc_save_psd(self._handle, b, len(b), t, len(t), _ctl(control)))
        return _decoded_warnings()

    def save_as(self, path, format=None, control=None):
        """Writes the document to `path` in `format`, a save dialog's `DialogResult.format`: a dict of one key,
        ``"bkimage"``, ``"ora"``, ``"psd"`` or ``"image"``, holding that format's options (such as ``{"image": {"format":
        {"jpeg": {"quality": 90}}}}``). With None, the format is the one of the path's extension, with its defaults.
        Returns the warnings: what the format cannot hold (always [] for ``.bkimage`` and images)."""
        if format is not None and not isinstance(format, dict):
            raise TypeError(f"format must be a dict of one format or None, not {type(format).__name__}")
        b = _fspath(path)
        t = b"" if format is None else _text(format)
        _check(_L.bk_img_doc_save_as(self._handle, b, len(b), t, len(t), _ctl(control)))
        return _decoded_warnings()

    def export(self, format="png", background=None, control=None, profile=None, **options):
        """The document flattened and encoded as `format` (a `Format` or its key; also ``"pfm"``) with that
        format's `options`, as `imaging.encode` takes them. `background` ``(r, g, b)`` (8-bit) flattens the image
        onto that colour; with None, formats with alpha keep it, JPEG fills it as its ``alpha`` option says (white)
        and PFM is flattened onto white. `profile` (an `imaging.Profile` or a built-in name; None: the working
        profile's colours as they are) converts the flattened image to it and embeds it."""
        t = _export_text(format, background, options, profile)
        return _bytes_out(_L.bk_img_doc_export, self._handle, t, len(t), _ctl(control))

    def export_to(self, path, format=None, background=None, control=None, profile=None, **options):
        """Exports as `export` into the file at `path`; with no `format`, it comes from the path's extension."""
        b = _fspath(path)
        if format is None and not options and background is None and profile is None:
            t = b""
        else:
            if format is None:
                format = _os.path.splitext(_os.fsdecode(path))[1].lstrip(".")
            t = _export_text(format, background, options, profile)
        _check(_L.bk_img_doc_export_to(self._handle, b, len(b), t, len(t), _ctl(control)))

    def export_layers(self, format="png", background=None, names=None, trim=False, groups=False, hidden=True,
                      control=None, profile=None, **options):
        """Each layer drawn alone (visible, normal, not clipped, with its opacity and mask; adjustment layers left
        out) and encoded as `export` does, in the order of `all_layers`; a list of `LayerFile`. `names` is the
        file name template (``{index}``, ``{index:N}``, ``{name}``, ``{id}``; default ``"{index:3}-{name}"``),
        `trim` gives each file the layer's own rectangle instead of the canvas, `groups` writes each group of the
        document's own stack as one file, `hidden=False` leaves out hidden layers, and `profile` converts each file
        as `export` does."""
        t = _layers_text(format, background, names, trim, groups, hidden, options, profile)
        h = c_void_p()
        _check(_L.bk_img_doc_export_layers(self._handle, t, len(t), _ctl(control), ctypes.byref(h)))
        try:
            n = c_size_t()
            _check(_L.bk_img_layer_files_count(h, ctypes.byref(n)))
            files = []
            for i in range(n.value):
                f = _LayerFile()
                _check(_L.bk_img_layer_files_get(h, i, ctypes.byref(f)))
                name = ctypes.string_at(f.name, f.name_len).decode("utf-8")
                files.append(LayerFile(f.id, name, ctypes.string_at(f.data, f.len) if f.len else b""))
            return files
        finally:
            _L.bk_img_layer_files_free(h)

    def export_layers_to(self, folder, format="png", background=None, names=None, trim=False, groups=False,
                         hidden=True, control=None, profile=None, **options):
        """Writes `export_layers`' files into `folder` (made if missing; files of the same names are replaced)
        and returns their paths (a list of `str`, in `export_layers`' order; 0.36: was how many it wrote)."""
        b = _fspath(folder, "folder")
        t = _layers_text(format, background, names, trim, groups, hidden, options, profile)
        h = c_void_p()
        _check(_L.bk_img_doc_export_layers_to_files(self._handle, b, len(b), t, len(t), _ctl(control),
                                                    ctypes.byref(h)))
        try:
            n = c_size_t()
            _check(_L.bk_img_layer_files_count(h, ctypes.byref(n)))
            return [_os.fsdecode(_out(_L.bk_img_layer_files_path, h, i)) for i in range(n.value)]
        finally:
            _L.bk_img_layer_files_free(h)

    def __repr__(self):
        w, h, d = self._info()
        return f"<imaging.Document {w}x{h}, {d}-bit, {len(self.layers)} layers>"


class Layer:
    """A layer of a `Document`, by its id: reading a property asks the document, setting one changes it there.
    Two `Layer` objects are equal when they name the same layer of the same document."""

    def __init__(self, doc, id):  # noqa: A002 - the layer's id
        self._doc, self._id = doc, id

    def __eq__(self, other):
        return isinstance(other, Layer) and other._doc is self._doc and other._id == self._id

    def __hash__(self):
        return hash((id(self._doc), self._id))

    def __repr__(self):
        return f"<imaging.Layer {self._id} {self.kind} {self.name!r}>"

    @property
    def id(self):
        """The layer's id in its document (unique there, never reused)."""
        return self._id

    @property
    def document(self):
        """The `Document` holding the layer."""
        return self._doc

    def _info(self):
        i = _LayerInfo()
        _check(_L.bk_img_doc_layer_info(self._doc._handle, self._id, ctypes.byref(i)))
        return i

    # BK_IMG_LAYER_SET_* by field
    _BITS = {"visible": 1, "locked": 2, "clip": 4, "blend": 8, "opacity": 16, "x": 32, "y": 32, "pass_through": 64}

    def _set(self, **fields):
        # Only the named fields are written, in one call under the document's lock: setting two properties of a
        # layer from two threads at once cannot lose either.
        i, which = _LayerInfo(), 0
        for k, v in fields.items():
            setattr(i, k, v)
            which |= self._BITS[k]
        _check(_L.bk_img_doc_layer_update(self._doc._handle, self._id, ctypes.byref(i), which))

    @property
    def kind(self):
        """``"pixels"``, ``"group"``, ``"adjustment"`` or ``"text"``."""
        return _KINDS.get(self._info().kind, "other")

    @property
    def name(self):
        """The name shown to the user."""
        return _out(_L.bk_img_doc_layer_name, self._doc._handle, self._id).decode("utf-8")

    @name.setter
    def name(self, name):
        b = _name(name)
        _check(_L.bk_img_doc_layer_set_name(self._doc._handle, self._id, b, len(b)))

    @property
    def visible(self):
        """Whether it is drawn."""
        return bool(self._info().visible)

    @visible.setter
    def visible(self, v):
        self._set(visible=1 if v else 0)

    @property
    def locked(self):
        """For editors: a locked layer should not be painted or moved (the document does not check it)."""
        return bool(self._info().locked)

    @locked.setter
    def locked(self, v):
        self._set(locked=1 if v else 0)

    @property
    def clip(self):
        """Whether it is clipped to the base below it."""
        return bool(self._info().clip)

    @clip.setter
    def clip(self, v):
        self._set(clip=1 if v else 0)

    @property
    def pass_through(self):
        """Groups: drawn straight onto what is below (True) or isolated (False). Ignored for other kinds."""
        return bool(self._info().pass_through)

    @pass_through.setter
    def pass_through(self, v):
        self._set(pass_through=1 if v else 0)

    @property
    def blend(self):
        """The blend mode's name: one of `imaging.BLEND_MODES` (``"normal"``, ``"multiply"``, ...)."""
        return BLEND_MODES[self._info().blend]

    @blend.setter
    def blend(self, mode):
        if mode not in BLEND_MODES:
            raise ValueError(f"unknown blend mode {mode!r}: one of {', '.join(BLEND_MODES)}")
        self._set(blend=BLEND_MODES.index(mode))

    @property
    def opacity(self):
        """From 0 to 1."""
        return self._info().opacity

    @opacity.setter
    def opacity(self, v):
        self._set(opacity=float(v))

    @property
    def offset(self):
        """Pixel layers: ``(x, y)`` of the top-left pixel on the canvas (text layers: of the pixels they draw)."""
        i = self._info()
        return (i.x, i.y)

    @offset.setter
    def offset(self, xy):
        x, y = xy
        self._set(x=int(x), y=int(y))

    @property
    def size(self):
        """Pixel layers: the size of the pixels (text layers: of those they draw; ``(0, 0)`` for other kinds)."""
        i = self._info()
        return (i.width, i.height)

    @property
    def parent(self):
        """The group holding the layer, or None for the document's own stack."""
        p, i = c_uint64(), c_size_t()
        _check(_L.bk_img_doc_layer_location(self._doc._handle, self._id, ctypes.byref(p), ctypes.byref(i)))
        return Layer(self._doc, p.value) if p.value else None

    @property
    def index(self):
        """Its place in its stack (0: the bottom)."""
        p, i = c_uint64(), c_size_t()
        _check(_L.bk_img_doc_layer_location(self._doc._handle, self._id, ctypes.byref(p), ctypes.byref(i)))
        return i.value

    @property
    def children(self):
        """Groups: the layers in it, bottom to top (empty for other kinds)."""
        return self._doc._stack(self._id) if self.kind == "group" else []

    @property
    def pixels(self):
        """Pixel layers: a copy of the `Raster` (tiles shared); set a `Raster` to replace it. Text layers: a copy of
        the pixels they draw (read only)."""
        h = c_void_p()
        _check(_L.bk_img_doc_layer_pixels(self._doc._handle, self._id, ctypes.byref(h)))
        return Raster._adopt(h.value)

    @pixels.setter
    def pixels(self, raster):
        if not isinstance(raster, Raster):
            raise TypeError(f"pixels must be an imaging.Raster, not {type(raster).__name__}")
        _check(_L.bk_img_doc_layer_set_pixels(self._doc._handle, self._id, raster._handle))

    def write(self, data, format=RGBA8, rect=None, stride=0):
        """Pixel layers: writes `data` (pixels in `format`) into `rect` ``(x, y, width, height)`` of the layer's
        own pixels (None: all of them), marking only that part of the canvas changed."""
        f = _fmt(format)._c()
        r, _size = _rect(rect, self.size)
        p, n, keep = _buffer(data)
        _check(_L.bk_img_doc_layer_write(self._doc._handle, self._id, ctypes.byref(r) if r is not None else None,
                                         ctypes.byref(f), p, n, _uint(stride, "stride", 64)))
        del keep

    @property
    def step(self):
        """Adjustment layers: the step as a dict (``{"levels": {...}}``); set a dict or JSON text to replace it."""
        d, n = POINTER(c_uint8)(), c_size_t()
        _check(_L.bk_img_doc_layer_step(self._doc._handle, self._id, ctypes.byref(d), ctypes.byref(n)))
        try:
            return _json.loads(ctypes.string_at(d, n.value).decode("utf-8"))
        finally:
            _L.bk_buffer_free(d, n.value)

    @step.setter
    def step(self, step):
        t = _step_text(step)
        _check(_L.bk_img_doc_layer_set_step(self._doc._handle, self._id, t, len(t)))

    @property
    def mask(self):
        """The `LayerMask`, or None; set a `LayerMask` (or a `Raster`: a mask at the canvas origin) or None."""
        if not self._info().has_mask:
            return None
        m, h = _MaskInfo(), c_void_p()
        _check(_L.bk_img_doc_layer_mask(self._doc._handle, self._id, ctypes.byref(m), ctypes.byref(h)))
        return LayerMask(Raster._adopt(h.value), m.x, m.y, bool(m.reveal_outside), bool(m.enabled))

    @mask.setter
    def mask(self, mask):
        if mask is None:
            _check(_L.bk_img_doc_layer_remove_mask(self._doc._handle, self._id))
            return
        if isinstance(mask, Raster):
            mask = LayerMask(mask)
        if not isinstance(mask, LayerMask) or not isinstance(mask.raster, Raster):
            raise TypeError("mask must be an imaging.LayerMask, a Raster or None")
        m = _MaskInfo(int(mask.x), int(mask.y), 1 if mask.reveal_outside else 0, 1 if mask.enabled else 0)
        _check(_L.bk_img_doc_layer_set_mask(self._doc._handle, self._id, ctypes.byref(m), mask.raster._handle))

    def write_mask(self, data, format=GREY8, rect=None, stride=0):
        """Writes `data` (values in `format`, grey 8-bit by default) into `rect` ``(x, y, width, height)`` of the
        layer's mask (None: all of it), marking only that part of the canvas changed."""
        m = self.mask
        if m is None:
            raise ValueError(f"layer {self._id} has no mask")
        f = _fmt(format)._c()
        r, _size = _rect(rect, m.raster.size)
        p, n, keep = _buffer(data)
        _check(_L.bk_img_doc_layer_write_mask(self._doc._handle, self._id,
                                              ctypes.byref(r) if r is not None else None, ctypes.byref(f), p, n,
                                              _uint(stride, "stride", 64)))
        del keep

    def remove(self):
        """Removes the layer, with everything in it."""
        _check(_L.bk_img_doc_remove(self._doc._handle, self._id))

    def move(self, parent=None, index=None):
        """Moves the layer to `index` of `parent`'s stack (a group `Layer`; None: the document's own), counted
        once it has left its place (None: the top)."""
        if parent is not None and not isinstance(parent, Layer):
            raise TypeError(f"parent must be a group Layer or None, not {type(parent).__name__}")
        p = parent._id if parent is not None else 0
        if index is None:
            n = c_size_t()
            _check(_L.bk_img_doc_layer_count(self._doc._handle, p, ctypes.byref(n)))
            here = self.parent
            index = n.value - (1 if (here._id if here is not None else 0) == p else 0)
        _check(_L.bk_img_doc_move(self._doc._handle, self._id, p, _uint(index, "index", 64)))

    def duplicate(self):
        """Adds a copy of the layer right above it (everything in it with new ids) and returns the copy."""
        id_ = c_uint64()
        _check(_L.bk_img_doc_duplicate(self._doc._handle, self._id, ctypes.byref(id_)))
        return Layer(self._doc, id_.value)


class _Recording:
    """What `Document.record` gives: `script` is the `Script` once the block ends."""
    script = None


class Script:
    """A recorded session (`brightkiln_session`): a document's commands in their steps, with the steps undone and
    redone, as `Document.take_script` (or `Document.record`) gives it, written as text and played back onto a
    document of the same canvas. Pixels are PNG files, inline or beside the script (`save(path, files=True)`)."""

    def __init__(self, *args, **kwargs):
        raise TypeError("make a Script with Document.take_script, Script.from_text or Script.load")

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    def __del__(self, _free=_L.bk_img_script_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @classmethod
    def from_text(cls, text, base=None):
        """Reads a script from JSON text; pictures given as files are read from the folder `base` (None: the
        current folder). Errors are `brightkiln.data.DataError`s with their line, column and path."""
        t = text.encode("utf-8") if isinstance(text, str) else bytes(text)
        b = _fsopt(base, "base")
        h = c_void_p()
        _check(_L.bk_img_script_from_text(t, len(t), b or None, len(b), ctypes.byref(h)))
        return cls._adopt(h.value)

    @classmethod
    def load(cls, path):
        """Reads a script from a file (JSON or the binary form; pictures given as files from its folder)."""
        b = _fspath(path)
        h = c_void_p()
        _check(_L.bk_img_script_load(b, len(b), ctypes.byref(h)))
        return cls._adopt(h.value)

    def to_text(self):
        """The script as JSON text, every picture inline."""
        return _bytes_out(_L.bk_img_script_to_text, self._h).decode("utf-8")

    def save(self, path, files=False):
        """Writes the script to `path` as JSON: pictures inline, or with `files` each in ``pixels/NNNN.png``
        beside it."""
        b = _fspath(path)
        _check(_L.bk_img_script_save(self._h, b, len(b), 1 if files else 0))

    def play(self, doc, control=None):
        """Plays the script onto `doc` (a `Document` of the canvas it was recorded on): its steps are made as
        recorded and join the document's history when that is on. A failing script changes nothing; the
        control's cancel flag is checked between entries."""
        if not isinstance(doc, Document):
            raise TypeError(f"doc must be an imaging.Document, not {type(doc).__name__}")
        _check(_L.bk_img_script_play(self._h, doc._handle, _ctl(control)))

    @property
    def has_hashes(self):
        """Whether its steps carry hashes (recorded with ``hashes=True``): playing then checks them."""
        return _check(_L.bk_img_script_has_hashes(self._h)) == 1

    def drop_hashes(self):
        """Drops the steps' hashes (to play the script onto another document than the one it was recorded from)."""
        _check(_L.bk_img_script_drop_hashes(self._h))

    def _info(self):
        w, h, d, n = c_uint32(), c_uint32(), c_uint32(), c_size_t()
        _check(_L.bk_img_script_info(self._h, ctypes.byref(w), ctypes.byref(h), ctypes.byref(d), ctypes.byref(n)))
        return w.value, h.value, 16 if d.value == 1 else 8, n.value

    @property
    def canvas(self):
        """``(width, height, depth)`` of the canvas it was recorded on."""
        return self._info()[:3]

    def __len__(self):
        """How many entries it has (steps, undos, redos, changes of the limits)."""
        return self._info()[3]

    def new_document(self):
        """A new empty `Document` of the script's canvas."""
        h = c_void_p()
        _check(_L.bk_img_script_new_document(self._h, ctypes.byref(h)))
        return Document._adopt(h.value)


def _pipeline_of(steps):
    if isinstance(steps, Pipeline):
        return steps
    if isinstance(steps, (dict, str, bytes)):
        steps = [steps]
    return Pipeline(steps)


_PREVIEW_STATES = {1: "running", 2: "done", 3: "failed", 4: "cancelled"}


class FilterPreview:
    """A filter's pixels computed on a thread of its own (`Document.preview`): poll `progress` and `state`,
    `cancel`, `wait`, draw the document showing it with `render`, and make it the step with
    `Document.apply_preview`. `close` (or leaving a ``with`` block) cancels it and waits for its thread."""

    def __init__(self, handle):
        self._h = handle

    def __del__(self):
        self.close()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def close(self, _free=_L.bk_img_preview_free):
        """Cancels the preview and frees it (waiting for its thread); later calls fail."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    def _live(self):
        if not self._h:
            raise ValueError("the preview is closed")
        return self._h

    @property
    def progress(self):
        """``(done, total)``: canvas tiles done of the tiles to do (total 0 until the thread has counted them)."""
        d, t = c_uint64(), c_uint64()
        _check(_L.bk_img_preview_progress(self._live(), ctypes.byref(d), ctypes.byref(t)))
        return d.value, t.value

    @property
    def state(self):
        """"running", "done", "failed" or "cancelled"."""
        s = c_uint32()
        _check(_L.bk_img_preview_state(self._live(), ctypes.byref(s)))
        return _PREVIEW_STATES[s.value]

    @property
    def done(self):
        """True once it has finished (not cancelled or failed)."""
        return self.state == "done"

    def cancel(self):
        """Asks its thread to stop: it ends "cancelled" unless it had finished."""
        _check(_L.bk_img_preview_cancel(self._live()))

    def wait(self, timeout=None):
        """Waits until it ends, or at most `timeout` seconds, and gives its `state` then."""
        ms = -1 if timeout is None else max(0, int(round(float(timeout) * 1000)))
        s = c_uint32()
        _check(_L.bk_img_preview_wait(self._live(), ms, ctypes.byref(s)))
        return _PREVIEW_STATES[s.value]

    def is_current(self, doc):
        """Whether its pixels still fit `doc` (the layer's pixels or mask, the selection and the canvas are those it
        started from)."""
        v = c_int32()
        _check(_L.bk_img_preview_is_current(self._live(), doc._handle, ctypes.byref(v)))
        return bool(v.value)

    def render(self, doc, rect=None, control=None):
        """A rectangle ``(x, y, width, height)`` (None: the whole canvas) of `doc` showing the preview, drawn into a
        new `Raster`. Waits for it; fails for one cancelled or failed, and when `doc` no longer fits it."""
        r, _size = _rect(rect, doc.size)
        out = c_void_p()
        _check(_L.bk_img_preview_render(self._live(), doc._handle, ctypes.byref(r) if r is not None else None,
                                        _ctl(control), ctypes.byref(out)))
        return Raster._adopt(out.value)


class Renderer:
    """Draws documents and keeps the canvas tiles it drew: drawing again redraws only the tiles that changed.
    One renderer is for one document and its copies."""

    def __init__(self):
        h = c_void_p()
        _check(_L.bk_img_renderer_new(ctypes.byref(h)))
        self._h = h.value

    def __del__(self, _free=_L.bk_img_renderer_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    def render(self, doc, rect=None, control=None):
        """As `Document.render`, taking unchanged tiles from what it kept."""
        if not isinstance(doc, Document):
            raise TypeError(f"doc must be an imaging.Document, not {type(doc).__name__}")
        r, _size = _rect(rect, doc.size)
        out = c_void_p()
        _check(_L.bk_img_renderer_render(self._h, doc._handle, ctypes.byref(r) if r is not None else None,
                                         _ctl(control), ctypes.byref(out)))
        return Raster._adopt(out.value)

    def clear(self):
        """Forgets every tile."""
        _check(_L.bk_img_renderer_clear(self._h))

    def _stats(self):
        d, k = c_uint64(), c_size_t()
        _check(_L.bk_img_renderer_stats(self._h, ctypes.byref(d), ctypes.byref(k)))
        return d.value, k.value

    @property
    def tiles_drawn(self):
        """How many canvas tiles it has drawn in all."""
        return self._stats()[0]

    @property
    def tiles_kept(self):
        """How many canvas tiles it keeps."""
        return self._stats()[1]


# ------------------------------------------------------------------ files

LayerFile = _namedtuple("LayerFile", "id name data")
LayerFile.__doc__ = """One file of `Document.export_layers`: the layer's `id`, the file `name` (extension included;
unique in the export, even ignoring case) and its bytes, `data`."""

LoadedDocument = _namedtuple("LoadedDocument", "document format warnings")
LoadedDocument.__doc__ = """What `load_document` and `open_document` read: the `Document`, what it was read from
(``"bkimage"``, ``"openraster"``, ``"psd"``, or the `Format` of an imported image file) and a list of
`ImagingWarning`."""

OraFile = _namedtuple("OraFile", "data warnings")
OraFile.__doc__ = """What `Document.to_ora` makes: the file's bytes, `data`, and a list of `ImagingWarning` (what
OpenRaster could not hold, and how it was kept)."""

PsdFile = _namedtuple("PsdFile", "data warnings")
PsdFile.__doc__ = """What `Document.to_psd` makes: the file's bytes, `data`, and a list of `ImagingWarning` (what PSD
could not hold, and how it was kept)."""


def _format_value(format, options):
    return _json.loads(_encode_text(format, options).decode("utf-8"))


def _export_text(format, background, options, profile=None):
    o = {"format": _format_value(format, options)}
    if background is not None:
        o["background"] = [int(v) for v in background]
    if profile is not None:
        o["profile"] = profile
    return _text(o)


def _layers_text(format, background, names, trim, groups, hidden, options, profile=None):
    o = {"format": _format_value(format, options)}
    if background is not None:
        o["background"] = [int(v) for v in background]
    if profile is not None:
        o["profile"] = profile
    if names is not None:
        o["names"] = names
    o.update(trim=bool(trim), groups=bool(groups), hidden=bool(hidden))
    return _text(o)


def _loaded(out):
    fmt = {1: "bkimage", 3: "openraster", 4: "psd"}.get(out.kind) or Format._all[out.image_format - 1]
    return LoadedDocument(Document._adopt(out.doc), fmt, _decoded_warnings())


def load_document(data, control=None, **options):
    """Reads a document from a file's bytes: a ``.bkimage`` file whole (equal to the document saved), an OpenRaster
    file (its layers, with warnings for what brightkiln reads differently), or an image file of any codec imported
    (one layer, ``Background``; an animation's frames or a TIFF file's pages one layer each, only the first
    visible). Options: `decode`'s, then ``max_layers``, ``max_document_bytes``, ``frames_as_layers`` (default
    True), ``zip`` (an OpenRaster file's archive limits: ``max_entries``, ``max_entry_size``, ``max_total``) and
    ``profile`` (an `imaging.Profile` or a built-in name: what is loaded is converted to it).
    Returns a `LoadedDocument`."""
    p, n, keep = _buffer(data)
    t = _text(options) if options else b""
    out = _Loaded()
    _check(_L.bk_img_doc_load(ctypes.cast(p, c_char_p), n, t, len(t), _ctl(control), ctypes.byref(out)))
    del keep
    return _loaded(out)


def open_document(path, control=None, **options):
    """Reads the file at `path` as `load_document` does."""
    b = _fspath(path)
    t = _text(options) if options else b""
    out = _Loaded()
    _check(_L.bk_img_doc_open(b, len(b), t, len(t), _ctl(control), ctypes.byref(out)))
    return _loaded(out)


def read_preview(data, **options):
    """The preview of a ``.bkimage`` file's bytes as an 8-bit RGBA `Raster` (None when it has none), reading
    nothing else of the file. Options: `decode`'s ``limits``."""
    p, n, keep = _buffer(data)
    t = _text(options) if options else b""
    out = c_void_p()
    _check(_L.bk_img_doc_read_preview(ctypes.cast(p, c_char_p), n, t, len(t), ctypes.byref(out)))
    del keep
    return Raster._adopt(out.value) if out.value else None


# ------------------------------------------------------------------ canvas views and render caches

_D = ctypes.c_double
_PD, _PI64 = POINTER(ctypes.c_double), POINTER(ctypes.c_int64)


class _CacheStats(Structure):
    _fields_ = [("budget", c_uint64), ("bytes", c_uint64), ("tiles", c_size_t), ("level_tiles", c_size_t),
                ("groups", c_size_t), ("tiles_drawn", c_uint64), ("tiles_reused", c_uint64),
                ("levels_drawn", c_uint64), ("levels_reused", c_uint64), ("groups_drawn", c_uint64),
                ("groups_reused", c_uint64)]


_view_sig = {
    "bk_img_view_new": [_U, _U, _D, _PP],
    "bk_img_view_free": [_P],
    "bk_img_view_size": [_P, _PU, _PU, _PD],
    "bk_img_view_set_size": [_P, _U, _U, _D],
    "bk_img_view_set_threads": [_P, _U],
    "bk_img_view_zoom": [_P, _PD],
    "bk_img_view_set_zoom": [_P, _D, _PD],
    "bk_img_view_zoom_step": [_P, c_int32, _PD],
    "bk_img_view_actual_size": [_P, _PD],
    "bk_img_view_actual_pixels": [_P, _PD],
    "bk_img_view_zoom_steps": [_PD, _S, _PS],
    "bk_img_view_fit": [_P, _P],
    "bk_img_view_fit_rect": [_P, _P, POINTER(_Rect)],
    "bk_img_view_fit_selection": [_P, _P, POINTER(c_int32)],
    "bk_img_view_origin": [_P, _PI64, _PI64],
    "bk_img_view_set_origin": [_P, ctypes.c_int64, ctypes.c_int64],
    "bk_img_view_pan_by": [_P, _D, _D],
    "bk_img_view_to_canvas": [_P, _D, _D, _PD, _PD],
    "bk_img_view_to_screen": [_P, _D, _D, _PD, _PD],
    "bk_img_view_to_canvas_px": [_P, _D, _D, _PD, _PD],
    "bk_img_view_to_screen_px": [_P, _D, _D, _PD, _PD],
    "bk_img_view_pixel_at": [_P, ctypes.c_int64, ctypes.c_int64, _PI64, _PI64],
    "bk_img_view_settings": [_P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_view_set_settings": [_P, _B, _S],
    "bk_img_view_ants_phase": [_P, POINTER(c_uint8)],
    "bk_img_view_set_ants_phase": [_P, c_uint8],
    "bk_img_view_cache": [_P, _PP],
    "bk_img_view_set_cache": [_P, _P],
    "bk_img_view_update": [_P, _P],
    "bk_img_view_state": [_P, _PU],
    "bk_img_view_progress": [_P, _PQ, _PQ],
    "bk_img_view_wait": [_P, ctypes.c_int64, _PU],
    "bk_img_view_cancel": [_P],
    "bk_img_view_error": [_P],
    "bk_img_view_render": [_P, _P, _PP],
    "bk_img_view_pixels": [_P, _PP],
    "bk_img_view_draw": [_P, _P],
    "bk_img_view_show": [_P, _P, _U],
    "bk_img_cache_new": [c_uint64, _PP],
    "bk_img_cache_free": [_P],
    "bk_img_cache_stats": [_P, POINTER(_CacheStats)],
    "bk_img_cache_budget": [_P, _PQ],
    "bk_img_cache_set_budget": [_P, c_uint64],
    "bk_img_cache_clear": [_P],
    "bk_img_cache_same": [_P, _P, POINTER(c_int32)],
    "bk_img_doc_cache": [_P, _PP],
    "bk_img_doc_set_cache": [_P, _P],
    "bk_img_doc_level_count": [_P, _PU],
    "bk_img_doc_level_size": [_P, _U, _PU, _PU],
    "bk_img_renderer_new_cached": [_P, _PP],
    "bk_img_renderer_render_level": [_P, _P, _U, POINTER(_Rect), _P, _PP],
}
for _n, _a in _view_sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
_HAS_VIEW_GPU = hasattr(_L, "bk_img_view_draw_gpu")
if _HAS_VIEW_GPU:
    _L.bk_img_view_draw_gpu.restype, _L.bk_img_view_draw_gpu.argtypes = c_int32, [_P, _P, c_int32, c_int32]
for _n in ("bk_img_view_live_handles", "bk_img_view_live_threads", "bk_img_cache_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []

CACHE_DEFAULT_BUDGET = 512 << 20

CacheStats = _namedtuple("CacheStats", "budget bytes tiles level_tiles groups tiles_drawn tiles_reused levels_drawn "
                                       "levels_reused groups_drawn groups_reused")
CacheStats.__doc__ = """What a `RenderCache` holds and has done: its `budget` and the `bytes` it keeps now (pixels
only); the canvas `tiles`, `level_tiles` (the pyramid's levels 1 and up) and composed `groups` tiles kept; and
counts of tiles drawn and reused (`tiles_drawn`, `tiles_reused`, `levels_drawn`, `levels_reused`, `groups_drawn`,
`groups_reused`)."""


class RenderCache:
    """A cache of drawn tiles (canvas tiles, the levels of the tile pyramid and composed groups) that documents
    (`Document.render_cache`), `Renderer`s and `View`s share: the tiles one drew, the others reuse. It keeps at most
    `budget` bytes of pixels (default `CACHE_DEFAULT_BUDGET`, 512 MiB), dropping the least recently used."""

    def __init__(self, budget=CACHE_DEFAULT_BUDGET):
        h = c_void_p()
        _check(_L.bk_img_cache_new(_uint(budget, "budget", 64), ctypes.byref(h)))
        self._h = h.value

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    def __del__(self, _free=_L.bk_img_cache_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @property
    def stats(self):
        """What it holds and has done, a `CacheStats`."""
        s = _CacheStats()
        _check(_L.bk_img_cache_stats(self._h, ctypes.byref(s)))
        return CacheStats(*(getattr(s, f) for f, _t in _CacheStats._fields_))

    @property
    def budget(self):
        """The most bytes it keeps; setting it drops the least recently used tiles past it."""
        b = c_uint64()
        _check(_L.bk_img_cache_budget(self._h, ctypes.byref(b)))
        return b.value

    @budget.setter
    def budget(self, value):
        _check(_L.bk_img_cache_set_budget(self._h, _uint(value, "budget", 64)))

    def clear(self):
        """Forgets every tile it keeps (its counts stay)."""
        _check(_L.bk_img_cache_clear(self._h))

    def same(self, other):
        """Whether `other` is this same cache (two objects can share one)."""
        if not isinstance(other, RenderCache):
            raise TypeError(f"other must be an imaging.RenderCache, not {type(other).__name__}")
        v = c_int32()
        _check(_L.bk_img_cache_same(self._h, other._h, ctypes.byref(v)))
        return bool(v.value)


def _doc_render_cache(self):
    out = c_void_p()
    _check(_L.bk_img_doc_cache(self._handle, ctypes.byref(out)))
    return RenderCache._adopt(out.value)


def _doc_set_render_cache(self, cache):
    if not isinstance(cache, RenderCache):
        raise TypeError(f"the cache must be an imaging.RenderCache, not {type(cache).__name__}")
    _check(_L.bk_img_doc_set_cache(self._handle, cache._h))


Document.render_cache = property(_doc_render_cache, _doc_set_render_cache, doc="""The `RenderCache` the document's
tools read the merged image through (the magic wand, colour range, fills sampling the merged image, the clone stamp,
picking): give it to a `View` or a `Renderer` to share its tiles. A copy of the document gets a cache of its own.
Setting it makes the tools read through another cache (their results never depend on it).""")


def _doc_level_count(self):
    n = c_uint32()
    _check(_L.bk_img_doc_level_count(self._handle, ctypes.byref(n)))
    return n.value


def _doc_level_size(self, level):
    """The ``(width, height)`` of a level of the document's tile pyramid (``ceil(w / 2**level)`` by
    ``ceil(h / 2**level)``); fails past its last level."""
    w, h = c_uint32(), c_uint32()
    _check(_L.bk_img_doc_level_size(self._handle, _uint(level, "level"), ctypes.byref(w), ctypes.byref(h)))
    return w.value, h.value


Document.level_count = property(_doc_level_count, doc="""How many levels the document's tile pyramid has: level 0
(the canvas) up to the first that is 1 x 1.""")
Document.level_size = _doc_level_size


def _renderer_init(self, cache=None):
    h = c_void_p()
    if cache is None:
        _check(_L.bk_img_renderer_new(ctypes.byref(h)))
    elif isinstance(cache, RenderCache):
        _check(_L.bk_img_renderer_new_cached(cache._h, ctypes.byref(h)))
    else:
        raise TypeError(f"cache must be an imaging.RenderCache or None, not {type(cache).__name__}")
    self._h = h.value


def _renderer_render_level(self, doc, level, rect=None, control=None):
    """A rectangle ``(x, y, width, height)`` (None: all of it) of level `level` of `doc`'s tile pyramid, in that
    level's pixels, as a new `Raster` in the document's format: each level is the one below halved (level 0 is
    `render`). The level tiles are kept in the renderer's cache, so after a change only those over changed canvas
    tiles are made again."""
    if not isinstance(doc, Document):
        raise TypeError(f"doc must be an imaging.Document, not {type(doc).__name__}")
    r, _size = _rect(rect, None)
    out = c_void_p()
    _check(_L.bk_img_renderer_render_level(self._h, doc._handle, _uint(level, "level"),
                                           ctypes.byref(r) if r is not None else None, _ctl(control),
                                           ctypes.byref(out)))
    return Raster._adopt(out.value)


Renderer.__init__ = _renderer_init
Renderer.__init__.__doc__ = """A renderer keeping its canvas tiles itself, or in `cache` (a `RenderCache`) when
one is given, where it shares them with whatever else draws through it."""
Renderer.render_level = _renderer_render_level
Renderer.__doc__ = """Draws documents and keeps the canvas tiles it drew: drawing again redraws only the tiles that
changed. One renderer is for one document and its copies. `Renderer(cache)` keeps its tiles in a `RenderCache`;
`render_level` draws the levels of the tile pyramid."""

_VIEW_STATES = {1: "current", 2: "working", 3: "failed"}

VIEW_DEFAULTS = {
    "checker_size": 8, "checker_light": [255, 255, 255], "checker_dark": [204, 204, 204],
    "background": [40, 40, 40], "edge": [16, 16, 16], "pixel_grid": 8, "pixel_grid_color": [128, 128, 128, 96],
    "grid": None, "outline": "ants", "bounds": None, "bounds_color": [0, 160, 255], "guide_color": [0, 255, 255],
}


def _anchor(anchor):
    if anchor is None:
        return None
    try:
        x, y = anchor
    except (TypeError, ValueError):
        raise TypeError("an anchor is an (x, y) pair of logical pixels, or None for the view's centre") from None
    return (ctypes.c_double * 2)(float(x), float(y))


def _layer_or_id(v):
    if isinstance(v, Layer):
        return v.id
    return v


class View:
    """A document shown zoomed and panned on a screen of `width` x `height` physical pixels at a device `scale`
    (0.25 to 16): at 100% with the canvas's corner at the view's to start with, drawing through a `RenderCache` of
    its own (share a document's with ``view.cache = doc.render_cache``). A view holds no document: `update`,
    `render` and the fits take one, and copy it (cheaply) as it is then.

    `update(doc)` starts drawing on a thread of its own and returns at once; poll `state` (``"current"``,
    ``"working"`` or ``"failed"``) and `progress`, `wait`, `cancel`; `pixels` gives what is in now, `render(doc)`
    the exact view. `show` puts it into a UI image (a viewport's), `draw_gpu` onto a GPU canvas. `settings` is a
    dict (see `VIEW_DEFAULTS`). `close` (or leaving a ``with`` block, or collection) stops the drawing and waits
    for its thread."""

    def __init__(self, width, height, scale=1.0):
        h = c_void_p()
        _check(_L.bk_img_view_new(_uint(width, "width"), _uint(height, "height"), float(scale), ctypes.byref(h)))
        self._h = h.value

    def __del__(self):
        self.close()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def close(self, _free=_L.bk_img_view_free):
        """Stops the drawing and frees the view (waiting for its thread); later calls fail."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    def _live(self):
        if not self._h:
            raise ValueError("the view is closed")
        return self._h

    @staticmethod
    def _doc(doc):
        if not isinstance(doc, Document):
            raise TypeError(f"doc must be an imaging.Document, not {type(doc).__name__}")
        return doc._handle

    def _size3(self):
        w, h, s = c_uint32(), c_uint32(), ctypes.c_double()
        _check(_L.bk_img_view_size(self._live(), ctypes.byref(w), ctypes.byref(h), ctypes.byref(s)))
        return w.value, h.value, s.value

    @property
    def size(self):
        """``(width, height)`` in physical pixels."""
        return self._size3()[:2]

    @property
    def scale(self):
        """The device scale: physical pixels per logical pixel."""
        return self._size3()[2]

    def set_size(self, width, height, scale=None):
        """Resizes the view (its origin kept, then clamped); a new `scale` (None: the same) keeps the zoom."""
        s = self.scale if scale is None else float(scale)
        _check(_L.bk_img_view_set_size(self._live(), _uint(width, "width"), _uint(height, "height"), s))

    def _set_threads(self, n):
        _check(_L.bk_img_view_set_threads(self._live(), _uint(n, "threads")))

    threads = property(None, _set_threads, doc="Threads for drawing (write only; 0, the default: one per core). "
                                               "The pixels never depend on it.")

    @property
    def zoom(self):
        """Logical pixels per canvas pixel (1 is 100%). Setting it is `set_zoom` about the view's centre."""
        z = ctypes.c_double()
        _check(_L.bk_img_view_zoom(self._live(), ctypes.byref(z)))
        return z.value

    @zoom.setter
    def zoom(self, value):
        self.set_zoom(value)

    def set_zoom(self, zoom, anchor=None):
        """Sets the zoom (clamped to 1/128 to 128), keeping the canvas point under logical point `anchor` (None:
        the view's centre) where it is. Fails for a zoom that is not finite and above 0."""
        _check(_L.bk_img_view_set_zoom(self._live(), float(zoom), _anchor(anchor)))

    def zoom_step(self, n, anchor=None):
        """Zooms `n` steps in (negative: out) along `zoom_steps`, keeping the point under `anchor`."""
        if isinstance(n, bool) or not isinstance(n, int):
            raise TypeError("n must be an int")
        if not -(2**31) <= n < 2**31:
            raise ValueError("n must fit in a 32-bit int")
        _check(_L.bk_img_view_zoom_step(self._live(), n, _anchor(anchor)))

    def actual_size(self, anchor=None):
        """100%: one canvas pixel per logical pixel."""
        _check(_L.bk_img_view_actual_size(self._live(), _anchor(anchor)))

    def actual_pixels(self, anchor=None):
        """One canvas pixel per physical pixel (zoom ``1 / scale``, clamped)."""
        _check(_L.bk_img_view_actual_pixels(self._live(), _anchor(anchor)))

    @staticmethod
    def zoom_steps():
        """The zoom steps `zoom_step` goes through, from 1/128 to 128, as a tuple."""
        n = c_size_t()
        _check(_L.bk_img_view_zoom_steps(None, 0, ctypes.byref(n)))
        arr = (ctypes.c_double * n.value)()
        _check(_L.bk_img_view_zoom_steps(arr, n.value, ctypes.byref(n)))
        return tuple(arr)

    def fit(self, doc):
        """The zoom fitting `doc`'s whole canvas in the view (clamped), the canvas centred."""
        _check(_L.bk_img_view_fit(self._live(), self._doc(doc)))

    def fit_rect(self, doc, rect):
        """The zoom fitting canvas rectangle ``(x, y, width, height)`` (not empty) in the view, it centred."""
        r, _size = _rect(rect, None)
        if r is None:
            raise TypeError("rect must be an (x, y, width, height) tuple")
        _check(_L.bk_img_view_fit_rect(self._live(), self._doc(doc), ctypes.byref(r)))

    def fit_selection(self, doc):
        """The zoom fitting the selection's bounds: True, or False (and nothing changed) when nothing is
        selected."""
        v = c_int32()
        _check(_L.bk_img_view_fit_selection(self._live(), self._doc(doc), ctypes.byref(v)))
        return bool(v.value)

    @property
    def origin(self):
        """Where canvas point (0, 0) falls, ``(x, y)`` in physical pixels from the view's corner. Setting it is
        clamped so the view's centre stays over the canvas (once a document has been given)."""
        x, y = ctypes.c_int64(), ctypes.c_int64()
        _check(_L.bk_img_view_origin(self._live(), ctypes.byref(x), ctypes.byref(y)))
        return x.value, y.value

    @origin.setter
    def origin(self, value):
        try:
            x, y = value
        except (TypeError, ValueError):
            raise TypeError("origin is an (x, y) pair of ints") from None
        for v in (x, y):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError("origin is an (x, y) pair of ints")
            if not -(2**63) <= v < 2**63:
                raise ValueError("the origin must fit in 64-bit ints")
        _check(_L.bk_img_view_set_origin(self._live(), x, y))

    def pan_by(self, dx, dy):
        """Moves the canvas by ``(dx, dy)`` logical pixels (rounded to physical), clamped."""
        _check(_L.bk_img_view_pan_by(self._live(), float(dx), float(dy)))

    def _map(self, fn, x, y):
        a, b = ctypes.c_double(), ctypes.c_double()
        _check(fn(self._live(), float(x), float(y), ctypes.byref(a), ctypes.byref(b)))
        return a.value, b.value

    def to_canvas(self, x, y):
        """The canvas point under logical point ``(x, y)`` of the view."""
        return self._map(_L.bk_img_view_to_canvas, x, y)

    def to_screen(self, x, y):
        """The logical point of the view where canvas point ``(x, y)`` falls."""
        return self._map(_L.bk_img_view_to_screen, x, y)

    def to_canvas_px(self, x, y):
        """The canvas point under physical point ``(x, y)`` of the view."""
        return self._map(_L.bk_img_view_to_canvas_px, x, y)

    def to_screen_px(self, x, y):
        """The physical point of the view where canvas point ``(x, y)`` falls."""
        return self._map(_L.bk_img_view_to_screen_px, x, y)

    def pixel_at(self, x, y):
        """The canvas pixel ``(x, y)`` physical pixel ``(x, y)`` of the view shows (under its centre; it may lie
        off the canvas)."""
        for v in (x, y):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError("pixel_at takes ints")
            if not -(2**63) <= v < 2**63:
                raise ValueError("pixel_at takes 64-bit ints")
        a, b = ctypes.c_int64(), ctypes.c_int64()
        _check(_L.bk_img_view_pixel_at(self._live(), x, y, ctypes.byref(a), ctypes.byref(b)))
        return a.value, b.value

    @property
    def settings(self):
        """The settings as a dict with every key of `VIEW_DEFAULTS`: ``checker_size`` (logical pixels, 1
        to 256), ``checker_light``, ``checker_dark``, ``background`` (``[r, g, b]``), ``edge`` (``[r, g, b]`` or
        None), ``pixel_grid`` (the zoom it shows from, or None), ``pixel_grid_color`` (``[r, g, b, a]``), ``grid``
        (None or ``{"spacing", "subdivisions", "color"}``), ``outline`` (``"ants"``, ``"none"`` or
        ``{"static": [r, g, b]}``), ``bounds`` (a layer id or None), ``bounds_color`` and ``guide_color``. Setting it
        takes a dict: keys left out take their defaults (`configure` changes only the keys given). The guides a view
        draws are the document's (`Document.guides`)."""
        t = _bytes_out(_L.bk_img_view_settings, self._live())
        d = dict(VIEW_DEFAULTS)
        d.update(_json.loads(t.decode("utf-8")))
        return d

    @settings.setter
    def settings(self, value):
        if not isinstance(value, dict):
            raise TypeError(f"settings is a dict, not {type(value).__name__}")
        v = dict(value)
        if "bounds" in v:
            v["bounds"] = _layer_or_id(v["bounds"])
        t = _text(v)
        _check(_L.bk_img_view_set_settings(self._live(), t, len(t)))

    def configure(self, **changes):
        """Changes only the settings given (as keyword arguments named as `settings`' keys); the rest stay."""
        d = self.settings
        for k in changes:
            if k not in VIEW_DEFAULTS:
                raise TypeError(f"unknown view setting {k!r} (expected one of {', '.join(VIEW_DEFAULTS)})")
        d.update(changes)
        self.settings = d

    @property
    def ants_phase(self):
        """The ants' phase, 0 to 7 (set modulo 8): advance it by one about every 100 ms to march them."""
        p = c_uint8()
        _check(_L.bk_img_view_ants_phase(self._live(), ctypes.byref(p)))
        return p.value

    @ants_phase.setter
    def ants_phase(self, value):
        if isinstance(value, bool) or not isinstance(value, int):
            raise TypeError("the phase is an int")
        _check(_L.bk_img_view_set_ants_phase(self._live(), value % 8))

    @property
    def cache(self):
        """The `RenderCache` it draws through; set another (a document's `render_cache`) to share its tiles."""
        out = c_void_p()
        _check(_L.bk_img_view_cache(self._live(), ctypes.byref(out)))
        return RenderCache._adopt(out.value)

    @cache.setter
    def cache(self, value):
        if not isinstance(value, RenderCache):
            raise TypeError(f"the cache must be an imaging.RenderCache, not {type(value).__name__}")
        _check(_L.bk_img_view_set_cache(self._live(), value._h))

    def update(self, doc):
        """Starts drawing what the view shows of `doc` (as it is now) on a thread of its own, cancelling the
        earlier update's drawing; returns at once. Chunks already drawn for it are kept."""
        _check(_L.bk_img_view_update(self._live(), self._doc(doc)))

    @property
    def state(self):
        """``"current"`` (every chunk shown is drawn for the document last given), ``"working"`` or ``"failed"``
        (`error` says why; `update` tries again)."""
        s = c_uint32()
        _check(_L.bk_img_view_state(self._live(), ctypes.byref(s)))
        return _VIEW_STATES[s.value]

    @property
    def progress(self):
        """``(done, total)``: chunks drawn and to draw for the last update."""
        d, t = c_uint64(), c_uint64()
        _check(_L.bk_img_view_progress(self._live(), ctypes.byref(d), ctypes.byref(t)))
        return d.value, t.value

    def wait(self, timeout=None):
        """Waits until the drawing under way ends (or is replaced by a newer update's), or at most `timeout`
        seconds, and gives the `state` then. Other calls on the view work meanwhile (from other threads)."""
        ms = -1 if timeout is None else max(0, int(round(float(timeout) * 1000)))
        s = c_uint32()
        _check(_L.bk_img_view_wait(self._live(), ms, ctypes.byref(s)))
        return _VIEW_STATES[s.value]

    def cancel(self):
        """Stops the drawing (what has finished is kept); `update` starts again."""
        _check(_L.bk_img_view_cancel(self._live()))

    @property
    def error(self):
        """The error (an `ImagingError`) that stopped the last update's drawing, or None."""
        try:
            _check(_L.bk_img_view_error(self._live()))
        except (ImagingError, DataError) as e:
            return e
        return None

    def render(self, doc):
        """What the view shows of `doc`, exactly, as a new 8-bit RGBA `Raster` of its physical size: `update`,
        `wait`, then `pixels`. Fails with the drawing's error, and as `Cancelled` when another thread cancelled or
        replaced the drawing meanwhile."""
        out = c_void_p()
        _check(_L.bk_img_view_render(self._live(), self._doc(doc), ctypes.byref(out)))
        return Raster._adopt(out.value)

    def pixels(self):
        """The view's pixels as they are now, a new 8-bit RGBA `Raster`: exact when `state` is ``"current"``,
        else with older chunks or the background where chunks are missing."""
        out = c_void_p()
        _check(_L.bk_img_view_pixels(self._live(), ctypes.byref(out)))
        return Raster._adopt(out.value)

    def draw(self, surface):
        """Draws the view into a `brightkiln.Surface` (resized to the view's size), as `pixels`."""
        from . import Surface
        if not isinstance(surface, Surface):
            raise TypeError(f"surface must be a brightkiln.Surface, not {type(surface).__name__}")
        _check(_L.bk_img_view_draw(self._live(), surface._handle))

    def show(self, ui, image):
        """Shows the view in registered image `image` of `ui` (a `brightkiln.ui.Ui`; a viewport's image, say),
        replacing its pixels with `pixels`'."""
        _check(_L.bk_img_view_show(self._live(), ui._handle, _uint(image, "image")))

    def draw_gpu(self, canvas, pos=(0, 0)):
        """Draws the view onto a `brightkiln.gpu.Canvas` with its top-left corner at `pos`: each chunk a texture
        uploaded once, the same pixels as `pixels`. Needs a library built with the ``gpu`` feature."""
        if not _HAS_VIEW_GPU:
            raise RuntimeError("this brightkiln library was built without the gpu feature")
        x, y = pos
        _check(_L.bk_img_view_draw_gpu(self._live(), canvas._h, int(x), int(y)))

    # ---------------------------------------------------------------- turning and overlays

    @property
    def rotation(self):
        """The view's rotation in degrees, clockwise, from 0 up to 360 (about its centre, keeping the canvas point
        there; quarter turns exact, others sampled bilinearly). Set any finite angle (taken modulo 360)."""
        d = ctypes.c_double()
        _check(_L.bk_img_view_rotation(self._live(), ctypes.byref(d)))
        return d.value

    @rotation.setter
    def rotation(self, degrees):
        _check(_L.bk_img_view_set_rotation(self._live(), float(degrees)))

    @property
    def flipped(self):
        """Whether the view shows the canvas mirrored left to right (about its centre)."""
        return _L.bk_img_view_flipped(self._live()) == 1

    @flipped.setter
    def flipped(self, on):
        _check(_L.bk_img_view_set_flip(self._live(), 1 if on else 0))

    @property
    def overlay(self):
        """The shapes drawn over the canvas (a `Tools` sets them), a list of dicts in canvas coordinates:
        ``{"path": {"points": [[x, y], ...], "closed": bool, "line": line}}``, ``{"ellipse": {"rect": [x, y, w, h],
        "line": line}}``, ``{"handle": {"at": [x, y], "kind": "square" | "round", "hot": bool}}`` and ``{"shade":
        {"points": [...]}}``, a line being ``"ants"``, ``"contrast"`` or ``{"solid": [r, g, b, a]}`` (``closed``,
        ``kind`` and ``hot`` may be left out). Set a list (empty: none)."""
        t = _bytes_out(_L.bk_img_view_overlay, self._live())
        return _json.loads(t.decode("utf-8"))

    @overlay.setter
    def overlay(self, shapes):
        if not isinstance(shapes, (list, tuple)):
            raise TypeError(f"the overlay is a list of shapes, not {type(shapes).__name__}")
        t = _text(list(shapes))
        _check(_L.bk_img_view_set_overlay(self._live(), t, len(t)))


_L.bk_img_view_flipped.restype, _L.bk_img_view_flipped.argtypes = c_int32, [_P]
for _n, _a in {
    "bk_img_view_rotation": [_P, POINTER(ctypes.c_double)],
    "bk_img_view_set_rotation": [_P, ctypes.c_double],
    "bk_img_view_set_flip": [_P, c_int32],
    "bk_img_view_overlay": [_P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_view_set_overlay": [_P, _B, _S],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


# -------------------------------------------------------------------- the tool controller

TOOLS = ("move", "marquee", "lasso", "wand", "pan", "zoom", "rotate_view", "crop", "brush", "eraser", "eyedropper",
         "fill", "gradient", "text")
TOOL_CURSORS = ("arrow", "crosshair", "crosshair_add", "crosshair_subtract", "crosshair_intersect", "move", "grab",
                "grabbing", "zoom_in", "zoom_out", "rotate", "resize_ew", "resize_ns", "resize_nwse", "resize_nesw",
                "not_allowed", "brush", "eyedropper", "fill", "text")
TOOL_EVENT_KINDS = (None, "status", "step_made", "tool_changed", "cursor_changed", "layer_chosen", "guides_changed",
                    "view_changed", "options_changed", "refused", "color_picked", "colors_changed", "text_wanted",
                    "sampled")
_DEVICES = {"mouse": 0, "pen": 1, "eraser": 2, "touch": 3}
_BUTTONS = {"primary": 0, "secondary": 1, "middle": 2}
_INPUTS = {"down": 1, "move": 2, "up": 3, "wheel": 4, "key": 5, "mods": 6, "leave": 7, "focus_lost": 8,
           "deactivated": 9, "modal_opened": 10}
# KMOD_* bits (SHIFT 1, CTRL 2, ALT 4, SUPER 8) to BK_UI_MOD_* bits (CTRL 1, SHIFT 2).
_KMODS = ((1, 2), (2, 1), (4, 4), (8, 8))


def _mods(m):
    if isinstance(m, bool) or not isinstance(m, int) or not 0 <= m < 16:
        raise ValueError(f"mods are KMOD_* bits (0 to 15), not {m!r}")
    return sum(c for k, c in _KMODS if m & k)


class _ToolSample(Structure):
    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double), ("time", ctypes.c_double),
                ("pressure", c_float), ("tilt", c_float * 2)]


class _ToolInput(Structure):
    _fields_ = [("kind", c_uint32), ("pointer", c_uint32), ("device", c_uint32), ("button", c_uint32),
                ("buttons", c_uint32), ("mods", c_uint32), ("samples", POINTER(_ToolSample)),
                ("sample_count", c_size_t), ("dx", ctypes.c_double), ("dy", ctypes.c_double), ("lines", c_int32),
                ("x", ctypes.c_double), ("y", ctypes.c_double), ("key", c_int32), ("down", c_int32),
                ("repeat", c_int32), ("time", ctypes.c_double)]


class _ToolEvent(Structure):
    _fields_ = [("kind", c_uint32), ("tool", c_uint32), ("temporary", c_int32), ("cursor", c_uint32),
                ("cursor_shape", c_uint32), ("layer", c_uint64), ("color", ctypes.c_uint16 * 4),
                ("background", c_int32), ("x", ctypes.c_double), ("y", ctypes.c_double), ("text", c_void_p),
                ("text_len", c_size_t), ("has_position", c_int32), ("has_pixel", c_int32),
                ("pixel_x", ctypes.c_int64), ("pixel_y", ctypes.c_int64), ("has_color", c_int32),
                ("has_selection", c_int32), ("sel_x", ctypes.c_int64), ("sel_y", ctypes.c_int64),
                ("sel_w", c_uint32), ("sel_h", c_uint32)]


def _sample(s):
    """A sample from ``(x, y)``, ``(x, y, time)``, ``(x, y, time, pressure)`` or ``(x, y, time, pressure, (tx,
    ty))``."""
    s = tuple(s)
    if not 2 <= len(s) <= 5:
        raise ValueError(f"a sample is (x, y[, time[, pressure[, (tilt_x, tilt_y)]]]), not {s!r}")
    x, y = float(s[0]), float(s[1])
    t = float(s[2]) if len(s) > 2 else 0.0
    p = float(s[3]) if len(s) > 3 else 1.0
    tx, ty = s[4] if len(s) > 4 else (0.0, 0.0)
    return _ToolSample(x, y, t, p, (c_float * 2)(float(tx), float(ty)))


class ToolEvent:
    """Something the tool controller tells the app (`Tools.poll`): `kind` (one of ``"status"``, ``"step_made"``,
    ``"tool_changed"``, ``"cursor_changed"``, ``"layer_chosen"``, ``"guides_changed"``, ``"view_changed"``,
    ``"options_changed"``, ``"refused"``, ``"color_picked"``, ``"colors_changed"``, ``"text_wanted"``,
    ``"sampled"``) and its data:
    `text` (a step's name, a refusal's reason, a text layer's text), `tool` and `temporary`, `cursor` (a name of
    `TOOL_CURSORS`) and `shape` (a ``CURSOR_*`` shape), `layer` (an id, or None), `color` (codes at the document's
    depth) and `background`, `at` (a canvas point: where text is wanted), and for ``"status"`` the `position`
    (canvas point under the pointer), `pixel`, `color` there and `selection` (``(x, y, w, h)``), each None when
    absent. Attributes that do not apply are None."""

    __slots__ = ("kind", "text", "tool", "temporary", "cursor", "shape", "layer", "color", "background", "at",
                 "position", "pixel", "selection")

    def __init__(self, kind, **data):
        self.kind = kind
        for n in self.__slots__[1:]:
            setattr(self, n, data.get(n))

    def __eq__(self, other):
        return isinstance(other, ToolEvent) and all(getattr(self, n) == getattr(other, n) for n in self.__slots__)

    def __repr__(self):
        extra = "".join(f", {n}={getattr(self, n)!r}" for n in self.__slots__[1:] if getattr(self, n) is not None)
        return f"imaging.ToolEvent({self.kind!r}{extra})"


def _tool_event(e):
    kind = TOOL_EVENT_KINDS[e.kind] if e.kind < len(TOOL_EVENT_KINDS) else None
    text = ctypes.string_at(e.text, e.text_len).decode("utf-8") if e.text else None
    if kind == "status":
        return ToolEvent(kind, position=(e.x, e.y) if e.has_position else None,
                         pixel=(e.pixel_x, e.pixel_y) if e.has_pixel else None,
                         color=tuple(e.color) if e.has_color else None,
                         selection=(e.sel_x, e.sel_y, e.sel_w, e.sel_h) if e.has_selection else None)
    if kind in ("step_made", "refused"):
        return ToolEvent(kind, text=text)
    if kind == "tool_changed":
        return ToolEvent(kind, tool=TOOLS[e.tool], temporary=bool(e.temporary))
    if kind == "cursor_changed":
        return ToolEvent(kind, cursor=TOOL_CURSORS[e.cursor], shape=e.cursor_shape)
    if kind == "layer_chosen":
        return ToolEvent(kind, layer=e.layer)
    if kind == "color_picked":
        return ToolEvent(kind, color=tuple(e.color), background=bool(e.background))
    if kind == "text_wanted":
        return ToolEvent(kind, layer=e.layer or None, at=(e.x, e.y), text=text)
    if kind == "sampled":
        return ToolEvent(kind, color=tuple(e.color))
    return ToolEvent(kind)


class Tools:
    """The tool controller (Rust's `imaging::doc::tools::Tools`): pointer, pen, wheel and key events in a `View`'s
    logical pixels turned into commands on a `Document`'s history (which must be on: `Document.history_on`) and
    changes of the view, headless. It holds no document and no view: each call that needs them takes both.

    Events: `press`, `move`, `release`, `wheel`, `key`, `set_mods`, `leave` and the interruptions (`focus_lost`,
    `deactivated`, `modal_opened`); positions in the view's logical pixels, `mods` as ``KMOD_*`` bits, times in
    seconds on the caller's clock. What it tells the app is polled (`poll`, `events`: `ToolEvent`s). `set_tool`,
    `run_command` (``"tool.brush"``, ``"color.swap"``, ...; `install` adds them with their shortcuts to a
    `brightkiln.ui.Ui`), `options` (``brightkiln tools 1`` text) and `apply_preset`; `foreground`, `background`,
    `layer`, `mask`; `set_text` answers a ``"text_wanted"`` (`set_rich_text` with styled text, from
    `wanted_rich_text`); `update_view` draws what the view should show (a free transform's preview while one is
    open). `close` (or ``with``, or collection) frees it."""

    def __init__(self, platform=None):
        h = c_void_p()
        _check(_L.bk_img_tools_new(ctypes.byref(h)))
        self._h = h.value
        if platform is not None:
            self.set_platform(platform)

    def __del__(self):
        self.close()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def close(self, _free=_L.bk_img_tools_free):
        """Frees the controller; later calls fail."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    def _live(self):
        if not self._h:
            raise ValueError("the tool controller is closed")
        return self._h

    @staticmethod
    def _dv(doc, view):
        if not isinstance(doc, Document):
            raise TypeError(f"doc must be an imaging.Document, not {type(doc).__name__}")
        if not isinstance(view, View):
            raise TypeError(f"view must be an imaging.View, not {type(view).__name__}")
        return doc._handle, view._live()

    @staticmethod
    def live_handles():
        """How many controllers are live (for leak checks)."""
        return _L.bk_img_tools_live_handles()

    def set_platform(self, platform):
        """``"mac"`` (the primary modifier is Cmd) or ``"other"`` (Ctrl); the native one by default."""
        p = {"mac": 0, "other": 1}.get(platform)
        if p is None:
            raise ValueError(f"the platform is \"mac\" or \"other\", not {platform!r}")
        _check(_L.bk_img_tools_set_platform(self._live(), p))

    # ------------------------------------------------------------ events

    def event(self, doc, view, kind, pointer=0, device="mouse", button="primary", buttons=0, samples=(), mods=0,
              dx=0.0, dy=0.0, lines=False, x=0.0, y=0.0, key=0, down=True, repeat=False, time=0.0):
        """Gives one event of `kind` (``"down"``, ``"move"``, ``"up"``, ``"wheel"``, ``"key"``, ``"mods"``,
        ``"leave"``, ``"focus_lost"``, ``"deactivated"``, ``"modal_opened"``) with the fields it reads (`samples`:
        ``(x, y, time[, pressure[, (tilt_x, tilt_y)]])`` tuples). The named methods are easier."""
        k = _INPUTS.get(kind)
        if k is None:
            raise ValueError(f"unknown event kind {kind!r} (expected one of {', '.join(_INPUTS)})")
        d, b = _DEVICES.get(device), _BUTTONS.get(button)
        if d is None:
            raise ValueError(f"device is one of {', '.join(_DEVICES)}, not {device!r}")
        if b is None:
            raise ValueError(f"button is one of {', '.join(_BUTTONS)}, not {button!r}")
        ss = [_sample(s) for s in samples]
        arr = (_ToolSample * len(ss))(*ss) if ss else None
        e = _ToolInput(k, _uint(pointer, "pointer"), d, b, _uint(buttons, "buttons"), _mods(mods),
                       ctypes.cast(arr, POINTER(_ToolSample)) if arr else None, len(ss), float(dx), float(dy),
                       1 if lines else 0, float(x), float(y), int(key), 1 if down else 0, 1 if repeat else 0,
                       float(time))
        hd, hv = self._dv(doc, view)
        _check(_L.bk_img_tools_event(self._live(), hd, hv, ctypes.byref(e)))

    def press(self, doc, view, x, y, time=0.0, mods=0, button="primary", pointer=0, device="mouse", pressure=1.0,
              tilt=(0.0, 0.0)):
        """A button went down at `(x, y)`."""
        self.event(doc, view, "down", pointer=pointer, device=device, button=button,
                   samples=[(x, y, time, pressure, tilt)], mods=mods)

    def move(self, doc, view, samples, buttons=1, mods=0, pointer=0, device="mouse"):
        """The pointer moved through `samples` (``(x, y, time[, pressure[, tilt]])``, oldest first; one tuple is
        fine) with `buttons` held (bits: 1 primary, 2 secondary, 4 middle; 0 for hovering)."""
        samples = list(samples)
        if samples and not isinstance(samples[0], (tuple, list)):
            samples = [samples]
        self.event(doc, view, "move", pointer=pointer, device=device, buttons=buttons, samples=samples, mods=mods)

    def release(self, doc, view, x, y, time=0.0, mods=0, button="primary", pointer=0):
        """A button went up at `(x, y)`."""
        self.event(doc, view, "up", pointer=pointer, button=button, samples=[(x, y, time)], mods=mods)

    def wheel(self, doc, view, dx, dy, x, y, lines=True, mods=0):
        """The wheel turned by `(dx, dy)` lines (`lines`) or logical pixels, the pointer at `(x, y)`."""
        self.event(doc, view, "wheel", dx=dx, dy=dy, lines=lines, x=x, y=y, mods=mods)

    def key(self, doc, view, key, down=True, time=0.0, mods=0, repeat=False):
        """Key `key` (a ``K_*`` code) went down (`down`) or up at `time`: Space, Escape, Enter, arrows, Backspace
        and the number keys (opacity) reach the controller this way; other keys are commands."""
        self.event(doc, view, "key", key=key, down=down, repeat=repeat, time=time, mods=mods)

    def set_mods(self, doc, view, mods):
        """The modifiers changed (and nothing else)."""
        self.event(doc, view, "mods", mods=mods)

    def leave(self, doc, view):
        """The pointer left the view."""
        self.event(doc, view, "leave")

    def focus_lost(self, doc, view):
        """The view lost the keyboard focus (a stroke is kept, other gestures cancelled)."""
        self.event(doc, view, "focus_lost")

    def deactivated(self, doc, view):
        """The window was deactivated."""
        self.event(doc, view, "deactivated")

    def modal_opened(self, doc, view):
        """A modal dialog opened over the view."""
        self.event(doc, view, "modal_opened")

    def poll(self):
        """The next `ToolEvent`, or None."""
        e = _ToolEvent()
        r = _L.bk_img_tools_poll(self._live(), ctypes.byref(e))
        if r == 1:
            return _tool_event(e)
        _check(r)
        return None

    def events(self):
        """Every waiting `ToolEvent`, oldest first."""
        out = []
        while (e := self.poll()) is not None:
            out.append(e)
        return out

    # ------------------------------------------------------------ tools, commands, options

    @property
    def tool(self):
        """The tool chosen (a name of `TOOLS`); `set_tool` chooses one."""
        t, a = c_uint32(), c_uint32()
        _check(_L.bk_img_tools_tool(self._live(), ctypes.byref(t), ctypes.byref(a)))
        return TOOLS[t.value]

    @property
    def active_tool(self):
        """The tool in use: a temporary one while its key is held (Space, Alt, a pen's eraser end), else `tool`."""
        t, a = c_uint32(), c_uint32()
        _check(_L.bk_img_tools_tool(self._live(), ctypes.byref(t), ctypes.byref(a)))
        return TOOLS[a.value]

    def set_tool(self, doc, view, tool):
        """Chooses a tool by name (`TOOLS`), finishing a gesture under way first."""
        if tool not in TOOLS:
            raise ValueError(f"unknown tool {tool!r} (expected one of {', '.join(TOOLS)})")
        hd, hv = self._dv(doc, view)
        _check(_L.bk_img_tools_set_tool(self._live(), hd, hv, TOOLS.index(tool)))

    @property
    def busy(self):
        """Whether a gesture is under way (a step may be open)."""
        return _L.bk_img_tools_busy(self._live()) == 1

    def finish(self, doc, view):
        """Ends the gesture under way as if it finished where it was."""
        hd, hv = self._dv(doc, view)
        _check(_L.bk_img_tools_finish(self._live(), hd, hv))

    def cancel(self, doc, view):
        """Cancels the gesture under way."""
        hd, hv = self._dv(doc, view)
        _check(_L.bk_img_tools_cancel(self._live(), hd, hv))

    def run_command(self, doc, view, name):
        """Runs a command by name (``"tool.brush"``, ``"view.fit"``, ``"color.swap"``, ...): False for a name it
        does not know."""
        b = str(name).encode("utf-8")
        r = c_int32()
        hd, hv = self._dv(doc, view)
        _check(_L.bk_img_tools_run_command(self._live(), hd, hv, b, len(b), ctypes.byref(r)))
        return r.value == 1

    @staticmethod
    def install(ui, scope=0):
        """Adds the controller's commands to `ui` (a `brightkiln.ui.Ui`) and binds their default shortcuts in the
        scope of widget `scope` (0: global) to those that have none there."""
        _check(_L.bk_img_tools_install(ui._handle, _uint(scope, "scope")))

    @property
    def options(self):
        """The options and presets as text (``brightkiln tools 1``, one ``group.key = value`` a line). Set text
        (keys left out take their defaults; all or nothing)."""
        return _bytes_out(_L.bk_img_tools_options, self._live()).decode("utf-8")

    @options.setter
    def options(self, text):
        b = str(text).encode("utf-8")
        _check(_L.bk_img_tools_set_options(self._live(), b, len(b)))

    def configure(self, **changes):
        """Changes the options given as keyword arguments named ``group_key`` (``brush_size=12``,
        ``gradient_kind="radial"``), keeping the rest."""
        lines = self.options.splitlines()
        for name, v in changes.items():
            group, _, key = name.partition("_")
            if isinstance(v, bool):
                v = "true" if v else "false"
            new = f"{group}.{key} = {v}"
            for i, line in enumerate(lines):
                if line.split("=")[0].strip() == f"{group}.{key}":
                    lines[i] = new
                    break
            else:
                raise ValueError(f"unknown option {group}.{key}")
        self.options = "\n".join(lines) + "\n"

    def apply_preset(self, name):
        """Applies a preset (its tool's options set, that tool chosen): False when there is none of that name."""
        b = str(name).encode("utf-8")
        r = c_int32()
        _check(_L.bk_img_tools_apply_preset(self._live(), b, len(b), ctypes.byref(r)))
        return r.value == 1

    @property
    def layer(self):
        """The current layer's id (None: none); set a `Layer`, an id or None."""
        v = c_uint64()
        _check(_L.bk_img_tools_layer(self._live(), ctypes.byref(v)))
        return v.value or None

    @layer.setter
    def layer(self, value):
        _check(_L.bk_img_tools_set_layer(self._live(), 0 if value is None else _layer_or_id(value)))

    @property
    def mask(self):
        """Whether the painting tools work on the current layer's mask (else its pixels)."""
        return _L.bk_img_tools_mask(self._live()) == 1

    @mask.setter
    def mask(self, on):
        _check(_L.bk_img_tools_set_mask(self._live(), 1 if on else 0))

    def _colors(self):
        f, b = (c_float * 4)(), (c_float * 4)()
        _check(_L.bk_img_tools_colors(self._live(), f, b))
        return tuple(f), tuple(b)

    @property
    def foreground(self):
        """The foreground colour, straight ``(r, g, b, a)`` from 0 to 1 (opaque black at first)."""
        return self._colors()[0]

    @foreground.setter
    def foreground(self, c):
        _check(_L.bk_img_tools_set_colors(self._live(), (c_float * 4)(*[float(v) for v in c]), None))

    @property
    def background(self):
        """The background colour (opaque white at first)."""
        return self._colors()[1]

    @background.setter
    def background(self, c):
        _check(_L.bk_img_tools_set_colors(self._live(), None, (c_float * 4)(*[float(v) for v in c])))

    def set_text(self, doc, view, text):
        """Gives the text the last ``"text_wanted"`` asked for: a new text layer, or the layer's new text."""
        b = str(text).encode("utf-8")
        hd, hv = self._dv(doc, view)
        _check(_L.bk_img_tools_set_text(self._live(), hd, hv, b, len(b)))

    def set_rich_text(self, doc, view, rich):
        """Gives styled text (a `text.RichText`, copied) for the last ``"text_wanted"`` (0.36), as `set_text` gives
        plain text: the layer's rich text becomes `rich` as it is, root style, spans and tags (start from
        `wanted_rich_text`). A family the styles name that the layer has no font for is taken from the document's
        other text layers."""
        if not isinstance(rich, _textmod.RichText):
            raise TypeError("set_rich_text takes a text.RichText")
        hd, hv = self._dv(doc, view)
        _check(_L.bk_img_tools_set_rich_text(self._live(), hd, hv, rich._live()))

    def wanted_rich_text(self, doc):
        """The `text.RichText` of what the last ``"text_wanted"`` asked for (0.36), to edit and give back with
        `set_rich_text`: the text layer's as it is now, or for a new layer no text under the root style the text
        options and the foreground colour give; None when no text is wanted or the layer is gone."""
        if not isinstance(doc, Document):
            raise TypeError(f"doc must be an imaging.Document, not {type(doc).__name__}")
        out = _P()
        _check(_L.bk_img_tools_wanted_rich_text(self._live(), doc._handle, ctypes.byref(out)))
        return _textmod.RichText._adopt(out.value) if out.value else None

    @property
    def cursor(self):
        """``(name, shape)``: the cursor the tool wants (a name of `TOOL_CURSORS`) and the nearest ``CURSOR_*``."""
        c, s = c_uint32(), c_uint32()
        _check(_L.bk_img_tools_cursor(self._live(), ctypes.byref(c), ctypes.byref(s)))
        return TOOL_CURSORS[c.value], _CursorShape._out(s.value)

    def update_view(self, doc, view):
        """Starts drawing what `view` should show of `doc`: a free transform's preview while one is open, else the
        document (as `View.update`)."""
        hd, hv = self._dv(doc, view)
        _check(_L.bk_img_tools_update_view(self._live(), hd, hv))

    @property
    def last_stroke(self):
        """The last brush or eraser stroke's points: ``(x, y, pressure)`` tuples in canvas coordinates."""
        n = c_size_t()
        _check(_L.bk_img_tools_last_stroke(self._live(), None, 0, ctypes.byref(n)))
        arr = (c_float * (3 * n.value))()
        _check(_L.bk_img_tools_last_stroke(self._live(), arr, n.value, ctypes.byref(n)))
        return [tuple(arr[3 * i:3 * i + 3]) for i in range(n.value)]

    @property
    def gradient_ends(self):
        """A gradient under way: ``((x0, y0), (x1, y1))`` canvas points, or None."""
        a = (ctypes.c_double * 4)()
        if _L.bk_img_tools_gradient_ends(self._live(), a) != 1:
            return None
        return (a[0], a[1]), (a[2], a[3])

    @property
    def transform_quad(self):
        """A free transform under way: its box's four corners (top left, then clockwise), or None."""
        a = (ctypes.c_double * 8)()
        if _L.bk_img_tools_transform_quad(self._live(), a) != 1:
            return None
        return [(a[2 * i], a[2 * i + 1]) for i in range(4)]

    @property
    def crop_box(self):
        """A crop box under way: ``((cx, cy), width, height, degrees)``, or None."""
        a = (ctypes.c_double * 5)()
        if _L.bk_img_tools_crop_box(self._live(), a) != 1:
            return None
        return (a[0], a[1]), int(a[2]), int(a[3]), a[4]


_PD4 = POINTER(ctypes.c_double)
for _n, _a in {
    "bk_img_tools_new": [_PP],
    "bk_img_tools_free": [_P],
    "bk_img_tools_set_platform": [_P, _U],
    "bk_img_tools_event": [_P, _P, _P, POINTER(_ToolInput)],
    "bk_img_tools_poll": [_P, POINTER(_ToolEvent)],
    "bk_img_tools_tool": [_P, _PU, _PU],
    "bk_img_tools_set_tool": [_P, _P, _P, _U],
    "bk_img_tools_finish": [_P, _P, _P],
    "bk_img_tools_cancel": [_P, _P, _P],
    "bk_img_tools_busy": [_P],
    "bk_img_tools_run_command": [_P, _P, _P, _B, _S, POINTER(c_int32)],
    "bk_img_tools_install": [_P, _U],
    "bk_img_tools_options": [_P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_tools_set_options": [_P, _B, _S],
    "bk_img_tools_apply_preset": [_P, _B, _S, POINTER(c_int32)],
    "bk_img_tools_layer": [_P, _PQ],
    "bk_img_tools_set_layer": [_P, c_uint64],
    "bk_img_tools_mask": [_P],
    "bk_img_tools_set_mask": [_P, c_int32],
    "bk_img_tools_colors": [_P, POINTER(c_float), POINTER(c_float)],
    "bk_img_tools_set_colors": [_P, POINTER(c_float), POINTER(c_float)],
    "bk_img_tools_set_text": [_P, _P, _P, _B, _S],
    "bk_img_tools_set_rich_text": [_P, _P, _P, _P],
    "bk_img_tools_wanted_rich_text": [_P, _P, _PP],
    "bk_img_tools_cursor": [_P, _PU, _PU],
    "bk_img_tools_update_view": [_P, _P, _P],
    "bk_img_tools_last_stroke": [_P, POINTER(c_float), _S, _PS],
    "bk_img_tools_gradient_ends": [_P, _PD4],
    "bk_img_tools_transform_quad": [_P, _PD4],
    "bk_img_tools_crop_box": [_P, _PD4],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
_L.bk_img_tools_live_handles.restype, _L.bk_img_tools_live_handles.argtypes = c_size_t, []


# -------------------------------------------------------------------- guides, rulers, numbers

RULER_UNITS = ("pixels", "inches", "centimeters", "millimeters")

RulerMark = _namedtuple("RulerMark", "at value major label")
RulerMark.__doc__ = """One mark of a ruler (`View.ruler_marks`): `at` (logical pixels from the view's left or top edge),
`value` (in the ruler's units), `major` (a mark with a number) and `label` (that number as text, None for a minor
mark)."""


class _RulerMark(Structure):
    _fields_ = [("at", ctypes.c_double), ("value", ctypes.c_double), ("major", c_uint8),
                ("label", ctypes.c_char * 24)]


class _TransformNumbers(Structure):
    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double), ("width", ctypes.c_double),
                ("height", ctypes.c_double), ("angle", ctypes.c_double), ("rectangle", c_uint8)]


TransformNumbers = _namedtuple("TransformNumbers", "x y width height angle rectangle")
TransformNumbers.__doc__ = """A free transform's box in numbers (`Tools.transform_numbers`): its centre `x`, `y`
(canvas pixels), `width` along its top edge, `height` down its side (negative when mirrored), `angle` (degrees
clockwise, above -180 up to 180) and `rectangle` (False once skewed or distorted)."""


def _guide_list(guides):
    out = []
    for g in guides:
        if isinstance(g, dict) and len(g) == 1 and next(iter(g)) in ("vertical", "horizontal"):
            k, v = next(iter(g.items()))
        else:
            try:
                k, v = g
            except (TypeError, ValueError):
                raise TypeError(f"a guide is {{\"vertical\": x}}, {{\"horizontal\": y}} or (\"vertical\" or "
                                f"\"horizontal\", position), not {g!r}") from None
            if k not in ("vertical", "horizontal"):
                raise ValueError(f"a guide is \"vertical\" or \"horizontal\", not {k!r}")
        if isinstance(v, bool) or not isinstance(v, (int, float)):
            raise TypeError(f"a guide's position is a number, not {v!r}")
        out.append({k: float(v)})
    return out


def _doc_guides(self):
    t = _bytes_out(_L.bk_img_doc_guides, self._handle)
    return _json.loads(t.decode("utf-8"))


def _set_doc_guides(self, guides):
    t = _json.dumps(_guide_list(guides), allow_nan=False).encode("utf-8") if guides else b""
    _check(_L.bk_img_doc_set_guides(self._handle, t, len(t)))


Document.guides = property(_doc_guides, _set_doc_guides, doc="""The guides: a list of ``{"vertical": x}`` and
``{"horizontal": y}`` dicts (canvas pixels, in the order given). Setting it takes such dicts or ``("vertical", x)``
pairs; a step named ``"guides"`` when the history is on and they change. At most 4096, each within 1e9 of the canvas's
origin. Crops, canvas and image sizes and quarter turns move them with the canvas; views draw them.""")


def _ruler_marks(self, doc, vertical=False, units="pixels"):
    """The marks of the ruler along the view's top edge (``vertical=False``: canvas x) or left edge (True: canvas y)
    in `units` (one of `RULER_UNITS`), for the view as it is and `doc`'s density (72 pixels per inch without one):
    `RulerMark` tuples in order of value. A turned view's rulers have none."""
    if units not in RULER_UNITS:
        raise ValueError(f"units are one of {', '.join(RULER_UNITS)}, not {units!r}")
    hv, hd = self._live(), doc._handle
    n = c_size_t()
    _check(_L.bk_img_view_ruler_marks(hv, hd, 1 if vertical else 0, RULER_UNITS.index(units), None, 0,
                                      ctypes.byref(n)))
    arr = (_RulerMark * n.value)()
    _check(_L.bk_img_view_ruler_marks(hv, hd, 1 if vertical else 0, RULER_UNITS.index(units), arr, n.value,
                                      ctypes.byref(n)))
    return [RulerMark(m.at, m.value, bool(m.major), m.label.decode("utf-8") if m.major else None)
            for m in arr[:n.value]]


View.ruler_marks = _ruler_marks


def _guide_from_ruler(self, doc, view, vertical, at, pointer=0):
    """Starts dragging a new guide out of a ruler: `vertical` its direction (True from the ruler along the left
    edge, False from the top), `at` the press, ``(x, y)`` logical (usually just outside the view). It follows the
    pointer's moves on whole pixels and is added as one step (``"add guide"``) where it is released over the view;
    released outside it, none is made."""
    x, y = at
    hd, hv = self._dv(doc, view)
    _check(_L.bk_img_tools_guide_from_ruler(self._live(), hd, hv, _uint(pointer, "pointer"), 1 if vertical else 0,
                                            float(x), float(y)))


def _sample_once(self, doc, view):
    """Makes the next press sample a colour for the app (a ``"sampled"`` event with codes at the document's depth)
    instead of doing what the tool does; the colours stay. Escape or `cancel` stops it."""
    hd, hv = self._dv(doc, view)
    _check(_L.bk_img_tools_sample_once(self._live(), hd, hv))


def _sampling(self):
    return bool(_check(_L.bk_img_tools_sampling(self._live())))


def _transform_numbers(self):
    n = _TransformNumbers()
    if _L.bk_img_tools_transform_numbers(self._live(), ctypes.byref(n)) != 1:
        return None
    return TransformNumbers(n.x, n.y, n.width, n.height, n.angle, bool(n.rectangle))


def _set_transform_numbers(self, doc, view, x, y, width, height, angle=0.0):
    """Sets an open free transform's box: a rectangle centred at (`x`, `y`), `width` along its top edge turned `angle`
    degrees clockwise, `height` down its side (negative: mirrored)."""
    n = _TransformNumbers(float(x), float(y), float(width), float(height), float(angle), 1)
    hd, hv = self._dv(doc, view)
    _check(_L.bk_img_tools_set_transform_numbers(self._live(), hd, hv, ctypes.byref(n)))


def _set_crop_box(self, doc, view, centre, width, height, angle=0.0):
    """Opens or replaces a crop box: centred at `centre` (``(x, y)``), `width` x `height` pixels (rounded), turned
    `angle` degrees. The crop tool must be in use or a crop box open."""
    cx, cy = centre
    a = (ctypes.c_double * 5)(float(cx), float(cy), float(width), float(height), float(angle))
    hd, hv = self._dv(doc, view)
    _check(_L.bk_img_tools_set_crop_box(self._live(), hd, hv, a))


Tools.guide_from_ruler = _guide_from_ruler
Tools.sample_once = _sample_once
Tools.sampling = property(_sampling, doc="Whether the next press samples a colour for the app (`sample_once`).")
Tools.transform_numbers = property(_transform_numbers, doc="""A free transform under way: its box as
`TransformNumbers`, or None.""")
Tools.set_transform_numbers = _set_transform_numbers
Tools.set_crop_box = _set_crop_box

for _n, _a in {
    "bk_img_doc_guides": [_P, POINTER(POINTER(c_uint8)), _PS],
    "bk_img_doc_set_guides": [_P, _B, _S],
    "bk_img_view_ruler_marks": [_P, _P, c_uint8, _U, POINTER(_RulerMark), _S, _PS],
    "bk_img_tools_guide_from_ruler": [_P, _P, _P, _U, c_uint8, ctypes.c_double, ctypes.c_double],
    "bk_img_tools_sample_once": [_P, _P, _P],
    "bk_img_tools_sampling": [_P],
    "bk_img_tools_transform_numbers": [_P, POINTER(_TransformNumbers)],
    "bk_img_tools_set_transform_numbers": [_P, _P, _P, POINTER(_TransformNumbers)],
    "bk_img_tools_set_crop_box": [_P, _P, _P, _PD4],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


# ---------------------------------------------------------------- merges, groups and the history's state (0.34)

def _ids_array(layers):
    ids = [_layer_id(x) for x in layers]
    return (c_uint64 * max(len(ids), 1))(*ids), len(ids)


def _merge(self, layers, name="Merged"):
    """Merges `layers` (Layers or ids, in any order) into one pixel layer named `name` at the topmost's place: what
    they draw by themselves over transparency (masks, clipping among them, adjustments and groups applied; hidden
    layers draw nothing), trimmed to its pixels; the others are removed. One step "merge layers". Returns the new
    layer's id."""
    a, n = _ids_array(layers)
    b = _name(name)
    made = c_uint64()
    _check(_L.bk_img_doc_merge(self._handle, a, n, b, len(b), ctypes.byref(made)))
    return made.value


def _merge_down(self, layer):
    """Merges `layer` with the one right below it in its stack, the result named after the lower one (a step
    "merge layers"). Returns the new layer's id."""
    made = c_uint64()
    _check(_L.bk_img_doc_merge_down(self._handle, _layer_id(layer), ctypes.byref(made)))
    return made.value


def _merge_visible(self):
    """Merges the visible layers of the document's own stack into one, named after the lowest (a step "merge
    layers"). Returns its id."""
    made = c_uint64()
    _check(_L.bk_img_doc_merge_visible(self._handle, ctypes.byref(made)))
    return made.value


def _flatten_layers(self):
    """Removes the hidden layers of the document's own stack and merges the rest into one named "Background" (a step
    "flatten"). Returns its id."""
    made = c_uint64()
    _check(_L.bk_img_doc_flatten_layers(self._handle, ctypes.byref(made)))
    return made.value


def _group_layers(self, layers, name="Group"):
    """Puts `layers` into a new group named `name`, passing through (so they draw as before), at the topmost's place
    (a step "group layers"). Returns the group's id."""
    a, n = _ids_array(layers)
    b = _name(name)
    made = c_uint64()
    _check(_L.bk_img_doc_group_layers(self._handle, a, n, b, len(b), ctypes.byref(made)))
    return made.value


def _ungroup(self, group):
    """Takes a group's layers out into its place and removes it (its opacity, blend mode and mask go with it); a
    step "ungroup"."""
    _check(_L.bk_img_doc_ungroup(self._handle, _layer_id(group)))


def _state(self):
    """A number that changes with every change to the document (undo and redo too) and comes back when the
    document does: an app keeps the one it saved at and compares (unsaved changes)."""
    v = c_uint64()
    _check(_L.bk_img_doc_state(self._handle, ctypes.byref(v)))
    return v.value


Document.merge = _merge
Document.merge_down = _merge_down
Document.merge_visible = _merge_visible
Document.flatten_layers = _flatten_layers
Document.group_layers = _group_layers
Document.ungroup = _ungroup
Document.state = property(_state, doc=_state.__doc__)

for _n, _a in {
    "bk_img_doc_merge": [_P, POINTER(c_uint64), _S, _B, _S, _PQ],
    "bk_img_doc_merge_down": [_P, c_uint64, _PQ],
    "bk_img_doc_merge_visible": [_P, _PQ],
    "bk_img_doc_flatten_layers": [_P, _PQ],
    "bk_img_doc_group_layers": [_P, POINTER(c_uint64), _S, _B, _S, _PQ],
    "bk_img_doc_ungroup": [_P, c_uint64],
    "bk_img_doc_state": [_P, _PQ],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a

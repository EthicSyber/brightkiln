"""brightkiln's text engine (0.35): font sets, styles as CSS, rich text and layouts. A thin layer over the C API's
``bk_font_set_*``, ``bk_rich_text_*`` and ``bk_layout_*`` (Rust's ``brightkiln::text``).

    from brightkiln import text

    fonts = text.FontSet()                                   # bk_sans
    rich = text.RichText("Hello, bold world", text.Style(font_size=20, color=(0.1, 0.2, 0.3)))
    rich.push_span(7, 11, text.Style(font_weight="bold", text_decoration_line="underline"))
    layout = fonts.layout(rich, width=90, align=text.Align.CENTER)
    for line in layout.lines():
        print(line.start, line.end, line.baseline)
    layout.draw(surface, 4, 4)

Styles are CSS declarations (`Style`; ``font-size: 24px; color: #c00``), read strictly. Positions are `str` indices
(code points), converted to the library's UTF-8 byte offsets on the way in and back on the way out; a position
inside nothing (past the end) raises ``ValueError``. Text with lone surrogates cannot be encoded and raises
``ValueError`` too. Handles are freed when their object is collected, or at once with ``close()``.
"""
from __future__ import annotations

import ctypes
import enum
import os
from bisect import bisect_right
from ctypes import POINTER, Structure, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p
from dataclasses import dataclass
from itertools import accumulate
from typing import Any, Dict, List, Optional, Sequence, Tuple, Union

from . import BrightkilnError, Surface, _L, _last_error

__all__ = [
    "Affinity",
    "Align",
    "Decoration",
    "FontSet",
    "Glyph",
    "GlyphBitmap",
    "Layout",
    "Line",
    "Rect",
    "RichText",
    "Span",
    "Style",
    "TaggedSpan",
    "TextError",
]

_P, _S, _U = c_void_p, c_size_t, c_uint32
_PS, _PU, _PP = POINTER(c_size_t), POINTER(c_uint32), POINTER(c_void_p)
_TEXT = [c_char_p, c_size_t]
_OUT = [c_void_p, c_size_t, _PS]


class _CRect(Structure):
    _fields_ = [("x", c_float), ("y", c_float), ("w", c_float), ("h", c_float)]


class _CLine(Structure):
    _fields_ = [("start", c_size_t), ("end", c_size_t), ("top", c_float), ("baseline", c_float), ("height", c_float),
                ("x", c_float), ("width", c_float), ("hanging", c_float), ("end_kind", c_uint32),
                ("flags", c_uint32), ("reserved", c_uint32 * 2)]


class _CGlyph(Structure):
    _fields_ = [("face", c_uint32), ("glyph", c_uint32), ("face_uid", c_uint64), ("size", c_float),
                ("oblique", c_float), ("bold", c_uint32), ("quarter", c_uint32), ("pen_x", c_int32),
                ("pen_y", c_int32), ("x", c_float), ("baseline", c_float), ("cluster", c_size_t), ("line", c_size_t),
                ("color", c_float * 4), ("flags", c_uint32), ("reserved", c_uint32 * 3)]


class _CDecoration(Structure):
    _fields_ = [("line", c_size_t), ("kind", c_uint32), ("style", c_uint32), ("color", c_float * 4),
                ("x0", c_float), ("x1", c_float), ("top", c_float), ("thickness", c_float), ("flags", c_uint32),
                ("reserved", c_uint32 * 3)]


class _CBitmap(Structure):
    _fields_ = [("width", c_uint32), ("height", c_uint32), ("left", c_int32), ("top", c_int32)]


_sig = {
    "bk_text_css_normalize": _TEXT + _OUT,
    "bk_font_set_new": [_PP],
    "bk_font_set_clone": [_P, _PP],
    "bk_font_set_add_bytes": [_P, c_char_p, _S, c_char_p, _S, _PU, _PU],
    "bk_font_set_family_count": [_P, _PS],
    "bk_font_set_family": [_P, _S] + _OUT,
    "bk_font_set_set_generic": [_P] + _TEXT + _TEXT,
    "bk_font_set_set_default_family": [_P] + _TEXT,
    "bk_font_set_push_fallback": [_P] + _TEXT,
    "bk_font_set_layout": [_P, _P] + _TEXT + [_PP],
    "bk_rich_text_new": _TEXT + _TEXT + [_PP],
    "bk_rich_text_clone": [_P, _PP],
    "bk_rich_text_push_span": [_P, _S, _S] + _TEXT,
    "bk_rich_text_push_span_tagged": [_P, _S, _S] + _TEXT + [c_uint64],
    "bk_rich_text_span_tag": [_P, _S, POINTER(c_uint64)],
    "bk_rich_text_set_root": [_P] + _TEXT,
    "bk_rich_text_replace_range": [_P, _S, _S] + _TEXT,
    "bk_rich_text_text": [_P] + _OUT,
    "bk_rich_text_root": [_P] + _OUT,
    "bk_rich_text_span_count": [_P, _PS],
    "bk_rich_text_span": [_P, _S, _PS, _PS] + _OUT,
    "bk_layout_relayout": [_P] + _TEXT,
    "bk_layout_set_width": [_P, c_float],
    "bk_layout_text": [_P] + _OUT,
    "bk_layout_size": [_P, POINTER(c_float), POINTER(c_float)],
    "bk_layout_first_baseline": [_P, POINTER(c_float)],
    "bk_layout_lines": [_P, POINTER(_CLine), _S, _PS],
    "bk_layout_glyphs": [_P, POINTER(_CGlyph), _S, _PS],
    "bk_layout_decorations": [_P, POINTER(_CDecoration), _S, _PS],
    "bk_layout_offset_at": [_P, c_float, c_float, _PS, _PU],
    "bk_layout_span_at": [_P, c_float, c_float, POINTER(c_uint64), _PS, _PS],
    "bk_layout_caret": [_P, _S, _U, POINTER(_CRect)],
    "bk_layout_selection_rects": [_P, _S, _S, POINTER(_CRect), _S, _PS],
    "bk_layout_draw": [_P, _P, c_int32, c_int32],
    "bk_layout_glyph_bitmap": [_P, POINTER(_CGlyph), c_void_p, _S, POINTER(_CBitmap)],
}
for _n, _a in _sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
for _n in ("bk_font_set_free", "bk_rich_text_free", "bk_layout_free"):
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, [_P]
for _n in ("bk_font_set_live_handles", "bk_rich_text_live_handles", "bk_layout_live_handles"):
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = ctypes.c_size_t, []
_GPU_DRAW = getattr(_L, "bk_gpu_draw_layout", None)  # missing from libraries built without the "gpu" feature
if _GPU_DRAW is not None:
    _GPU_DRAW.restype, _GPU_DRAW.argtypes = c_int32, [_P, _P, c_int32, c_int32]

_ERR_INVALID, _ERR_DECODE, _ERR_LIMIT = -4, -5, -11


class TextError(BrightkilnError, ValueError):
    """A style that does not read as CSS, a span that crosses another, a range outside the text."""


def _check(code: int) -> int:
    if code == _ERR_INVALID:
        raise TextError(_last_error())
    if code == _ERR_DECODE:
        raise ValueError(_last_error())
    if code < 0:
        raise BrightkilnError(f"brightkiln: text error (code {code}): {_last_error()}")
    return code


def _utf8(s: str, what: str = "text") -> bytes:
    if not isinstance(s, str):
        raise TypeError(f"{what} must be a str, not {type(s).__name__}")
    try:
        return s.encode("utf-8")
    except UnicodeEncodeError as e:
        raise ValueError(f"{what} holds a character UTF-8 cannot encode (a lone surrogate at {e.start})") from None


def _read_text(fn: Any, *args: Any) -> str:
    """Text a C call writes: a call for the length, then one for the bytes."""
    n = c_size_t()
    _check(fn(*args, None, 0, ctypes.byref(n)))
    buf = ctypes.create_string_buffer(n.value)
    m = c_size_t()
    _check(fn(*args, buf, n.value, ctypes.byref(m)))
    return buf.raw[:m.value].decode("utf-8")


def _read_list(fn: Any, ctype: Any, *args: Any) -> Any:
    n = c_size_t()
    _check(fn(*args, None, 0, ctypes.byref(n)))
    arr = (ctype * n.value)()
    _check(fn(*args, arr, n.value, ctypes.byref(n)))
    return arr


class _Index:
    """Maps a text's `str` indices to UTF-8 byte offsets and back (ASCII text as is)."""

    __slots__ = ("_ascii", "_bytes", "_n")

    def __init__(self, s: str) -> None:
        self._n = len(s)
        self._ascii = s.isascii()
        # the byte offset of each code point, and of the end (empty for ASCII text)
        self._bytes: List[int] = [] if self._ascii else [
            0, *accumulate(1 if o < 0x80 else 2 if o < 0x800 else 3 if o < 0x10000 else 4 for o in map(ord, s))]

    def byte(self, i: int, what: str = "index") -> int:
        if isinstance(i, bool) or not isinstance(i, int):
            raise TypeError(f"{what} must be an int, not {type(i).__name__}")
        if i < 0:
            i += self._n
        if not 0 <= i <= self._n:
            raise ValueError(f"{what} {i} is outside the text (0 to {self._n})")
        return i if self._ascii else self._bytes[i]

    def char(self, b: int) -> int:
        if self._ascii:
            return b
        return bisect_right(self._bytes, b) - 1


# ---------------------------------------------------------------------------------------------------------- styles

_PROPS = ("font-family", "font-size", "font-weight", "font-style", "font-stretch", "color", "line-height",
          "letter-spacing", "text-decoration-line", "text-decoration-color", "text-decoration-style",
          "text-decoration-thickness")
_KEYWORDS = {p.replace("-", "_"): p for p in _PROPS}
_KEYWORDS["text_decoration"] = "text-decoration"
_GENERICS = ("serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "ui-serif", "ui-sans-serif",
             "ui-monospace", "ui-rounded", "math", "emoji", "fangsong")
_PX = {"font_size", "letter_spacing", "text_decoration_thickness"}


def _num(v: float) -> str:
    return repr(float(v)) if isinstance(v, float) else str(v)


def _css_value(key: str, v: Any) -> str:
    """A keyword argument's value as CSS text."""
    if isinstance(v, str):
        return v
    if isinstance(v, bool):
        raise TypeError(f"{key} is not a bool")
    if key == "font_family":
        if isinstance(v, (list, tuple)):
            out = []
            for name in v:
                if not isinstance(name, str):
                    raise TypeError("font_family's names are strings")
                out.append(name if name.lower() in _GENERICS else '"' + name.replace("\\", "\\\\").replace('"', '\\"') + '"')
            return ", ".join(out)
        raise TypeError("font_family is CSS text or a list of family names")
    if key in ("color", "text_decoration_color"):
        if isinstance(v, (list, tuple)) and len(v) in (3, 4):
            r, g, b, *a = (float(x) for x in v)
            return f"color(srgb {_num(r)} {_num(g)} {_num(b)} / {_num(a[0] if a else 1.0)})"
        raise TypeError(f"{key} is CSS text or (r, g, b[, a]) floats from 0 to 1")
    if isinstance(v, (int, float)):
        if key in _PX:
            return f"{_num(v)}px"
        if key == "font_stretch":
            return f"{_num(v)}%"
        if key in ("font_weight", "line_height"):
            return _num(v)
    raise TypeError(f"{key} does not take a {type(v).__name__}")


def _split_css(css: str) -> Dict[str, str]:
    """A normalized declaration list (``prop: value; ...``) as a dict, minding quoted family names."""
    out: Dict[str, str] = {}
    part: List[str] = []
    quote, esc = False, False
    parts: List[str] = []
    for ch in css:
        if esc:
            esc = False
        elif ch == "\\":
            esc = True
        elif ch == '"':
            quote = not quote
        elif ch == ";" and not quote:
            parts.append("".join(part))
            part = []
            continue
        part.append(ch)
    if part:
        parts.append("".join(part))
    for p in parts:
        name, _, value = p.strip().partition(": ")
        if name:
            out[name] = value
    return out


def _normalize(css: str) -> str:
    b = _utf8(css, "a style")
    n = c_size_t()
    _check(_L.bk_text_css_normalize(b, len(b), None, 0, ctypes.byref(n)))
    buf = ctypes.create_string_buffer(n.value)
    _check(_L.bk_text_css_normalize(b, len(b), buf, n.value, ctypes.byref(n)))
    return buf.raw[:n.value].decode("utf-8")


def _color(v: Optional[str]) -> Optional[Tuple[float, float, float, float]]:
    if v is None:
        return None
    if v.startswith("#"):
        h = v[1:]
        c = [int(h[i:i + 2], 16) / 255.0 for i in range(0, len(h), 2)]
        return (c[0], c[1], c[2], c[3] if len(c) > 3 else 1.0)
    if v.startswith("color(srgb "):
        nums = v[len("color(srgb "):-1].replace("/", " ").split()
        f = [float(x) for x in nums]
        return (f[0], f[1], f[2], f[3] if len(f) > 3 else 1.0)
    return None


class Style:
    """A text style: CSS declarations for the properties the text engine knows (``font-family``, ``font-size``,
    ``font-weight``, ``font-style``, ``font-stretch``, ``color``, ``line-height``, ``letter-spacing`` and
    ``text-decoration`` with its longhands), each set or left to inherit. Immutable.

    Keyword arguments are the property names with ``_`` for ``-``. A value is CSS text, or: a number of pixels for
    ``font_size``, ``letter_spacing`` and ``text_decoration_thickness``; a number for ``font_weight`` (1 to 1000)
    and ``line_height`` (a factor of the font size); a percentage for ``font_stretch``; ``(r, g, b[, a])`` floats
    from 0 to 1 for ``color`` and ``text_decoration_color``; a list of family names for ``font_family`` (generic
    keywords such as ``"serif"`` stay keywords). ``text_decoration`` takes the shorthand. The values read back as
    their normal CSS text (``Style(font_size=24).font_size == "24px"``); `size_px`, `weight` and `color` give
    numbers. ``TextError`` for a value the engine does not accept.

        >>> Style(font_size=24, font_weight="bold").to_css()
        'font-size: 24px; font-weight: 700'
    """

    __slots__ = ("_css", "_decl")
    _css: str
    _decl: Dict[str, str]

    def __init__(self, **properties: Any) -> None:
        parts = []
        for key, v in properties.items():
            prop = _KEYWORDS.get(key)
            if prop is None:
                raise TypeError(f"Style has no property {key!r} (one of {', '.join(sorted(_KEYWORDS))})")
            if v is not None:
                parts.append(f"{prop}: {_css_value(key, v)}")
        self._set(_normalize("; ".join(parts)))

    def _set(self, css: str) -> None:
        object.__setattr__(self, "_css", css)
        object.__setattr__(self, "_decl", _split_css(css))

    @classmethod
    def from_css(cls, css: str) -> "Style":
        """A style from CSS declaration text (read strictly; ``TextError`` with the byte offset for text that does
        not read)."""
        s = cls.__new__(cls)
        s._set(_normalize(css))
        return s

    def to_css(self) -> str:
        """The style's normal CSS text: longhands in a fixed order, numbers as the shortest decimals that read
        back, colours as ``#rrggbb[aa]`` when each sample is a whole number of 255ths (else ``color(srgb ...)``);
        empty for no declarations."""
        return self._css

    def get(self, prop: str) -> Optional[str]:
        """A property's value as normal CSS text (``"font-size"`` or ``"font_size"``), or None when not set."""
        return self._decl.get(_KEYWORDS.get(prop, prop))

    def replace(self, **properties: Any) -> "Style":
        """A copy with the properties given changed (None removes one)."""
        decl = dict(self._decl)
        for key, v in properties.items():
            prop = _KEYWORDS.get(key)
            if prop is None or prop == "text-decoration":
                raise TypeError(f"Style.replace takes the longhand properties, not {key!r}")
            if v is None:
                decl.pop(prop, None)
            else:
                decl[prop] = _css_value(key, v)
        return Style.from_css("; ".join(f"{k}: {v}" for k, v in decl.items()))

    def __getattr__(self, name: str) -> Optional[str]:
        prop = _KEYWORDS.get(name)
        if prop is None or prop == "text-decoration":
            raise AttributeError(name)
        return self._decl.get(prop)

    def __setattr__(self, name: str, value: Any) -> None:
        raise AttributeError("a Style cannot be changed (use replace)")

    @property
    def size_px(self) -> Optional[float]:
        """The font size in pixels, or None when unset or relative (``em``, ``%``)."""
        v = self._decl.get("font-size")
        return float(v[:-2]) if v and v.endswith("px") else None

    @property
    def weight(self) -> Optional[float]:
        """The font weight as a number (1 to 1000), or None when unset, ``bolder`` or ``lighter``."""
        v = self._decl.get("font-weight")
        try:
            return float(v) if v is not None else None
        except ValueError:
            return None

    @property
    def color(self) -> Optional[Tuple[float, float, float, float]]:  # type: ignore[override]
        """The colour as ``(r, g, b, a)`` floats from 0 to 1, or None when unset."""
        return _color(self._decl.get("color"))

    @property
    def families(self) -> Optional[List[str]]:
        """The family list as names (generic keywords as they are), or None when unset."""
        v = self._decl.get("font-family")
        if v is None:
            return None
        names, cur, quote, esc = [], [], False, False
        for ch in v:
            if esc:
                cur.append(ch)
                esc = False
            elif ch == "\\" and quote:
                esc = True
            elif ch == '"':
                quote = not quote
            elif ch == "," and not quote:
                names.append("".join(cur).strip())
                cur = []
            else:
                cur.append(ch)
        names.append("".join(cur).strip())
        return names

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Style) and other._css == self._css

    def __hash__(self) -> int:
        return hash(self._css)

    def __repr__(self) -> str:
        return f"Style.from_css({self._css!r})"

    def __bool__(self) -> bool:
        return bool(self._css)


def _style_text(style: Union[Style, str, None], what: str) -> bytes:
    if style is None:
        return b""
    if isinstance(style, Style):
        return style.to_css().encode("utf-8")
    if isinstance(style, str):
        return _utf8(style, what)
    raise TypeError(f"{what} is a Style, CSS text or None, not {type(style).__name__}")


# ---------------------------------------------------------------------------------------------------------- rich text

@dataclass(frozen=True)
class Span:
    """A span of rich text: `str` indices `start` to `end`, its `style`, and its `tag` (0.36: a number of your
    own that layout ignores and `Layout.span_at` reports, 0 for none; in a UI label a tagged span is a link)."""

    start: int
    end: int
    style: Style
    tag: int = 0


@dataclass(frozen=True)
class TaggedSpan:
    """A tagged span found by hit testing (`Layout.span_at`): its `tag` and its whole range as `str` indices."""

    tag: int
    start: int
    end: int


def _value(h: c_void_p) -> int:
    """A handle a C call wrote (never null after success)."""
    if not h.value:
        raise BrightkilnError("brightkiln: a call gave no handle")
    return h.value


class _Handle:
    __slots__ = ("_h", "__weakref__")
    _free: Any = None
    _h: Optional[int]

    def close(self) -> None:
        """Frees the native handle now (the object cannot be used after)."""
        h, self._h = self._h, None
        if h:
            type(self)._free(h)

    def __del__(self) -> None:
        try:
            self.close()
        except Exception:  # noqa: BLE001 - interpreter shutdown
            pass

    def _live(self) -> int:
        if self._h is None or not self._h:
            raise ValueError(f"the {type(self).__name__} was closed")
        return self._h


class RichText(_Handle):
    """Text with a root style and spans that nest, as elements do in HTML.

    `text` is a str; `style` the root style (a `Style`, CSS text or None for the defaults: the default family at 16
    pixels, opaque black). Positions are `str` indices.
    """

    __slots__ = ("_text", "_index")
    _free = _L.bk_rich_text_free
    _text: str
    _index: _Index

    def __init__(self, text: str = "", style: Union[Style, str, None] = None) -> None:
        self._h = None
        t = _utf8(text)
        css = _style_text(style, "the root style")
        h = c_void_p()
        _check(_L.bk_rich_text_new(t, len(t), css, len(css), ctypes.byref(h)))
        self._h = _value(h)
        self._text = text
        self._index = _Index(text)

    @classmethod
    def _adopt(cls, h: int) -> "RichText":
        r = cls.__new__(cls)
        r._h = h
        r._text = _read_text(_L.bk_rich_text_text, h)
        r._index = _Index(r._text)
        return r

    @property
    def text(self) -> str:
        """The text."""
        return self._text

    @property
    def root(self) -> Style:
        """The root style."""
        return Style.from_css(_read_text(_L.bk_rich_text_root, self._live()))

    def set_root(self, style: Union[Style, str, None]) -> None:
        """Replaces the root style."""
        css = _style_text(style, "the root style")
        _check(_L.bk_rich_text_set_root(self._live(), css, len(css)))

    @property
    def spans(self) -> List[Span]:
        """The spans, in the order added."""
        h = self._live()
        n = c_size_t()
        _check(_L.bk_rich_text_span_count(h, ctypes.byref(n)))
        out = []
        for i in range(n.value):
            a, b = c_size_t(), c_size_t()
            css = _read_text(_L.bk_rich_text_span, h, i, ctypes.byref(a), ctypes.byref(b))
            tag = c_uint64()
            _check(_L.bk_rich_text_span_tag(h, i, ctypes.byref(tag)))
            out.append(Span(self._index.char(a.value), self._index.char(b.value), Style.from_css(css), tag.value))
        return out

    def push_span(self, start: int, end: int, style: Union[Style, str], tag: int = 0) -> None:
        """Styles `start` to `end`. Spans nest: a new one lies apart from, inside or around each one there
        (``TextError`` if it crosses one's edge); one with the same range as another overrides it. `tag` (0.36) is
        a number of your own, 0 to 2**64 - 1 (0: none), that layout ignores and `Layout.span_at` reports: in a UI
        label a tagged span is a link."""
        a, b = self._index.byte(start, "start"), self._index.byte(end, "end")
        css = _style_text(style, "the span's style")
        if isinstance(tag, bool) or not isinstance(tag, int):
            raise TypeError(f"tag must be an int, not {type(tag).__name__}")
        if not 0 <= tag < 2**64:
            raise ValueError("tag must be 0 to 2**64 - 1")
        _check(_L.bk_rich_text_push_span_tagged(self._live(), a, b, css, len(css), tag))

    def replace_range(self, start: int, end: int, text: str) -> None:
        """Replaces `start` to `end` with `text`, carrying the spans along as an editor does: spans after the range
        move with the text, a span's edges inside it go to the new text's end (so typing at a span's end joins
        it), and spans left empty go."""
        a, b = self._index.byte(start, "start"), self._index.byte(end, "end")
        t = _utf8(text)
        _check(_L.bk_rich_text_replace_range(self._live(), a, b, t, len(t)))
        s, e = self._index.char(a), self._index.char(b)
        self._text = self._text[:s] + text + self._text[e:]
        self._index = _Index(self._text)

    def copy(self) -> "RichText":
        """A copy of its own."""
        h = c_void_p()
        _check(_L.bk_rich_text_clone(self._live(), ctypes.byref(h)))
        return RichText._adopt(_value(h))

    __copy__ = copy

    def __deepcopy__(self, memo: Any) -> "RichText":
        return self.copy()

    def __repr__(self) -> str:
        return f"RichText({self._text!r}, {self.root!r}, spans={len(self.spans)})"


def _rich(text: Union["RichText", str], style: Union[Style, str, None] = None) -> "RichText":
    if isinstance(text, RichText):
        return text
    return RichText(text, style)


# ---------------------------------------------------------------------------------------------------------- font sets

def _font_bytes(font: Any) -> bytes:
    if isinstance(font, (bytes, bytearray, memoryview)):
        return bytes(font)
    if isinstance(font, (str, os.PathLike)):
        with open(font, "rb") as f:
            return f.read()
    raise TypeError("a font is the bytes or the path of a TrueType or OpenType file")


class Align(enum.Enum):
    """How lines sit in a layout's width (CSS's ``text-align``; without bidi, start is left)."""

    START = "start"
    END = "end"
    CENTER = "center"
    JUSTIFY = "justify"


class Affinity(enum.Enum):
    """Which side of a wrap point a position belongs to: DOWNSTREAM is the next line's start, UPSTREAM the end of the
    line before."""

    DOWNSTREAM = 0
    UPSTREAM = 1


_ALIGNS = {"start": "start", "left": "start", "end": "end", "right": "end", "center": "center",
           "justify": "justify"}


def _align(a: Union[Align, str]) -> str:
    if isinstance(a, Align):
        return a.value
    v = _ALIGNS.get(a) if isinstance(a, str) else None
    if v is None:
        raise ValueError(f"an alignment is an Align or one of {', '.join(_ALIGNS)}, not {a!r}")
    return v


_UNSET: Any = object()


def _options(width: Any = _UNSET, align: Any = _UNSET, tab_size: Any = _UNSET) -> bytes:
    parts = []
    if width is not _UNSET and width is not None:
        if isinstance(width, bool) or not isinstance(width, (int, float)):
            raise TypeError(f"width must be a number or None, not {type(width).__name__}")
        if width != width or width < 0 or width > 1e9:
            raise ValueError(f"a layout's width is 0 to 1e9 pixels, not {width}")
        parts.append(f'"width": {float(width)!r}')
    if align is not _UNSET:
        parts.append(f'"align": "{_align(align)}"')
    if tab_size is not _UNSET:
        if isinstance(tab_size, bool) or not isinstance(tab_size, (int, float)):
            raise TypeError(f"tab_size must be a number, not {type(tab_size).__name__}")
        if not 0 <= tab_size <= 1000:
            raise ValueError(f"tab_size is 0 to 1000 spaces, not {tab_size}")
        parts.append(f'"tab_size": {float(tab_size)!r}')
    return ("{" + ", ".join(parts) + "}").encode("utf-8")


class FontSet(_Handle):
    """Fonts that styles match faces in, as CSS matches them: bk_sans to start with (family ``bk_sans``, which the
    generic families give until set otherwise)."""

    __slots__ = ()
    _free = _L.bk_font_set_free

    def __init__(self) -> None:
        self._h = None
        h = c_void_p()
        _check(_L.bk_font_set_new(ctypes.byref(h)))
        self._h = _value(h)

    @classmethod
    def _adopt(cls, h: int) -> "FontSet":
        s = cls.__new__(cls)
        s._h = h
        return s

    def add(self, font: Union[bytes, str, "os.PathLike[str]"], family: Optional[str] = None) -> List[int]:
        """Adds every face of a TrueType or OpenType file or collection (its bytes or path) under `family`, or each
        under the family its ``name`` table gives; returns their face ids. ``ValueError`` (nothing added) for a file
        that does not read."""
        data = _font_bytes(font)
        fam = b"" if family is None else _utf8(family, "the family name")
        if family is not None and not fam:
            raise ValueError("the family name is empty")
        first, count = c_uint32(), c_uint32()
        _check(_L.bk_font_set_add_bytes(self._live(), data, len(data), fam or None, len(fam), ctypes.byref(first),
                                        ctypes.byref(count)))
        return list(range(first.value, first.value + count.value))

    @property
    def families(self) -> List[str]:
        """The family names, in the order first added."""
        h = self._live()
        n = c_size_t()
        _check(_L.bk_font_set_family_count(h, ctypes.byref(n)))
        return [_read_text(_L.bk_font_set_family, h, i) for i in range(n.value)]

    def set_generic(self, generic: str, family: str) -> None:
        """Makes a CSS generic family (``"serif"``, ``"monospace"``, ...) give one of the set's families."""
        g, f = _utf8(generic, "the generic family"), _utf8(family, "the family name")
        _check(_L.bk_font_set_set_generic(self._live(), g, len(g), f, len(f)))

    def set_default_family(self, family: str) -> None:
        """Makes one of the set's families what the generic families give when not set."""
        f = _utf8(family, "the family name")
        _check(_L.bk_font_set_set_default_family(self._live(), f, len(f)))

    def push_fallback(self, family: str) -> None:
        """Adds one of the set's families to the fallback list: tried for characters none of a style's families has,
        before bk_sans."""
        f = _utf8(family, "the family name")
        _check(_L.bk_font_set_push_fallback(self._live(), f, len(f)))

    def copy(self) -> "FontSet":
        """A copy of its own (glyph bitmaps shared)."""
        h = c_void_p()
        _check(_L.bk_font_set_clone(self._live(), ctypes.byref(h)))
        return FontSet._adopt(_value(h))

    __copy__ = copy

    def layout(self, text: Union[RichText, str], width: Optional[float] = None, align: Union[Align, str] = Align.START,
               tab_size: float = 8, style: Union[Style, str, None] = None) -> "Layout":
        """Lays `text` (a `RichText`, or a str in `style`) out in lines: wrapped at `width` pixels (None: only at
        line breaks), aligned, tab stops every `tab_size` spaces. The layout keeps its own copy of the text and the
        set."""
        rich = _rich(text, style)
        o = _options(width, align, tab_size)
        h = c_void_p()
        _check(_L.bk_font_set_layout(self._live(), rich._live(), o, len(o), ctypes.byref(h)))
        return Layout._adopt(_value(h))


# ---------------------------------------------------------------------------------------------------------- layouts

_LINE_ENDS = ("wrap", "break", "end")
_DECO_KINDS = ("underline", "overline", "line-through")
_DECO_STYLES = ("solid", "double", "dotted", "dashed", "wavy")


@dataclass(frozen=True)
class Rect:
    """A rectangle in a layout's pixels (y down)."""

    x: float
    y: float
    w: float
    h: float


@dataclass(frozen=True)
class Line:
    """One line of a layout: `str` indices `start` to `end` (its hanging white space and its line break included),
    its box (`top`, `height`), `baseline`, `x` (its alignment), `width` (without the white space hanging at its end,
    which is `hanging` wide) and how it ends (``"wrap"``, ``"break"`` or ``"end"``)."""

    start: int
    end: int
    top: float
    baseline: float
    height: float
    x: float
    width: float
    hanging: float
    ends: str


@dataclass(frozen=True)
class Glyph:
    """One glyph, placed: its `face` in the set, `glyph` id, `face_uid` (names the face across sets; key caches by
    it), `size` in pixels, synthesized `oblique` degrees and `bold`, its pen (`x` and `baseline`, and rounded as
    brightkiln rounds them: `pen_x` plus `quarter` quarter pixels, `pen_y`), its cluster's `str` index, its `line`
    and its `color` (floats 0 to 1)."""

    face: int
    glyph: int
    face_uid: int
    size: float
    oblique: float
    bold: bool
    quarter: int
    pen_x: int
    pen_y: int
    x: float
    baseline: float
    cluster: int
    line: int
    color: Tuple[float, float, float, float]

    def _c(self, index: _Index) -> _CGlyph:
        g = _CGlyph()
        g.face, g.glyph, g.face_uid, g.size, g.oblique = self.face, self.glyph, self.face_uid, self.size, self.oblique
        g.bold, g.quarter, g.pen_x, g.pen_y = int(self.bold), self.quarter, self.pen_x, self.pen_y
        g.x, g.baseline, g.line = self.x, self.baseline, self.line
        g.cluster = index.byte(self.cluster) if index is not None else self.cluster
        g.color = (c_float * 4)(*self.color)
        return g


@dataclass(frozen=True)
class GlyphBitmap:
    """A glyph's coverage: `width` x `height` bytes from 0 to 255 (row-major), its left edge `left` pixels right of
    the pen's whole pixel and its top edge `top` pixels above the baseline. Draw it at ``(pen_x + left, pen_y -
    top)``."""

    width: int
    height: int
    left: int
    top: int
    coverage: bytes


@dataclass(frozen=True)
class Decoration:
    """One decoration line across a piece of one line: `kind` (``"underline"``, ``"overline"``,
    ``"line-through"``), `style` (``"solid"``, ``"double"``, ``"dotted"``, ``"dashed"``, ``"wavy"``), `color`,
    from `x0` to `x1`, its first stroke's `top` and `thickness`."""

    line: int
    kind: str
    style: str
    color: Tuple[float, float, float, float]
    x0: float
    x1: float
    top: float
    thickness: float


def _glyph(g: _CGlyph, index: Optional[_Index]) -> Glyph:
    return Glyph(g.face, g.glyph, g.face_uid, g.size, g.oblique, bool(g.bold), g.quarter, g.pen_x, g.pen_y, g.x,
                 g.baseline, index.char(g.cluster) if index is not None else g.cluster, g.line, tuple(g.color))


def _decoration(d: _CDecoration) -> Decoration:
    return Decoration(d.line, _DECO_KINDS[d.kind], _DECO_STYLES[d.style], tuple(d.color), d.x0, d.x1, d.top,
                      d.thickness)


def _bitmap(fn: Any, h: int, g: _CGlyph) -> GlyphBitmap:
    info = _CBitmap()
    _check(fn(h, ctypes.byref(g), None, 0, ctypes.byref(info)))
    n = info.width * info.height
    buf = ctypes.create_string_buffer(n)
    _check(fn(h, ctypes.byref(g), buf, n, ctypes.byref(info)))
    return GlyphBitmap(info.width, info.height, info.left, info.top, buf.raw[:n])


class Layout(_Handle):
    """Rich text laid out in lines (`FontSet.layout`): lines with their boxes, glyphs placed, decorations, and hit
    testing by grapheme cluster. Positions are pixels from the top-left corner of the first line box; text
    positions are `str` indices. A layout owns its text and a copy of its font set."""

    __slots__ = ("_text", "_index")
    _free = _L.bk_layout_free
    _text: str
    _index: _Index

    @classmethod
    def _adopt(cls, h: int) -> "Layout":
        l = cls.__new__(cls)
        l._h = h
        l._text = _read_text(_L.bk_layout_text, h)
        l._index = _Index(l._text)
        return l

    @property
    def text(self) -> str:
        """The text laid out."""
        return self._text

    @property
    def size(self) -> Tuple[float, float]:
        """``(width, height)``: the widest line (hanging white space left out) and the line boxes' height."""
        w, h = c_float(), c_float()
        _check(_L.bk_layout_size(self._live(), ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    @property
    def first_baseline(self) -> float:
        """The first line's baseline, in pixels from the top."""
        b = c_float()
        _check(_L.bk_layout_first_baseline(self._live(), ctypes.byref(b)))
        return b.value

    def lines(self) -> List[Line]:
        """The lines (at least one)."""
        c = self._index.char
        return [Line(c(l.start), c(l.end), l.top, l.baseline, l.height, l.x, l.width, l.hanging, _LINE_ENDS[l.end_kind])
                for l in _read_list(_L.bk_layout_lines, _CLine, self._live())]

    def glyphs(self) -> List[Glyph]:
        """The glyphs, placed, in line order."""
        return [_glyph(g, self._index) for g in _read_list(_L.bk_layout_glyphs, _CGlyph, self._live())]

    def decorations(self) -> List[Decoration]:
        """The underlines, overlines and line-throughs."""
        return [_decoration(d) for d in _read_list(_L.bk_layout_decorations, _CDecoration, self._live())]

    def offset_at(self, x: float, y: float) -> Tuple[int, Affinity]:
        """The grapheme cluster boundary nearest a point: its index and affinity (UPSTREAM past a wrapped line's
        end)."""
        at, aff = c_size_t(), c_uint32()
        _check(_L.bk_layout_offset_at(self._live(), float(x), float(y), ctypes.byref(at), ctypes.byref(aff)))
        return self._index.char(at.value), Affinity(aff.value)

    def span_at(self, x: float, y: float) -> Optional[TaggedSpan]:
        """The innermost tagged span under a point (0.36): the grapheme cluster whose box holds it, then of the
        tagged spans holding that the innermost; None between a line's end and the box's edge, above or below the
        lines, or where no tagged span lies."""
        tag, a, b = c_uint64(), c_size_t(), c_size_t()
        if not _check(_L.bk_layout_span_at(self._live(), float(x), float(y), ctypes.byref(tag), ctypes.byref(a),
                                           ctypes.byref(b))):
            return None
        return TaggedSpan(tag.value, self._index.char(a.value), self._index.char(b.value))

    def caret(self, index: int, affinity: Affinity = Affinity.DOWNSTREAM) -> Rect:
        """The caret at an index (inside a grapheme cluster it goes to the cluster's start): a rectangle one pixel
        wide, its line box's height."""
        if not isinstance(affinity, Affinity):
            raise TypeError("affinity is an Affinity")
        r = _CRect()
        _check(_L.bk_layout_caret(self._live(), self._index.byte(index), affinity.value, ctypes.byref(r)))
        return Rect(r.x, r.y, r.w, r.h)

    def selection_rects(self, start: int, end: int) -> List[Rect]:
        """The rectangles a selection from `start` to `end` covers, one per line."""
        a, b = self._index.byte(start, "start"), self._index.byte(end, "end")
        return [Rect(r.x, r.y, r.w, r.h)
                for r in _read_list(_L.bk_layout_selection_rects, _CRect, self._live(), a, b)]

    def relayout(self, *, width: Any = _UNSET, align: Any = _UNSET, tab_size: Any = _UNSET) -> None:
        """Lays the text out again with the options given changed (``width=None`` for no wrapping); the others
        stay."""
        h = self._live()
        if width is None:
            _check(_L.bk_layout_set_width(h, -1.0))
            width = _UNSET
        o = _options(width, align, tab_size)
        _check(_L.bk_layout_relayout(h, o, len(o)))

    def set_width(self, width: Optional[float]) -> None:
        """Lays the text out again at another width (None for no wrapping), other options unchanged."""
        if width is None:
            width = -1.0
        elif isinstance(width, bool) or not isinstance(width, (int, float)):
            raise TypeError("width is a number or None")
        elif not 0 <= width <= 1e9:
            raise ValueError(f"a layout's width is 0 to 1e9 pixels, not {width}")
        _check(_L.bk_layout_set_width(self._live(), float(width)))

    def draw(self, target: Any, x: int = 0, y: int = 0) -> None:
        """Draws the layout onto a `Surface` or a ``gpu.Canvas`` with its top-left corner at (x, y): underlines and
        overlines, glyphs, line-throughs, each in its colour."""
        if isinstance(target, Surface):
            _check(_L.bk_layout_draw(self._live(), target._handle, int(x), int(y)))
            return
        from . import gpu as _gpu

        if not isinstance(target, _gpu.Canvas):
            raise TypeError("a layout is drawn onto a Surface or a gpu.Canvas")
        if _GPU_DRAW is None:
            raise BrightkilnError("this library was built without GPU support")
        _check(_GPU_DRAW(target._handle, self._live(), int(x), int(y)))

    def glyph_bitmap(self, glyph: Glyph) -> GlyphBitmap:
        """A glyph's bitmap (one of `glyphs()`, or any glyph of the layout's faces)."""
        return _bitmap(_L.bk_layout_glyph_bitmap, self._live(), glyph._c(self._index))

    def __repr__(self) -> str:
        return f"<Layout of {len(self._text)} characters, {len(self.lines())} lines>"

"""brightkiln's own GUI toolkit: a retained widget tree, laid out in logical pixels and drawn by brightkiln itself (on
a `Surface`, a gpu `Canvas`, or by your own code from its draw list). A thin layer over the C UI API (``bk_ui_*``).

    from brightkiln import ui

    menu_ui = ui.Ui(320, 240)
    menu = menu_ui.add_column(menu_ui.root)
    menu_ui.set_anchor(menu, "center")
    menu_ui.set_gap(menu, 8)
    play = menu_ui.add_button(menu, "Play")
    ...
    for event in bk.event.get():
        if not menu_ui.handle_event(event):   # consumed by the UI: the game skips it
            game.handle(event)
    while (e := menu_ui.poll()) is not None:
        if e.widget == play and e.kind == "clicked":
            start()
    menu_ui.draw(screen)                      # also ends the frame

A `Ui` owns every widget. Widgets are ints from 1, never reused; the root (`ROOT`, 1) is an anchor box that fills the
viewport. A removed or never-made id raises `NoSuchWidget` (a ``ValueError``); a call that does not apply to a
widget's kind, or a bad value, raises ``ValueError``; a wrong type raises ``TypeError``.

Sizes are `Size` values (``ui.FIT``, ``ui.Size.fixed(px)``, ``ui.Size.fill(weight)``; a plain number means fixed);
alignments, anchors, widget kinds and event kinds are strings (``"center"``, ``"bottom_right"``, ``"slider"``,
``"clicked"``); colours are ``(r, g, b[, a])`` tuples; looks are `StateColors`, `WidgetStyle` and `Theme` values.
A theme can be kept in a text file (`Theme.load`, `Theme.save`, `Theme.from_text`, `Theme.to_text`; the format is in
the tutorial's section 16); wrong text raises `ThemeParseError` (a ``ValueError``) with the line number.
"""
import ctypes
from ctypes import POINTER, Structure, c_char_p, c_float, c_int32, c_size_t, c_uint32, c_void_p

from . import BrightkilnError, Event, Surface, _CEvent, _L, _last_error, _rgba
from . import Font as _Font
from . import actions as _actions
from . import gpu as _gpu

ROOT = 1
BUILTIN_FONT = 1

_INVALID = -4
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle"}
_P = c_void_p
_U32_MAX = 2**32 - 1
_INF = float("inf")

ALIGNS = ("start", "center", "end", "stretch")
ANCHORS = ("top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right")
KINDS = ("row", "column", "grid", "anchor_box", "label", "button", "image", "checkbox", "slider", "text_input",
         "viewport")
EVENT_KINDS = ("clicked", "changed", "submitted", "back")
DRAW_KINDS = ("rect", "rect_outline", "text", "image", "push_clip", "pop_clip")
_SIZE_KINDS = ("fit", "fixed", "fill")
# Window modifier bits (KMOD_SHIFT 1, KMOD_CTRL 2, ALT 4, SUPER 8) to the C API's BK_UI_MOD_* bits.
_MODS = ((1, 2), (2, 1), (4, 4), (8, 8))


class NoSuchWidget(ValueError):
    """Raised for a widget id that is not live (removed, or never made)."""


class ThemeParseError(ValueError):
    """Theme text that could not be read; `line` is its line number (from 1)."""

    def __init__(self, message, line):
        super().__init__(message)
        self.line = line


_IO = -9


class _CSize(Structure):
    _fields_ = [("kind", c_uint32), ("value", c_float)]


class _CEdges(Structure):
    _fields_ = [("left", c_float), ("top", c_float), ("right", c_float), ("bottom", c_float)]


class _CRect(Structure):
    _fields_ = [("x", c_int32), ("y", c_int32), ("w", c_int32), ("h", c_int32)]


class _CColors(Structure):
    _fields_ = [("background", c_uint32), ("border", c_uint32), ("text", c_uint32)]


class _CStyle(Structure):
    _fields_ = [("normal", _CColors), ("hovered", _CColors), ("pressed", _CColors), ("disabled", _CColors),
                ("padding", _CEdges), ("text_px", c_float), ("border_width", c_float)]


_STYLE_NAMES = ("panel", "label", "button", "image", "checkbox", "slider", "text_input", "viewport")


class _CTheme(Structure):
    _fields_ = [(n, _CStyle) for n in _STYLE_NAMES] + [
        ("focus", c_uint32), ("slider_length", c_float), ("text_input_length", c_float)]


class _CNav(Structure):
    _fields_ = [(n, c_uint32) for n in ("up", "down", "left", "right", "accept", "back")]


class _CUiEvent(Structure):
    _fields_ = [("widget", c_uint32), ("kind", c_uint32)]


class _CDrawCmd(Structure):
    _fields_ = [("kind", c_uint32), ("rect", _CRect), ("color", c_uint32), ("thickness", c_int32), ("x", c_int32),
                ("y", c_int32), ("px", c_float), ("font", c_uint32), ("text_len", c_size_t), ("image", c_uint32),
                ("src", _CRect)]


_W = c_uint32
_LIST = [c_size_t, POINTER(c_size_t)]
_TEXT = [c_char_p, c_size_t]
_sig = {
    "bk_ui_new": [c_uint32, c_uint32, POINTER(_P)],
    "bk_ui_free": [_P],
    "bk_ui_set_viewport": [_P, c_uint32, c_uint32],
    "bk_ui_viewport": [_P, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_ui_set_scale": [_P, c_float],
    "bk_ui_scale": [_P, POINTER(c_float)],
    "bk_ui_contains": [_P, _W],
    "bk_ui_add_row": [_P, _W, POINTER(_W)],
    "bk_ui_add_column": [_P, _W, POINTER(_W)],
    "bk_ui_add_grid": [_P, _W, POINTER(_CSize), c_size_t, POINTER(_W)],
    "bk_ui_add_anchor_box": [_P, _W, POINTER(_W)],
    "bk_ui_add_label": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_add_button": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_add_image": [_P, _W, c_uint32, POINTER(_W)],
    "bk_ui_add_checkbox": [_P, _W] + _TEXT + [c_int32, POINTER(_W)],
    "bk_ui_add_slider": [_P, _W, c_float, c_float, c_float, POINTER(_W)],
    "bk_ui_add_text_input": [_P, _W] + _TEXT + [POINTER(_W)],
    "bk_ui_add_viewport": [_P, _W, c_uint32, POINTER(_W)],
    "bk_ui_remove": [_P, _W],
    "bk_ui_parent": [_P, _W, POINTER(_W)],
    "bk_ui_children": [_P, _W, POINTER(_W)] + _LIST,
    "bk_ui_kind": [_P, _W, POINTER(c_uint32)],
    "bk_ui_text": [_P, _W, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_set_text": [_P, _W] + _TEXT,
    "bk_ui_set_size": [_P, _W, _CSize, _CSize],
    "bk_ui_size": [_P, _W, POINTER(_CSize), POINTER(_CSize)],
    "bk_ui_set_min_max": [_P, _W, c_float, c_float, c_float, c_float],
    "bk_ui_set_padding": [_P, _W, POINTER(_CEdges)],
    "bk_ui_set_margin": [_P, _W, _CEdges],
    "bk_ui_set_gap": [_P, _W, c_float],
    "bk_ui_set_align": [_P, _W, c_uint32],
    "bk_ui_set_columns": [_P, _W, POINTER(_CSize), c_size_t],
    "bk_ui_set_anchor": [_P, _W, c_uint32, c_float, c_float],
    "bk_ui_set_visible": [_P, _W, c_int32],
    "bk_ui_is_visible": [_P, _W],
    "bk_ui_set_enabled": [_P, _W, c_int32],
    "bk_ui_is_enabled": [_P, _W],
    "bk_ui_is_hovered": [_P, _W],
    "bk_ui_is_pressed": [_P, _W],
    "bk_ui_layout": [_P],
    "bk_ui_rect": [_P, _W, POINTER(_CRect)],
    "bk_ui_set_style": [_P, _W, POINTER(_CStyle)],
    "bk_ui_style": [_P, _W, POINTER(_CStyle)],
    "bk_ui_theme_default": [POINTER(_CTheme)],
    "bk_ui_set_theme": [_P, POINTER(_CTheme)],
    "bk_ui_theme": [_P, POINTER(_CTheme)],
    "bk_ui_theme_to_text": [POINTER(_CTheme), c_char_p, c_size_t, POINTER(c_size_t)],
    "bk_ui_theme_from_text": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_CTheme)],
    "bk_ui_theme_load": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_CTheme)],
    "bk_ui_theme_save": [POINTER(_CTheme), c_char_p, c_size_t],
    "bk_ui_register_font": [_P, _P, POINTER(c_uint32)],
    "bk_ui_set_font": [_P, _W, c_uint32],
    "bk_ui_register_image": [_P, _P, POINTER(c_uint32)],
    "bk_ui_update_image": [_P, c_uint32, _P],
    "bk_ui_set_image": [_P, _W, c_uint32],
    "bk_ui_set_tint": [_P, _W, c_uint32],
    "bk_ui_checked": [_P, _W],
    "bk_ui_set_checked": [_P, _W, c_int32],
    "bk_ui_value": [_P, _W, POINTER(c_float)],
    "bk_ui_set_value": [_P, _W, c_float],
    "bk_ui_slider_range": [_P, _W, POINTER(c_float), POINTER(c_float)],
    "bk_ui_set_slider_step": [_P, _W, POINTER(c_float)],
    "bk_ui_slider_step": [_P, _W, POINTER(c_float)],
    "bk_ui_caret": [_P, _W, POINTER(c_size_t)],
    "bk_ui_set_max_chars": [_P, _W, POINTER(c_size_t)],
    "bk_ui_max_chars": [_P, _W, POINTER(c_size_t)],
    "bk_ui_type_text": [_P] + _TEXT,
    "bk_ui_viewport_point": [_P, _W, c_int32, c_int32, POINTER(c_float), POINTER(c_float)],
    "bk_ui_focus": [_P, _W],
    "bk_ui_focused": [_P, POINTER(_W)],
    "bk_ui_clear_focus": [_P],
    "bk_ui_set_key_nav": [_P, c_int32],
    "bk_ui_key_nav": [_P],
    "bk_ui_key": [_P, c_int32, c_int32, c_uint32],
    "bk_ui_handle_actions": [_P, _P, POINTER(_CNav)],
    "bk_ui_pointer_moved": [_P, c_int32, c_int32],
    "bk_ui_pointer_button": [_P, c_int32, c_int32, c_int32, c_int32],
    "bk_ui_pointer_left": [_P],
    "bk_ui_poll": [_P, POINTER(_CUiEvent)],
    "bk_ui_clicked": [_P, _W],
    "bk_ui_submitted": [_P, _W],
    "bk_ui_imm_begin": [_P, _W],
    "bk_ui_imm_end": [_P],
    "bk_ui_imm_active": [_P],
    "bk_ui_imm_id": [_P, c_char_p, c_size_t],
    "bk_ui_imm_last": [_P, POINTER(_W)],
    "bk_ui_imm_created": [_P],
    "bk_ui_imm_label": [_P, c_char_p, c_size_t, POINTER(_W)],
    "bk_ui_imm_button": [_P, c_char_p, c_size_t],
    "bk_ui_imm_image": [_P, _W, POINTER(_W)],
    "bk_ui_imm_checkbox": [_P, c_char_p, c_size_t, POINTER(c_int32)],
    "bk_ui_imm_slider": [_P, c_float, c_float, POINTER(c_float)],
    "bk_ui_imm_text_input": [_P, c_char_p, c_size_t],
    "bk_ui_imm_begin_row": [_P, POINTER(_W)],
    "bk_ui_imm_begin_column": [_P, POINTER(_W)],
    "bk_ui_imm_begin_grid": [_P, POINTER(_CSize), c_size_t, POINTER(_W)],
    "bk_ui_imm_end_scope": [_P],
    "bk_ui_draw": [_P, _P],
    "bk_ui_draw_list": [_P, POINTER(_CDrawCmd)] + _LIST,
    "bk_ui_last_draw_list": [_P, POINTER(_CDrawCmd)] + _LIST,
    "bk_ui_draw_text": [_P, c_size_t, c_void_p, c_size_t, POINTER(c_size_t)],
}
for _n, _a in _sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
_L.bk_ui_live_handles.restype, _L.bk_ui_live_handles.argtypes = c_size_t, []
for _n, _a in {"bk_ui_draw_canvas": [_P, _P], "bk_ui_set_gpu_image": [_P, c_uint32, _P],
               "bk_ui_handle_event": [_P, POINTER(_CEvent)]}.items():
    _fn = getattr(_L, _n, None)  # missing from libraries built without the "gpu" or "window" feature
    if _fn is not None:
        _fn.restype, _fn.argtypes = c_int32, _a


def _check(code):
    """A negative code becomes an exception (NoSuchWidget or ValueError for an invalid argument); 0 and 1 pass."""
    if code == _INVALID:
        msg = _last_error()
        raise (NoSuchWidget if msg.startswith("no such widget") else ValueError)(msg)
    if code < 0:
        raise BrightkilnError(f"brightkiln: {_ERR_NAMES.get(code, 'error')} (code {code}): {_last_error()}")
    return code


def _check_io(code):
    if code == _IO:
        raise OSError(_last_error())
    return _check(code)


def _path_arg(path):
    if hasattr(path, "__fspath__"):
        path = path.__fspath__()
    if isinstance(path, bytes):
        return path
    if not isinstance(path, str):
        raise TypeError("path must be a str, bytes or path-like object")
    return path.encode("utf-8")


def live_handles():
    """How many native Ui handles are open (for finding leaks)."""
    return _L.bk_ui_live_handles()


def _id(v, what="widget id"):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"a {what} is an int, not {type(v).__name__}")
    if not 0 <= v <= _U32_MAX:
        raise NoSuchWidget(f"no such widget: {v}") if what == "widget id" else ValueError(f"no such {what}: {v}")
    return v


def _num(v, name):
    """A number as a float (NaN and infinities pass through to be refused by the library where they are bad)."""
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, not {type(v).__name__}")
    return float(v)


def _text(v, what="text"):
    if not isinstance(v, str):
        raise TypeError(f"{what} must be a string, not {type(v).__name__}")
    return v.encode("utf-8")


def _bool(v, name):
    if not isinstance(v, (bool, int)):
        raise TypeError(f"{name} must be a bool, not {type(v).__name__}")
    return 1 if v else 0


def _color_out(c):
    return ((c >> 24) & 255, (c >> 16) & 255, (c >> 8) & 255, c & 255)


def _choice(v, names, what):
    if not isinstance(v, str):
        raise TypeError(f"{what} must be a string, not {type(v).__name__}")
    try:
        return names.index(v)
    except ValueError:
        raise ValueError(f"{what} must be one of {', '.join(names)}, not {v!r}") from None


def _read_text(fn, *args):
    n = c_size_t()
    _check(fn(*args, None, 0, ctypes.byref(n)))
    buf = ctypes.create_string_buffer(max(n.value, 1))
    _check(fn(*args, buf, n.value, ctypes.byref(n)))
    return buf.raw[: n.value].decode("utf-8")


class Size:
    """A widget's length rule along one axis: `Size.fixed` (exact logical pixels, padding included), `Size.fit`
    (just big enough for its content, the default; also ``ui.FIT``) or `Size.fill` (a share of the space left, by
    weight). Wherever a size is taken, a plain number means `Size.fixed`."""

    __slots__ = ("kind", "value")

    def __init__(self, kind="fit", value=0.0):
        _choice(kind, _SIZE_KINDS, "kind")
        self.kind, self.value = kind, 0.0 if kind == "fit" else _num(value, "value")

    @classmethod
    def fixed(cls, px):
        """Exactly `px` logical pixels (0 to 1e6)."""
        return cls("fixed", px)

    @classmethod
    def fit(cls):
        """Just big enough for the content."""
        return cls("fit")

    @classmethod
    def fill(cls, weight=1.0):
        """A share of the space left, by `weight` (above 0)."""
        return cls("fill", weight)

    def __eq__(self, other):
        return isinstance(other, Size) and (self.kind, self.value) == (other.kind, other.value)

    def __hash__(self):
        return hash((self.kind, self.value))

    def __repr__(self):
        return "ui.FIT" if self.kind == "fit" else f"ui.Size.{self.kind}({self.value!r})"

    def _to_c(self):
        return _CSize(_SIZE_KINDS.index(self.kind), self.value)

    @staticmethod
    def _from_c(c):
        return Size(_SIZE_KINDS[c.kind], c.value)


FIT = Size.fit()


def _size_arg(v, name):
    if isinstance(v, Size):
        return v._to_c()
    if v == "fit":
        return FIT._to_c()
    return Size.fixed(_num(v, name))._to_c()


class Edges:
    """Space on each side in logical pixels. Wherever edges are taken, a number means all four sides, a pair
    ``(x, y)`` means left and right, top and bottom, and four numbers are ``(left, top, right, bottom)``."""

    __slots__ = ("left", "top", "right", "bottom")

    def __init__(self, left=0.0, top=0.0, right=0.0, bottom=0.0):
        self.left, self.top = _num(left, "left"), _num(top, "top")
        self.right, self.bottom = _num(right, "right"), _num(bottom, "bottom")

    @classmethod
    def all(cls, v):
        """The same on every side."""
        return cls(v, v, v, v)

    @classmethod
    def xy(cls, x, y):
        """`x` left and right, `y` top and bottom."""
        return cls(x, y, x, y)

    def __eq__(self, other):
        return isinstance(other, Edges) and self._t() == other._t()

    def __repr__(self):
        return f"ui.Edges{self._t()}"

    def _t(self):
        return (self.left, self.top, self.right, self.bottom)

    def _to_c(self):
        return _CEdges(*self._t())

    @staticmethod
    def _from_c(c):
        return Edges(c.left, c.top, c.right, c.bottom)


def _edges(v, name):
    if isinstance(v, Edges):
        return v
    if isinstance(v, (int, float)) and not isinstance(v, bool):
        return Edges.all(v)
    try:
        parts = tuple(v)
    except TypeError:
        raise TypeError(f"{name} must be Edges, a number, an (x, y) pair or four numbers") from None
    if len(parts) == 2:
        return Edges.xy(*parts)
    if len(parts) == 4:
        return Edges(*parts)
    raise ValueError(f"{name} must be a number, an (x, y) pair or four numbers")


class StateColors:
    """The colours of a widget in one state (``(r, g, b, a)`` tuples; fully transparent parts are not drawn)."""

    __slots__ = ("background", "border", "text")

    def __init__(self, background=(0, 0, 0, 0), border=(0, 0, 0, 0), text=(255, 255, 255, 255)):
        self.background, self.border, self.text = background, border, text

    def __eq__(self, other):
        return isinstance(other, StateColors) and self._c() == other._c()

    def __repr__(self):
        return f"ui.StateColors(background={self.background}, border={self.border}, text={self.text})"

    def _c(self):
        return (_rgba(self.background), _rgba(self.border), _rgba(self.text))

    def _to_c(self):
        return _CColors(*self._c())

    @staticmethod
    def _from_c(c):
        return StateColors(_color_out(c.background), _color_out(c.border), _color_out(c.text))


class WidgetStyle:
    """How one kind of widget (or one widget) looks: colours for the `normal`, `hovered`, `pressed` and `disabled`
    states, the default `padding` (`Edges`), `text_px` (1 to 512) and `border_width` (0 to 64), in logical pixels.
    Get one with `Ui.style` or from a `Theme`, change it, and set it with `Ui.set_style`."""

    __slots__ = ("normal", "hovered", "pressed", "disabled", "padding", "text_px", "border_width")

    def __init__(self, normal=None, hovered=None, pressed=None, disabled=None, padding=None, text_px=16.0,
                 border_width=0.0):
        self.normal = normal or StateColors()
        self.hovered = hovered or StateColors()
        self.pressed = pressed or StateColors()
        self.disabled = disabled or StateColors()
        self.padding = padding if padding is not None else Edges()
        self.text_px, self.border_width = text_px, border_width

    def __eq__(self, other):
        return isinstance(other, WidgetStyle) and bytes(self._to_c()) == bytes(other._to_c())

    def __repr__(self):
        return (f"ui.WidgetStyle(normal={self.normal!r}, hovered={self.hovered!r}, pressed={self.pressed!r}, "
                f"disabled={self.disabled!r}, padding={self.padding!r}, text_px={self.text_px!r}, "
                f"border_width={self.border_width!r})")

    def _to_c(self):
        for n in ("normal", "hovered", "pressed", "disabled"):
            if not isinstance(getattr(self, n), StateColors):
                raise TypeError(f"WidgetStyle.{n} must be StateColors")
        return _CStyle(self.normal._to_c(), self.hovered._to_c(), self.pressed._to_c(), self.disabled._to_c(),
                       _edges(self.padding, "padding")._to_c(), _num(self.text_px, "text_px"),
                       _num(self.border_width, "border_width"))

    @staticmethod
    def _from_c(c):
        return WidgetStyle(StateColors._from_c(c.normal), StateColors._from_c(c.hovered),
                           StateColors._from_c(c.pressed), StateColors._from_c(c.disabled),
                           Edges._from_c(c.padding), c.text_px, c.border_width)


class Theme:
    """One `WidgetStyle` per kind of widget (`panel` for rows, columns, grids and anchor boxes; `label`, `button`,
    `image`, `checkbox`, `slider`, `text_input`, `viewport`), the `focus` outline colour (transparent for none) and
    the `Fit` widths of sliders and text inputs (`slider_length`, `text_input_length`, logical pixels without
    padding). `Theme()` is the default dark theme."""

    __slots__ = _STYLE_NAMES + ("focus", "slider_length", "text_input_length")

    def __init__(self):
        c = _CTheme()
        _check(_L.bk_ui_theme_default(ctypes.byref(c)))
        self._set_from_c(c)

    def _set_from_c(self, c):
        for n in _STYLE_NAMES:
            setattr(self, n, WidgetStyle._from_c(getattr(c, n)))
        self.focus = _color_out(c.focus)
        self.slider_length, self.text_input_length = c.slider_length, c.text_input_length

    @staticmethod
    def _from_c(c):
        t = Theme.__new__(Theme)
        t._set_from_c(c)
        return t

    def _to_c(self):
        for n in _STYLE_NAMES:
            if not isinstance(getattr(self, n), WidgetStyle):
                raise TypeError(f"Theme.{n} must be a WidgetStyle")
        return _CTheme(*[getattr(self, n)._to_c() for n in _STYLE_NAMES], _rgba(self.focus),
                       _num(self.slider_length, "slider_length"), _num(self.text_input_length, "text_input_length"))

    def to_text(self):
        """The theme as theme text (see the tutorial's section 16): every setting, one per line in a fixed order,
        with numbers that read back exactly. ``ValueError`` if the theme is not valid."""
        n = c_size_t()
        c = self._to_c()
        _check(_L.bk_ui_theme_to_text(ctypes.byref(c), None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(_L.bk_ui_theme_to_text(ctypes.byref(c), buf, n.value, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8")

    @classmethod
    def from_text(cls, text):
        """A theme read from theme text; settings left out keep the default theme's values. `ThemeParseError`
        (a ``ValueError``) names the wrong line; nothing is read then."""
        b = _text(text)
        return cls._read(_L.bk_ui_theme_from_text, b, len(b))

    @classmethod
    def load(cls, path):
        """A theme read from the theme text file at `path`. ``OSError`` if it cannot be read, `ThemeParseError` if
        the text is wrong."""
        b = _path_arg(path)
        return cls._read(_L.bk_ui_theme_load, b, len(b))

    def save(self, path):
        """Write the theme as theme text to the file at `path`. ``ValueError`` if the theme is not valid,
        ``OSError`` if the file cannot be written."""
        b = _path_arg(path)
        _check_io(_L.bk_ui_theme_save(ctypes.byref(self._to_c()), b, len(b)))

    @classmethod
    def _read(cls, fn, *args):
        c, at = _CTheme(), c_uint32()
        code = fn(*args, ctypes.byref(at), ctypes.byref(c))
        if code == _INVALID and at.value:
            raise ThemeParseError(_last_error(), at.value)
        _check_io(code)
        return cls._from_c(c)

    def __eq__(self, other):
        return isinstance(other, Theme) and bytes(self._to_c()) == bytes(other._to_c())

    def __repr__(self):
        return f"<ui.Theme focus={self.focus}>"


class UiNav:
    """The actions (names or ids in an `actions.Actions`) that move focus and press widgets, for
    `Ui.handle_actions`: `up`, `down`, `left`, `right`, `accept` (as Enter) and `back` (as Escape)."""

    __slots__ = ("up", "down", "left", "right", "accept", "back")

    def __init__(self, up, down, left, right, accept, back):
        self.up, self.down, self.left, self.right, self.accept, self.back = up, down, left, right, accept, back

    def __repr__(self):
        return "ui.UiNav(" + ", ".join(f"{n}={getattr(self, n)!r}" for n in self.__slots__) + ")"


class UiEvent:
    """Something that happened to a widget, from `Ui.poll`: `widget` (an id) and `kind` (``"clicked"``,
    ``"changed"``, ``"submitted"`` or ``"back"``)."""

    __slots__ = ("widget", "kind")

    def __init__(self, widget, kind):
        self.widget, self.kind = widget, kind

    def __eq__(self, other):
        return isinstance(other, UiEvent) and (self.widget, self.kind) == (other.widget, other.kind)

    def __repr__(self):
        return f"ui.UiEvent({self.widget}, {self.kind!r})"


class DrawCmd:
    """One drawing step from `Ui.draw_list`, in physical pixels. `kind` says which attributes are used (the rest
    are None): ``"rect"`` (`rect`, `color`), ``"rect_outline"`` (`rect`, `thickness`, `color`, drawn inward),
    ``"text"`` (`pos` of the top-left corner, `text`, `px`, `color`, `font`), ``"image"`` (`rect`, `image`, `src`,
    `tint`), ``"push_clip"`` (`rect`) and ``"pop_clip"``."""

    __slots__ = ("kind", "rect", "color", "thickness", "pos", "text", "px", "font", "image", "src", "tint")

    def __init__(self, kind, **kw):
        self.kind = kind
        for n in self.__slots__[1:]:
            setattr(self, n, kw.get(n))

    def __eq__(self, other):
        return isinstance(other, DrawCmd) and all(getattr(self, n) == getattr(other, n) for n in self.__slots__)

    def __repr__(self):
        d = {n: getattr(self, n) for n in self.__slots__[1:] if getattr(self, n) is not None}
        return f"<ui.DrawCmd {self.kind} {d}>"


def _rect_out(r):
    return (r.x, r.y, r.w, r.h)


class Ui:
    """A tree of widgets, its layout, its look and its input state, for a `width` x `height` viewport in physical
    pixels. It starts at scale 1 with the default `Theme`, holding just the root (`ROOT`) and the built-in font
    (`BUILTIN_FONT`)."""

    def __init__(self, width, height):
        for n, v in (("width", width), ("height", height)):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError(f"{n} must be an int")
            if not 0 <= v <= _U32_MAX:
                raise ValueError(f"{n} must be in 0..2^32-1")
        h = _P()
        _check(_L.bk_ui_new(width, height, ctypes.byref(h)))
        self._h = h.value
        self._ev = None

    def close(self):
        """Free the native Ui now (it is also freed when the object is collected). Later calls raise."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            _L.bk_ui_free(h)

    def __del__(self):
        self.close()

    @property
    def _handle(self):
        if not self._h:
            raise BrightkilnError("this Ui was closed")
        return self._h

    def _add(self, fn, parent, *args):
        out = c_uint32()
        _check(fn(self._handle, _id(parent), *args, ctypes.byref(out)))
        return out.value

    # ---- the viewport

    @property
    def root(self):
        """The root widget, `ROOT` (1): an anchor box that always fills the viewport."""
        return ROOT

    @property
    def viewport(self):
        """The viewport size ``(width, height)`` in physical pixels; set it when the window is resized."""
        w, h = c_uint32(), c_uint32()
        _check(_L.bk_ui_viewport(self._handle, ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    @viewport.setter
    def viewport(self, size):
        try:
            w, h = size
        except (TypeError, ValueError):
            raise TypeError("viewport must be a (width, height) pair") from None
        for n, v in (("width", w), ("height", h)):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError(f"{n} must be an int")
            if not 0 <= v <= _U32_MAX:
                raise ValueError(f"{n} must be in 0..2^32-1")
        _check(_L.bk_ui_set_viewport(self._handle, w, h))

    @property
    def scale(self):
        """Physical pixels per logical pixel, 0.25 to 16 (2.0 on most high-DPI screens)."""
        s = c_float()
        _check(_L.bk_ui_scale(self._handle, ctypes.byref(s)))
        return s.value

    @scale.setter
    def scale(self, value):
        _check(_L.bk_ui_set_scale(self._handle, _num(value, "scale")))

    def contains(self, widget):
        """Whether `widget` is a live widget id."""
        if isinstance(widget, bool) or not isinstance(widget, int):
            raise TypeError(f"a widget id is an int, not {type(widget).__name__}")
        return 0 <= widget <= _U32_MAX and _check(_L.bk_ui_contains(self._handle, widget)) == 1

    # ---- widgets

    def add_row(self, parent):
        """Add a row (children side by side, left to right) at the end of `parent`'s children; returns its id."""
        return self._add(_L.bk_ui_add_row, parent)

    def add_column(self, parent):
        """Add a column (children one under another); returns its id."""
        return self._add(_L.bk_ui_add_column, parent)

    def add_grid(self, parent, columns):
        """Add a grid whose column tracks are `columns` (1 to 1024 sizes, each fixed, fit or fill); children fill it
        row by row. Returns its id."""
        cols = self._columns(columns)
        return self._add(_L.bk_ui_add_grid, parent, cols, len(cols))

    @staticmethod
    def _columns(columns):
        try:
            items = list(columns)
        except TypeError:
            raise TypeError("columns must be a list of sizes") from None
        return (_CSize * len(items))(*[_size_arg(c, "column") for c in items])

    def add_anchor_box(self, parent):
        """Add an anchor box (children pinned to anchor points, overlapping, later ones on top); returns its id."""
        return self._add(_L.bk_ui_add_anchor_box, parent)

    def add_label(self, parent, text):
        """Add a label showing `text`; returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_label, parent, t, len(t))

    def add_button(self, parent, text):
        """Add a button showing `text`; returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_button, parent, t, len(t))

    def add_image(self, parent, image):
        """Add an image widget showing registered image `image` (from `register_image`); returns its id."""
        return self._add(_L.bk_ui_add_image, parent, _id(image, "image"))

    def add_checkbox(self, parent, text, checked=False):
        """Add a checkbox with the label `text`; returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_checkbox, parent, t, len(t), _bool(checked, "checked"))

    def add_slider(self, parent, min, max, value):
        """Add a slider over ``min..max`` (finite, `min` not above `max`) at `value` (limited to the range); returns
        its id."""
        return self._add(_L.bk_ui_add_slider, parent, _num(min, "min"), _num(max, "max"), _num(value, "value"))

    def add_text_input(self, parent, text=""):
        """Add a one-line text input holding `text` (control characters dropped); returns its id."""
        t = _text(text)
        return self._add(_L.bk_ui_add_text_input, parent, t, len(t))

    def add_viewport(self, parent, image):
        """Add a viewport showing registered image `image` (a render target you redraw, then `update_image`),
        stretched over it; pointer input over it passes through to the game. Its `Fit` size is the image's; along a
        `Fill` axis the image asks for no room, so a target kept the size of the viewport's `rect` is safe. Returns
        its id."""
        return self._add(_L.bk_ui_add_viewport, parent, _id(image, "image"))

    def remove(self, widget):
        """Remove a widget and everything under it (not the root); its ids are never used again."""
        _check(_L.bk_ui_remove(self._handle, _id(widget)))

    def parent(self, widget):
        """A widget's parent id (None for the root)."""
        p = c_uint32()
        _check(_L.bk_ui_parent(self._handle, _id(widget), ctypes.byref(p)))
        return p.value or None

    def children(self, widget):
        """A widget's children ids, in order (empty for widgets that hold none)."""
        n = c_size_t()
        _check(_L.bk_ui_children(self._handle, _id(widget), None, 0, ctypes.byref(n)))
        arr = (c_uint32 * max(n.value, 1))()
        _check(_L.bk_ui_children(self._handle, widget, arr, n.value, ctypes.byref(n)))
        return list(arr[: n.value])

    def kind(self, widget):
        """What a widget is: ``"row"``, ``"column"``, ``"grid"``, ``"anchor_box"``, ``"label"``, ``"button"``,
        ``"image"``, ``"checkbox"``, ``"slider"``, ``"text_input"`` or ``"viewport"``."""
        k = c_uint32()
        _check(_L.bk_ui_kind(self._handle, _id(widget), ctypes.byref(k)))
        return KINDS[k.value]

    def text(self, widget):
        """The text of a label, button, checkbox or text input."""
        return _read_text(_L.bk_ui_text, self._handle, _id(widget))

    def set_text(self, widget, text):
        """Change the text of a label, button, checkbox or text input (a text input drops control characters, keeps
        its character limit and puts the caret at the end). No event is queued."""
        t = _text(text)
        _check(_L.bk_ui_set_text(self._handle, _id(widget), t, len(t)))

    # ---- layout

    def set_size(self, widget, width, height):
        """Set a widget's width and height rules (`Size`, ``ui.FIT`` or a number for fixed); not the root's."""
        _check(_L.bk_ui_set_size(self._handle, _id(widget), _size_arg(width, "width"), _size_arg(height, "height")))

    def size(self, widget):
        """A widget's ``(width, height)`` rules as `Size` values."""
        w, h = _CSize(), _CSize()
        _check(_L.bk_ui_size(self._handle, _id(widget), ctypes.byref(w), ctypes.byref(h)))
        return (Size._from_c(w), Size._from_c(h))

    def set_min_max(self, widget, min=(0, 0), max=(_INF, _INF)):
        """Set a widget's smallest and largest ``(width, height)`` in logical pixels (padding included; the minimum
        wins if they cross; ``float("inf")`` for no maximum)."""
        (a, b), (c, d) = self._pair(min, "min"), self._pair(max, "max")
        _check(_L.bk_ui_set_min_max(self._handle, _id(widget), a, b, c, d))

    @staticmethod
    def _pair(v, name):
        try:
            a, b = v
        except (TypeError, ValueError):
            raise TypeError(f"{name} must be a (width, height) pair") from None
        return _num(a, name), _num(b, name)

    def set_padding(self, widget, padding):
        """Set the space inside a widget (`Edges`, a number, ``(x, y)`` or four numbers); None uses the theme's."""
        e = None if padding is None else ctypes.byref(_edges(padding, "padding")._to_c())
        _check(_L.bk_ui_set_padding(self._handle, _id(widget), e))

    def set_margin(self, widget, margin):
        """Set the space outside a widget, kept free by its container (not the root's)."""
        _check(_L.bk_ui_set_margin(self._handle, _id(widget), _edges(margin, "margin")._to_c()))

    def set_gap(self, widget, gap):
        """Set the space between the children of a row, column or grid."""
        _check(_L.bk_ui_set_gap(self._handle, _id(widget), _num(gap, "gap")))

    def set_align(self, widget, align):
        """Set where a row's or column's children go across it (and inside their cells in a grid): ``"start"``,
        ``"center"``, ``"end"`` or ``"stretch"`` (the default)."""
        _check(_L.bk_ui_set_align(self._handle, _id(widget), _choice(align, ALIGNS, "align")))

    def set_columns(self, widget, columns):
        """Change a grid's column tracks."""
        cols = self._columns(columns)
        _check(_L.bk_ui_set_columns(self._handle, _id(widget), cols, len(cols)))

    def set_anchor(self, widget, anchor, offset=(0, 0)):
        """Pin a child of an anchor box (the root is one) to `anchor` (``"top_left"``, ``"top"``, ``"top_right"``,
        ``"left"``, ``"center"``, ``"right"``, ``"bottom_left"``, ``"bottom"``, ``"bottom_right"``), moved by
        `offset` logical pixels (right and down)."""
        dx, dy = self._pair(offset, "offset")
        _check(_L.bk_ui_set_anchor(self._handle, _id(widget), _choice(anchor, ANCHORS, "anchor"), dx, dy))

    def set_visible(self, widget, visible):
        """Show or hide a widget and everything under it (hidden widgets take no space and get no input)."""
        _check(_L.bk_ui_set_visible(self._handle, _id(widget), _bool(visible, "visible")))

    def is_visible(self, widget):
        """Whether a widget is set visible (False for a removed id)."""
        return _check(_L.bk_ui_is_visible(self._handle, _id(widget))) == 1

    def set_enabled(self, widget, enabled):
        """Enable or disable a widget and everything under it (disabled widgets look greyed and take no input)."""
        _check(_L.bk_ui_set_enabled(self._handle, _id(widget), _bool(enabled, "enabled")))

    def is_enabled(self, widget):
        """Whether a widget is set enabled (False for a removed id)."""
        return _check(_L.bk_ui_is_enabled(self._handle, _id(widget))) == 1

    def is_hovered(self, widget):
        """Whether a widget is under the pointer."""
        return _check(_L.bk_ui_is_hovered(self._handle, _id(widget))) == 1

    def is_pressed(self, widget):
        """Whether a widget is held down (or a slider dragged)."""
        return _check(_L.bk_ui_is_pressed(self._handle, _id(widget))) == 1

    def layout(self):
        """Run the layout now if anything changed (drawing and input do it themselves)."""
        _check(_L.bk_ui_layout(self._handle))

    def rect(self, widget):
        """A widget's ``(x, y, width, height)`` in physical pixels as of the last layout, or None if it is not
        shown."""
        r = _CRect()
        return _rect_out(r) if _check(_L.bk_ui_rect(self._handle, _id(widget), ctypes.byref(r))) else None

    # ---- look

    def set_style(self, widget, style):
        """Give one widget its own `WidgetStyle`, or go back to the theme's for its kind with None."""
        if style is not None and not isinstance(style, WidgetStyle):
            raise TypeError("style must be a WidgetStyle or None")
        s = None if style is None else ctypes.byref(style._to_c())
        _check(_L.bk_ui_set_style(self._handle, _id(widget), s))

    def style(self, widget):
        """A widget's `WidgetStyle`: its own, or the theme's for its kind (a copy; change it and `set_style`)."""
        c = _CStyle()
        _check(_L.bk_ui_style(self._handle, _id(widget), ctypes.byref(c)))
        return WidgetStyle._from_c(c)

    @property
    def theme(self):
        """The `Theme` (a copy: change it and assign it back; every style and length is checked)."""
        c = _CTheme()
        _check(_L.bk_ui_theme(self._handle, ctypes.byref(c)))
        return Theme._from_c(c)

    @theme.setter
    def theme(self, theme):
        if not isinstance(theme, Theme):
            raise TypeError("theme must be a Theme")
        _check(_L.bk_ui_set_theme(self._handle, ctypes.byref(theme._to_c())))

    def register_font(self, font):
        """Register a copy of a `Font` for widget text; returns its id (the built-in font is `BUILTIN_FONT`)."""
        if not isinstance(font, _Font):
            raise TypeError("font must be a brightkiln Font")
        out = c_uint32()
        _check(_L.bk_ui_register_font(self._handle, font._h, ctypes.byref(out)))
        return out.value

    def set_font(self, widget, font):
        """Draw a widget's text with registered font `font`."""
        _check(_L.bk_ui_set_font(self._handle, _id(widget), _id(font, "font")))

    def register_image(self, surface):
        """Register a copy of a `Surface`'s pixels as an image (for image widgets and viewports); returns its id."""
        if not isinstance(surface, Surface):
            raise TypeError("register_image takes a Surface")
        out = c_uint32()
        _check(_L.bk_ui_register_image(self._handle, surface._handle, ctypes.byref(out)))
        return out.value

    def update_image(self, image, surface):
        """Replace registered image `image`'s pixels with a copy of `surface`'s (any size)."""
        if not isinstance(surface, Surface):
            raise TypeError("update_image takes a Surface")
        _check(_L.bk_ui_update_image(self._handle, _id(image, "image"), surface._handle))

    def set_image(self, widget, image):
        """Show registered image `image` in an image widget or viewport."""
        _check(_L.bk_ui_set_image(self._handle, _id(widget), _id(image, "image")))

    def set_tint(self, widget, tint):
        """Multiply an image widget's colours by `tint`."""
        _check(_L.bk_ui_set_tint(self._handle, _id(widget), _rgba(tint)))

    def set_gpu_image(self, image, gpu_image):
        """Draw registered image `image` from a `gpu.Image` (the same size) on canvases of that image's context,
        instead of uploading the registered pixels. Needs a library built with the "gpu" feature."""
        if not hasattr(_L, "bk_ui_set_gpu_image"):
            raise BrightkilnError("this library was built without GPU support")
        if not isinstance(gpu_image, _gpu.Image):
            raise TypeError("set_gpu_image takes a gpu.Image")
        _check(_L.bk_ui_set_gpu_image(self._handle, _id(image, "image"), gpu_image._handle))

    # ---- controls

    def checked(self, widget):
        """Whether a checkbox is checked."""
        return _check(_L.bk_ui_checked(self._handle, _id(widget))) == 1

    def set_checked(self, widget, checked):
        """Check or uncheck a checkbox (no event is queued)."""
        _check(_L.bk_ui_set_checked(self._handle, _id(widget), _bool(checked, "checked")))

    def value(self, widget):
        """A slider's value."""
        v = c_float()
        _check(_L.bk_ui_value(self._handle, _id(widget), ctypes.byref(v)))
        return v.value

    def set_value(self, widget, value):
        """Set a slider's value (finite; limited to its range and moved onto its step). No event is queued."""
        _check(_L.bk_ui_set_value(self._handle, _id(widget), _num(value, "value")))

    def slider_range(self, widget):
        """A slider's ``(min, max)``."""
        lo, hi = c_float(), c_float()
        _check(_L.bk_ui_slider_range(self._handle, _id(widget), ctypes.byref(lo), ctypes.byref(hi)))
        return (lo.value, hi.value)

    def set_slider_step(self, widget, step):
        """Make a slider's values ``min + k * step`` (`step` above 0), or any value in range with None."""
        s = None if step is None else ctypes.byref(c_float(_num(step, "step")))
        _check(_L.bk_ui_set_slider_step(self._handle, _id(widget), s))

    def slider_step(self, widget):
        """A slider's step, or None if it has none."""
        s = c_float()
        return s.value if _check(_L.bk_ui_slider_step(self._handle, _id(widget), ctypes.byref(s))) else None

    def caret(self, widget):
        """Where a text input's caret is, as a byte offset into its UTF-8 text (use ``len(text.encode()[:caret]
        .decode())`` for characters)."""
        c = c_size_t()
        _check(_L.bk_ui_caret(self._handle, _id(widget), ctypes.byref(c)))
        return c.value

    def set_max_chars(self, widget, max_chars):
        """Limit a text input to `max_chars` characters (longer text is cut at once), or lift the limit with None."""
        if max_chars is not None:
            if isinstance(max_chars, bool) or not isinstance(max_chars, int):
                raise TypeError("max_chars must be an int or None")
            if not 0 <= max_chars < 2**63:
                raise ValueError("max_chars must be 0 or more")
        m = None if max_chars is None else ctypes.byref(c_size_t(max_chars))
        _check(_L.bk_ui_set_max_chars(self._handle, _id(widget), m))

    def max_chars(self, widget):
        """A text input's character limit, or None."""
        m = c_size_t()
        return m.value if _check(_L.bk_ui_max_chars(self._handle, _id(widget), ctypes.byref(m))) else None

    def type_text(self, text):
        """Type `text` into the focused text input (control characters dropped). Returns whether a text input has
        focus, so the game should not take the text."""
        t = _text(text)
        return _check(_L.bk_ui_type_text(self._handle, t, len(t))) == 1

    def viewport_point(self, widget, pos):
        """Where physical pixel `pos` falls in a viewport's image, as ``(x, y)`` in image pixels, or None outside
        its visible content."""
        x, y = self._ipos(pos)
        fx, fy = c_float(), c_float()
        hit = _check(_L.bk_ui_viewport_point(self._handle, _id(widget), x, y, ctypes.byref(fx), ctypes.byref(fy)))
        return (fx.value, fy.value) if hit else None

    @staticmethod
    def _ipos(pos):
        try:
            x, y = pos
        except (TypeError, ValueError):
            raise TypeError("pos must be an (x, y) pair") from None
        for v in (x, y):
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError("pos must hold ints")
            if not -(2**31) <= v < 2**31:
                raise ValueError("pos must fit in 32-bit ints")
        return x, y

    # ---- focus and keys

    def focus(self, widget):
        """Focus a shown, enabled button, checkbox, slider, text input or viewport."""
        _check(_L.bk_ui_focus(self._handle, _id(widget)))

    @property
    def focused(self):
        """The focused widget's id, or None."""
        f = c_uint32()
        return f.value if _check(_L.bk_ui_focused(self._handle, ctypes.byref(f))) else None

    def clear_focus(self):
        """Take focus away from any widget."""
        _check(_L.bk_ui_clear_focus(self._handle))

    @property
    def key_nav(self):
        """Whether keyboard navigation (Tab, the arrows, Enter and Space) is on (the default). Off leaves those keys
        to the game; text editing and Escape still work."""
        return _check(_L.bk_ui_key_nav(self._handle)) == 1

    @key_nav.setter
    def key_nav(self, on):
        _check(_L.bk_ui_set_key_nav(self._handle, _bool(on, "key_nav")))

    def key(self, key, down, mods=0):
        """Key `key` (a ``K_*`` code) went down or up with modifiers `mods` (``KMOD_*`` bits, as in `Event.mods`).
        Returns whether the UI consumed it (the game should skip it)."""
        if isinstance(key, bool) or not isinstance(key, int):
            raise TypeError("key must be an int K_* code")
        if not -(2**31) <= key < 2**31:
            raise ValueError("key must fit in a 32-bit int")
        if isinstance(mods, bool) or not isinstance(mods, int):
            raise TypeError("mods must be an int of KMOD_* bits")
        if not 0 <= mods <= 15:
            raise ValueError("mods must be KMOD_* bits (0 to 15)")
        bits = sum(c for w, c in _MODS if mods & w)
        return _check(_L.bk_ui_key(self._handle, key, _bool(down, "down"), bits)) == 1

    def handle_actions(self, actions, nav):
        """Move focus and press widgets from `actions` (an `actions.Actions`, read as of its last update) through
        the actions named in `nav` (a `UiNav`). Returns whether any of them was pressed."""
        if not isinstance(actions, _actions.Actions):
            raise TypeError("handle_actions takes an actions.Actions")
        if not isinstance(nav, UiNav):
            raise TypeError("nav must be a UiNav")
        c = _CNav(*[actions._id(getattr(nav, n)) for n in UiNav.__slots__])
        return _check(_L.bk_ui_handle_actions(self._handle, actions._handle, ctypes.byref(c))) == 1

    # ---- pointer and events

    def pointer_moved(self, pos):
        """The pointer moved to physical pixel `pos`. Returns whether the UI consumed it."""
        x, y = self._ipos(pos)
        return _check(_L.bk_ui_pointer_moved(self._handle, x, y)) == 1

    def pointer_button(self, button, down, pos):
        """Mouse `button` (1 left, 2 middle, 3 right) went down or up at `pos`. Returns whether the UI consumed it."""
        if isinstance(button, bool) or not isinstance(button, int) or not -(2**31) <= button < 2**31:
            raise TypeError("button must be an int")
        x, y = self._ipos(pos)
        return _check(_L.bk_ui_pointer_button(self._handle, button, _bool(down, "down"), x, y)) == 1

    def pointer_left(self):
        """The pointer left the window: nothing is hovered or held any more."""
        _check(_L.bk_ui_pointer_left(self._handle))

    def handle_event(self, event):
        """Take a window `Event` into account (pointer motion, buttons, the wheel, leaving, focus, keys and typed
        text). Returns whether the UI consumed it, so the game should skip it. Needs a library built with the
        "window" feature."""
        if not isinstance(event, Event):
            raise TypeError(f"handle_event takes an Event, not {type(event).__name__}")
        if not hasattr(_L, "bk_ui_handle_event"):
            raise BrightkilnError("this library was built without window support")
        if self._ev is None:
            self._ev = _CEvent()
        c = self._ev
        ctypes.memset(ctypes.byref(c), 0, ctypes.sizeof(c))
        c.kind, c.mods = event.type, event.mods or 0
        if event.key is not None:
            c.a, c.b, c.c = event.key, -1 if event.scancode is None else event.scancode, 1 if event.repeat else 0
        elif event.button is not None:
            c.a, (c.b, c.c) = event.button, event.pos or (0, 0)
        elif event.pos is not None:
            c.a, c.b = event.pos
            if event.rel is not None:
                c.c, c.d = event.rel
            if event.wheel is not None:
                c.fx, c.fy, c.c = event.wheel[0], event.wheel[1], 1 if event.precise else 0
        elif event.size is not None:
            c.a, c.b = event.size
        if event.text:
            data = event.text.encode("utf-8")[:511]
            ctypes.memmove(ctypes.addressof(c) + _CEvent.text.offset, data, len(data))
        return _check(_L.bk_ui_handle_event(self._handle, ctypes.byref(c))) == 1

    def poll(self):
        """The next `UiEvent`, oldest first, or None (at most 4096 wait; older ones are dropped)."""
        e = _CUiEvent()
        if not _check(_L.bk_ui_poll(self._handle, ctypes.byref(e))):
            return None
        return UiEvent(e.widget, EVENT_KINDS[e.kind] if e.kind < len(EVENT_KINDS) else "unknown")

    def clicked(self, widget):
        """Whether `widget` was clicked this frame (since the last draw)."""
        return _check(_L.bk_ui_clicked(self._handle, _id(widget))) == 1

    def submitted(self, widget):
        """Whether the text input `widget` was submitted (Enter, or the accept action) this frame (since the last
        draw)."""
        return _check(_L.bk_ui_submitted(self._handle, _id(widget))) == 1

    # ---- immediate style

    def imm(self, panel):
        """An `Imm` for immediate-style frames building into the container `panel`: use it as
        ``with ui.imm(panel) as im:`` once per frame, after input and before drawing."""
        return Imm(self, panel)

    @property
    def imm_active(self):
        """Whether an immediate-style frame is open on this Ui."""
        return _check(_L.bk_ui_imm_active(self._handle)) == 1

    # ---- drawing

    def draw(self, surface):
        """Draw the UI onto `surface` (within its clip rectangle). Ends the frame."""
        if not isinstance(surface, Surface):
            raise TypeError("draw takes a Surface (use draw_canvas for a gpu.Canvas)")
        _check(_L.bk_ui_draw(self._handle, surface._handle))

    def draw_canvas(self, canvas):
        """Draw the UI onto a `gpu.Canvas`: the same pixels as `draw`, within 2 per channel. Ends the frame."""
        if not hasattr(_L, "bk_ui_draw_canvas"):
            raise BrightkilnError("this library was built without GPU support")
        if not isinstance(canvas, _gpu.Canvas):
            raise TypeError("draw_canvas takes a gpu.Canvas")
        _check(_L.bk_ui_draw_canvas(self._handle, canvas._handle))

    def draw_list(self):
        """The commands that draw the UI, as a list of `DrawCmd`, in physical pixels (for your own renderer). Ends
        the frame."""
        n = c_size_t()
        _check(_L.bk_ui_draw_list(self._handle, None, 0, ctypes.byref(n)))
        arr = (_CDrawCmd * max(n.value, 1))()
        _check(_L.bk_ui_last_draw_list(self._handle, arr, n.value, ctypes.byref(n)))
        out = []
        for i, c in enumerate(arr[: n.value]):
            kind = DRAW_KINDS[c.kind]
            if kind == "rect":
                out.append(DrawCmd(kind, rect=_rect_out(c.rect), color=_color_out(c.color)))
            elif kind == "rect_outline":
                out.append(DrawCmd(kind, rect=_rect_out(c.rect), thickness=c.thickness, color=_color_out(c.color)))
            elif kind == "text":
                text = _read_text(_L.bk_ui_draw_text, self._handle, i)
                out.append(DrawCmd(kind, pos=(c.x, c.y), text=text, px=c.px, color=_color_out(c.color), font=c.font))
            elif kind == "image":
                out.append(DrawCmd(kind, rect=_rect_out(c.rect), image=c.image, src=_rect_out(c.src),
                                   tint=_color_out(c.color)))
            elif kind == "push_clip":
                out.append(DrawCmd(kind, rect=_rect_out(c.rect)))
            else:
                out.append(DrawCmd(kind))
        return out


class _ImmScope:
    """A row, column or grid opened by an `Imm`; leaving the ``with`` block closes it."""

    def __init__(self, imm, widget):
        self._imm, self.widget = imm, widget

    def __enter__(self):
        return self.widget

    def __exit__(self, *exc):
        if self._imm._ui.imm_active:
            self._imm.end_scope()
        return False


class Imm:
    """Immediate-style frames on a `Ui`: per-frame calls such as ``if im.button("Play"):`` or
    ``volume = im.slider(0, 1, volume)`` that make retained widgets in the container `panel` the first time and
    reuse them later (by kind and place among same-kind calls in their scope, or by an ``id=``), removing those not
    called in a frame. What the user did comes back from the next frame's call. Make one with `Ui.imm`."""

    def __init__(self, ui, panel):
        if not isinstance(ui, Ui):
            raise TypeError("ui must be a brightkiln.ui.Ui")
        self._ui, self.panel = ui, _id(panel)
        self._changed = False

    def begin(self):
        """Start a frame (``with`` does this): the calls until `Imm.end` describe the panel."""
        _check(_L.bk_ui_imm_begin(self._ui._handle, self.panel))
        self._changed = False

    def end(self):
        """Finish the frame (``with`` does this): close open scopes, remove widgets not called this frame and put
        the rest in call order."""
        _check(_L.bk_ui_imm_end(self._ui._handle))

    def __enter__(self):
        self.begin()
        return self

    def __exit__(self, *exc):
        if self._ui.imm_active:
            self.end()
        return False

    def _key(self, id):
        if id is not None:
            t = _text(id, "id")
            _check(_L.bk_ui_imm_id(self._ui._handle, t, len(t)))

    def _out_id(self, fn, *args, id=None):
        self._key(id)
        out = c_uint32()
        _check(fn(self._ui._handle, *args, ctypes.byref(out)))
        return out.value

    def label(self, text, id=None):
        """A label showing `text`; returns its widget id."""
        t = _text(text)
        return self._out_id(_L.bk_ui_imm_label, t, len(t), id=id)

    def button(self, text, id=None):
        """A button showing `text`; True when it was clicked this frame (since the last draw)."""
        t = _text(text)
        self._key(id)
        return _check(_L.bk_ui_imm_button(self._ui._handle, t, len(t))) == 1

    def image(self, image, id=None):
        """An image widget showing registered image `image`; returns its widget id."""
        return self._out_id(_L.bk_ui_imm_image, _id(image, "image"), id=id)

    def checkbox(self, text, checked, id=None):
        """A checkbox labelled `text` showing `checked`; returns the state to keep: the user's toggle if there was
        one since the last call (then `Imm.changed` is True), else `checked`."""
        t = _text(text)
        v = c_int32(_bool(checked, "checked"))
        self._key(id)
        self._changed = _check(_L.bk_ui_imm_checkbox(self._ui._handle, t, len(t), ctypes.byref(v))) == 1
        return bool(v.value) if self._changed else bool(checked)

    def slider(self, min, max, value, id=None):
        """A slider over `min`..`max` showing `value`; returns the value to keep: the user's if they moved it since
        the last call (then `Imm.changed` is True), else `value`. A changed range applies at once."""
        v = c_float(_num(value, "value"))
        self._key(id)
        self._changed = _check(_L.bk_ui_imm_slider(self._ui._handle, _num(min, "min"), _num(max, "max"),
                                                   ctypes.byref(v))) == 1
        return v.value if self._changed else value

    def text_input(self, text, id=None):
        """A single-line text input showing `text`; returns the text to keep: the user's if they edited it since the
        last call (then `Imm.changed` is True), else `text`. `Imm.submitted` says whether Enter was pressed."""
        t = _text(text)
        self._key(id)
        self._changed = _check(_L.bk_ui_imm_text_input(self._ui._handle, t, len(t))) == 1
        return self._ui.text(self.last) if self._changed else text

    def row(self, id=None):
        """Open a row scope: ``with im.row() as row:`` (the widget id); calls inside go into it."""
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_row, id=id))

    def column(self, id=None):
        """Open a column scope: ``with im.column() as col:``."""
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_column, id=id))

    def grid(self, columns, id=None):
        """Open a grid scope with these column `Size` tracks: ``with im.grid([ui.FIT, Size.fill()]) as g:``."""
        c = Ui._columns(columns)
        return _ImmScope(self, self._out_id(_L.bk_ui_imm_begin_grid, c, len(c), id=id))

    def end_scope(self):
        """Close the scope opened last (``with`` does this)."""
        _check(_L.bk_ui_imm_end_scope(self._ui._handle))

    @property
    def last(self):
        """The widget of the last call this frame (None before the first): style or place it with the `Ui` calls."""
        out = c_uint32()
        _check(_L.bk_ui_imm_last(self._ui._handle, ctypes.byref(out)))
        return out.value or None

    @property
    def created(self):
        """Whether the last call made its widget (its first frame): the time to style it once."""
        return _check(_L.bk_ui_imm_created(self._ui._handle)) == 1

    @property
    def changed(self):
        """Whether the user changed the last checkbox, slider or text input since its previous call."""
        return self._changed

    @property
    def submitted(self):
        """Whether the last widget is a text input submitted this frame (Enter, or the accept action)."""
        last = self.last
        return last is not None and self._ui.submitted(last)

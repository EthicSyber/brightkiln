"""Python wrapper over the brightkiln Rust core (ctypes; no compile step beyond cargo).

Design rules: every argument is validated in Python *before* it reaches C (ctypes silently
wraps out-of-range ints), every status code becomes an exception, and surfaces owned by the
display are invalidated when the display closes so a stale handle can never be dereferenced.
"""
import ctypes
import os
import sys
import time as _time
from ctypes import POINTER, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint32, c_void_p

__version__ = "0.12.1"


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
    "bk_surface_new": (_P, [c_uint32, c_uint32]),
    "bk_surface_free": (None, [_P]),
    "bk_surface_from_rgba": (_P, [c_uint32, c_uint32, c_char_p, c_size_t]),
    "bk_surface_load": (_P, [c_char_p, c_size_t]),
    "bk_surface_encode_png": (c_int32, [_P, POINTER(POINTER(c_uint8)), POINTER(c_size_t)]),
    "bk_buffer_free": (None, [POINTER(c_uint8), c_size_t]),
    "bk_surface_width": (c_uint32, [_P]),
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
    "bk_blit": (c_int32, [_P, _P, c_int32, c_int32]),
    "bk_font_load": (_P, [c_char_p, c_size_t]),
    "bk_font_free": (None, [_P]),
    "bk_font_draw": (c_int32, [_P, _P, c_char_p, c_size_t, c_int32, c_int32, c_float, c_uint32]),
    "bk_font_measure": (c_int32, [_P, c_char_p, c_size_t, c_float, POINTER(c_int32), POINTER(c_int32)]),
    "bk_display_open": (_P, [c_uint32, c_uint32, c_char_p]),
    "bk_display_close": (None, [_P]),
    "bk_display_surface": (_P, [_P]),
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
}
_I32_MIN, _I32_MAX = -(2**31), 2**31 - 1


class BrightkilnError(RuntimeError):
    """Raised when the native library reports a failure."""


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
        detail = _last_error() if code in (-3, -4, -6) else ""
        raise BrightkilnError(f"{msg}: {detail}" if detail else msg)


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


class Surface:
    """A block of RGBA8 pixels. `Surface((w, h))` allocates; use `image.load` for files."""

    def __init__(self, size):
        w, h = _size(size)
        self._h = _L.bk_surface_new(w, h)
        self._owned = True
        if not self._h:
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

    def __del__(self):
        h, self._h = getattr(self, "_h", None), None
        if h and getattr(self, "_owned", False):
            _L.bk_surface_free(h)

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

    def _font_draw(self, font, text, x, y, px, c):
        _check(_L.bk_font_draw(font._h, self._handle, text, len(text), x, y, px, c))

    def get_size(self):
        """(width, height) in pixels."""
        return (_L.bk_surface_width(self._handle), _L.bk_surface_height(self._handle))

    def get_width(self):
        """Width in pixels."""
        return self.get_size()[0]

    def get_height(self):
        """Height in pixels."""
        return self.get_size()[1]

    def fill(self, color):
        """Set every pixel to `color`, replacing what was there (alpha included)."""
        _check(_L.bk_surface_fill(self._handle, _rgba(color)))

    def blit(self, src, dest=(0, 0)):
        """Draw `src` (a Surface) onto this one with its top-left corner at `dest`, blending its alpha over what is there. Anything outside is clipped. A surface cannot be blitted onto itself; use `copy()` first."""
        if not isinstance(src, Surface):
            raise TypeError("src must be a Surface")
        if src._handle == self._handle:
            raise ValueError("cannot blit a surface onto itself; use copy() first")
        x, y = _pt(dest, "dest")
        _check(_L.bk_blit(self._handle, src._handle, x, y))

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


class image:
    @staticmethod
    def frombytes(data, size):
        """Build a Surface from raw RGBA bytes (len must be w*h*4)."""
        w, h = _size(size)
        data = bytes(data)
        handle = _L.bk_surface_from_rgba(w, h, data, len(data))
        if not handle:
            raise ValueError("data length does not match size, or size too large")
        return Surface._adopt(handle)

    @staticmethod
    def loads(data):
        """Decode PNG or JPEG bytes into a Surface. Raises ValueError if they cannot be decoded."""
        data = bytes(data)
        handle = _L.bk_surface_load(data, len(data))
        if not handle:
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
    """A TrueType/OpenType font. `Font(path)` or `Font(data=bytes)`; sizes are in pixels."""

    def __init__(self, path=None, *, data=None):
        if (path is None) == (data is None):
            raise TypeError("pass exactly one of path or data=")
        if data is None:
            with open(path, "rb") as f:
                data = f.read()
        data = bytes(data)
        self._h = _L.bk_font_load(data, len(data))
        if not self._h:
            raise ValueError("not a valid font file")

    def __del__(self):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _L.bk_font_free(h)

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

# Modifier keys, as bits of `Event.mods` and the result of `key.get_mods()`. SUPER is the Command key on macOS
# and the Windows key elsewhere.
KMOD_NONE, KMOD_SHIFT, KMOD_CTRL, KMOD_ALT, KMOD_SUPER = 0, 1, 2, 4, 8

# Mouse buttons, as `Event.button` reports them.
BUTTON_LEFT, BUTTON_MIDDLE, BUTTON_RIGHT, BUTTON_BACK, BUTTON_FORWARD = 1, 2, 3, 4, 5

# Cursor grab modes for `mouse.set_grab`.
GRAB_NONE, GRAB_CONFINED, GRAB_LOCKED = 0, 1, 2

# Scroll distances reported in pixels (touchpads) are divided by this to express them in lines.
WHEEL_PIXELS_PER_LINE = 20.0

from .keys import *  # noqa: E402,F401,F403 - the K_* constants and KEY_NAMES, generated from the library's key table
from .keys import KEY_NAMES  # noqa: E402


class _CEvent(ctypes.Structure):
    _fields_ = [
        ("kind", c_uint32), ("a", c_int32), ("b", c_int32), ("c", c_int32), ("d", c_int32), ("mods", c_uint32),
        ("fx", ctypes.c_float), ("fy", ctypes.c_float), ("text", ctypes.c_char * 512),
    ]


class _CPointer(ctypes.Structure):
    _fields_ = [
        ("x", c_int32), ("y", c_int32), ("buttons", c_uint32), ("mods", c_uint32),
        ("focused", ctypes.c_bool), ("inside", ctypes.c_bool),
    ]


# Input state and control functions exist once for each kind of window (software and GPU).
_INPUT_SIGS = {
    "key_down": (c_int32, [c_void_p, c_int32]),
    "pressed_keys": (ctypes.c_size_t, [c_void_p, POINTER(c_int32), ctypes.c_size_t]),
    "pointer_state": (c_int32, [c_void_p, POINTER(_CPointer)]),
    "set_key_repeat": (c_int32, [c_void_p, c_int32]),
    "set_cursor_visible": (c_int32, [c_void_p, c_int32]),
    "set_cursor_grab": (c_int32, [c_void_p, c_uint32]),
}
for _prefix in ("bk_display_", "bk_gpu_window_"):
    for _name, (_res, _args) in _INPUT_SIGS.items():
        _fn = getattr(_L, _prefix + _name, None)
        if _fn is not None:
            _fn.restype, _fn.argtypes = _res, _args

# The window that the `key` and `mouse` functions talk to: (function prefix, handle getter, owner). There is one
# window at a time; opening a window registers it, closing it forgets it.
_current = [None]


def _register_window(prefix, get_handle, owner):
    _current[0] = (prefix, get_handle, owner)


def _forget_window(owner):
    if _current[0] is not None and _current[0][2] is owner:
        _current[0] = None


def _input_target():
    target = _current[0]
    handle = target[1]() if target else None
    if not handle:
        raise RuntimeError("no window is open: call display.set_mode() or open a gpu.Window first")
    return target[0], handle


def _pointer():
    prefix, handle = _input_target()
    state = _CPointer()
    _check(getattr(_L, prefix + "pointer_state")(handle, ctypes.byref(state)))
    return state


_EVENT_CB = ctypes.CFUNCTYPE(c_int32, c_void_p, POINTER(_CEvent))
_FRAME_CB = ctypes.CFUNCTYPE(c_int32, c_void_p, c_void_p)
if hasattr(_L, "bk_display_run"):
    _L.bk_display_run.restype = c_int32
    _L.bk_display_run.argtypes = [c_void_p, _EVENT_CB, _FRAME_CB, c_void_p, c_uint32]


class Event:
    """An input event from `event.get()` (or a gpu.Window's `events()`).

    `type` says what happened; the other attributes are filled in for the types they belong to and are None
    otherwise. See the reference for which type has which."""

    __slots__ = ("type", "key", "pos", "button", "size", "mods", "text", "rel", "wheel", "precise", "repeat", "scancode", "path")

    def __init__(self, type, **kw):
        self.type = type
        for k in self.__slots__[1:]:
            setattr(self, k, kw.get(k))

    def __repr__(self):
        d = {k: getattr(self, k) for k in self.__slots__[1:] if getattr(self, k) is not None}
        return f"<Event {self.type} {d}>"


def _convert(e):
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
    if t == DROPFILE:
        return Event(t, path=e.text.decode("utf-8", "replace"), mods=mods)
    if t == VIDEORESIZE:
        return Event(t, size=(e.a, e.b), mods=mods)
    return Event(t, mods=mods)


def _run_loop(native_run, handle, target, on_frame, on_event, fps):
    """Shared by `display.run` and `gpu.Window.run`: adapt Python callbacks to the native main loop.

    A callback that returns False stops the loop. An exception in a callback stops it too and is re-raised
    here, once the window system has been left cleanly."""
    if isinstance(fps, bool) or not isinstance(fps, int) or fps < 0:
        raise ValueError("fps must be an integer >= 0 (0 means as fast as the display allows)")
    if not callable(on_frame):
        raise TypeError("on_frame must be callable")
    if on_event is not None and not callable(on_event):
        raise TypeError("on_event must be callable or None")
    errors = []

    def on_native_event(_user, raw):
        try:
            e = _convert(raw.contents)
            if on_event is None:
                return 0 if e.type == QUIT else 1
            return 0 if on_event(e) is False else 1
        except BaseException as exc:  # noqa: BLE001 - must not unwind into native code
            errors.append(exc)
            return 0

    def on_native_frame(_user, _window):
        try:
            return 0 if on_frame(target) is False else 1
        except BaseException as exc:  # noqa: BLE001
            errors.append(exc)
            return 0

    ev_cb, fr_cb = _EVENT_CB(on_native_event), _FRAME_CB(on_native_frame)  # kept alive for the whole call
    code = native_run(handle, ev_cb, fr_cb, None, fps)
    if errors:
        raise errors[0]
    _check(code)


class _Display:
    def __init__(self):
        self._h = None
        self._surf = None

    def set_mode(self, size, caption="brightkiln"):
        """Open a window with a drawing surface of `size` and return that Surface. There is one window at a time: calling it again replaces the first. Raises RuntimeError if no window can be opened."""
        w, h = _size(size)
        if not hasattr(_L, "bk_display_open"):
            raise RuntimeError("this build of libbrightkiln has no window support")
        self.quit()
        self._h = _L.bk_display_open(w, h, str(caption).encode())
        if not self._h:
            raise RuntimeError("could not open a window (is a display available?)")
        self._surf = Surface._borrow(_L.bk_display_surface(self._h))
        _register_window("bk_display_", lambda: display._h, self)
        return self._surf

    def get_surface(self):
        """The window's drawing surface (None before `set_mode`)."""
        return self._surf

    def set_size(self, size):
        """Ask for the window to be resized (logical pixels). The window system may decline; the surface
        keeps its size and is scaled to fit."""
        w, h = _size(size)
        _check(_L.bk_display_set_size(self._need(), w, h))

    def run(self, on_frame, on_event=None, fps=60):
        """Run a callback-driven main loop instead of polling.

        `on_frame(surface)` is called whenever a frame is due: draw on `surface`; the loop presents it. Return
        False to stop. `on_event(event)` gets input events; return False to stop (by default the loop stops
        when the window is closed). `fps=0` runs as fast as possible. Frames keep coming while the window is
        being resized, which polling cannot do on macOS. Call from the main thread; do not call `flip()`."""
        if not hasattr(_L, "bk_display_run"):
            raise RuntimeError("this build of libbrightkiln has no window support")
        _run_loop(_L.bk_display_run, self._need(), self._surf, on_frame, on_event, fps)

    def _need(self):
        if not self._h:
            raise RuntimeError("call display.set_mode() first")
        return self._h

    def flip(self):
        """Show what you have drawn on the window's surface. Call it once per frame (not needed inside `run()`)."""
        _check(_L.bk_display_flip(self._need()))

    update = flip

    def set_caption(self, title):
        """Change the window's title."""
        _check(_L.bk_display_set_title(self._need(), str(title).encode()))

    def quit(self):
        """Close the window. Its surface becomes unusable."""
        if self._surf is not None:
            self._surf._h = None  # invalidate: the native framebuffer dies with the display
        if self._h:
            _L.bk_display_close(self._h)
        self._h = self._surf = None
        _forget_window(self)

    def has_focus(self):
        """True while the window has the keyboard focus (as of the last event you were given)."""
        return bool(_pointer().focused)


display = _Display()


class event:
    @staticmethod
    def get():
        """Drain and return all pending events."""
        out, raw, h = [], _CEvent(), display._need()
        while _L.bk_display_poll(h, ctypes.byref(raw)) == 1:
            out.append(_convert(raw))
        return out


class key:
    """Keyboard state. It reflects the events you have been given, so call `event.get()` (or run a `run()`
    loop) every frame; it describes the window opened last."""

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
        n = fn(handle, None, 0)
        buf = (c_int32 * max(n, 1))()
        got = min(n, fn(handle, buf, n))
        return frozenset(buf[:got])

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
    (or run a `run()` loop) every frame; it describes the window opened last. Positions are in the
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
    def set_grab(mode):
        """Grab the cursor: `GRAB_NONE` (or False), `GRAB_CONFINED` (or True: it cannot leave the window) or
        `GRAB_LOCKED` (it stays put and you read `Event.rel`). Not every platform supports every mode; an
        unsupported one raises BrightkilnError."""
        mode = int(mode)
        if mode not in (GRAB_NONE, GRAB_CONFINED, GRAB_LOCKED):
            raise ValueError("mode must be GRAB_NONE, GRAB_CONFINED or GRAB_LOCKED")
        prefix, handle = _input_target()
        _check(getattr(_L, prefix + "set_cursor_grab")(handle, mode))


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


from . import gpu  # noqa: E402  (needs the helpers above)

__all__ = [
    "Surface", "Font", "BrightkilnError", "draw", "image", "gpu", "display", "event", "Event", "Clock", "key", "mouse",
    "QUIT", "KEYDOWN", "KEYUP", "MOUSEMOTION", "MOUSEBUTTONDOWN", "MOUSEBUTTONUP", "VIDEORESIZE", "MOUSEWHEEL",
    "MOUSEENTER", "MOUSELEAVE", "FOCUSGAINED", "FOCUSLOST", "TEXTINPUT", "DROPFILE",
    "KMOD_NONE", "KMOD_SHIFT", "KMOD_CTRL", "KMOD_ALT", "KMOD_SUPER",
    "BUTTON_LEFT", "BUTTON_MIDDLE", "BUTTON_RIGHT", "BUTTON_BACK", "BUTTON_FORWARD",
    "GRAB_NONE", "GRAB_CONFINED", "GRAB_LOCKED", "WHEEL_PIXELS_PER_LINE", "KEY_NAMES",
]

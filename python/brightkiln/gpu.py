"""GPU rendering through wgpu: Metal on macOS, Vulkan on Linux, DirectX 12 on Windows.

Needs a libbrightkiln built with GPU support: ``cargo build --release --features gpu``.

A `Canvas` is a drawing surface on the GPU. The ordinary ``brightkiln.draw`` functions work on it exactly
as they do on a software `Surface`, and produce the same pixels::

    import brightkiln as bk

    win = bk.gpu.Window((800, 600), "demo")
    while True:
        for e in win.events():
            ...
        win.canvas.clear((16, 18, 28))
        bk.draw.circle(win.canvas, (240, 170, 60), (400, 300), 40)
        win.flip()

Headless use (no window), e.g. to render to an image::

    canvas = bk.gpu.Canvas((256, 256))
    bk.draw.polygon(canvas, (80, 200, 140), [(10, 10), (240, 40), (120, 230)])
    bk.image.save(canvas.read(), "out.png")
"""
import atexit
import ctypes
import weakref
from ctypes import POINTER, c_char_p, c_float, c_int32, c_size_t, c_uint32, c_void_p

from . import (
    timer,
    _forget_window,
    _register_window,
    BrightkilnError,
    Event,
    Surface,
    _CEvent,
    _EVENT_CB,
    _FRAME_CB,
    _L,
    _blit_args,
    _check,
    _check_window,
    _clip_out,
    _list_out,
    _made,
    _text_out,
    _convert,
    _i,
    _last_error,
    _pt,
    _rect4,
    _rgba,
    _run_loop,
    _size,
    _window_options,
    _WindowControls,
    _choice,
    _DEF_FOLLOW,
    _DEF_HIGH_DPI,
    _DEF_RESIZABLE,
    _DEF_WINDOW_MODE,
    _DEF_VSYNC,
    VsyncMode,
)

_P = c_void_p
_sig = {
    "bk_gpu_context_new": (c_int32, [POINTER(_P)]),
    "bk_gpu_context_free": (c_int32, [_P]),
    "bk_gpu_context_live_handles": (c_size_t, []),
    "bk_gpu_context_adapter_name": (c_int32, [_P, c_void_p, c_size_t, POINTER(c_size_t)]),
    "bk_gpu_canvas_new": (c_int32, [_P, c_uint32, c_uint32, POINTER(_P)]),
    "bk_gpu_canvas_free": (c_int32, [_P]),
    "bk_gpu_canvas_live_handles": (c_size_t, []),
    "bk_gpu_canvas_width": (c_uint32, [_P]),
    "bk_gpu_canvas_height": (c_uint32, [_P]),
    "bk_gpu_canvas_clear": (c_int32, [_P, c_uint32]),
    "bk_gpu_canvas_flush": (c_int32, [_P]),
    "bk_gpu_canvas_read": (c_int32, [_P, POINTER(_P)]),
    "bk_gpu_fill_rect": (c_int32, [_P] + [c_int32] * 4 + [c_uint32]),
    "bk_gpu_rect_outline": (c_int32, [_P] + [c_int32] * 5 + [c_uint32]),
    "bk_gpu_line": (c_int32, [_P] + [c_int32] * 4 + [c_uint32]),
    "bk_gpu_line_thick": (c_int32, [_P] + [c_int32] * 4 + [ctypes.c_float, c_uint32]),
    "bk_gpu_fill_circle": (c_int32, [_P] + [c_int32] * 3 + [c_uint32]),
    "bk_gpu_circle_outline": (c_int32, [_P] + [c_int32] * 3 + [c_uint32]),
    "bk_gpu_fill_polygon": (c_int32, [_P, POINTER(c_int32), c_size_t, c_uint32]),
    "bk_gpu_smooth_polygon": (c_int32, [_P, POINTER(c_float), c_size_t, c_uint32]),
    "bk_gpu_smooth_line": (c_int32, [_P, POINTER(c_float), c_size_t, c_int32, c_float, c_uint32]),
    "bk_gpu_smooth_ellipse": (c_int32, [_P, c_float, c_float, c_float, c_float, c_uint32]),
    "bk_gpu_font_draw": (c_int32, [_P, _P, c_char_p, c_size_t, c_int32, c_int32, ctypes.c_float, c_uint32]),
    "bk_gpu_image_new": (c_int32, [_P, _P, POINTER(_P)]),
    "bk_gpu_image_free": (c_int32, [_P]),
    "bk_gpu_image_live_handles": (c_size_t, []),
    "bk_gpu_image_width": (c_uint32, [_P]),
    "bk_gpu_image_height": (c_uint32, [_P]),
    "bk_gpu_blit": (c_int32, [_P, _P, c_int32, c_int32]),
    "bk_gpu_canvas_to_image": (c_int32, [_P, POINTER(_P)]),
    "bk_gpu_canvas_blit_ex": (c_int32, [_P, _P, ctypes.c_float, ctypes.c_float, c_void_p]),
    "bk_gpu_canvas_set_clip": (c_int32, [_P, c_int32, c_int32, c_int32, c_int32]),
    "bk_gpu_canvas_reset_clip": (c_int32, [_P]),
    "bk_gpu_canvas_clip": (c_int32, [_P] + [POINTER(c_int32)] * 4),
    "bk_gpu_window_open": (c_int32, [c_uint32, c_uint32, c_char_p, POINTER(_P)]),
    "bk_gpu_window_close": (c_int32, [_P]),
    "bk_gpu_window_live_handles": (c_size_t, []),
    "bk_gpu_window_canvas": (c_int32, [_P, POINTER(_P)]),
    "bk_gpu_window_image_new": (c_int32, [_P, _P, POINTER(_P)]),
    "bk_gpu_window_flip": (c_int32, [_P]),
    "bk_gpu_window_poll": (c_int32, [_P, _P]),
    "bk_gpu_window_set_title": (c_int32, [_P, c_char_p]),
    "bk_gpu_window_adapter_name": (c_int32, [_P, c_void_p, c_size_t, POINTER(c_size_t)]),
    "bk_gpu_window_set_size": (c_int32, [_P, c_uint32, c_uint32]),
    "bk_gpu_window_context": (c_int32, [_P, POINTER(_P)]),
    "bk_gpu_window_vsync": (c_int32, [_P]),
    "bk_gpu_window_set_vsync": (c_int32, [_P, c_uint32]),
    "bk_gpu_window_vsync_modes": (c_int32, [_P, POINTER(c_uint32), c_size_t, POINTER(c_size_t)]),
    "bk_gpu_canvas_resize": (c_int32, [_P, c_uint32, c_uint32]),
}

VSYNC_FIFO, VSYNC_MAILBOX, VSYNC_IMMEDIATE = VsyncMode
for _n, (_r, _a) in _sig.items():
    try:
        _f = getattr(_L, _n)
    except AttributeError:  # this build has no GPU (or no window) support
        continue
    _f.restype, _f.argtypes = _r, _a

# Bound now so destructors keep working while the interpreter shuts down and module globals are cleared.
_context_free = getattr(_L, "bk_gpu_context_free", None)
_canvas_free = getattr(_L, "bk_gpu_canvas_free", None)
_image_free = getattr(_L, "bk_gpu_image_free", None)
_window_close = getattr(_L, "bk_gpu_window_close", None)

if hasattr(_L, "bk_gpu_window_run"):
    _L.bk_gpu_window_run.restype = c_int32
    _L.bk_gpu_window_run.argtypes = [_P, _EVENT_CB, _FRAME_CB, c_void_p, c_uint32]

HAS_GPU = hasattr(_L, "bk_gpu_context_new")
HAS_WINDOW = hasattr(_L, "bk_gpu_window_open")

_NO_GPU = "this build of libbrightkiln has no GPU support; rebuild it with `cargo build --release --features gpu`"
_NO_WINDOW = "this build of libbrightkiln has no GPU window support (it needs the `gpu` and `window` features)"


def _require():
    if not HAS_GPU:
        raise RuntimeError(_NO_GPU)


def _fail(what):
    """The exception for a native constructor that returned null, with the library's explanation."""
    detail = _last_error()
    return BrightkilnError(f"{what}: {detail}" if detail else what)


def _name(fn, handle):
    return _text_out(lambda buf, cap, n: fn(handle, buf, cap, n)).decode("utf-8", "replace")


class Context:
    """A GPU device. Canvases and images belong to one context, and can only be used together."""

    def __init__(self):
        _require()
        code, self._h = _made(_L.bk_gpu_context_new)
        if code:
            raise _fail("could not create a GPU context")

    @classmethod
    def _adopt(cls, handle):
        self = cls.__new__(cls)
        self._h = handle
        return self

    def __del__(self):
        self.close()

    def close(self, _free=_context_free):
        """Release this handle. Canvases and images made from it keep working."""
        h, self._h = getattr(self, "_h", None), None
        if h and _free:
            _free(h)

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("GPU context is closed")
        return self._h

    @property
    def adapter(self):
        """Description of the GPU in use, e.g. 'Apple M4 Pro (Metal, IntegratedGpu)'."""
        return _name(_L.bk_gpu_context_adapter_name, self._handle)

    def canvas(self, size):
        """A new offscreen Canvas of `size` on this context."""
        return Canvas(size, self)

    def image(self, surface):
        """Upload a Surface to the GPU as an Image on this context."""
        return Image(surface, self)


_default = None


def default_context():
    """The shared headless context used when you do not pass one."""
    global _default
    if _default is None:
        _default = Context()
    return _default


@atexit.register
def _release_default_context():
    global _default
    if _default is not None:
        _default.close()
        _default = None


def is_available():
    """True if this build has GPU support and a GPU (or software fallback) can be opened."""
    if not HAS_GPU:
        return False
    try:
        default_context()
        return True
    except (BrightkilnError, RuntimeError):
        return False


class Canvas:
    """A GPU drawing surface. Use ``brightkiln.draw.*`` on it, then `read()` it back or `flip()` its window."""

    def __init__(self, size, context=None):
        _require()
        ctx = context if context is not None else default_context()
        w, h = _size(size)
        self._owned, self._owner, self._ctx = True, None, ctx
        code, self._h = _made(_L.bk_gpu_canvas_new, ctx._handle, w, h)
        if code:
            raise _fail(f"could not create a {w}x{h} GPU canvas")

    @classmethod
    def _borrow(cls, handle, owner):
        """Wrap a canvas owned by a window; never freed here, and invalid once the window closes."""
        self = cls.__new__(cls)
        self._h, self._owned, self._owner, self._ctx = handle, False, owner, None
        return self

    def __del__(self, _free=_canvas_free):
        h, self._h = getattr(self, "_h", None), None
        if h and _free and getattr(self, "_owned", False):
            _free(h)

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("canvas is closed (its window was closed)")
        return self._h

    @property
    def context(self):
        """The `Context` this canvas belongs to (for a window's canvas, the window's context)."""
        return self._ctx if self._ctx is not None else self._owner.context

    def get_size(self):
        """(width, height) in pixels."""
        return (_L.bk_gpu_canvas_width(self._handle), _L.bk_gpu_canvas_height(self._handle))

    def get_width(self):
        """Width in pixels."""
        return self.get_size()[0]

    def get_height(self):
        """Height in pixels."""
        return self.get_size()[1]

    def clear(self, color):
        """Fill the whole canvas (or only its clip, if it has one) with `color`, replacing what was there."""
        _check(_L.bk_gpu_canvas_clear(self._handle, _rgba(color)))

    fill = clear

    def blit(self, image, dest=(0, 0), area=None, *, scale=None, angle=None, flip=None, pivot=None, alpha=None, tint=None,
             blend=None):
        """Draw a gpu.Image with its top-left corner at `dest`, blending its alpha. The image must come from the same context as the canvas (BrightkilnError otherwise).

        With any of the keywords, `dest` may be fractional and the image is transformed (nearest-pixel
        sampling, the same pixels on a GPU `Canvas`): `area` (x, y, width, height) draws only that part of it;
        `pivot` is the point of the drawn part, in its pixels, placed at `dest` and turned about (default its top-left
        corner; `'center'` for the middle); `scale` is a number or an (x, y) pair (scales outside 1/1024..1024 draw
        nothing); `angle` turns it that many degrees clockwise; `flip` is a (flip_x, flip_y) pair of bools; `alpha`
        (0..255) fades it; `tint` (r, g, b[, a]) multiplies every pixel, alpha included (white leaves it unchanged);
        `blend` is 'alpha' (the default) or 'add' (colour times alpha added to what is there, for glows)."""
        if not isinstance(image, Image):
            raise TypeError("blit needs a gpu.Image; make one with context.image(surface) or window.image(surface)")
        if all(v is None for v in (area, scale, angle, flip, pivot, alpha, tint, blend)):
            x, y = _pt(dest, "dest")
            _check(_L.bk_gpu_blit(self._handle, image._handle, x, y))
            return
        x, y, o = _blit_args(image.get_size(), dest, area, scale, angle, flip, pivot, alpha, tint, blend)
        _check(_L.bk_gpu_canvas_blit_ex(self._handle, image._handle, x, y, ctypes.byref(o)))

    def draw_tiles(self, layer, tileset, camera):
        """Draw the cells of `layer` (a `tiles.TileLayer`) that `camera` (a `camera.Camera`) can see, from `tileset`
        (a `tiles.TileSet` made from a gpu.Image of this canvas's context; BrightkilnError otherwise), inside the
        camera's viewport and this canvas's clip: the same pixels as `Surface.draw_tiles`, in one batch per layer."""
        from . import tiles

        tiles._draw(self, layer, tileset, camera)

    def draw_particles(self, particles, style=None, camera=None):
        """Draw particles as `Surface.draw_particles` does (the same pixels, within 2 per channel), in one batch; the
        style's image must be a gpu.Image of this canvas's context (BrightkilnError otherwise)."""
        from . import particles as _particles

        _particles._draw(self, particles, style, camera)

    def resize(self, size):
        """Change the canvas's size, like `Surface.resize`: pixels in both sizes keep their place at the top left,
        new pixels are transparent and the clip is lifted. Raises ValueError for a size the GPU cannot make (the
        canvas is unchanged). A following window canvas takes the window's size again at the next
        `VIDEORESIZE`."""
        w, h = _size(size)
        r = _L.bk_gpu_canvas_resize(self._handle, w, h)
        if r == -4:
            raise ValueError(_last_error())
        _check(r)

    def set_clip(self, rect=None):
        """Limit all drawing on this canvas (clear, draw.*, blits, text) to `rect` (x, y, width, height), cut to the canvas; `None` removes the limit. Reading back is not limited."""
        if rect is None:
            _check(_L.bk_gpu_canvas_reset_clip(self._handle))
        else:
            _check(_L.bk_gpu_canvas_set_clip(self._handle, *_rect4(rect)))

    def get_clip(self):
        """The clip rectangle as (x, y, width, height): the whole canvas when there is none."""
        return _clip_out(_L.bk_gpu_canvas_clip, self._handle)

    def flush(self):
        """Send queued drawing to the GPU (read() and Window.flip() do this for you)."""
        _check(_L.bk_gpu_canvas_flush(self._handle))

    def read(self):
        """Copy the canvas into a new software `Surface`."""
        code, h = _made(_L.bk_gpu_canvas_read, self._handle)
        if code:
            raise _fail("could not read the canvas back")
        return Surface._adopt(h)

    def to_image(self):
        """Copy the canvas, as it is now, into a new `Image` on its context (render to texture). The copy stays on
        the GPU, so it is much cheaper than ``read()`` and draws exactly the same pixels. Drawing on the canvas
        afterwards does not change the image, and the image may be drawn onto this canvas too."""
        code, h = _made(_L.bk_gpu_canvas_to_image, self._handle)
        if code:
            raise _fail("could not copy the canvas into an image")
        return Image._adopt(h, self._ctx if self._ctx is not None else self._owner)

    def get_at(self, pos):
        """One pixel. This reads the whole canvas back, so use `read()` when you need many."""
        return self.read().get_at(pos)

    def to_bytes(self):
        """The canvas as raw RGBA bytes (reads the whole canvas back, like `read()`)."""
        return self.read().to_bytes()

    # Primitive hooks used by brightkiln.draw.* (a Surface provides the same set).
    def _rect(self, x, y, w, h, c):
        _check(_L.bk_gpu_fill_rect(self._handle, x, y, w, h, c))

    def _rect_outline(self, x, y, w, h, t, c):
        _check(_L.bk_gpu_rect_outline(self._handle, x, y, w, h, t, c))

    def _line(self, x0, y0, x1, y1, c):
        _check(_L.bk_gpu_line(self._handle, x0, y0, x1, y1, c))

    def _line_thick(self, x0, y0, x1, y1, width, c):
        _check(_L.bk_gpu_line_thick(self._handle, x0, y0, x1, y1, float(width), c))

    def _circle(self, cx, cy, r, c):
        _check(_L.bk_gpu_fill_circle(self._handle, cx, cy, r, c))

    def _circle_outline(self, cx, cy, r, c):
        _check(_L.bk_gpu_circle_outline(self._handle, cx, cy, r, c))

    def _polygon(self, flat, n, c):
        _check(_L.bk_gpu_fill_polygon(self._handle, flat, n, c))

    def _smooth_polygon(self, flat, n, c):
        _check(_L.bk_gpu_smooth_polygon(self._handle, flat, n, c))

    def _smooth_line(self, flat, n, closed, width, c):
        _check(_L.bk_gpu_smooth_line(self._handle, flat, n, closed, width, c))

    def _smooth_ellipse(self, x, y, w, h, c):
        _check(_L.bk_gpu_smooth_ellipse(self._handle, x, y, w, h, c))

    def _font_draw(self, font, text, x, y, px, c):
        _check(_L.bk_gpu_font_draw(self._handle, font._h, text, len(text), x, y, px, c))


class Image:
    """A picture uploaded to the GPU, for drawing onto a `Canvas` of the same context with `Canvas.blit`."""

    def __init__(self, surface, context=None):
        _require()
        if not isinstance(surface, Surface):
            raise TypeError("an Image is made from a Surface")
        ctx = context if context is not None else default_context()
        self._owner = ctx
        code, self._h = _made(_L.bk_gpu_image_new, ctx._handle, surface._handle)
        if code:
            raise _fail("could not upload the image")

    @classmethod
    def _adopt(cls, handle, owner):
        self = cls.__new__(cls)
        self._h, self._owner = handle, owner
        return self

    def __del__(self, _free=_image_free):
        h, self._h = getattr(self, "_h", None), None
        if h and _free:
            _free(h)

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("image is closed")
        return self._h

    def get_size(self):
        """(width, height) in pixels."""
        return (_L.bk_gpu_image_width(self._handle), _L.bk_gpu_image_height(self._handle))


class Window(_WindowControls):
    """A window showing a GPU canvas. Open it on the main thread; any number of windows (software and GPU) can be
    open at once, each with its own events (`events()`), key and pointer state, canvas and `flip()`.

    The keywords are those of `display.set_mode`, plus `vsync` (``"fifo"``, ``"mailbox"`` or ``"immediate"``, or
    `VSYNC_FIFO`, ... ; see `set_vsync`). By default the canvas keeps the size you gave here and is scaled to fit
    the window; with `follow=True` it takes the window's size whenever the window is resized (a `VIDEORESIZE`
    event says so), in screen pixels with `high_dpi=True`. The `canvas` object stays the same throughout.

    `context` picks the GPU device: None (the default) shares the context of the first open GPU window that can
    present to this one, so images and canvases work in both (if none can, the window gets its own); a `Context`
    uses exactly that one (pass a fresh `Context()` for a device of its own) and raises BrightkilnError if it
    cannot present to this window. Raises ValueError for a bad size, limits or mode. Close it with `close()` or a
    ``with`` block."""

    _pfx = "bk_gpu_window_"

    def __init__(self, size, caption="brightkiln", *, follow=_DEF_FOLLOW, high_dpi=_DEF_HIGH_DPI,
                 resizable=_DEF_RESIZABLE, min_size=None, max_size=None, window_mode=_DEF_WINDOW_MODE,
                 vsync=_DEF_VSYNC, context=None):
        _require()
        if context is not None and not isinstance(context, Context):
            raise TypeError("context must be a gpu.Context or None")
        if not HAS_WINDOW:
            raise RuntimeError(_NO_WINDOW)
        opts, self._min, self._max = _window_options(size, follow, high_dpi, resizable, min_size, max_size,
                                                     window_mode, vsync)
        title = str(caption).encode()
        if context is None:
            code, self._h = _made(_L.bk_gpu_window_open_ex, ctypes.byref(opts), title, len(title))
        else:
            code, self._h = _made(_L.bk_gpu_window_open_shared, ctypes.byref(opts), title, len(title),
                                  context._handle)
        if code:
            raise _fail("could not open a GPU window (is a display available?)")
        code, c = _made(_L.bk_gpu_window_canvas, self._h)
        _check_window(code)
        self.canvas = Canvas._borrow(c, self)
        _register_window("bk_gpu_window_", lambda ref=weakref.ref(self): getattr(ref(), "_h", None), self)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        self.close()

    def _frame_target(self):
        return self.canvas

    def close(self, _close=_window_close, _forget=_forget_window):
        """Close the window. Its canvas becomes unusable; images made from it keep working. Closing it from a
        callback of its own `run()` loop stops that loop; the window closes when `run()` returns."""
        if self._in_run:
            self._close_requested = True
            return
        canvas = getattr(self, "canvas", None)
        if canvas is not None:
            canvas._h = None
        h, self._h = getattr(self, "_h", None), None
        _forget(self)
        if h and _close:
            _close(h)

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("window is closed")
        return self._h

    def _need(self):
        return self._handle

    def get_vsync(self):
        """How frames are presented now, a `VsyncMode` (``VsyncMode.FIFO``: equal to `VSYNC_FIFO`, its `str`
        ``"fifo"``)."""
        m = _L.bk_gpu_window_vsync(self._handle)
        if m < 0:
            _check_window(m)
        return VsyncMode._out(m)

    def set_vsync(self, mode):
        """Choose how frames are presented: `VSYNC_FIFO` waits for the display's refresh (never tears; always
        available), `VSYNC_MAILBOX` waits too but replaces a waiting frame with a newer one, `VSYNC_IMMEDIATE`
        presents at once (least delay; may tear). A mode the system lacks falls back to `VSYNC_FIFO`. `mode` is
        the word (``"fifo"``, ``"mailbox"``, ``"immediate"``), a `VsyncMode` or its number. Returns the mode now in
        use, a `VsyncMode`."""
        mode = _choice(VsyncMode._arg(mode, "vsync"), "vsync", VSYNC_IMMEDIATE)
        m = _L.bk_gpu_window_set_vsync(self._handle, mode)
        if m < 0:
            _check_window(m)
        return VsyncMode._out(m)

    def get_vsync_modes(self):
        """The vsync modes this window's system offers (`VsyncMode`s), in number order (always including
        `VSYNC_FIFO`)."""
        h = self._handle
        got = _list_out(lambda buf, cap, n: _L.bk_gpu_window_vsync_modes(h, buf, cap, n), c_uint32)
        return [VsyncMode._out(m) for m in got]

    @property
    def adapter(self):
        """Description of the GPU this window uses, e.g. 'Apple M4 Pro (Metal, IntegratedGpu)'."""
        return _name(_L.bk_gpu_window_adapter_name, self._handle)

    @property
    def context(self):
        """The window's GPU `Context`: offscreen canvases made on it (``window.context.canvas(size)``) can be
        turned into images with `Canvas.to_image` and drawn onto the window's canvas."""
        if getattr(self, "_context", None) is None:
            code, h = _made(_L.bk_gpu_window_context, self._handle)
            if code:
                raise _fail("could not get the window's GPU context")
            self._context = Context._adopt(h)
        return self._context

    def image(self, surface):
        """Upload a software Surface as an Image for this window's canvas."""
        if not isinstance(surface, Surface):
            raise TypeError("an Image is made from a Surface")
        code, h = _made(_L.bk_gpu_window_image_new, self._handle, surface._handle)
        if code:
            raise _fail("could not upload the image")
        return Image._adopt(h, self)

    def flip(self):
        """Present the canvas (with `VSYNC_FIFO`, the default, it waits for the display's refresh)."""
        _check_window(_L.bk_gpu_window_flip(self._handle))

    def events(self):
        """This window's pending input events, as a list of `brightkiln.Event` (each with `window` set to this
        window's id). When its queue is empty, the window system is checked once, which also queues other windows'
        events."""
        out, raw, h = [], _CEvent(), self._handle
        while _L.bk_gpu_window_poll(h, ctypes.byref(raw)) == 1:
            out.append(_convert(raw))
        timer.update()  # timers that are due run here, on your thread
        out.extend(timer.take_events())
        return out

    def set_caption(self, title):
        """Change the window's title."""
        _check_window(_L.bk_gpu_window_set_title(self._handle, str(title).encode()))

    def set_size(self, size):
        """Ask for the window to be resized (logical pixels). The window system may decline. A fixed canvas
        keeps its size and is scaled to fit; a following one takes the new size (see `set_follow`)."""
        w, h = _size(size)
        _check_window(_L.bk_gpu_window_set_size(self._handle, w, h))

    def run(self, on_frame, on_event=None, fps=0):
        """Run a callback-driven main loop instead of polling.

        `on_frame(canvas)` is called whenever a frame is due: draw on `canvas`; the loop presents it. Return
        False to stop. `on_event(event)` gets input events; return False to stop (by default the loop stops
        when the window is closed). `fps=0` is paced by vsync. Frames keep coming while the window is being
        resized, which polling cannot do on macOS. Call from the main thread (`flip()` does nothing inside the
        loop). Windows with a frame callback (`set_on_frame`, software ones too) are drawn by the loop as well;
        see `display.run`::

            def frame(canvas):
                canvas.clear((16, 18, 28))
                bk.draw.circle(canvas, (240, 170, 60), (400, 300), 40)

            win.run(frame)
        """
        _run_loop(_L.bk_gpu_window_run, self._handle, self.canvas, on_frame, on_event, fps, window=self)


__all__ = ["Context", "Canvas", "Image", "Window", "default_context", "is_available", "HAS_GPU", "HAS_WINDOW",
           "VSYNC_FIFO", "VSYNC_MAILBOX", "VSYNC_IMMEDIATE", "VsyncMode"]

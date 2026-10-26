"""Tile maps: grids of tile ids drawn through a `camera.Camera`. A thin layer over the C tile API
(``bk_tilelayer_*``).

    from brightkiln import camera, tiles

    level = tiles.TileLayer.load("level1.txt")
    tileset = tiles.TileSet(bk.image.load("tiles.png"), (16, 16))   # 16 x 16 frames
    cam = camera.Camera((0, 0, 640, 360))
    ...
    screen.draw_tiles(level, tileset, cam)

A cell holds a tile id: 0 is empty, and id n shows frame n - 1 of the tile set's sheet (`tile_id` and `tile_frame`
convert). The top bits of an id flip or turn the tile: `FLIP_X` mirrors it left to right, `FLIP_Y` top to bottom, and
`DIAG` mirrors it across its main diagonal before the flips (a quarter turn clockwise is ``DIAG | FLIP_X``, a half
turn ``FLIP_X | FLIP_Y``, a quarter turn counterclockwise ``DIAG | FLIP_Y``). Each frame is stretched to fill its
cell, and cells sharing an edge share the same rounded screen edge, so there are no seams at any zoom.

A layer is saved as text (`TileLayer.to_text`, `TileLayer.save`): a ``brightkiln tiles 1`` line, ``size W H``,
``tile TW TH``, then optional ``offset X Y``, ``opacity A`` (0 to 255) and ``visible 0|1`` lines, then ``rows`` and H
lines of W cells, each ``.`` (empty) or an id followed by the letters ``x``, ``y`` and ``d`` (in that order) for its
flags. ``#`` starts a comment. Bad text raises `TileParseError` (a ``ValueError``) with the line number.

Bad input (a size of 0, a cell outside the layer for `TileLayer.set`, a NaN) raises ``ValueError``.
"""
import ctypes
from ctypes import POINTER, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint32, c_void_p

from . import BrightkilnError, Surface, SpriteSheet, _CSpriteSheet, _L, _last_error
from .camera import Camera, _aabb, _CAabb, _rect_out
from .collide import _V, _num, _vec

FLIP_X = 0x8000_0000
FLIP_Y = 0x4000_0000
DIAG = 0x2000_0000
FRAME_MASK = 0x1FFF_FFFF
MAX_CELLS = 1 << 24

_INVALID, _IO = -4, -9
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle", -9: "file"}
_U32 = 2**32

_P = c_void_p
_LIST = [c_size_t, POINTER(c_size_t)]
_sig = {
    "bk_tile_id": [c_uint32, c_int32, c_int32, c_int32, POINTER(c_uint32)],
    "bk_tile_frame": [c_uint32, POINTER(c_uint32)],
    "bk_tilelayer_new": [c_uint32, c_uint32, c_float, c_float, POINTER(_P)],
    "bk_tilelayer_free": [_P],
    "bk_tilelayer_size": [_P, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_tilelayer_tile_size": [_P, POINTER(c_float), POINTER(c_float)],
    "bk_tilelayer_set_tile_size": [_P, c_float, c_float],
    "bk_tilelayer_offset": [_P, POINTER(_V)],
    "bk_tilelayer_set_offset": [_P, _V],
    "bk_tilelayer_opacity": [_P, POINTER(c_uint8)],
    "bk_tilelayer_set_opacity": [_P, c_uint8],
    "bk_tilelayer_visible": [_P],
    "bk_tilelayer_set_visible": [_P, c_int32],
    "bk_tilelayer_get": [_P, c_uint32, c_uint32, POINTER(c_uint32)],
    "bk_tilelayer_set": [_P, c_uint32, c_uint32, c_uint32],
    "bk_tilelayer_fill_rect": [_P, c_uint32, c_uint32, c_uint32, c_uint32, c_uint32],
    "bk_tilelayer_clear": [_P],
    "bk_tilelayer_tiles": [_P, POINTER(c_uint32)] + _LIST,
    "bk_tilelayer_set_tiles": [_P, POINTER(c_uint32), c_size_t],
    "bk_tilelayer_cell_rect": [_P, c_uint32, c_uint32, POINTER(_CAabb)],
    "bk_tilelayer_world_bounds": [_P, POINTER(_CAabb)],
    "bk_tilelayer_cell_at": [_P, _V, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_tilelayer_cells_in": [_P, _CAabb] + [POINTER(c_uint32)] * 4,
    "bk_tilelayer_to_text": [_P, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_tilelayer_from_text": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_P)],
    "bk_tilelayer_load": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_P)],
    "bk_tilelayer_save": [_P, c_char_p, c_size_t],
    "bk_surface_draw_tiles": [_P, _P, _P, POINTER(_CSpriteSheet), _P],
    "bk_gpu_canvas_draw_tiles": [_P, _P, _P, POINTER(_CSpriteSheet), _P],
}
for _n, _a in _sig.items():
    try:
        _f = getattr(_L, _n)
    except AttributeError:  # bk_gpu_canvas_draw_tiles: this build has no GPU support
        continue
    _f.restype, _f.argtypes = c_int32, _a
_L.bk_tilelayer_live_handles.restype, _L.bk_tilelayer_live_handles.argtypes = c_size_t, []
_layer_free = _L.bk_tilelayer_free


class TileParseError(ValueError):
    """Tile layer text that could not be read; `line` is its line number (from 1)."""

    def __init__(self, message, line):
        super().__init__(message)
        self.line = line


def _check(code):
    """A negative code becomes an exception with the library's message (ValueError for an invalid argument, OSError
    for a file that cannot be read or written); 0 and 1 (no / yes) pass."""
    if code == _INVALID:
        raise ValueError(_last_error())
    if code == _IO:
        raise OSError(_last_error())
    if code < 0:
        raise BrightkilnError(f"brightkiln: {_ERR_NAMES.get(code, 'error')} (code {code}): {_last_error()}")
    return code


def _u32(v, name):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not 0 <= v < _U32:
        raise ValueError(f"{name} must be 0 to {_U32 - 1}, not {v}")
    return v


def _cell(x, y):
    """A cell index; a negative or too big one is just outside the layer."""
    for n, v in (("x", x), ("y", y)):
        if isinstance(v, bool) or not isinstance(v, int):
            raise TypeError(f"{n} must be an int, not {type(v).__name__}")
    return x, y


def _text_arg(s, name):
    if not isinstance(s, str):
        raise TypeError(f"{name} must be a str")
    return s.encode("utf-8")


def _path_arg(path):
    if hasattr(path, "__fspath__"):
        path = path.__fspath__()
    if isinstance(path, bytes):
        return path
    return _text_arg(path, "path")


def tile_id(frame, flip_x=False, flip_y=False, diag=False):
    """The tile id that shows frame `frame` (from 0) mirrored left to right if `flip_x`, top to bottom if `flip_y`,
    and across its main diagonal (before the flips) if `diag`. ``ValueError`` if `frame` is too big for an id."""
    for n, v in (("flip_x", flip_x), ("flip_y", flip_y), ("diag", diag)):
        if not isinstance(v, bool):
            raise TypeError(f"{n} must be a bool")
    out = c_uint32()
    if not _check(_L.bk_tile_id(_u32(frame, "frame"), int(flip_x), int(flip_y), int(diag), ctypes.byref(out))):
        raise ValueError(f"frame {frame} is too big for a tile id (frames go up to {FRAME_MASK - 1})")
    return out.value


def tile_frame(id):  # noqa: A002
    """The frame tile id `id` shows (from 0), or None for an empty cell (an id whose frame bits are 0)."""
    out = c_uint32()
    return out.value if _check(_L.bk_tile_frame(_u32(id, "id"), ctypes.byref(out))) else None


class TileSet:
    """An image and the `SpriteSheet` that cuts it into tiles: tile id n draws frame n - 1. `image` is a Surface
    (for drawing on surfaces) or a gpu.Image (for drawing on GPU canvases); `sheet` is a `SpriteSheet` or a frame
    (width, height) pair, for a plain grid over the whole image. The tile set keeps both alive; changing the image's
    pixels later shows in what it draws."""

    def __init__(self, image, sheet):
        if not isinstance(image, Surface):
            from . import gpu

            if not isinstance(image, gpu.Image):
                raise TypeError("a tile set's image must be a Surface or a gpu.Image")
        if not isinstance(sheet, SpriteSheet):
            sheet = SpriteSheet(image, sheet)
        self._image, self._sheet = image, sheet

    @property
    def image(self):
        """The image the tiles are cut from (a Surface or a gpu.Image)."""
        return self._image

    @property
    def sheet(self):
        """The `SpriteSheet` that cuts the image into frames."""
        return self._sheet

    def __len__(self):
        return len(self._sheet)

    def __repr__(self):
        return f"TileSet({type(self._image).__name__} {self._image.get_size()}, {self._sheet!r})"


def _draw(target, layer, tileset, camera):
    """Draw for Surface.draw_tiles and gpu.Canvas.draw_tiles."""
    if not isinstance(layer, TileLayer):
        raise TypeError("draw_tiles needs a tiles.TileLayer")
    if not isinstance(tileset, TileSet):
        raise TypeError("draw_tiles needs a tiles.TileSet")
    if not isinstance(camera, Camera):
        raise TypeError("draw_tiles needs a camera.Camera")
    sheet = ctypes.byref(tileset.sheet._c)
    if isinstance(target, Surface):
        if not isinstance(tileset.image, Surface):
            raise TypeError("drawing on a Surface needs a tile set made from a Surface")
        if tileset.image._handle == target._handle:
            raise ValueError("a surface cannot draw tiles cut from itself; use copy() first")
        _check(_L.bk_surface_draw_tiles(target._handle, layer._handle, tileset.image._handle, sheet, camera._handle))
        return
    from . import gpu

    if not isinstance(tileset.image, gpu.Image):
        raise TypeError("drawing on a gpu.Canvas needs a tile set made from a gpu.Image")
    try:
        _check(_L.bk_gpu_canvas_draw_tiles(target._handle, layer._handle, tileset.image._handle, sheet,
                                           camera._handle))
    except ValueError as e:  # the only way left: an image from another context
        raise BrightkilnError(str(e)) from None


def _made(fn, *args, line=True):
    h, at = c_void_p(), c_uint32()
    code = fn(*args, ctypes.byref(at), ctypes.byref(h))
    if code == _INVALID and line and at.value:
        raise TileParseError(_last_error(), at.value)
    _check(code)
    layer = TileLayer.__new__(TileLayer)
    layer._h = h.value
    return layer


class TileLayer:
    """A `width` x `height` grid of tile ids (1 to `MAX_CELLS` cells), each cell `tile_size` (width, height) world
    units (above 0), with its top-left corner at world point `offset` (default (0, 0)). Cells start empty (id 0).
    Use it as a context manager, or `close` it, to free it at once."""

    def __init__(self, width, height, tile_size):
        try:
            tw, th = tile_size
        except (TypeError, ValueError):
            raise TypeError("tile_size must be a (width, height) pair") from None
        h = c_void_p()
        _check(_L.bk_tilelayer_new(_u32(width, "width"), _u32(height, "height"), _num(tw, "tile_size"),
                                   _num(th, "tile_size"), ctypes.byref(h)))
        self._h = h.value

    @classmethod
    def from_text(cls, text):
        """A layer read from tile layer text (see the module notes). `TileParseError` if the text is wrong."""
        b = _text_arg(text, "text")
        return _made(_L.bk_tilelayer_from_text, b, len(b))

    @classmethod
    def load(cls, path):
        """A layer read from the tile layer text file at `path`. ``OSError`` if it cannot be read, `TileParseError`
        if the text is wrong."""
        b = _path_arg(path)
        return _made(_L.bk_tilelayer_load, b, len(b))

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the tile layer is closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless."""
        h, self._h = self._h, None
        if h is not None:
            _check(_layer_free(h))

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 (nothing to do about it at exit)
            pass

    def _size(self):
        w, h = c_uint32(), c_uint32()
        _check(_L.bk_tilelayer_size(self._handle, ctypes.byref(w), ctypes.byref(h)))
        return w.value, h.value

    @property
    def width(self):
        """Columns of cells."""
        return self._size()[0]

    @property
    def height(self):
        """Rows of cells."""
        return self._size()[1]

    @property
    def tile_size(self):
        """The (width, height) of one cell in world units (above 0; the layer must stay inside the coordinate
        range)."""
        w, h = c_float(), c_float()
        _check(_L.bk_tilelayer_tile_size(self._handle, ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    @tile_size.setter
    def tile_size(self, size):
        try:
            w, h = size
        except (TypeError, ValueError):
            raise TypeError("tile_size must be a (width, height) pair") from None
        _check(_L.bk_tilelayer_set_tile_size(self._handle, _num(w, "tile_size"), _num(h, "tile_size")))

    @property
    def offset(self):
        """The world point of the layer's top-left corner."""
        out = _V()
        _check(_L.bk_tilelayer_offset(self._handle, ctypes.byref(out)))
        return (out.x, out.y)

    @offset.setter
    def offset(self, p):
        _check(_L.bk_tilelayer_set_offset(self._handle, _vec(p, "offset")))

    @property
    def opacity(self):
        """The opacity the layer is drawn with, 0 to 255 (default 255; 0 draws nothing)."""
        out = c_uint8()
        _check(_L.bk_tilelayer_opacity(self._handle, ctypes.byref(out)))
        return out.value

    @opacity.setter
    def opacity(self, a):
        if isinstance(a, bool) or not isinstance(a, int) or not 0 <= a <= 255:
            raise ValueError(f"opacity must be an int 0 to 255, not {a!r}")
        _check(_L.bk_tilelayer_set_opacity(self._handle, a))

    @property
    def visible(self):
        """Whether the layer is drawn (default True)."""
        return bool(_check(_L.bk_tilelayer_visible(self._handle)))

    @visible.setter
    def visible(self, on):
        if not isinstance(on, bool):
            raise TypeError("visible must be a bool")
        _check(_L.bk_tilelayer_set_visible(self._handle, int(on)))

    def get(self, x, y):
        """The tile id at cell (`x`, `y`), or None outside the layer."""
        x, y = _cell(x, y)
        if not (0 <= x < _U32 and 0 <= y < _U32):
            return None
        out = c_uint32()
        return out.value if _check(_L.bk_tilelayer_get(self._handle, x, y, ctypes.byref(out))) else None

    def set(self, x, y, id):  # noqa: A002
        """Put tile id `id` at cell (`x`, `y`) (0 empties it). ``ValueError`` outside the layer."""
        x, y = _cell(x, y)
        if not (0 <= x < _U32 and 0 <= y < _U32):
            raise ValueError(f"cell ({x}, {y}) is outside the tile layer")
        _check(_L.bk_tilelayer_set(self._handle, x, y, _u32(id, "id")))

    def fill_rect(self, x, y, w, h, id):  # noqa: A002
        """Put tile id `id` in every cell of the `w` x `h` block at (`x`, `y`); the part outside the layer is
        ignored."""
        x, y = _cell(x, y)
        w, h = _cell(w, h)
        x0, y0 = max(x, 0), max(y, 0)
        x1, y1 = min(x + max(w, 0), _U32 - 1), min(y + max(h, 0), _U32 - 1)
        if x1 > x0 and y1 > y0:
            _check(_L.bk_tilelayer_fill_rect(self._handle, x0, y0, x1 - x0, y1 - y0, _u32(id, "id")))
        else:
            _u32(id, "id")

    def clear(self):
        """Empty every cell."""
        _check(_L.bk_tilelayer_clear(self._handle))

    def tiles(self):
        """Every cell's id as a list, row by row from the top (``width * height`` of them; cell (x, y) is at
        ``y * width + x``)."""
        n = c_size_t()
        _check(_L.bk_tilelayer_tiles(self._handle, None, 0, ctypes.byref(n)))
        arr = (c_uint32 * n.value)()
        _check(_L.bk_tilelayer_tiles(self._handle, arr, n.value, ctypes.byref(n)))
        return list(arr)

    def set_tiles(self, ids):
        """Replace every cell's id with `ids`, row by row from the top: ``width * height`` ints (``ValueError``
        otherwise, changing nothing)."""
        ids = [_u32(v, "id") for v in ids]
        arr = (c_uint32 * len(ids))(*ids)
        _check(_L.bk_tilelayer_set_tiles(self._handle, arr, len(ids)))

    def cell_rect(self, x, y):
        """The world rectangle (a `collide.Rect`) of cell (`x`, `y`), or None outside the layer."""
        x, y = _cell(x, y)
        if not (0 <= x < _U32 and 0 <= y < _U32):
            return None
        out = _CAabb()
        return _rect_out(out) if _check(_L.bk_tilelayer_cell_rect(self._handle, x, y, ctypes.byref(out))) else None

    @property
    def world_bounds(self):
        """The world rectangle (a `collide.Rect`) the whole layer covers: a good `Camera.bounds`."""
        out = _CAabb()
        _check(_L.bk_tilelayer_world_bounds(self._handle, ctypes.byref(out)))
        return _rect_out(out)

    def cell_at(self, p):
        """The cell (x, y) world point `p` lies in, or None outside the layer. A point on an edge belongs to the
        cell right of or below it."""
        x, y = c_uint32(), c_uint32()
        found = _check(_L.bk_tilelayer_cell_at(self._handle, _vec(p), ctypes.byref(x), ctypes.byref(y)))
        return (x.value, y.value) if found else None

    def cells_in(self, rect):
        """The block of cells touching world rectangle `rect` (a `collide.Rect` or (x, y, width, height)), as
        ``(x0, y0, x1, y1)``: columns ``range(x0, x1)`` and rows ``range(y0, y1)``, inside the layer (empty when
        `rect` misses it). It may hold one extra cell on each side."""
        out = [c_uint32() for _ in range(4)]
        _check(_L.bk_tilelayer_cells_in(self._handle, _aabb(rect), *(ctypes.byref(v) for v in out)))
        return tuple(v.value for v in out)

    def to_text(self):
        """The layer as tile layer text (see the module notes)."""
        n = c_size_t()
        _check(_L.bk_tilelayer_to_text(self._handle, None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(n.value)
        _check(_L.bk_tilelayer_to_text(self._handle, buf, n.value, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8")

    def save(self, path):
        """Write the layer as tile layer text to the file at `path`. ``OSError`` if it cannot be written."""
        b = _path_arg(path)
        _check(_L.bk_tilelayer_save(self._handle, b, len(b)))

    def __repr__(self):
        if self._h is None:
            return "TileLayer(closed)"
        return f"TileLayer({self.width}x{self.height} cells of {self.tile_size})"


def live_handles():
    """How many native tile layers are alive (for finding leaks)."""
    return _L.bk_tilelayer_live_handles()

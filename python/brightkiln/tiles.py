"""Tile maps: grids of tile ids drawn through a `camera.Camera`. A thin layer over the C tile API
(``bk_tile_layer_*``).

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

`TileCollider` turns a layer's solid cells into rectangles for the `collide` module, kept up to date in a
`collide.SpatialGrid` (as shapes) or a `collide.World` (as static bodies)::

    walls = tiles.TileCollider(level, solid=[0, 1, 4])   # frames 0, 1 and 4 are solid; or a function of the id
    walls.sync(level, world)                             # adds the rectangles as static bodies
    level.set(x, y, 0)                                   # later: break a block
    walls.invalidate(x, y)
    walls.sync(level, world)                             # rebuilds only the chunk it was in
"""
import ctypes
from ctypes import CFUNCTYPE as _CFUNCTYPE
from ctypes import POINTER, Structure, c_char_p, c_float, c_int32, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p

from . import BrightkilnError, Surface, SpriteSheet, _CSpriteSheet, _L, _last_error, _Options
from ._paths import fspath as _fspath
from .camera import Camera, _aabb, _CAabb, _rect_out
from .collide import SpatialGrid, World, _V, _num, _vec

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
_SOLID_ANY, _SOLID_FRAMES, _SOLID_IDS = 0, 1, 2
_SolidFn = _CFUNCTYPE(c_int32, c_uint32, c_void_p)


class _CBodyOptions(Structure):
    _fields_ = [("layer", c_uint32), ("mask", c_uint32), ("friction", c_float), ("restitution", c_float),
                ("user_data", c_uint64)]


_sig = {
    "bk_tile_id": [c_uint32, c_int32, c_int32, c_int32, POINTER(c_uint32)],
    "bk_tile_frame": [c_uint32, POINTER(c_uint32)],
    "bk_tile_layer_new": [c_uint32, c_uint32, c_float, c_float, POINTER(_P)],
    "bk_tile_layer_free": [_P],
    "bk_tile_layer_size": [_P, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_tile_layer_tile_size": [_P, POINTER(c_float), POINTER(c_float)],
    "bk_tile_layer_set_tile_size": [_P, c_float, c_float],
    "bk_tile_layer_offset": [_P, POINTER(_V)],
    "bk_tile_layer_set_offset": [_P, _V],
    "bk_tile_layer_opacity": [_P, POINTER(c_uint8)],
    "bk_tile_layer_set_opacity": [_P, c_uint8],
    "bk_tile_layer_visible": [_P],
    "bk_tile_layer_set_visible": [_P, c_int32],
    "bk_tile_layer_get": [_P, c_uint32, c_uint32, POINTER(c_uint32)],
    "bk_tile_layer_set": [_P, c_uint32, c_uint32, c_uint32],
    "bk_tile_layer_fill_rect": [_P, c_uint32, c_uint32, c_uint32, c_uint32, c_uint32],
    "bk_tile_layer_clear": [_P],
    "bk_tile_layer_tiles": [_P, POINTER(c_uint32)] + _LIST,
    "bk_tile_layer_set_tiles": [_P, POINTER(c_uint32), c_size_t],
    "bk_tile_layer_cell_rect": [_P, c_uint32, c_uint32, POINTER(_CAabb)],
    "bk_tile_layer_world_bounds": [_P, POINTER(_CAabb)],
    "bk_tile_layer_cell_at": [_P, _V, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_tile_layer_cells_in": [_P, _CAabb] + [POINTER(c_uint32)] * 4,
    "bk_tile_layer_to_text": [_P, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_tile_layer_from_text": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_P)],
    "bk_tile_layer_load": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_P)],
    "bk_tile_layer_save": [_P, c_char_p, c_size_t],
    "bk_surface_draw_tiles": [_P, _P, _P, POINTER(_CSpriteSheet), _P],
    "bk_gpu_canvas_draw_tiles": [_P, _P, _P, POINTER(_CSpriteSheet), _P],
    "bk_tile_collider_new": [_P, c_uint32, POINTER(c_uint32), c_size_t, c_uint32, POINTER(_P)],
    "bk_tile_collider_new_fn": [_P, _SolidFn, c_void_p, c_uint32, POINTER(_P)],
    "bk_tile_collider_free": [_P],
    "bk_tile_collider_chunk": [_P, POINTER(c_uint32)],
    "bk_tile_collider_set_solid": [_P, c_uint32, POINTER(c_uint32), c_size_t],
    "bk_tile_collider_set_solid_fn": [_P, _SolidFn, c_void_p],
    "bk_tile_collider_invalidate": [_P, c_uint32, c_uint32, c_uint32, c_uint32],
    "bk_tile_collider_invalidate_all": [_P],
    "bk_tile_collider_rebuild": [_P, _P, POINTER(c_size_t)],
    "bk_tile_collider_rects": [_P, POINTER(_CAabb)] + _LIST,
    "bk_tile_collider_ids": [_P, POINTER(c_uint32)] + _LIST,
    "bk_tile_collider_owns": [_P, c_uint32],
    "bk_tile_collider_sync_grid": [_P, _P, _P, POINTER(_CBodyOptions)],
    "bk_tile_collider_sync_world": [_P, _P, _P, POINTER(_CBodyOptions)],
    "bk_tile_collider_detach_grid": [_P, _P],
    "bk_tile_collider_detach_world": [_P, _P],
    "bk_tile_body_options_default": [POINTER(_CBodyOptions)],
    "bk_tile_body_options_from_text": [c_char_p, c_size_t, POINTER(_CBodyOptions)],
    "bk_tile_body_options_to_text": [POINTER(_CBodyOptions), c_char_p, c_size_t, POINTER(c_size_t)],
}
for _n, _a in _sig.items():
    try:
        _f = getattr(_L, _n)
    except AttributeError:  # bk_gpu_canvas_draw_tiles: this build has no GPU support
        continue
    _f.restype, _f.argtypes = c_int32, _a
_L.bk_tile_layer_live_handles.restype, _L.bk_tile_layer_live_handles.argtypes = c_size_t, []
_L.bk_tile_collider_live_handles.restype, _L.bk_tile_collider_live_handles.argtypes = c_size_t, []
_layer_free = _L.bk_tile_layer_free
# The body options' defaults are C's (`bk_tile_body_options_default`).
_BD = _CBodyOptions()
_L.bk_tile_body_options_default(ctypes.byref(_BD))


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


def _body_c(layer_bits, mask, friction, restitution, data):
    """The C body options, checked."""
    if isinstance(data, bool) or not isinstance(data, int) or not 0 <= data < 2**64:
        raise ValueError("data must be an int 0 to 2**64 - 1")
    o = _CBodyOptions(_u32(layer_bits, "layer_bits"), _u32(mask, "mask"), _num(friction, "friction"),
                      _num(restitution, "restitution"), data)
    if o.friction < 0 or o.restitution < 0:
        raise ValueError("friction and restitution must be 0 or more")
    return o


class TileBodyOptions(_Options):
    """`TileCollider.sync`'s keywords as one object, for settings files:
    ``TileBodyOptions.from_text('{"friction": 0, "layer": 2}')``, then ``collider.sync(layer, world, **options)``.
    Attributes: `layer_bits`, `mask`, `friction`, `restitution` and `data`, with the C API's defaults
    (`bk_tile_body_options_default`). The text is C's (`bk_tile_body_options_from_text`): `layer`, `mask`,
    `friction`, `restitution` and `user_data`."""

    _names = ("layer_bits", "mask", "friction", "restitution", "data")
    _what = "tile body"
    _ctype = _CBodyOptions

    @staticmethod
    def _from_text_fn():
        return _L.bk_tile_body_options_from_text

    @staticmethod
    def _to_text_fn():
        return _L.bk_tile_body_options_to_text

    @staticmethod
    def _default_c(kw):
        o = _CBodyOptions()
        _check(_L.bk_tile_body_options_default(ctypes.byref(o)))
        return o

    @staticmethod
    def _from_c(o):
        return {"layer_bits": o.layer, "mask": o.mask, "friction": o.friction, "restitution": o.restitution,
                "data": o.user_data}

    def _c(self):
        return _body_c(self.layer_bits, self.mask, self.friction, self.restitution, self.data)


def _text_arg(s, name):
    if not isinstance(s, str):
        raise TypeError(f"{name} must be a str")
    return s.encode("utf-8")


def _path_arg(path):
    """A path (str, bytes or path-like) as the system's bytes (see `brightkiln._paths`)."""
    return _fspath(path)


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
        _check(_L.bk_tile_layer_new(_u32(width, "width"), _u32(height, "height"), _num(tw, "tile_size"),
                                   _num(th, "tile_size"), ctypes.byref(h)))
        self._h = h.value

    @classmethod
    def from_text(cls, text):
        """A layer read from tile layer text (see the module notes). `TileParseError` if the text is wrong."""
        b = _text_arg(text, "text")
        return _made(_L.bk_tile_layer_from_text, b, len(b))

    @classmethod
    def load(cls, path):
        """A layer read from the tile layer text file at `path`. ``OSError`` if it cannot be read, `TileParseError`
        if the text is wrong."""
        b = _path_arg(path)
        return _made(_L.bk_tile_layer_load, b, len(b))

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
        _check(_L.bk_tile_layer_size(self._handle, ctypes.byref(w), ctypes.byref(h)))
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
        _check(_L.bk_tile_layer_tile_size(self._handle, ctypes.byref(w), ctypes.byref(h)))
        return (w.value, h.value)

    @tile_size.setter
    def tile_size(self, size):
        try:
            w, h = size
        except (TypeError, ValueError):
            raise TypeError("tile_size must be a (width, height) pair") from None
        _check(_L.bk_tile_layer_set_tile_size(self._handle, _num(w, "tile_size"), _num(h, "tile_size")))

    @property
    def offset(self):
        """The world point of the layer's top-left corner."""
        out = _V()
        _check(_L.bk_tile_layer_offset(self._handle, ctypes.byref(out)))
        return (out.x, out.y)

    @offset.setter
    def offset(self, p):
        _check(_L.bk_tile_layer_set_offset(self._handle, _vec(p, "offset")))

    @property
    def opacity(self):
        """The opacity the layer is drawn with, 0 to 255 (default 255; 0 draws nothing)."""
        out = c_uint8()
        _check(_L.bk_tile_layer_opacity(self._handle, ctypes.byref(out)))
        return out.value

    @opacity.setter
    def opacity(self, a):
        if isinstance(a, bool) or not isinstance(a, int) or not 0 <= a <= 255:
            raise ValueError(f"opacity must be an int 0 to 255, not {a!r}")
        _check(_L.bk_tile_layer_set_opacity(self._handle, a))

    @property
    def visible(self):
        """Whether the layer is drawn (default True)."""
        return bool(_check(_L.bk_tile_layer_visible(self._handle)))

    @visible.setter
    def visible(self, on):
        if not isinstance(on, bool):
            raise TypeError("visible must be a bool")
        _check(_L.bk_tile_layer_set_visible(self._handle, int(on)))

    def get(self, x, y):
        """The tile id at cell (`x`, `y`), or None outside the layer."""
        x, y = _cell(x, y)
        if not (0 <= x < _U32 and 0 <= y < _U32):
            return None
        out = c_uint32()
        return out.value if _check(_L.bk_tile_layer_get(self._handle, x, y, ctypes.byref(out))) else None

    def set(self, x, y, id):  # noqa: A002
        """Put tile id `id` at cell (`x`, `y`) (0 empties it). ``ValueError`` outside the layer."""
        x, y = _cell(x, y)
        if not (0 <= x < _U32 and 0 <= y < _U32):
            raise ValueError(f"cell ({x}, {y}) is outside the tile layer")
        _check(_L.bk_tile_layer_set(self._handle, x, y, _u32(id, "id")))

    def fill_rect(self, x, y, w, h, id):  # noqa: A002
        """Put tile id `id` in every cell of the `w` x `h` block at (`x`, `y`); the part outside the layer is
        ignored."""
        x, y = _cell(x, y)
        w, h = _cell(w, h)
        x0, y0 = max(x, 0), max(y, 0)
        x1, y1 = min(x + max(w, 0), _U32 - 1), min(y + max(h, 0), _U32 - 1)
        if x1 > x0 and y1 > y0:
            _check(_L.bk_tile_layer_fill_rect(self._handle, x0, y0, x1 - x0, y1 - y0, _u32(id, "id")))
        else:
            _u32(id, "id")

    def clear(self):
        """Empty every cell."""
        _check(_L.bk_tile_layer_clear(self._handle))

    def tiles(self):
        """Every cell's id as a list, row by row from the top (``width * height`` of them; cell (x, y) is at
        ``y * width + x``)."""
        n = c_size_t()
        _check(_L.bk_tile_layer_tiles(self._handle, None, 0, ctypes.byref(n)))
        arr = (c_uint32 * n.value)()
        _check(_L.bk_tile_layer_tiles(self._handle, arr, n.value, ctypes.byref(n)))
        return list(arr)

    def set_tiles(self, ids):
        """Replace every cell's id with `ids`, row by row from the top: ``width * height`` ints (``ValueError``
        otherwise, changing nothing)."""
        ids = [_u32(v, "id") for v in ids]
        arr = (c_uint32 * len(ids))(*ids)
        _check(_L.bk_tile_layer_set_tiles(self._handle, arr, len(ids)))

    def cell_rect(self, x, y):
        """The world rectangle (a `collide.Rect`) of cell (`x`, `y`), or None outside the layer."""
        x, y = _cell(x, y)
        if not (0 <= x < _U32 and 0 <= y < _U32):
            return None
        out = _CAabb()
        return _rect_out(out) if _check(_L.bk_tile_layer_cell_rect(self._handle, x, y, ctypes.byref(out))) else None

    @property
    def world_bounds(self):
        """The world rectangle (a `collide.Rect`) the whole layer covers: a good `Camera.bounds`."""
        out = _CAabb()
        _check(_L.bk_tile_layer_world_bounds(self._handle, ctypes.byref(out)))
        return _rect_out(out)

    def cell_at(self, p):
        """The cell (x, y) world point `p` lies in, or None outside the layer. A point on an edge belongs to the
        cell right of or below it."""
        x, y = c_uint32(), c_uint32()
        found = _check(_L.bk_tile_layer_cell_at(self._handle, _vec(p), ctypes.byref(x), ctypes.byref(y)))
        return (x.value, y.value) if found else None

    def cells_in(self, rect):
        """The block of cells touching world rectangle `rect` (a `collide.Rect` or (x, y, width, height)), as
        ``(x0, y0, x1, y1)``: columns ``range(x0, x1)`` and rows ``range(y0, y1)``, inside the layer (empty when
        `rect` misses it). It may hold one extra cell on each side."""
        out = [c_uint32() for _ in range(4)]
        _check(_L.bk_tile_layer_cells_in(self._handle, _aabb(rect), *(ctypes.byref(v) for v in out)))
        return tuple(v.value for v in out)

    def to_text(self):
        """The layer as tile layer text (see the module notes)."""
        n = c_size_t()
        _check(_L.bk_tile_layer_to_text(self._handle, None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(n.value)
        _check(_L.bk_tile_layer_to_text(self._handle, buf, n.value, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8")

    def save(self, path):
        """Write the layer as tile layer text to the file at `path`. ``OSError`` if it cannot be written."""
        b = _path_arg(path)
        _check(_L.bk_tile_layer_save(self._handle, b, len(b)))

    def __repr__(self):
        if self._h is None:
            return "TileLayer(closed)"
        return f"TileLayer({self.width}x{self.height} cells of {self.tile_size})"


def live_handles():
    """How many native tile layers are alive (for finding leaks)."""
    return _L.bk_tile_layer_live_handles()


_collider_free = _L.bk_tile_collider_free


def _layer_arg(layer):
    if not isinstance(layer, TileLayer):
        raise TypeError("layer must be a tiles.TileLayer")
    return layer._handle


def _solid_args(solid, ids):
    """(mode, array, count, callable) for a solid argument."""
    if solid is None:
        return _SOLID_ANY, None, 0, None
    if callable(solid):
        return None, None, 0, solid
    if isinstance(solid, (str, bytes)):
        raise TypeError("solid must be None, a function of the tile id, or an iterable of frames or ids")
    try:
        items = [_u32(v, "a solid id" if ids else "a solid frame") for v in solid]
    except TypeError as e:
        if "not iterable" in str(e):
            raise TypeError("solid must be None, a function of the tile id, or an iterable of frames or ids") from None
        raise
    return (_SOLID_IDS if ids else _SOLID_FRAMES), (c_uint32 * len(items))(*items), len(items), None


class TileCollider:
    """A tile layer's solid cells merged into rectangles for the `collide` module, kept up to date in a
    `collide.SpatialGrid` (as plain shapes) or a `collide.World` (as static bodies).

    `solid` says which cells are solid: None (every non-empty cell), an iterable of frame numbers (from 0; those
    frames turned or flipped any way), an iterable of exact ids (flag bits included) with ``ids=True``, or a function
    taking a tile id and answering true or false (asked at most once per distinct id each rebuild, never for id 0).

    The layer is cut into chunks of `chunk` x `chunk` cells (0: the whole layer is one chunk). Within a chunk, cells
    are scanned row by row from the top, left to right; each solid cell not yet in a rectangle starts one, which takes
    the longest run of free solid cells to its right, then grows down while every cell under that run is free and
    solid. Rectangles never cross a chunk's edge and share the cells' edges exactly, so the same cells always give the
    same rectangles. After changing cells, `invalidate` them: the next `sync` (or `rebuild`) re-merges only the chunks
    they touch, and a chunk that comes out the same keeps its shapes and their ids. A change to the layer's size,
    tile size or offset is noticed by itself.

    Use it as a context manager, or `close` it, to free it at once (its shapes stay in the grid or world; `detach`
    first to remove them)."""

    def __init__(self, layer, solid=None, chunk=16, *, ids=False):
        self._h, self._fn, self._err = None, None, None
        mode, arr, n, fn = _solid_args(solid, ids)
        h = c_void_p()
        if fn is None:
            code = _L.bk_tile_collider_new(_layer_arg(layer), mode, arr, n, _u32(chunk, "chunk"), ctypes.byref(h))
        else:
            cfn = self._wrap(fn)
            code = _L.bk_tile_collider_new_fn(_layer_arg(layer), cfn, None, _u32(chunk, "chunk"), ctypes.byref(h))
            self._fn = cfn
        self._raise_err()
        _check(code)
        self._h = h.value
        self._target = None

    def _wrap(self, fn):
        def call(id, _user):  # noqa: A002
            if self._err is not None:
                return 0
            try:
                return 1 if fn(id) else 0
            except BaseException as e:  # noqa: BLE001 (raised again once the call returns)
                self._err = e
                return 0
        return _SolidFn(call)

    def _raise_err(self):
        e, self._err = self._err, None
        if e is not None:
            raise e

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the tile collider is closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless. Its shapes stay
        in the grid or world."""
        h, self._h = self._h, None
        if h is not None:
            _check(_collider_free(h))

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 (nothing to do about it at exit)
            pass

    @property
    def chunk(self):
        """The chunk size in cells (0: the whole layer is one chunk)."""
        out = c_uint32()
        _check(_L.bk_tile_collider_chunk(self._handle, ctypes.byref(out)))
        return out.value

    def set_solid(self, solid=None, *, ids=False):
        """Change which cells are solid (as for the constructor); everything is rebuilt on the next `sync` or
        `rebuild`."""
        mode, arr, n, fn = _solid_args(solid, ids)
        if fn is None:
            _check(_L.bk_tile_collider_set_solid(self._handle, mode, arr, n))
            self._fn = None
        else:
            cfn = self._wrap(fn)
            _check(_L.bk_tile_collider_set_solid_fn(self._handle, cfn, None))
            self._fn = cfn

    def invalidate(self, x, y, w=1, h=1):
        """Mark the chunks touching cells ``x .. x + w``, ``y .. y + h`` (clipped to the layer) to be rebuilt: call it
        after changing those cells."""
        x, y = _cell(x, y)
        w, h = _u32(w, "w"), _u32(h, "h")
        if x < 0:
            w, x = max(0, w + x), 0
        if y < 0:
            h, y = max(0, h + y), 0
        if x >= _U32 or y >= _U32:
            return
        _check(_L.bk_tile_collider_invalidate(self._handle, x, y, w, h))

    def invalidate_all(self):
        """Mark every chunk to be rebuilt."""
        _check(_L.bk_tile_collider_invalidate_all(self._handle))

    def rebuild(self, layer):
        """Re-merge the marked chunks of `layer` (all of them if its size, tile size or offset changed) without
        touching the grid or world, and return how many chunks' rectangles changed. `sync` does this itself."""
        n = c_size_t()
        code = _L.bk_tile_collider_rebuild(self._handle, _layer_arg(layer), ctypes.byref(n))
        self._raise_err()
        _check(code)
        return n.value

    def rects(self):
        """Every rectangle (a list of `collide.Rect`) as of the last `rebuild` or `sync`, chunk by chunk."""
        n = c_size_t()
        _check(_L.bk_tile_collider_rects(self._handle, None, 0, ctypes.byref(n)))
        arr = (_CAabb * n.value)()
        _check(_L.bk_tile_collider_rects(self._handle, arr, n.value, ctypes.byref(n)))
        return [_rect_out(a) for a in arr]

    def ids(self):
        """The ids of the collider's shapes (or bodies) in its grid or world, in the order of `rects` as of the last
        `sync`; empty before the first sync and after `detach`."""
        n = c_size_t()
        _check(_L.bk_tile_collider_ids(self._handle, None, 0, ctypes.byref(n)))
        arr = (c_uint32 * n.value)()
        _check(_L.bk_tile_collider_ids(self._handle, arr, n.value, ctypes.byref(n)))
        return list(arr)

    def owns(self, id):  # noqa: A002
        """Whether shape or body `id` is one of the collider's."""
        if isinstance(id, bool) or not isinstance(id, int):
            raise TypeError("id must be an int")
        if not 0 <= id < _U32:
            return False
        return bool(_check(_L.bk_tile_collider_owns(self._handle, id)))

    def sync(self, layer, target, *, layer_bits=_BD.layer, mask=_BD.mask, friction=_BD.friction,
             restitution=_BD.restitution, data=_BD.user_data):
        """Rebuild what is out of date and bring `target` (a `collide.SpatialGrid` or `collide.World`) in line:
        changed chunks' old shapes are removed and their new rectangles added, on layers `layer_bits` colliding with
        `mask`, with user data `data` (0 to 2**64 - 1). In a World they are static bodies with this `friction` and
        `restitution`. Changed options re-add every shape.

        A collider feeds one grid or world: syncing with another one while it is open raises ``ValueError`` until
        you `detach` (one that was closed is simply forgotten). The keywords' defaults are C's
        (`bk_tile_body_options_default`); a `TileBodyOptions` passes them all at once (``**options``)."""
        o = _body_c(layer_bits, mask, friction, restitution, data)
        if isinstance(target, World):
            fn = _L.bk_tile_collider_sync_world
        elif isinstance(target, SpatialGrid):
            fn = _L.bk_tile_collider_sync_grid
        else:
            raise TypeError("target must be a collide.SpatialGrid or a collide.World")
        code = fn(self._handle, _layer_arg(layer), target._handle, ctypes.byref(o))
        self._raise_err()
        _check(code)
        self._target = target

    def detach(self, target):
        """Remove every shape the collider added to `target` (its grid or world), so it can sync with another."""
        if isinstance(target, World):
            fn = _L.bk_tile_collider_detach_world
        elif isinstance(target, SpatialGrid):
            fn = _L.bk_tile_collider_detach_grid
        else:
            raise TypeError("target must be a collide.SpatialGrid or a collide.World")
        _check(fn(self._handle, target._handle))
        self._target = None

    def __repr__(self):
        if self._h is None:
            return "TileCollider(closed)"
        return f"TileCollider({len(self.rects())} rects, chunk={self.chunk})"


def live_colliders():
    """How many native tile colliders are alive (for finding leaks)."""
    return _L.bk_tile_collider_live_handles()

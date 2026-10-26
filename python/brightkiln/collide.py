"""2D collision: shapes, contacts, raycasts, swept casts, a spatial grid and move-and-slide. A thin layer over the C
collision API (``bk_collide_*``).

    from brightkiln import collide

    world = collide.SpatialGrid(64)
    world.insert(collide.Rect(0, 400, 800, 40))          # the floor
    player = collide.Circle((100, 100), 16)
    moved = world.move_and_slide(player, (vx * dt, vy * dt))
    player = player.translated(moved.delta)
    vx, vy = moved.clip((vx, vy))                         # stop falling once on the floor
    if moved.on_floor and jump_pressed:
        vy = -400

Coordinates are screen coordinates with y down, as ``float`` (stored as 32-bit floats); points and vectors are
``(x, y)`` tuples. Shapes are values that never change: `translated` returns a new one. Every shape includes its edge,
so shapes that only touch overlap (with depth 0). Angles are degrees, clockwise on screen. Bad input (a NaN, a
negative radius, a polygon that is not strictly convex) raises ``ValueError``.

A `SpatialGrid` holds shapes under ids (ints counting up from 1, never reused); calls about an id it does not hold
answer ``None`` or ``False``. Each shape is on layers (a bit set, `DEFAULT_LAYER` at first) and collides with the
layers in its mask (`ALL_LAYERS` at first); see `SpatialGrid.set_layers`. Queries, casts and slides take ``ignore=``,
one id to pass through (the moving shape itself, if it is in the grid; 0 ignores nothing), and ``mask=``: only shapes
on a layer in it are looked at, and the ignored shape's own mask applies too.
"""
import ctypes
from ctypes import POINTER, Structure, c_float, c_int32, c_size_t, c_uint32, c_uint64, c_void_p

from . import BrightkilnError, _L, _last_error

MAX_POLYGON_POINTS = 8
ALL_LAYERS = 0xFFFFFFFF
DEFAULT_LAYER = 1

_INVALID = -4
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle"}
_RECT, _CIRCLE, _POLYGON, _SEGMENT = 0, 1, 2, 3
_U32 = 2**32
_U64 = 2**64


class _V(Structure):
    _fields_ = [("x", c_float), ("y", c_float)]


class _Shape(Structure):
    _fields_ = [("kind", c_uint32), ("count", c_uint32), ("radius", c_float), ("points", _V * 8)]


class _Contact(Structure):
    _fields_ = [("normal", _V), ("depth", c_float), ("point_count", c_uint32), ("points", _V * 2)]


class _RayHit(Structure):
    _fields_ = [("t", c_float), ("point", _V), ("normal", _V), ("inside", c_uint32)]


class _CastHit(Structure):
    _fields_ = [("t", c_float), ("point", _V), ("normal", _V), ("start_overlap", c_uint32)]


class _Pair(Structure):
    _fields_ = [("a", c_uint32), ("b", c_uint32)]


class _PairContact(Structure):
    _fields_ = [("a", c_uint32), ("b", c_uint32), ("contact", _Contact)]


class _SlideOptions(Structure):
    _fields_ = [("up", _V), ("max_iterations", c_uint32), ("skin", c_float), ("floor_max_angle", c_float)]


class _SlideHit(Structure):
    _fields_ = [("id", c_uint32), ("normal", _V), ("point", _V)]


class _SlideResult(Structure):
    _fields_ = [("position", _V), ("delta", _V), ("on_floor", c_uint32), ("on_wall", c_uint32),
                ("on_ceiling", c_uint32), ("has_floor_normal", c_uint32), ("floor_normal", _V)]


_P = c_void_p
_S = POINTER(_Shape)
_LIST = [c_size_t, POINTER(c_size_t)]
_sig = {
    "bk_collide_rect": [c_float, c_float, c_float, c_float, _S],
    "bk_collide_circle": [_V, c_float, _S],
    "bk_collide_segment": [_V, _V, _S],
    "bk_collide_polygon": [POINTER(_V), c_size_t, _S],
    "bk_collide_rotated_rect": [_V, _V, c_float, _S],
    "bk_collide_regular": [_V, c_float, c_uint32, c_float, _S],
    "bk_collide_check": [_S],
    "bk_collide_translate": [_S, _V, _S],
    "bk_collide_aabb": [_S, _S],
    "bk_collide_center": [_S, POINTER(_V)],
    "bk_collide_contains_point": [_S, _V],
    "bk_collide_contact": [_S, _S, POINTER(_Contact)],
    "bk_collide_overlaps": [_S, _S],
    "bk_collide_raycast": [_S, _V, _V, POINTER(_RayHit)],
    "bk_collide_cast": [_S, _V, _S, POINTER(_CastHit)],
    "bk_collide_grid_new": [c_float, POINTER(_P)],
    "bk_collide_grid_free": [_P],
    "bk_collide_grid_insert": [_P, _S, c_uint64, POINTER(c_uint32)],
    "bk_collide_grid_set_shape": [_P, c_uint32, _S],
    "bk_collide_grid_translate": [_P, c_uint32, _V],
    "bk_collide_grid_remove": [_P, c_uint32, _S],
    "bk_collide_grid_get": [_P, c_uint32, _S],
    "bk_collide_grid_user_data": [_P, c_uint32, POINTER(c_uint64)],
    "bk_collide_grid_set_user_data": [_P, c_uint32, c_uint64],
    "bk_collide_grid_len": [_P, POINTER(c_size_t)],
    "bk_collide_grid_clear": [_P],
    "bk_collide_grid_cell_size": [_P, POINTER(c_float)],
    "bk_collide_grid_ids": [_P, POINTER(c_uint32)] + _LIST,
    "bk_collide_grid_query_aabb": [_P, c_float, c_float, c_float, c_float, POINTER(c_uint32)] + _LIST,
    "bk_collide_grid_set_layers": [_P, c_uint32, c_uint32, c_uint32],
    "bk_collide_grid_layers": [_P, c_uint32, POINTER(c_uint32), POINTER(c_uint32)],
    "bk_collide_grid_query_shape": [_P, _S, c_uint32, c_uint32, POINTER(c_uint32)] + _LIST,
    "bk_collide_grid_query_point": [_P, _V, c_uint32, c_uint32, POINTER(c_uint32)] + _LIST,
    "bk_collide_grid_pairs": [_P, POINTER(_Pair)] + _LIST,
    "bk_collide_grid_contacts": [_P, POINTER(_PairContact)] + _LIST,
    "bk_collide_grid_raycast": [_P, _V, _V, c_uint32, c_uint32, POINTER(c_uint32), POINTER(_RayHit)],
    "bk_collide_grid_cast": [_P, _S, _V, c_uint32, c_uint32, POINTER(c_uint32), POINTER(_CastHit)],
    "bk_collide_slide_defaults": [POINTER(_SlideOptions)],
    "bk_collide_grid_move_and_slide": [_P, _S, _V, POINTER(_SlideOptions), c_uint32, c_uint32,
                                       POINTER(_SlideResult),
                                       POINTER(_SlideHit)] + _LIST,
    "bk_collide_clip": [POINTER(_SlideHit), c_size_t, _V, POINTER(_V)],
}
for _n, _a in _sig.items():
    _f = getattr(_L, _n)
    _f.restype, _f.argtypes = c_int32, _a
_L.bk_collide_grid_live_handles.restype, _L.bk_collide_grid_live_handles.argtypes = c_size_t, []


def _check(code):
    """A negative code becomes an exception with the library's message (ValueError for an invalid argument); 0 and
    1 (no / yes) pass."""
    if code == _INVALID:
        raise ValueError(_last_error())
    if code < 0:
        raise BrightkilnError(f"brightkiln: {_ERR_NAMES.get(code, 'error')} (code {code}): {_last_error()}")
    return code


def _num(v, name):
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, not {type(v).__name__}")
    return float(v)


def _vec(p, name="point"):
    try:
        x, y = p
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be an (x, y) pair, not {p!r}") from None
    return _V(_num(x, name), _num(y, name))


def _tup(v):
    return (v.x, v.y)


def _id(v, name="id"):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not 0 <= v < _U32:
        raise ValueError(f"{name} must be 0 to {_U32 - 1}, not {v}")
    return v


def _data(v):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"data must be an int, not {type(v).__name__}")
    if not 0 <= v < _U64:
        raise ValueError(f"data must be 0 to {_U64 - 1}, not {v}")
    return v


def _shape_arg(s, name="shape"):
    if not isinstance(s, Shape):
        raise TypeError(f"{name} must be a collide shape, not {type(s).__name__}")
    return ctypes.byref(s._c)


def live_handles():
    """How many native grid handles are open (for finding leaks)."""
    return _L.bk_collide_grid_live_handles()


# ------------------------------------------------------------------ results


class Contact:
    """How two overlapping shapes meet: ``normal`` (unit, from the first shape toward the second), ``depth`` (how
    far they overlap along it; 0 when they only touch) and ``points`` (one or two contact points)."""
    __slots__ = ("normal", "depth", "points")

    def __init__(self, normal, depth, points):
        self.normal, self.depth, self.points = normal, depth, points

    @classmethod
    def _from(cls, k):
        return cls(_tup(k.normal), k.depth, tuple(_tup(k.points[i]) for i in range(k.point_count)))

    def __eq__(self, o):
        return isinstance(o, Contact) and (self.normal, self.depth, self.points) == (o.normal, o.depth, o.points)

    def __repr__(self):
        return f"Contact(normal={self.normal}, depth={self.depth}, points={self.points})"


class RayHit:
    """Where a cast segment first meets a shape: ``t`` (0 at its start to 1 at its end), ``point``, ``normal`` (unit,
    facing back toward the cast; ``(0, 0)`` when ``inside``) and ``inside`` (the cast started inside the shape)."""
    __slots__ = ("t", "point", "normal", "inside")

    def __init__(self, t, point, normal, inside):
        self.t, self.point, self.normal, self.inside = t, point, normal, inside

    @classmethod
    def _from(cls, h):
        return cls(h.t, _tup(h.point), _tup(h.normal), bool(h.inside))

    def __eq__(self, o):
        return isinstance(o, RayHit) and (self.t, self.point, self.normal, self.inside) == (o.t, o.point, o.normal,
                                                                                            o.inside)

    def __repr__(self):
        return f"RayHit(t={self.t}, point={self.point}, normal={self.normal}, inside={self.inside})"


class CastHit:
    """Where a moving shape first meets another: ``t`` (0 to 1 along the motion), ``point`` (on the other shape),
    ``normal`` (the other shape's surface, facing the mover) and ``start_overlap`` (they already overlapped and the
    motion goes deeper; then ``t`` is 0 and ``normal`` is the way out)."""
    __slots__ = ("t", "point", "normal", "start_overlap")

    def __init__(self, t, point, normal, start_overlap):
        self.t, self.point, self.normal, self.start_overlap = t, point, normal, start_overlap

    @classmethod
    def _from(cls, h):
        return cls(h.t, _tup(h.point), _tup(h.normal), bool(h.start_overlap))

    def __eq__(self, o):
        return isinstance(o, CastHit) and ((self.t, self.point, self.normal, self.start_overlap)
                                           == (o.t, o.point, o.normal, o.start_overlap))

    def __repr__(self):
        return f"CastHit(t={self.t}, point={self.point}, normal={self.normal}, start_overlap={self.start_overlap})"


class SlideHit:
    """One thing a slide ran into: ``id``, ``normal`` (unit, facing the moving shape) and ``point``."""
    __slots__ = ("id", "normal", "point")

    def __init__(self, id, normal, point):  # noqa: A002 (the field is called id)
        self.id, self.normal, self.point = id, normal, point

    def __eq__(self, o):
        return isinstance(o, SlideHit) and (self.id, self.normal, self.point) == (o.id, o.normal, o.point)

    def __repr__(self):
        return f"SlideHit(id={self.id}, normal={self.normal}, point={self.point})"


class SlideResult:
    """What `SpatialGrid.move_and_slide` did: ``position`` (the moved shape's center), ``delta`` (how far it moved in
    all), ``hits`` (a tuple of `SlideHit`, in order), ``on_floor``, ``on_wall``, ``on_ceiling`` and ``floor_normal``
    (the floor hit's normal facing most nearly up, or None)."""
    __slots__ = ("position", "delta", "hits", "on_floor", "on_wall", "on_ceiling", "floor_normal")

    def __init__(self, position, delta, hits, on_floor, on_wall, on_ceiling, floor_normal):
        self.position, self.delta, self.hits = position, delta, hits
        self.on_floor, self.on_wall, self.on_ceiling, self.floor_normal = on_floor, on_wall, on_ceiling, floor_normal

    def clip(self, velocity):
        """`velocity` (an ``(x, y)`` pair) with the parts pushing into what was hit taken out: keeps a falling speed
        from building up while standing, and stops a jump at a ceiling."""
        v = _vec(velocity, "velocity")
        hits = (_SlideHit * max(len(self.hits), 1))()
        for k, h in enumerate(self.hits):
            hits[k] = _SlideHit(h.id, _V(*h.normal), _V(*h.point))
        out = _V()
        _check(_L.bk_collide_clip(hits, len(self.hits), v, ctypes.byref(out)))
        return _tup(out)

    def __repr__(self):
        return (f"SlideResult(position={self.position}, delta={self.delta}, hits={len(self.hits)}, "
                f"on_floor={self.on_floor}, on_wall={self.on_wall}, on_ceiling={self.on_ceiling})")


# ------------------------------------------------------------------ shapes


class Shape:
    """A shape to test for collision: a `Rect`, `Circle`, `Polygon` or `Segment` (make one of those). Shapes never
    change and can be compared with ``==``."""
    __slots__ = ("_c",)

    def __init__(self):
        raise TypeError("make a Rect, Circle, Polygon or Segment")

    @staticmethod
    def _wrap(c):
        """The Python shape for a C one."""
        cls = {_RECT: Rect, _CIRCLE: Circle, _POLYGON: Polygon, _SEGMENT: Segment}[c.kind]
        s = object.__new__(cls)
        s._c = c
        return s

    def collide(self, other):
        """How this shape and `other` overlap, as a `Contact` (normal from this shape toward `other`), or None if
        they do not (touching counts as overlapping)."""
        k = _Contact()
        if _check(_L.bk_collide_contact(ctypes.byref(self._c), _shape_arg(other, "other"), ctypes.byref(k))):
            return Contact._from(k)
        return None

    def overlaps(self, other):
        """Whether this shape and `other` overlap (touching counts): the same answer as ``collide(other) is not
        None``."""
        return bool(_check(_L.bk_collide_overlaps(ctypes.byref(self._c), _shape_arg(other, "other"))))

    def raycast(self, from_, to):
        """The first `RayHit` where the segment from `from_` to `to` meets this shape, or None if it misses."""
        h = _RayHit()
        if _check(_L.bk_collide_raycast(ctypes.byref(self._c), _vec(from_, "from_"), _vec(to, "to"),
                                        ctypes.byref(h))):
            return RayHit._from(h)
        return None

    def cast(self, motion, other):
        """Sweeps this shape by `motion` against `other` (which stays put): the first `CastHit`, or None if the
        motion stays clear. Shapes already overlapping hit at once only when the motion goes deeper; a zero motion
        never hits."""
        h = _CastHit()
        if _check(_L.bk_collide_cast(ctypes.byref(self._c), _vec(motion, "motion"), _shape_arg(other, "other"),
                                     ctypes.byref(h))):
            return CastHit._from(h)
        return None

    def contains_point(self, p):
        """Whether the point `p` is inside this shape or on its edge."""
        return bool(_check(_L.bk_collide_contains_point(ctypes.byref(self._c), _vec(p))))

    def aabb(self):
        """The smallest `Rect` holding this shape."""
        out = _Shape()
        _check(_L.bk_collide_aabb(ctypes.byref(self._c), ctypes.byref(out)))
        return Shape._wrap(out)

    def translated(self, d):
        """This shape moved by `d` (an ``(x, y)`` pair), as a new shape."""
        out = _Shape()
        _check(_L.bk_collide_translate(ctypes.byref(self._c), _vec(d, "offset"), ctypes.byref(out)))
        return Shape._wrap(out)

    @property
    def center(self):
        """The center: a rect's or circle's center, a segment's midpoint, a polygon's centroid."""
        out = _V()
        _check(_L.bk_collide_center(ctypes.byref(self._c), ctypes.byref(out)))
        return _tup(out)

    def _key(self):
        c = self._c
        return (c.kind, c.radius, tuple(_tup(c.points[i]) for i in range(c.count)))

    def __eq__(self, o):
        return isinstance(o, Shape) and self._key() == o._key()

    def __hash__(self):
        return hash(self._key())

    def __reduce__(self):
        raise TypeError("collide shapes are not picklable; keep the numbers that made them")


def _made(fn, *args):
    c = _Shape()
    _check(fn(*args, ctypes.byref(c)))
    return c


class Rect(Shape):
    """An axis-aligned rectangle with its top left at ``(x, y)``, ``w`` wide and ``h`` high (a negative size goes
    the other way)."""
    __slots__ = ()

    def __init__(self, x, y, w, h):
        self._c = _made(_L.bk_collide_rect, _num(x, "x"), _num(y, "y"), _num(w, "w"), _num(h, "h"))

    @property
    def x(self):
        """The left edge."""
        return self._c.points[0].x

    @property
    def y(self):
        """The top edge."""
        return self._c.points[0].y

    @property
    def w(self):
        """The width (as 32-bit floats give it: right edge minus left edge)."""
        return self._c.points[1].x - self._c.points[0].x

    @property
    def h(self):
        """The height (bottom edge minus top edge)."""
        return self._c.points[1].y - self._c.points[0].y

    @property
    def min(self):
        """The top left corner."""
        return _tup(self._c.points[0])

    @property
    def max(self):
        """The bottom right corner."""
        return _tup(self._c.points[1])

    def __repr__(self):
        return f"Rect({self.x}, {self.y}, {self.w}, {self.h})"


class Circle(Shape):
    """A circle around `center` (an ``(x, y)`` pair) with `radius` (not negative)."""
    __slots__ = ()

    def __init__(self, center, radius):
        self._c = _made(_L.bk_collide_circle, _vec(center, "center"), _num(radius, "radius"))

    @property
    def radius(self):
        """The radius."""
        return self._c.radius

    def __repr__(self):
        return f"Circle({self.center}, {self.radius})"


class Segment(Shape):
    """A line segment from `a` to `b`, with no thickness."""
    __slots__ = ()

    def __init__(self, a, b):
        self._c = _made(_L.bk_collide_segment, _vec(a, "a"), _vec(b, "b"))

    @property
    def a(self):
        """The start."""
        return _tup(self._c.points[0])

    @property
    def b(self):
        """The end."""
        return _tup(self._c.points[1])

    def __repr__(self):
        return f"Segment({self.a}, {self.b})"


class Polygon(Shape):
    """A strictly convex polygon through 3 to `MAX_POLYGON_POINTS` points, given going either way round (kept
    clockwise on screen)."""
    __slots__ = ()

    def __init__(self, points):
        pts = [_vec(p) for p in points]
        if len(pts) > MAX_POLYGON_POINTS:
            raise ValueError(f"a polygon has at most {MAX_POLYGON_POINTS} points, not {len(pts)}")
        arr = (_V * max(len(pts), 1))(*pts)
        self._c = _made(_L.bk_collide_polygon, arr, len(pts))

    @classmethod
    def rotated_rect(cls, center, size, degrees):
        """A `size` (``(w, h)``) rectangle around `center`, turned `degrees` clockwise on screen."""
        return Shape._wrap(_made(_L.bk_collide_rotated_rect, _vec(center, "center"), _vec(size, "size"),
                                 _num(degrees, "degrees")))

    @classmethod
    def regular(cls, center, radius, sides, degrees=0.0):
        """A regular polygon of `sides` corners (3 to 8) on a circle of `radius` around `center`, the first corner
        straight up, turned `degrees` clockwise on screen."""
        if isinstance(sides, bool) or not isinstance(sides, int):
            raise TypeError(f"sides must be an int, not {type(sides).__name__}")
        if not 0 <= sides < _U32:
            raise ValueError(f"sides must be 3 to {MAX_POLYGON_POINTS}, not {sides}")
        return Shape._wrap(_made(_L.bk_collide_regular, _vec(center, "center"), _num(radius, "radius"), sides,
                                 _num(degrees, "degrees")))

    @property
    def points(self):
        """The corners, clockwise on screen, as a tuple of ``(x, y)`` pairs."""
        return tuple(_tup(self._c.points[i]) for i in range(self._c.count))

    def __repr__(self):
        return f"Polygon({list(self.points)})"


# ------------------------------------------------------------------ the grid


def _ids(fn, *args):
    n = c_size_t()
    _check(fn(*args, None, 0, ctypes.byref(n)))
    while True:
        cap = n.value
        arr = (c_uint32 * max(cap, 1))()
        _check(fn(*args, arr, cap, ctypes.byref(n)))
        if n.value <= cap:
            return list(arr[: n.value])


def _items(fn, typ, *args):
    n = c_size_t()
    _check(fn(*args, None, 0, ctypes.byref(n)))
    while True:
        cap = n.value
        arr = (typ * max(cap, 1))()
        _check(fn(*args, arr, cap, ctypes.byref(n)))
        if n.value <= cap:
            return arr[: n.value]


class SpatialGrid:
    """Shapes kept in a sparse grid of square cells `cell_size` wide (about the size of a typical shape works well),
    for finding what overlaps what without testing every pair. Each shape has an id (an int counting up from 1,
    never reused) and a number of yours (``data``, 0 to 2**64 - 1). Use it as a context manager, or `close` it, to
    free it at once."""

    def __init__(self, cell_size):
        h = c_void_p()
        _check(_L.bk_collide_grid_new(_num(cell_size, "cell_size"), ctypes.byref(h)))
        self._h = h.value

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the grid is closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless."""
        h, self._h = self._h, None
        if h is not None:
            _check(_L.bk_collide_grid_free(h))

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 (nothing to do about it at exit)
            pass

    def insert(self, shape, data=0):
        """Adds `shape` with the number `data`, and returns its new id."""
        out = c_uint32()
        _check(_L.bk_collide_grid_insert(self._handle, _shape_arg(shape), _data(data), ctypes.byref(out)))
        return out.value

    def set_shape(self, id, shape):  # noqa: A002
        """Replaces the shape with id `id`; False if there is no such shape."""
        return bool(_check(_L.bk_collide_grid_set_shape(self._handle, _id(id), _shape_arg(shape))))

    def translate(self, id, d):  # noqa: A002
        """Moves the shape with id `id` by `d`; False if there is no such shape (or the result is not finite)."""
        return bool(_check(_L.bk_collide_grid_translate(self._handle, _id(id), _vec(d, "offset"))))

    def remove(self, id):  # noqa: A002
        """Takes the shape with id `id` out and returns it, or None if there is no such shape."""
        out = _Shape()
        if _check(_L.bk_collide_grid_remove(self._handle, _id(id), ctypes.byref(out))):
            return Shape._wrap(out)
        return None

    def get(self, id):  # noqa: A002
        """The shape with id `id`, or None."""
        out = _Shape()
        if _check(_L.bk_collide_grid_get(self._handle, _id(id), ctypes.byref(out))):
            return Shape._wrap(out)
        return None

    def user_data(self, id):  # noqa: A002
        """The number given with the shape with id `id`, or None if there is no such shape."""
        out = c_uint64()
        if _check(_L.bk_collide_grid_user_data(self._handle, _id(id), ctypes.byref(out))):
            return out.value
        return None

    def set_user_data(self, id, data):  # noqa: A002
        """Changes the number given with the shape; False if there is no such shape."""
        return bool(_check(_L.bk_collide_grid_set_user_data(self._handle, _id(id), _data(data))))

    def set_layers(self, id, layer, mask):  # noqa: A002
        """Puts the shape with id `id` on the layers `layer` (a bit set, usually one bit) and makes it collide only
        with shapes on a layer in `mask`; False if there is no such shape. `pairs` and `contacts` list two shapes only
        when each one's mask holds a layer of the other."""
        return bool(_check(_L.bk_collide_grid_set_layers(self._handle, _id(id), _id(layer, "layer"),
                                                         _id(mask, "mask"))))

    def layers(self, id):  # noqa: A002
        """The shape's ``(layer, mask)``, or None if there is no such shape."""
        layer, mask = c_uint32(), c_uint32()
        if _check(_L.bk_collide_grid_layers(self._handle, _id(id), ctypes.byref(layer), ctypes.byref(mask))):
            return layer.value, mask.value
        return None

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_collide_grid_len(self._handle, ctypes.byref(n)))
        return n.value

    def __contains__(self, id):  # noqa: A002
        if isinstance(id, bool) or not isinstance(id, int) or not 0 <= id < _U32:
            return False
        return bool(_check(_L.bk_collide_grid_get(self._handle, id, None)))

    def __iter__(self):
        return iter(self.ids())

    def ids(self):
        """The ids of every shape, in order."""
        return _ids(_L.bk_collide_grid_ids, self._handle)

    def clear(self):
        """Removes every shape (ids keep counting up)."""
        _check(_L.bk_collide_grid_clear(self._handle))

    @property
    def cell_size(self):
        """The width of a cell."""
        out = c_float()
        _check(_L.bk_collide_grid_cell_size(self._handle, ctypes.byref(out)))
        return out.value

    def query_aabb(self, rect):
        """The ids of the shapes whose bounding rectangles overlap `rect` (a `Rect` or an ``(x, y, w, h)``
        tuple), in order."""
        if isinstance(rect, Rect):
            x, y, w, h = rect.x, rect.y, rect.w, rect.h
        else:
            try:
                x, y, w, h = rect
            except (TypeError, ValueError):
                raise TypeError(f"rect must be a Rect or an (x, y, w, h) tuple, not {rect!r}") from None
        return _ids(_L.bk_collide_grid_query_aabb, self._handle, _num(x, "x"), _num(y, "y"), _num(w, "w"),
                    _num(h, "h"))

    def query_shape(self, shape, ignore=0, mask=ALL_LAYERS):
        """The ids of the shapes overlapping `shape` (touching counts), except `ignore`, on a layer in `mask` (and
        in `ignore`'s mask), in order."""
        return _ids(_L.bk_collide_grid_query_shape, self._handle, _shape_arg(shape), _id(ignore, "ignore"),
                    _id(mask, "mask"))

    def query_point(self, p, ignore=0, mask=ALL_LAYERS):
        """The ids of the shapes holding the point `p` (edges count), except `ignore`, on a layer in `mask` (and
        in `ignore`'s mask), in order."""
        return _ids(_L.bk_collide_grid_query_point, self._handle, _vec(p), _id(ignore, "ignore"), _id(mask, "mask"))

    def pairs(self):
        """Every pair of overlapping shapes whose layers match as ``(a, b)`` with ``a < b``, sorted."""
        return [(p.a, p.b) for p in _items(_L.bk_collide_grid_pairs, _Pair, self._handle)]

    def contacts(self):
        """Every pair of overlapping shapes as ``(a, b, Contact)`` (normal from `a` to `b`), in the order of
        `pairs`."""
        return [(p.a, p.b, Contact._from(p.contact)) for p in _items(_L.bk_collide_grid_contacts, _PairContact,
                                                                     self._handle)]

    def raycast(self, from_, to, ignore=0, mask=ALL_LAYERS):
        """The first shape other than `ignore`, on a layer in `mask` (and in `ignore`'s mask), that the segment
        from `from_` to `to` meets, as ``(id, RayHit)`` (a tie goes to the smaller id), or None."""
        i, h = c_uint32(), _RayHit()
        if _check(_L.bk_collide_grid_raycast(self._handle, _vec(from_, "from_"), _vec(to, "to"),
                                             _id(ignore, "ignore"), _id(mask, "mask"), ctypes.byref(i),
                                             ctypes.byref(h))):
            return i.value, RayHit._from(h)
        return None

    def cast(self, shape, motion, ignore=0, mask=ALL_LAYERS):
        """The first shape other than `ignore`, on a layer in `mask` (and in `ignore`'s mask), that `shape` moved
        by `motion` meets, as ``(id, CastHit)``, or None."""
        i, h = c_uint32(), _CastHit()
        if _check(_L.bk_collide_grid_cast(self._handle, _shape_arg(shape), _vec(motion, "motion"),
                                          _id(ignore, "ignore"), _id(mask, "mask"), ctypes.byref(i),
                                          ctypes.byref(h))):
            return i.value, CastHit._from(h)
        return None

    def move_and_slide(self, shape, motion, *, up=(0.0, -1.0), max_iterations=4, skin=0.01, floor_max_angle=45.0,
                       ignore=0, mask=ALL_LAYERS):
        """Moves `shape` (a character) by `motion` through the grid: it stops `skin` short of what it meets and
        slides along it, at most `max_iterations` sweeps, after first being pushed out of anything it starts in.
        Shape `ignore` is passed through, and only shapes on a layer in `mask` (and in `ignore`'s mask) count. A
        hit counts as floor when its normal is within `floor_max_angle` degrees of `up`, as ceiling within that of
        the opposite, as wall otherwise. Returns a `SlideResult`; the grid is not changed (move the character's own
        shape yourself)."""
        if isinstance(max_iterations, bool) or not isinstance(max_iterations, int):
            raise TypeError(f"max_iterations must be an int, not {type(max_iterations).__name__}")
        if not 0 <= max_iterations < _U32:
            raise ValueError(f"max_iterations must be 0 to {_U32 - 1}, not {max_iterations}")
        opts = _SlideOptions(_vec(up, "up"), max_iterations, _num(skin, "skin"), _num(floor_max_angle,
                                                                                      "floor_max_angle"))
        args = (self._handle, _shape_arg(shape), _vec(motion, "motion"), ctypes.byref(opts), _id(ignore, "ignore"),
                _id(mask, "mask"))
        r, n = _SlideResult(), c_size_t()
        cap = max_iterations + 2
        while True:
            hits = (_SlideHit * cap)()
            _check(_L.bk_collide_grid_move_and_slide(*args, ctypes.byref(r), hits, cap, ctypes.byref(n)))
            if n.value <= cap:
                break
            cap = n.value
        found = tuple(SlideHit(h.id, _tup(h.normal), _tup(h.point)) for h in hits[: n.value])
        floor = _tup(r.floor_normal) if r.has_floor_normal else None
        return SlideResult(_tup(r.position), _tup(r.delta), found, bool(r.on_floor), bool(r.on_wall),
                           bool(r.on_ceiling), floor)

    def __repr__(self):
        if self._h is None:
            return "SpatialGrid(closed)"
        return f"SpatialGrid(cell_size={self.cell_size}, shapes={len(self)})"

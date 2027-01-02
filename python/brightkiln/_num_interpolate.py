"""Curves and surfaces through points (0.39), as `num.interpolate`: splines and Bézier curves, and surfaces through values at scattered places (0.40) (Rust's ``num::interpolate``). Straight lines between points are `num.interp`.

    from brightkiln import num

    s = num.interpolate.Spline.cubic([0, 1, 2, 3], [0.0, 1.0, 0.0, 1.0])
    s(1.5), s.slope(1.5), s.area(0, 3)
    path = num.interpolate.BezierPath.through([(0, 0), (100, 50), (200, 0)])
    path.even(20)                                       # twenty places, equally far apart along it
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_double, c_int32, c_size_t, c_uint32

from .num import _A, _L, _P, _PP, Array, _check, _index, _new, _operand, _sign, stack

_PD = POINTER(c_double)


class _CNearest(Structure):
    _fields_ = [("t", c_double), ("point", c_double * 3), ("distance", c_double)]


_sign({
    "bk_spline_cubic": [_A, _A, c_uint32, c_double, c_double, _PP],
    "bk_spline_monotone": [_A, _A, _PP],
    "bk_spline_at": [_P, c_uint32, c_double, _PD],
    "bk_spline_array": [_P, c_uint32, _A, _PP],
    "bk_spline_area": [_P, c_double, c_double, _PD],
    "bk_spline_free": [_P],
    "bk_bezier_curve": [_PD, c_size_t, c_double, _PD, _PD, _PD],
    "bk_bezier_part": [_PD, c_size_t, c_double, c_double, _PD],
    "bk_bezier_new": [_PD, c_size_t, c_size_t, _PP],
    "bk_bezier_through": [_PD, c_size_t, c_size_t, c_int32, _PP],
    "bk_bezier_free": [_P],
    "bk_bezier_at": [_P, c_double, _PD, _PD],
    "bk_bezier_length": [_P, _PD],
    "bk_bezier_t_at": [_P, c_double, _PD],
    "bk_bezier_bounds": [_P, _PD, _PD],
    "bk_bezier_nearest": [_P, _PD, POINTER(_CNearest)],
    "bk_bezier_even": [_P, c_size_t, _PP],
    "bk_bezier_flat": [_P, c_double, _PP],
    "bk_bezier_curves": [_P, _PP],
    "bk_scattered_new": [_A, _A, c_int32, _PP],
    "bk_scattered_free": [_P],
    "bk_scattered_at": [_P, _A, _PP],
    "bk_scattered_grid": [_P, _A, _A, _PP],
})
_L.bk_spline_live_handles.restype, _L.bk_spline_live_handles.argtypes = c_size_t, []


def live_handles():
    """How many splines and Bézier paths are alive, for finding leaks."""
    return _L.bk_spline_live_handles()


class Spline:
    """A smooth curve through points, made by `Spline.cubic` or `Spline.monotone`. Call it with a place, or an array of them."""

    __slots__ = ("_h", "__weakref__")

    def __init__(self):
        raise TypeError("splines are made with Spline.cubic and Spline.monotone")

    @classmethod
    def _made(cls, fn, *args):
        s = object.__new__(cls)
        s._h = ctypes.c_void_p()
        _check(fn(*args, ctypes.byref(s._h)))
        return s

    def __del__(self, _free=_L.bk_spline_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    @classmethod
    def cubic(cls, x, y, ends="smooth"):
        """The cubic spline through values `y` at places `x`, which have to grow: neither the curve nor its slope nor its bend jumps. `ends` is ``"smooth"`` (the first two pieces are one
        curve, and so are the last two), ``"natural"`` (no bend there), ``"periodic"`` (it begins again after the last point), or the slopes at the two ends."""
        kinds = ("smooth", "natural", None, "periodic")
        first = last = 0.0
        if isinstance(ends, str):
            if ends not in kinds:
                raise ValueError(f"ends must be 'smooth', 'natural', 'periodic' or two slopes, not {ends!r}")
            kind = kinds.index(ends)
        else:
            kind, (first, last) = 2, ends
        return cls._made(_L.bk_spline_cubic, _operand(x), _operand(y), kind, first, last)

    @classmethod
    def monotone(cls, x, y):
        """A smooth curve that never goes beyond the values of neighbouring points (SciPy's ``PchipInterpolator``)."""
        return cls._made(_L.bk_spline_monotone, _operand(x), _operand(y))

    def _at(self, derivative, x):
        if isinstance(x, (int, float)):
            v = c_double()
            _check(_L.bk_spline_at(self._h, derivative, x, ctypes.byref(v)))
            return v.value
        r = _new(_L.bk_spline_array, self._h, derivative, _operand(x))
        return r if isinstance(x, Array) or r.shape else r.item()

    def __call__(self, x):
        """The curve at `x`. Beyond its points it goes on with its last piece, which soon leads far away; a periodic one goes round."""
        return self._at(0, x)

    def slope(self, x):
        """The slope of the curve at `x`."""
        return self._at(1, x)

    def bend(self, x):
        """The bend of the curve at `x`, its second derivative."""
        return self._at(2, x)

    def area(self, low, high):
        """The area under the curve from `low` to `high`."""
        v = c_double()
        _check(_L.bk_spline_area(self._h, low, high, ctypes.byref(v)))
        return v.value


class Surface:
    """A surface through values at scattered places on a plane: for heights, temperatures, or anything that was measured where it could be. It is made of flat triangles, or with ``smooth=True`` it has no edges.

    >>> s = num.interpolate.Surface([(0, 0), (4, 0), (0, 4), (4, 4)], [1.0, 2.0, 3.0, 4.0])
    >>> s(2, 1)
    2.0

    Outside the hull of the places it is NaN. `grid` gives a table for a chart's heat map and contours."""

    __slots__ = ("_h", "__weakref__")

    def __init__(self, points, values, smooth=False):
        points = _operand(points if hasattr(points, "shape") else [tuple(p) for p in points])
        self._h = ctypes.c_void_p()
        _check(_L.bk_scattered_new(points, _operand(values), bool(smooth), ctypes.byref(self._h)))

    def __del__(self, _free=_L.bk_scattered_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    def __call__(self, x, y):
        """The value at a place; for arrays of places along x and along y, which have the same shape, an array of values."""
        x, y = _operand(x), _operand(y)
        if x.shape != y.shape:
            raise ValueError(f"places along x of shape {x.shape}, and along y of shape {y.shape}")
        r = _new(_L.bk_scattered_at, self._h, stack([x.reshape(-1), y.reshape(-1)], 1)).reshape(x.shape)
        return r if r.shape else r.item()

    def grid(self, x, y):
        """The values on a grid: a row for each number in `y`, with a column for each in `x`."""
        return _new(_L.bk_scattered_grid, self._h, _operand(x), _operand(y))


Nearest = _namedtuple("Nearest", "t point distance")
Nearest.__doc__ = "The place on a curve that is nearest to a point: how far along it is, the place itself, and how far that is from the point."


def _points(points):
    """Points as doubles one after the other: ``(numbers, how many, dimensions)``."""
    points = [tuple(map(float, p)) for p in points]
    dims = len(points[0]) if points else 2
    if dims not in (2, 3) or any(len(p) != dims for p in points):
        raise ValueError("points have 2 or 3 numbers, all as many")
    return (c_double * (dims * len(points)))(*(v for p in points for v in p)), len(points), dims


class BezierPath:
    """Bézier curves one after the other, on a plane or in space: from `curves`, each a `Bezier` or its four points, of which each begins exactly where the last one ends."""

    __slots__ = ("_h", "_dims", "__weakref__")

    def __init__(self, curves):
        curves = [c.points if isinstance(c, Bezier) else tuple(c) for c in curves]
        if any(len(c) != 4 for c in curves):
            raise ValueError("a curve has four points")
        numbers, n, self._dims = _points([p for c in curves for p in c])
        self._h = ctypes.c_void_p()
        _check(_L.bk_bezier_new(numbers, n // 4, self._dims, ctypes.byref(self._h)))

    def __del__(self, _free=_L.bk_bezier_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    @classmethod
    def through(cls, points, closed=False):
        """A smooth path through points, or with ``closed=True`` a ring back to the first. Each point pulls only on the curves next to it, and there are no loops or peaks that the points do not
        have."""
        numbers, n, dims = _points(points)
        p = object.__new__(cls)
        p._h, p._dims = ctypes.c_void_p(), dims
        _check(_L.bk_bezier_through(numbers, n, dims, bool(closed), ctypes.byref(p._h)))
        return p

    @property
    def curves(self):
        """Its curves, as a list of `Bezier`."""
        return [Bezier(c) for c in _new(_L.bk_bezier_curves, self._h).tolist()]

    def _two(self, fn, *args):
        a, b = (c_double * self._dims)(), (c_double * self._dims)()
        _check(fn(self._h, *args, a, b))
        return tuple(a), tuple(b)

    def _number(self, fn, *args):
        v = c_double()
        _check(fn(self._h, *args, ctypes.byref(v)))
        return v.value

    def __call__(self, t):
        """The place at `t`, from 0 at the beginning to 1 at the end; each curve has an equal part of that."""
        return self._two(_L.bk_bezier_at, t)[0]

    def velocity(self, t):
        """Where it goes at `t`: how much the place changes for each 1 of `t`."""
        return self._two(_L.bk_bezier_at, t)[1]

    @property
    def length(self):
        """How long it is."""
        return self._number(_L.bk_bezier_length)

    def t_at(self, distance):
        """The `t` at which it is `distance` long from its beginning: for something that moves along it at an even speed."""
        return self._number(_L.bk_bezier_t_at, distance)

    def bounds(self):
        """The corners of the smallest upright box around it: the least and the greatest of each coordinate."""
        return self._two(_L.bk_bezier_bounds)

    def nearest(self, point):
        """The place on it that is `Nearest` to a point."""
        numbers, _, dims = _points([point])
        if dims != self._dims:
            raise ValueError(f"the point has {dims} numbers, and the curve {self._dims} dimensions")
        r = _CNearest()
        _check(_L.bk_bezier_nearest(self._h, numbers, ctypes.byref(r)))
        return Nearest(r.t, tuple(r.point[:dims]), r.distance)

    def even(self, n):
        """`n` places on it, equally far apart along it, as an array with a row for each: with both ends if the ends differ, and round a ring with one distance from the last to the first."""
        n = _index(n, "n")
        if n < 0:
            raise ValueError(f"n is negative: {n}")
        return _new(_L.bk_bezier_even, self._h, n)

    def flat(self, within=0.25):
        """Points on it, a row for each, so that straight lines between them are nowhere further from it than `within`: for drawing it."""
        return _new(_L.bk_bezier_flat, self._h, within)


class Bezier:
    """One Bézier curve from its four points: the two ends, and between them the two that it leans towards. All that a `BezierPath` can be asked goes for it too."""

    __slots__ = ("points", "_numbers", "_dims", "_path")

    def __init__(self, points):
        self._numbers, n, self._dims = _points(points)
        if n != 4:
            raise ValueError(f"a curve has four points, not {n}")
        d = self._dims
        self.points = tuple(tuple(self._numbers[i * d:(i + 1) * d]) for i in range(4))
        self._path = None

    @classmethod
    def line(cls, start, end):
        """A straight line, along which it goes at the same speed."""
        between = [tuple(a + (b - a) * k / 3 for a, b in zip(start, end)) for k in (1, 2)]
        return cls([start, *between, end])

    @classmethod
    def quadratic(cls, points):
        """A curve with one point between its ends, as in TrueType fonts: the same curve with two."""
        a, b, c = points
        return cls([a, tuple(p + (q - p) * 2 / 3 for p, q in zip(a, b)), tuple(p + (q - p) * 2 / 3 for p, q in zip(c, b)), c])

    def __eq__(self, other):
        return self.points == other.points if isinstance(other, Bezier) else NotImplemented

    def __hash__(self):
        return hash(self.points)

    def __repr__(self):
        return f"Bezier({list(self.points)})"

    def _three(self, t):
        r = [(c_double * self._dims)() for _ in range(3)]
        _check(_L.bk_bezier_curve(self._numbers, self._dims, t, *r))
        return [tuple(v) for v in r]

    def __call__(self, t):
        """The place at `t`, from 0 at the beginning to 1 at the end. Equal steps of `t` are not equally long: for that, see `t_at`."""
        return self._three(t)[0]

    def velocity(self, t):
        """Where it goes at `t`, and how fast."""
        return self._three(t)[1]

    def acceleration(self, t):
        """How the velocity changes at `t`."""
        return self._three(t)[2]

    def part(self, start, end):
        """The part from one `t` to another; backwards if the second is less."""
        r = (c_double * (4 * self._dims))()
        _check(_L.bk_bezier_part(self._numbers, self._dims, start, end, r))
        d = self._dims
        return Bezier([r[i * d:(i + 1) * d] for i in range(4)])

    def split(self, t):
        """The part up to `t`, and the part from there on."""
        return self.part(0.0, t), self.part(t, 1.0)

    def reversed(self):
        """The same curve from its end to its beginning."""
        return Bezier(self.points[::-1])

    def _as_path(self):
        if self._path is None:
            self._path = BezierPath([self])
        return self._path

    @property
    def length(self):
        """How long it is, to about 11 digits."""
        return self._as_path().length

    def t_at(self, distance):
        """The `t` at which it is `distance` long from its beginning."""
        return self._as_path().t_at(distance)

    def bounds(self):
        """The corners of the smallest upright box around it."""
        return self._as_path().bounds()

    def nearest(self, point):
        """The place on it that is `Nearest` to a point."""
        return self._as_path().nearest(point)

    def even(self, n):
        """`n` places on it, equally far apart along it, as an array with a row for each."""
        return self._as_path().even(n)

    def flat(self, within=0.25):
        """Points on it, a row for each, so that straight lines between them are nowhere further from it than `within`."""
        return self._as_path().flat(within)

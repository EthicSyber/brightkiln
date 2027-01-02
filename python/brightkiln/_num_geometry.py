"""Points and outlines (0.40), as `num.geometry`: hulls, nearest neighbours, triangles, cells, contour lines, and shapes combined and grown (Rust's ``num::geometry``).

    from brightkiln import num

    stars = num.geometry.scatter(num.random.Generator(1), (0, 0), (640, 480), 20)
    sky = num.geometry.triangulate(stars)
    which, far = num.geometry.Neighbours(stars).nearest((320, 240))

Points are rows of an array, or a list of pairs. An outline is the points around a shape, without the first again at the end, and a shape is a list of outlines: one within another is a hole.
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import POINTER, c_double, c_int32, c_size_t, c_uint32, c_void_p

from .num import _A, _L, _P, _PP, Array, _check, _index, _new, _operand, _several, _sign, concat, zeros

_PD, _PI = POINTER(c_double), POINTER(c_int32)

_sign({
    "bk_geometry_turn": [_PD, _PD, _PD, _PI],
    "bk_geometry_side": [_PD, _PD, _PD, _PD, _PI],
    "bk_geometry_in_circle": [_PD, _PD, _PD, _PD, _PI],
    "bk_geometry_hull": [_A, _PP],
    "bk_geometry_hull_3": [_A, _PP, _PP, _PP, _PP, _PD, _PD],
    "bk_geometry_scatter": [_P, _PD, _PD, c_size_t, c_double, _PP],
    "bk_neighbours_new": [_A, _PP],
    "bk_neighbours_free": [_P],
    "bk_neighbours_nearest": [_P, _A, c_size_t, _PP, _PP],
    "bk_neighbours_within": [_P, _A, c_double, _PP, _PP, _PP],
    "bk_neighbours_pairs": [_P, c_double, _PP],
    "bk_triangulation_new": [_A, _P, _PP],
    "bk_triangulation_free": [_P],
    "bk_triangulation_arrays": [_P, _PP, _PP, _PP],
    "bk_triangulation_find": [_P, _A, _PP, _PP],
    "bk_geometry_triangulate_outlines": [_A, _A, _PP],
    "bk_geometry_voronoi": [_A, _PD, _PD, _PP, _PP],
    "bk_geometry_contours": [_A, _A, _A, c_double, _PP, _PP, _PP],
    "bk_geometry_combine": [_A, _A, _A, _A, c_uint32, _PP, _PP],
    "bk_geometry_untangle": [_A, _A, c_uint32, _PP, _PP],
    "bk_geometry_grow": [_A, _A, c_double, c_uint32, _PP, _PP],
    "bk_geometry_inside": [_A, _A, _A, _PP],
    "bk_geometry_area": [_A, _A, _PD],
})
_L.bk_geometry_live_handles.restype, _L.bk_geometry_live_handles.argtypes = c_size_t, []

COMBINE = ("join", "overlap", "subtract", "differ")
FILLS = ("even-odd", "non-zero")
CORNERS = ("round", "sharp", "cut")


def live_handles():
    """How many neighbours, triangulations and surfaces are alive, for finding leaks."""
    return _L.bk_geometry_live_handles()


def _one_of(v, names, what):
    if v not in names:
        raise ValueError(f"{what} must be one of {', '.join(map(repr, names))}, not {v!r}")
    return names.index(v)


def _point(p, dims, what="a point"):
    p = tuple(map(float, p))
    if len(p) != dims:
        raise ValueError(f"{what} has {dims} numbers here, not {len(p)}")
    return (c_double * dims)(*p)


def _points(points):
    """Points as an array with a row for each."""
    if hasattr(points, "shape"):
        return _operand(points)
    return _operand([p if isinstance(p, (int, float)) else tuple(p) for p in points])


def _asked(at):
    """Places as an array with a row for each, and whether it was only one."""
    a = _operand(at)
    return (a.reshape(1, -1), True) if a.ndim == 1 and a.size else (a, False)


def _outlines(outlines):
    """Outlines as C takes them: their corners one after the other, and how many each has."""
    all = [_points(o) for o in outlines]
    for o in all:
        if o.size and (o.ndim != 2 or o.shape[1] != 2):
            raise ValueError("an outline is a list of corners with two numbers each")
    some = [o.astype("float64") for o in all if o.size]
    return concat(some) if some else zeros((0, 2)), _operand([o.shape[0] for o in all] or zeros(0, "int64"))


def _split(all, counts):
    out, at = [], 0
    for n in counts.tolist():
        out.append(all[at:at + n])
        at += n
    return out


def _exact(fn, dims, *points):
    r = c_int32()
    _check(fn(*(_point(p, dims) for p in points), ctypes.byref(r)))
    return r.value


def turn(a, b, c):
    """Which way it turns from `a` over `b` to `c`: 1 to the left (with y going up), -1 to the right, 0 straight on. Without a mistake, however near to straight it is."""
    return _exact(_L.bk_geometry_turn, 2, a, b, c)


def side(a, b, c, d):
    """On which side of the plane through `a`, `b` and `c` the point `d` is, in space: 1 where those are seen to go counterclockwise, -1 on the other side, 0 on the plane. Without a mistake."""
    return _exact(_L.bk_geometry_side, 3, a, b, c, d)


def in_circle(a, b, c, d):
    """Whether `d` is in the circle through `a`, `b` and `c`: 1 inside, -1 outside, 0 on it. Without a mistake."""
    return _exact(_L.bk_geometry_in_circle, 2, a, b, c, d)


def hull(points):
    """The corners of the smallest convex shape around points on a plane, counterclockwise, as their places in `points`.

    >>> num.geometry.hull([(0, 0), (2, 0), (1, 1), (2, 2), (0, 2)]).tolist()
    [0, 1, 3, 4]"""
    return _new(_L.bk_geometry_hull, _points(points))


Hull3 = _namedtuple("Hull3", "corners faces triangles volume area")
Hull3.__doc__ = """The sheet around points in space, made by `hull_3`: the places of its `corners` in the points, its `faces`, each a list of places that goes counterclockwise as seen from outside, the faces cut into
`triangles` (an array with a row for each), and the `volume` and the `area`."""


def hull_3(points):
    """The smallest convex sheet around points in space, as a `Hull3`. Points that are in one plane make one face, however many they are."""
    points, volume, area = _points(points), c_double(), c_double()
    corners, faces, counts, triangles = _several(4, _L.bk_geometry_hull_3, points, after=(ctypes.byref(volume), ctypes.byref(area)))
    return Hull3(corners, [f.tolist() for f in _split(faces, counts)], triangles, volume.value, area.value)


def scatter(random, low, high, apart):
    """Random points that are nowhere nearer to each other than `apart`, and fill the box from `low` to `high` evenly: for trees, stars, or places to measure at. `random` is a `num.random.Generator`; the box has one to
    three dimensions. An array with a row for each point."""
    low = tuple(low)
    return _new(_L.bk_geometry_scatter, random._h, _point(low, len(low)), _point(high, len(low)), len(low), float(apart))


class Neighbours:
    """Points, sorted so that the nearest ones to a place are found quickly, in any number of dimensions (SciPy's ``cKDTree``).

    >>> n = num.geometry.Neighbours([(0, 0), (3, 0), (3, 4)])
    >>> n.nearest((2.5, 0))
    (1, 0.5)"""

    __slots__ = ("_h", "_shape", "__weakref__")

    def __init__(self, points):
        points = _points(points)
        self._h = c_void_p()
        _check(_L.bk_neighbours_new(points, ctypes.byref(self._h)))
        self._shape = tuple(points.shape)

    def __del__(self, _free=_L.bk_neighbours_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    def __len__(self):
        """How many points there are."""
        return self._shape[0]

    def nearest(self, at, many=None):
        """The point nearest to a place: where it is in the points, and how far away. With `many`, two arrays with so many of them, the nearest first; where there are fewer points, -1 and infinity.
        For an array of places, or a list of them, each result has a row for each."""
        places, one = _asked(at)
        which, far = _several(2, _L.bk_neighbours_nearest, self._h, places, 1 if many is None else _count(many, "many"))
        if many is None:
            which, far = which[:, 0], far[:, 0]
        if not one:
            return which, far
        return (which[0], far[0]) if many is None else (which[0], far[0])

    def within(self, at, radius):
        """All points at most `radius` from a place, the nearest first: where they are in the points, and how far away. For several places, a list of such pairs."""
        places, one = _asked(at)
        counts, which, far = _several(3, _L.bk_neighbours_within, self._h, places, float(radius))
        all = list(zip(_split(which, counts), _split(far, counts)))
        return all[0] if one else all

    def pairs(self, radius):
        """All pairs of points at most `radius` from each other, as an array with a row of two places for each, the smaller first."""
        return _new(_L.bk_neighbours_pairs, self._h, float(radius))

    def __repr__(self):
        return f"<{self._shape[0]} points in {self._shape[1]} dimensions>"


def _count(v, what):
    v = _index(v, what)
    if v < 0:
        raise ValueError(f"{what} is negative: {v}")
    return v


class Triangulation:
    """Points joined to triangles, made by `triangulate`. `points` are those that it was made of, and `triangles` has a row for each, with the places of its corners in the points, counterclockwise."""

    __slots__ = ("_h", "points", "triangles", "__weakref__")

    def __init__(self):
        raise TypeError("num.geometry.triangulate makes these")

    def __del__(self, _free=_L.bk_triangulation_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    @property
    def beyond(self):
        """Which triangle is beyond each side of each triangle, -1 for none: first the side from its first corner to its second."""
        return _several(3, _L.bk_triangulation_arrays, self._h)[1]

    @property
    def edges(self):
        """All sides, each once, as rows of two places in the points."""
        return _several(3, _L.bk_triangulation_arrays, self._h)[2]

    def find(self, at):
        """Which triangle a place is in, -1 for none, and the shares of its corners in the place, which are 1 together: for finding a value there from those at the corners. For several places, two arrays."""
        places, one = _asked(at)
        which, shares = _several(2, _L.bk_triangulation_find, self._h, places)
        return (which[0], shares[0]) if one else (which, shares)

    def __len__(self):
        """How many triangles there are."""
        return self.triangles.shape[0]

    def __bool__(self):
        return True

    def __repr__(self):
        return f"<{len(self)} triangles of {self.points.shape[0]} points>"


def triangulate(points, edges=None):
    """Joins points on a plane to triangles that are as even as can be (Delaunay's), as a `Triangulation`. `edges`, pairs of places in the points, have to be there as sides; they must not cross."""
    t = object.__new__(Triangulation)
    t.points = _points(points)
    if edges is not None:
        edges = _operand(edges if hasattr(edges, "shape") else [tuple(e) for e in edges] or zeros((0, 2), "int64"))
    t._h = c_void_p()
    _check(_L.bk_triangulation_new(t.points, None if edges is None else edges._h, ctypes.byref(t._h)))
    t.triangles = _several(3, _L.bk_triangulation_arrays, t._h)[0]
    return t


def triangulate_outlines(outlines):
    """Cuts a shape into triangles, for drawing it: an array of their corners, a row of three for each, as places in the corners of all outlines one after the other. Outlines must not cross (see `untangle`)."""
    return _new(_L.bk_geometry_triangulate_outlines, *_outlines(outlines))


def voronoi(points, low, high):
    """Which part of the box from `low` to `high` is nearest to each point: a list with an outline for each, in the order of the points. One without corners has no part of the box."""
    return _split(*_several(2, _L.bk_geometry_voronoi, _points(points), _point(low, 2), _point(high, 2)))


Contour = _namedtuple("Contour", "points closed")
Contour.__doc__ = "A line from `contours`: its points, a row for each, and whether it is a ring, which goes on from its last point to its first."


def contours(values, x, y, level):
    """The lines on which a table of values has a level, as on a map of heights: a list of `Contour`. The columns of `values` are at the places `x` and its rows at `y`. To show them, see `Chart.contours`."""
    points, counts, closed = _several(3, _L.bk_geometry_contours, _operand(values), _operand(x), _operand(y), float(level))
    return [Contour(p, c) for p, c in zip(_split(points, counts), closed.tolist())]


def combine(a, b, how="join"):
    """Combines two shapes: ``"join"`` is what is in one of them or in both, ``"overlap"`` what is in both, ``"subtract"`` what is in the first but not in the second, and ``"differ"`` what is in only one.

    >>> wall, window = [(0, 0), (6, 0), (6, 3), (0, 3)], [(1, 1), (2, 1), (2, 2), (1, 2)]
    >>> num.geometry.area(num.geometry.combine([wall], [window], "subtract"))
    17.0

    What comes out is a list of outlines that do not cross: counterclockwise (with y going up) around what is filled, and clockwise around holes."""
    how = _one_of(how, COMBINE, "how")
    return _split(*_several(2, _L.bk_geometry_combine, *_outlines(a), *_outlines(b), how))


def untangle(outlines, fill="even-odd"):
    """Takes the crossings out of outlines. With ``"even-odd"`` that is inside which an odd number of outlines go around, and with ``"non-zero"`` what is gone around more often one way than the other, as in fonts."""
    return _split(*_several(2, _L.bk_geometry_untangle, *_outlines(outlines), _one_of(fill, FILLS, "fill")))


def grow(outlines, by, corners="round"):
    """Makes a shape larger by a distance all around, or smaller by a negative one. Its corners become ``"round"``, stay ``"sharp"`` or are ``"cut"`` off."""
    return _split(*_several(2, _L.bk_geometry_grow, *_outlines(outlines), float(by), _one_of(corners, CORNERS, "corners")))


def inside(outlines, at):
    """Whether a place is in a shape: 1 inside, 0 on an outline, -1 outside. For several places, an array."""
    places, one = _asked(at)
    r = _new(_L.bk_geometry_inside, *_outlines(outlines), places)
    return r[0] if one else r


def area(outlines):
    """How large outlines are. What goes counterclockwise (with y going up) counts, and what goes clockwise is taken away, as holes are in what `combine` and the like give."""
    r = c_double()
    _check(_L.bk_geometry_area(*_outlines(outlines), ctypes.byref(r)))
    return r.value

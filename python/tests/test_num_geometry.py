"""Points and outlines (`num.geometry`), surfaces through scattered places, and contours in charts."""
import gc
import math

import pytest

from brightkiln import num

g = num.geometry
SQUARE = [(0, 0), (4, 0), (4, 4), (0, 4)]
HOLE = [(1, 1), (3, 1), (3, 3), (1, 3)]


def some(n, dims=2, apart=1.0):
    return g.scatter(num.random.Generator(3), (0,) * dims, (n,) * dims, apart)


def test_exact_questions():
    assert [g.turn((0, 0), (1, 0), p) for p in ((2, 1), (2, -1), (2, 0))] == [1, -1, 0]
    # a third of the way is not on the line, in doubles, and it says on which side it is
    assert g.turn((0, 0), (3, 3), (0.1, 0.1)) == 0 and g.turn((0, 0), (3, 3), (0.1, math.nextafter(0.1, 1))) == 1
    assert [g.side((0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, z)) for z in (1, -1, 0)].count(0) == 1
    assert [g.in_circle((1, 0), (0, 1), (-1, 0), p) for p in ((0, 0), (0, -1), (0, -2))] == [1, 0, -1]
    with pytest.raises(ValueError, match="2 numbers"):
        g.turn((0, 0, 0), (1, 0), (2, 1))


def test_hulls():
    assert g.hull([*SQUARE, (2, 2), (2, 0)]).tolist() == [0, 1, 2, 3]
    cube = [(x, y, z) for x in (0, 2) for y in (0, 2) for z in (0, 2)] + [(1, 1, 1)]
    h = g.hull_3(cube)
    assert h.corners.tolist() == list(range(8)) and h.volume == 8 and h.area == 24
    assert sorted(map(len, h.faces)) == [4] * 6 and h.triangles.shape == (12, 3)
    with pytest.raises(num.NumError):
        g.hull([(0, 0, 0)])


def test_scattered_points_keep_their_distance():
    for dims in (1, 2, 3):
        p = some(9, dims)
        assert p.shape[1] == dims and len(g.Neighbours(p).pairs(0.999)) == 0
    assert some(20).tolist() == some(20).tolist()
    for low, high in (((), ()), ((0,) * 4, (1,) * 4)):
        with pytest.raises(num.NumError, match="dimensions"):
            g.scatter(num.random.Generator(1), low, high, 1)


def test_neighbours_beside_looking_at_all():
    points = some(12)
    all, n = points.tolist(), g.Neighbours(points)
    assert len(n) == len(all) and repr(n) == f"<{len(all)} points in 2 dimensions>"
    far = lambda p: sorted((math.hypot(p[0] - q[0], p[1] - q[1]), i) for i, q in enumerate(all))
    for at in ((3, 4), (-5.0, 20.0), (6.5, 6.5)):
        wanted = far(at)
        which, distance = n.nearest(at)
        assert isinstance(which, int) and which == wanted[0][1] and distance == pytest.approx(wanted[0][0])
        which, distance = n.nearest(at, 5)
        assert which.tolist() == [i for _, i in wanted[:5]] and distance.tolist() == pytest.approx([d for d, _ in wanted[:5]])
        assert n.within(at, 3)[0].tolist() == [i for d, i in wanted if d <= 3]
    places = [(3, 4), (6, 6)]
    assert n.nearest(places)[0].tolist() == [n.nearest(p)[0] for p in places]
    assert n.nearest(places, 3)[1].shape == (2, 3)
    assert [w.tolist() for w, _ in n.within(places, 2)] == [n.within(p, 2)[0].tolist() for p in places]
    assert n.pairs(1.5).tolist() == [[i, j] for i, p in enumerate(all) for j, q in enumerate(all) if i < j and math.dist(p, q) <= 1.5]
    few = g.Neighbours([(0, 0, 0, 0, 1)])
    assert few.nearest((0, 0, 0, 0, 0), 2)[0].tolist() == [0, -1] and few.nearest((0,) * 5, 2)[1].tolist() == [1, math.inf]
    for wrong in (lambda: n.nearest((1, 2, 3)), lambda: g.Neighbours([1.0, 2.0]), lambda: n.within((0, 0), -1), lambda: n.nearest((1, 2), -1)):
        with pytest.raises(ValueError):
            wrong()


def test_triangles():
    points = some(8)
    t = g.triangulate(points)
    assert len(t) == t.triangles.shape[0] == t.beyond.shape[0] and bool(t)
    hull = len(g.hull(points))
    assert len(t) == 2 * points.shape[0] - 2 - hull and t.edges.shape[0] == 3 * points.shape[0] - 3 - hull
    assert sum(b == -1 for row in t.beyond.tolist() for b in row) == hull
    which, shares = t.find((4, 4))
    corners = [points.tolist()[i] for i in t.triangles[which].tolist()]
    assert [sum(s * c[k] for s, c in zip(shares.tolist(), corners)) for k in (0, 1)] == pytest.approx([4, 4])
    which, shares = t.find([(4, 4), (99, 99)])
    assert which.tolist()[1] == -1 and math.isnan(shares.tolist()[1][0])
    # an edge that would not be there by itself
    flat = [(0, 0), (4, 1), (8, 0), (4, -1)]
    assert [0, 2] not in g.triangulate(flat).edges.tolist() and [0, 2] in g.triangulate(flat, [(2, 0)]).edges.tolist()
    assert g.triangulate(flat, []).triangles.tolist() == g.triangulate(flat).triangles.tolist()
    for edges in ([(0, 9)], [(0, -1)], [(0.5, 1)], [(0, 1, 2)]):
        with pytest.raises((ValueError, TypeError)):
            g.triangulate(flat, edges)
    with pytest.raises(TypeError):
        g.Triangulation()


def test_cells_and_contours():
    points = some(6)
    cells = g.voronoi(points, (0, 0), (6, 6))
    assert len(cells) == points.shape[0] and sum(g.area([c]) for c in cells) == pytest.approx(36)
    assert all(g.inside([c], p) == 1 for c, p in zip(cells, points.tolist()))
    x = num.linspace(-2, 2, 41)
    hill = x * x + (x * x).reshape(-1, 1)
    ring, = g.contours(hill, x, x, 1)
    assert ring.closed and num.hypot(ring.points[:, 0], ring.points[:, 1]).tolist() == pytest.approx([1] * ring.points.shape[0], abs=2e-3)
    line, = g.contours([[0, 1], [0, 1]], [0, 1], [0, 1], 0.5)
    assert not line.closed and sorted(line.points.tolist()) == [[0.5, 0], [0.5, 1]]
    assert g.contours(hill, x, x, 99) == []


def test_shapes_combined():
    size = lambda how: g.area(g.combine([SQUARE], [[(2, 2), (6, 2), (6, 6), (2, 6)]], how))
    assert [size(how) for how in ("join", "overlap", "subtract", "differ")] == [28, 4, 12, 24]
    ring = g.combine([SQUARE], [HOLE], "subtract")
    assert len(ring) == 2 and g.area(ring) == 12 and g.inside(ring, [(0.5, 2), (2, 2), (1, 2), (9, 9)]).tolist() == [1, -1, 0, -1]
    t = g.triangulate_outlines(ring).tolist()
    corners = [tuple(c) for o in ring for c in o.tolist()]
    assert sum(g.area([[corners[i] for i in row]]) for row in t) == 12
    bow = [(0, 0), (2, 2), (2, 0), (0, 2)]
    assert len(g.untangle([bow])) == 2 and g.area(g.untangle([bow])) == 2
    twice = [(0, 0), (1, 0), (1, 1), (0, 1)] * 2
    assert g.untangle([twice]) == [] and g.area(g.untangle([twice], "non-zero")) == 1
    assert g.area(g.grow([SQUARE], 1, "sharp")) == pytest.approx(36) and g.area(g.grow([SQUARE], -1)) == pytest.approx(4)
    assert 31 < g.area(g.grow([SQUARE], 1, "cut")) < g.area(g.grow([SQUARE], 1)) < 16 + 16 + math.pi
    assert g.combine([], []) == [] and g.area([]) == 0 and g.inside([], (1, 1)) == -1
    assert g.area([num.array(SQUARE)]) == 16
    for wrong in (lambda: g.combine([SQUARE], [], "add"), lambda: g.grow([SQUARE], 1, "soft"), lambda: g.untangle([SQUARE], "odd"), lambda: g.area([[(1, 2, 3)]])):
        with pytest.raises(ValueError):
            wrong()


def test_surfaces_through_scattered_places():
    points = some(9)
    x, y = points[:, 0], points[:, 1]
    for smooth in (False, True):
        s = num.interpolate.Surface(points, 2 * x - y, smooth)
        assert s(x, y).tolist() == pytest.approx((2 * x - y).tolist()) and s(4, 5) == pytest.approx(3)
        assert math.isnan(s(-50, 0)) and s([[4, 5]], [[5, 4]]).shape == (1, 2)
        assert s.grid([4, 5], [3, 4, 5]).tolist() == [pytest.approx([2 * a - b for a in (4, 5)]) for b in (3, 4, 5)]
    bowl = num.interpolate.Surface(points, x * x + y * y, smooth=True)
    flat = num.interpolate.Surface(points, x * x + y * y)
    assert abs(bowl(4, 5) - 41) < abs(flat(4, 5) - 41)
    with pytest.raises(ValueError):
        bowl([1, 2], [1])
    with pytest.raises(num.NumError):
        num.interpolate.Surface(points, [1.0])


def test_contours_in_a_chart():
    x = num.linspace(-2, 2, 21)
    hill = num.exp(-(x * x) - (x * x).reshape(-1, 1))
    c = num.Chart(size=(200, 150)).heat_map(hill).contours(hill, color=(0, 0, 0))
    assert len(c) == 2 and "<svg" in c.to_svg()
    few, many = (num.Chart().contours(hill, levels, extent=(-2, 2, -2, 2)).to_svg() for levels in ([0.5], [0.2, 0.5, 0.8]))
    assert len(few) < len(many)
    with pytest.raises(num.NumError):
        num.Chart().contours(hill, [math.nan])


def test_nothing_is_left():
    gc.collect()
    before = g.live_handles()
    t, n = g.triangulate(SQUARE), g.Neighbours(SQUARE)
    s = num.interpolate.Surface(SQUARE, [1, 2, 3, 4])
    assert g.live_handles() == before + 3
    del t, n, s
    gc.collect()
    assert g.live_handles() == before

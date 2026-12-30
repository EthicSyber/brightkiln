"""The collide module: shapes and their tests, the spatial grid against testing every shape, move-and-slide, and
misuse. Runs anywhere (no window needed)."""
import gc
import math
import os
import re

import pytest
from hypothesis import example, given, settings
from hypothesis import strategies as st

import brightkiln as bk
from brightkiln import collide as co

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def close(a, b, eps=1e-4):
    return all(abs(x - y) <= eps for x, y in zip(a, b))


def test_constants_match_the_c_header():
    header = open(os.path.join(ROOT, "include", "brightkiln.h"), encoding="utf-8").read()
    defined = dict(re.findall(r"#define BK_COLLIDE_(\w+) (\d+)\n", header))
    assert int(defined["MAX_POLYGON_POINTS"]) == co.MAX_POLYGON_POINTS
    assert [int(defined[k]) for k in ("RECT", "CIRCLE", "POLYGON", "SEGMENT")] == [co._RECT, co._CIRCLE,
                                                                                  co._POLYGON, co._SEGMENT]


def test_shapes():
    r = co.Rect(10, 20, -4, 5)
    assert (r.x, r.y, r.w, r.h, r.min, r.max) == (6, 20, 4, 5, (6, 20), (10, 25))
    assert r == co.Rect(6, 20, 4, 5) and hash(r) == hash(co.Rect(6, 20, 4, 5)) and r != co.Rect(6, 20, 4, 6)
    assert repr(r) == "Rect(6.0, 20.0, 4.0, 5.0)" and r.center == (8, 22.5)
    c = co.Circle((1, 2), 3)
    assert (c.center, c.radius) == ((1, 2), 3) and c.aabb() == co.Rect(-2, -1, 6, 6)
    s = co.Segment((0, 0), (4, 2))
    assert (s.a, s.b, s.center) == ((0, 0), (4, 2), (2, 1))
    p = co.Polygon([(0, 0), (0, 10), (10, 0)])
    (ax, ay), (bx, by), (cx, cy) = p.points
    assert (bx - ax) * (cy - by) - (by - ay) * (cx - bx) > 0  # kept clockwise on screen
    assert set(p.points) == set(co.Polygon([(0, 0), (10, 0), (0, 10)]).points) and p == co.Polygon(p.points)
    assert len(co.Polygon.regular((0, 0), 5, 6).points) == 6
    q = co.Polygon.rotated_rect((0, 0), (4, 2), 90)
    assert close(sorted(q.aabb().min), sorted((-1, -2)))
    assert set(p.translated((1, 1)).points) == {(1, 1), (1, 11), (11, 1)}
    assert isinstance(r.translated((1, 0)), co.Rect)
    with pytest.raises(TypeError):
        co.Shape()


def test_bad_shapes():
    with pytest.raises(ValueError, match="convex"):
        co.Polygon([(0, 0), (5, 5), (10, 10)])
    with pytest.raises(ValueError):
        co.Polygon([(0, 0), (1, 0)])
    with pytest.raises(ValueError):
        co.Polygon([(math.cos(k), math.sin(k)) for k in range(9)])
    with pytest.raises(ValueError):
        co.Polygon.regular((0, 0), 5, 9)
    with pytest.raises(ValueError, match="radius"):
        co.Circle((0, 0), -1)
    with pytest.raises(ValueError):
        co.Rect(float("nan"), 0, 1, 1)
    with pytest.raises(ValueError):
        co.Rect(0, 0, 1, 1).translated((float("inf"), 0))
    with pytest.raises(TypeError):
        co.Circle(5, 1)
    with pytest.raises(TypeError):
        co.Rect("0", 0, 1, 1)
    with pytest.raises(TypeError):
        co.Rect(0, 0, 1, 1).overlaps((0, 0, 1, 1))


def test_tests_between_shapes():
    a, b = co.Rect(0, 0, 10, 10), co.Rect(8, 2, 10, 10)
    k = a.collide(b)
    assert close(k.normal, (1, 0)) and math.isclose(k.depth, 2) and 1 <= len(k.points) <= 2
    assert a.overlaps(b) and b.collide(a).normal == (-k.normal[0], -k.normal[1])
    assert a.collide(co.Rect(10, 0, 5, 5)).depth == 0  # touching counts
    c = co.Circle((50, 5), 4)
    assert a.collide(c) is None and not a.overlaps(c)
    h = c.raycast((30, 5), (70, 5))
    assert math.isclose(h.t, 0.4, abs_tol=1e-5) and close(h.normal, (-1, 0)) and not h.inside
    assert c.raycast((50, 5), (70, 5)).inside and c.raycast((30, 50), (70, 50)) is None
    ch = a.cast((100, 0), c)
    assert 0.3 < ch.t < 0.37 and close(ch.normal, (-1, 0)) and not ch.start_overlap
    assert a.cast((0, 0), c) is None
    assert a.contains_point((10, 10)) and not a.contains_point((10.5, 10))


def test_grid_ids_data_and_queries():
    with co.SpatialGrid(16) as g:
        assert g.cell_size == 16 and len(g) == 0
        a = g.insert(co.Rect(0, 0, 10, 10), data=7)
        b = g.insert(co.Rect(5, 5, 10, 10), data=8)
        c = g.insert(co.Circle((100, 100), 5), data=2**64 - 1)
        assert (a, b, c) == (1, 2, 3) and list(g) == [1, 2, 3] and len(g) == 3
        assert g.user_data(c) == 2**64 - 1 and g.set_user_data(a, 70) and g.user_data(a) == 70
        assert g.get(b) == co.Rect(5, 5, 10, 10) and b in g and 99 not in g and "x" not in g
        assert g.query_point((7, 7)) == [a, b] and g.query_point((7, 7), ignore=a) == [b]
        assert g.query_shape(co.Rect(0, 0, 10, 10), ignore=a) == [b]
        assert g.query_aabb((90, 90, 20, 20)) == [c] == g.query_aabb(co.Rect(90, 90, 20, 20))
        assert g.pairs() == [(a, b)]
        (pa, pb, k), = g.contacts()
        assert (pa, pb) == (a, b) and math.isclose(k.depth, 5)
        assert g.raycast((-20, 7), (200, 7))[0] == a and g.raycast((-20, 7), (200, 7), ignore=a)[0] == b
        hit = g.cast(co.Circle((100, 50), 5), (0, 100))
        assert hit[0] == c and close(hit[1].normal, (0, -1))
        assert g.cast(co.Circle((100, 50), 5), (0, 100), ignore=c) is None

        assert g.remove(a) == co.Rect(0, 0, 10, 10)
        assert g.remove(a) is None and g.get(a) is None and g.user_data(a) is None
        assert not g.set_shape(a, co.Rect(0, 0, 1, 1)) and not g.translate(a, (1, 1))
        assert g.translate(b, (100, 0)) and g.get(b) == co.Rect(105, 5, 10, 10)
        g.clear()
        assert len(g) == 0 and g.insert(co.Rect(0, 0, 1, 1)) == 4  # never reused
        with pytest.raises(ValueError):
            g.get(-1)
        with pytest.raises(ValueError):
            g.insert(co.Rect(0, 0, 1, 1), data=-1)
        with pytest.raises(TypeError):
            g.get(1.0)
        assert "SpatialGrid(cell_size=16.0, shapes=1)" == repr(g)
    with pytest.raises(bk.BrightkilnError):
        len(g)
    with pytest.raises(ValueError):
        co.SpatialGrid(0)


def test_handles_are_freed():
    gc.collect()
    before = co.live_handles()
    g = co.SpatialGrid(8)
    assert co.live_handles() == before + 1
    del g
    gc.collect()
    assert co.live_handles() == before
    g = co.SpatialGrid(8)
    g.close()
    g.close()
    assert co.live_handles() == before and repr(g) == "SpatialGrid(closed)"


def test_layers_and_masks():
    with co.SpatialGrid(32) as g:
        a = g.insert(co.Rect(0, 0, 10, 10))
        b = g.insert(co.Rect(5, 5, 10, 10))
        assert g.layers(a) == (co.DEFAULT_LAYER, co.ALL_LAYERS) and g.layers(999) is None
        assert g.pairs() == [(a, b)]
        assert g.set_layers(b, 2, 4) and not g.set_layers(999, 1, 1)
        assert g.layers(b) == (2, 4)
        assert g.pairs() == [] and g.contacts() == []
        assert g.query_point((7, 7)) == [a, b]
        assert g.query_point((7, 7), mask=2) == [b]
        assert g.query_point((7, 7), ignore=b) == []          # b's own mask (4) leaves out a
        assert g.query_shape(co.Rect(0, 0, 20, 20), mask=1) == [a]
        assert g.raycast((-5, 7), (30, 7), mask=2)[0] == b
        assert g.cast(co.Circle((-20, 12), 2), (40, 0), mask=4) is None
        assert g.move_and_slide(co.Rect(-30, 0, 10, 10), (60, 0), mask=2).hits[0].id == b
        with pytest.raises(ValueError):
            g.set_layers(a, -1, 0)
        with pytest.raises(ValueError):
            g.query_point((0, 0), mask=2**32)


def test_move_and_slide_onto_a_floor():
    with co.SpatialGrid(32) as g:
        floor = g.insert(co.Rect(-100, 50, 200, 10))
        body = co.Circle((0, 20), 10)
        me = g.insert(body)
        r = g.move_and_slide(body, (20, 100), ignore=me)
        assert r.on_floor and not r.on_wall and not r.on_ceiling and close(r.floor_normal, (0, -1))
        assert r.hits[0].id == floor and 39.9 < r.position[1] < 40 and abs(r.position[0] - 20) < 0.05
        assert close(r.delta, (r.position[0] - 0, r.position[1] - 20))
        assert close(r.clip((3, 9)), (3, 0)) and close(r.clip((3, -9)), (3, -9))
        free = g.move_and_slide(body, (0, -5), ignore=me)
        assert free.hits == () and free.floor_normal is None and close(free.position, (0, 15))
        wall = g.move_and_slide(body, (0, 100), up=(1, 0), ignore=me)
        assert wall.on_wall and not wall.on_floor
        with pytest.raises(ValueError, match="skin"):
            g.move_and_slide(body, (0, 1), skin=-1)
        with pytest.raises(ValueError):
            g.move_and_slide(body, (0, 1), max_iterations=-1)


# ------------------------------------------------------------------ properties

coord = st.floats(-200, 200, allow_nan=False, width=32)
size = st.floats(0, 80, allow_nan=False, width=32)


@st.composite
def shapes(draw):
    kind = draw(st.sampled_from(["rect", "circle", "segment", "polygon"]))
    x, y = draw(coord), draw(coord)
    if kind == "rect":
        return co.Rect(x, y, draw(size), draw(size))
    if kind == "circle":
        return co.Circle((x, y), draw(size))
    if kind == "segment":
        return co.Segment((x, y), (draw(coord), draw(coord)))
    return co.Polygon.regular((x, y), draw(st.floats(1, 60, width=32)), draw(st.integers(3, 8)),
                              draw(st.floats(0, 360, width=32)))


@settings(max_examples=60, deadline=None)
@given(st.lists(shapes(), max_size=14), shapes(), st.floats(4, 120, width=32))
# (0.38: a rectangle this thin held points beside it)
@example([co.Rect(0, 0, 0, 0), co.Rect(0.5, 0, 1, 1.401298464324817e-45)], co.Rect(0, 0, 0, 0), 4.0)
def test_grid_agrees_with_testing_every_shape(items, probe, cell):
    with co.SpatialGrid(cell) as g:
        ids = [g.insert(s, data=k) for k, s in enumerate(items)]
        assert g.ids() == ids and [g.user_data(i) for i in ids] == list(range(len(items)))
        assert g.query_shape(probe) == [i for i, s in zip(ids, items) if probe.overlaps(s)]
        p = probe.center
        assert g.query_point(p) == [i for i, s in zip(ids, items) if s.contains_point(p)]
        want_pairs = [(ids[j], ids[k]) for j in range(len(items)) for k in range(j + 1, len(items))
                      if items[j].overlaps(items[k])]
        assert g.pairs() == want_pairs
        assert [(a, b, k) for a, b, k in g.contacts()] == [(a, b, g.get(a).collide(g.get(b))) for a, b in want_pairs]


@settings(max_examples=60, deadline=None)
@given(st.lists(shapes(), min_size=1, max_size=12), coord, coord, coord, coord)
def test_grid_raycast_finds_the_first_hit(items, x0, y0, x1, y1):
    with co.SpatialGrid(32) as g:
        ids = [g.insert(s) for s in items]
        hits = [(s.raycast((x0, y0), (x1, y1)), i) for i, s in zip(ids, items)]
        hits = [(h.t, i, h) for h, i in hits if h is not None]
        got = g.raycast((x0, y0), (x1, y1))
        if not hits:
            assert got is None
        else:
            t = min(h[0] for h in hits)
            assert got is not None and math.isclose(got[1].t, t, abs_tol=1e-5)
            assert got[1] == g.get(got[0]).raycast((x0, y0), (x1, y1))


@settings(max_examples=40, deadline=None)
@given(st.lists(shapes(), max_size=10), shapes(), coord, coord)
# (0.38: the way out of shapes this close was read from rounding errors)
@example([co.Rect(0, -1.0000100135803223, 2, 0)], co.Segment((0, -5), (-4.523797960548069e-22, 0)), 1.0, 0.0)
def test_slides_never_end_inside_anything(items, body, mx, my):
    with co.SpatialGrid(40) as g:
        for s in items:
            g.insert(s)
        if any(body.collide(s) and body.collide(s).depth > 0.02 for s in items):
            return  # starting inside is covered by the Rust tests
        r = g.move_and_slide(body, (mx, my))
        moved = body.translated(r.delta)
        # Pushed out of one shape, it can end in the next: at most 4 times, each time 0.01 (the skin) further.
        most = 0.061 if any(body.overlaps(s) for s in items) else 0.02
        for s in items:
            k = moved.collide(s)
            assert k is None or k.depth < most

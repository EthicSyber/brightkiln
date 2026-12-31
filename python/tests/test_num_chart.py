"""Charts: `num.Chart`, smooth shapes, and the chart widget (0.39). The pictures themselves are tested in Rust (tests/charts.rs); here it is that each argument goes where it belongs."""
import copy
import gc
import math
import os
import xml.etree.ElementTree as ET

import pytest

import brightkiln as bk
from brightkiln import _L, gpu, image, num, text, ui
from test_gpu import both, ctx  # noqa: F401 (a fixture)

NAN = math.nan


@pytest.fixture(autouse=True)
def nothing_left():
    def count():
        gc.collect()
        return _L.bk_chart_live_handles(), num.Array.live_handles(), _L.bk_buffer_live_handles()

    before = count()
    yield
    assert count() == before


def words(chart):
    return ["".join(t.itertext()) for t in ET.fromstring(chart.to_svg()).iter("{http://www.w3.org/2000/svg}text")]


def test_a_chart_in_a_few_lines(tmp_path):
    chart = num.Chart(title="Speed by run", xlabel="run", ylabel="m/s", size=(400, 300))
    assert chart.line([3.0, 4.0, 3.5], label="mean", yerr=0.5).line(num.array([1, 2, 3]), label="least", dashed=True) is chart
    assert len(chart) == 2 and bool(num.Chart()) and chart.size == (400, 300)
    w = words(chart)
    assert {"Speed by run", "run", "m/s", "mean", "least"} <= set(w)
    assert chart.save(tmp_path / "speed.svg") is chart
    chart.save(os.fsencode(tmp_path / "speed.png"))
    assert (tmp_path / "speed.svg").read_text("utf-8") == chart.to_svg() == chart._repr_svg_()
    assert image.load(str(tmp_path / "speed.png")).get_size() == (800, 600)
    assert chart.to_png(0.5)[:4] == b"\x89PNG" and chart.to_surface().get_size() == (400, 300)
    with pytest.raises(ValueError):
        chart.save(tmp_path / "speed.gif")
    with pytest.raises(OSError):
        chart.save(tmp_path / "none" / "speed.svg")


def test_every_kind_and_option():
    c = num.Chart(xscale="log", yscale="log", theme="dark")
    c.scatter([1, 10, 100], [1, 2, 3], color=(255, 0, 0), width=12, marker="diamond", xerr=([0.5, 5, 50], [1, 1, 1]), yerr=[1, 1, 1])
    assert "#ff0000" in c.to_svg()
    b = num.Chart().bar(["a", "b & c"], [1, -2], label="one", width=20, yerr=0.1).bar([0, 1], [2, 3], label="two").set_sideways()
    assert {"a", "b & c", "one", "two"} <= set(words(b))
    assert "one" not in words(b.set_legend(False)) and "one" in words(b.set_legend(None))
    assert "a" not in words(b.set_names("x", []))
    h = num.Chart().histogram([1, 2, 2, 3, 9], bins=4, range=(1, 5), density=True, label="h", color=(1, 2, 3)).set_legend(True)
    assert "h" in words(h) and h.layout().x_range[0] <= 1
    m = num.Chart().heat_map([[1, NAN], [3, 4]], extent=(0, 10, 0, 5)).set_label("color", "strength").set_middle(2.0)
    assert "strength" in words(m) and m.layout().x_range == (0.0, 10.0)
    m.set_middle(None).set_grid(False).set_background((1, 2, 3)).set_theme("light")
    assert m.to_surface().get_at((0, 0)) == (1, 2, 3, 255)
    m.set_background((0, 0, 0, 0))
    assert m.to_surface().get_at((0, 0))[3] == 0
    m.set_background(None)
    assert m.to_surface().get_at((0, 0))[3] == 255
    assert len(m.clear()) == 0
    m.set_fonts(text.FontSet()).to_svg()


def test_numpy_arrays():
    np = pytest.importorskip("numpy")
    a = num.Chart().line(np.arange(5), np.arange(5) ** 2).histogram(np.arange(9.0)).heat_map(np.eye(3)).bar(np.arange(3), np.ones(3, "f4"))
    b = num.Chart().line(range(5), [0, 1, 4, 9, 16]).histogram(list(range(9))).heat_map([[1, 0, 0], [0, 1, 0], [0, 0, 1]]).bar(range(3), [1, 1, 1])
    assert a.to_svg() == b.to_svg()


def test_copies_are_their_own():
    a = num.Chart("one").line([1, 2])
    for b in (copy.copy(a), copy.deepcopy(a), a.copy()):
        before = a.to_svg()
        assert b.to_svg() == before
        b.set_title("two").line([3, 4])
        assert len(a) == 1 and a.to_svg() == before != b.to_svg()


def test_places():
    c = num.Chart(xscale="log").line([1, 10, 100], [0, 1, 2]).set_range("x", 1, 100).set_range("y", 0)
    at = c.layout((640, 480))
    left, top, right, bottom = at.plot
    assert at.x_range == (1.0, 100.0) and at.y_range[0] == 0
    assert at.position(1, 0) == pytest.approx((left, bottom)) and at.position(10, 0)[0] == pytest.approx((left + right) / 2)
    assert at.numbers(*at.position(20, 1.5)) == pytest.approx((20, 1.5))
    assert at.position(0, 1) is None and at.position(1, NAN) is None
    c.set_range("x", None, None).set_scale("x", "linear")
    assert at.x_range == (1.0, 100.0) and at.position(1, 0) == pytest.approx((left, bottom))  # as it was then
    with pytest.raises(TypeError):
        type(at)()


def test_drawn_on_a_surface():
    c = num.Chart(size=(100, 80)).line([1, 2, 1])
    s = bk.Surface((100, 80))
    assert c.draw(s) is c and s.to_bytes() == c.to_surface().to_bytes()
    big = bk.Surface((300, 200))
    c.draw(big, (50, 20, 200, 160), scale=2)
    assert big.get_at((49, 19))[3] == 0 and big.get_at((50, 20))[3] == 255
    for bad in (0, -1, NAN, math.inf):
        with pytest.raises(ValueError):
            c.draw(s, scale=bad)
    with pytest.raises(TypeError):
        c.draw("nothing")


def test_mistakes_are_named():
    c = num.Chart()
    for wrong in (
        lambda: c.line([1, 2], [1]), lambda: c.line([[1, 2]], [[1, 2]]), lambda: c.line([1, 2], yerr=[1]), lambda: c.line([1], width=0), lambda: c.line([1], width=NAN),
        lambda: c.scatter([1], [1], marker="star"), lambda: c.heat_map([1, 2]), lambda: c.heat_map([[1]], extent=(0, 0, 1, 2)), lambda: c.set_scale("z", "log"),
        lambda: c.set_scale("x", "square"), lambda: c.set_range("x", 2, 1), lambda: c.set_range("x", NAN, 1), lambda: c.set_size((0, 5)), lambda: c.set_size((5, 1e9)),
        lambda: c.set_theme("blue"), lambda: num.Chart(theme=None), lambda: c.to_surface(0), lambda: c.to_png(1e9),
    ):
        with pytest.raises(ValueError):
            wrong()
    for wrong in (lambda: num.Chart(5), lambda: c.set_label("x", None), lambda: c.line([1j]), lambda: c.line(["a"]), lambda: c.set_names("x", [1])):
        with pytest.raises((TypeError, ValueError)):
            wrong()
    assert len(c) == 0


def test_smooth_shapes():
    s = bk.Surface((40, 40))
    bk.draw.smooth_ellipse(s, (255, 255, 255), (4.5, 4.5, 20, 20))
    assert s.get_at((14, 14)) == (255, 255, 255, 255) and 100 < s.get_at((4, 14))[3] < 150 and s.get_at((3, 14))[3] == 0
    s.fill((0, 0, 0))
    bk.draw.smooth_polygon(s, (0, 255, 0), [(10.5, 10), (30, 10), (30, 30), (10.5, 30)])
    assert s.get_at((20, 20)) == (0, 255, 0, 255) and 120 <= s.get_at((10, 20))[1] <= 135
    s.fill((0, 0, 0))
    bk.draw.smooth_line(s, (0, 0, 255), [(5, 5), (35, 5), (35, 35)], width=4, closed=True)
    assert s.get_at((20, 20))[2] == 255 and s.get_at((10, 30))[2] == 0
    for wrong in (NAN, -1, 5000):
        with pytest.raises((ValueError, bk.BrightkilnError)):
            bk.draw.smooth_line(s, (0, 0, 255), [(5, 5), (35, 5)], width=wrong)
    with pytest.raises(TypeError):
        bk.draw.smooth_ellipse(5, (0, 0, 0), (1, 2, 3, 4))


def test_on_the_gpu(ctx):  # noqa: F811
    chart = num.Chart().line([1, 3, 2], label="a").scatter([0, 1], [2, 2])

    def scene(t):
        bk.draw.smooth_polygon(t, (200, 90, 10, 200), [(5.5, 5), (60, 20.5), (30, 70)])
        bk.draw.smooth_line(t, (20, 90, 210), [(5, 90), (50.5, 60), (140, 95)], 3.5, closed=True)
        bk.draw.smooth_ellipse(t, (20, 190, 90, 99), (70, 10, 50, 40.5))
        chart.draw(t, (60, 50, 120, 90))

    both(ctx, (170, 120), scene, tol=2)
    assert gpu.HAS_GPU


def test_the_widget():
    chart = num.Chart().line([1, 3, 2])
    u = ui.Ui(300, 200)
    w = u.add_chart(u.root, chart)
    u.set_size(w, ui.Size.fill(), ui.Size.fill())
    s = bk.Surface((300, 200))
    u.draw(s)
    assert u.kind(w) == "chart" and "chart" in ui.KINDS
    x, y = u.chart_at(w, 150, 100)
    assert 0.5 < x < 1.5 and 1 < y < 3 and u.chart_at(w, 0, 0) is None
    before = s.to_bytes()
    chart.set_theme("dark")
    u.draw(s)
    assert s.to_bytes() == before
    u.set_chart(w, chart)
    u.draw(s)
    assert s.to_bytes() != before
    with pytest.raises(TypeError):
        u.add_chart(u.root, "chart")
    with pytest.raises(ValueError):
        u.set_chart(u.root, chart)
    with pytest.raises(ValueError):
        u.chart_at(u.root, 1, 1)

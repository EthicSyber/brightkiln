"""Fitting, least values within limits, and differential equations in Python (0.40), beside SciPy where it is there."""
import gc
import math

import pytest

from brightkiln import num
from brightkiln.num import ode, optimize

TIMES, HEAT = [0, 5, 10, 15, 20, 25, 30], [902, 548, 331, 200, 123, 73, 46]


def cooling(t, a, k):
    return a * num.exp(-k * t)


def near(a, b, off):
    a, b = num.array(a, "float64"), num.array(b, "float64")
    assert a.shape == b.shape and (abs(a - b) / (abs(b) + 1e-300)).max() <= off, (a, b)


def test_fitting():
    f = optimize.fit(cooling, TIMES, HEAT, [500, 0.05])
    near(f.x, [902.3, 0.1001], 1e-3)
    near(f.errors, [1.03, 0.00021], 0.02)
    near([f.covariance[0, 0] ** 0.5, f.covariance[1, 1] ** 0.5], f.errors, 1e-12)
    near(f.residuals, num.array(HEAT) - cooling(num.array(TIMES), *f.x), 1e-9)
    assert f.weights.tolist() == [1.0] * 7 and isinstance(f.calls, int)
    # the slopes by num.autodiff, or given
    exact = optimize.fit(cooling, TIMES, HEAT, [500, 0.05], exact=True)
    own = optimize.fit(cooling, TIMES, HEAT, [500, 0.05], slope=lambda t, a, k: [num.exp(-k * t), -a * t * num.exp(-k * t)])
    near(exact.x, f.x, 1e-7)
    near(own.x, exact.x, 1e-12)
    assert own.calls == exact.calls < f.calls
    # limits, noise, outliers
    held = optimize.fit(cooling, TIMES, HEAT, [500, 0.05], low=0, high=[None, 0.09])
    assert held.x[1] == 0.09 and held.errors[1] == 0.0
    sure = optimize.fit(cooling, TIMES, HEAT, [500, 0.05], noise=2.0, noise_is_known=True, exact=True)
    near(sure.x, exact.x, 1e-9)
    near(sure.residuals, exact.residuals / 2, 1e-6)
    wild = list(HEAT)
    wild[3] = 700
    for way in ("ignore", "soften"):
        w = optimize.fit(cooling, TIMES, wild, [500, 0.05], outliers=way, outlier_size=5 if way == "soften" else None)
        near(w.x, f.x, 5e-2 if way == "soften" else 2e-3)
        assert w.weights[3] < 0.1
    # several things, and values in a table
    a, b = num.arange(6.0).reshape(2, 3), num.array([[1.0, 0.5, 2.0], [3.0, 1.0, 0.0]])
    t = optimize.fit(lambda x, p, q, r: p * x[0] + q * x[1] + r, (a, b), 2 * a - b + 5, [1, 1, 1], exact=True)
    near(t.x, [2, -1, 5], 1e-12)
    assert t.residuals.shape == t.weights.shape == (2, 3)


def test_least_squares():
    def arm(a):
        return [3 * num.cos(a[0]) + 2 * num.cos(a[0] + a[1]) - 1, 3 * num.sin(a[0]) + 2 * num.sin(a[0] + a[1]) - 4]

    plain, exact = optimize.least_squares(arm, [0.5, 0.5]), optimize.least_squares(arm, [0.5, 0.5], exact=True)
    near(plain.x, exact.x, 1e-9)
    assert plain.squares < 1e-20 and exact.squares < 1e-25
    line = optimize.least_squares(lambda p: p[0] * num.arange(4.0) - 3, [0.0], slope=lambda p: num.arange(4.0).reshape(4, 1))
    near(line.x, [18 / 14], 1e-14)
    r = optimize.root_system(arm, [0.5, 0.5], exact=True)
    near(r.x, exact.x, 1e-12)
    near(optimize.root_system(lambda p: [p[0] ** 2 - p[1], p[1] - 2], [1, 1], slope=lambda p: [[2 * p[0], -1], [0, 1]]).x, [2**0.5, 2], 1e-15)


def test_within_limits():
    def size(b):
        return -b[0] * b[0] * b[1]

    def sheet(b):
        return 2 * b[0] * b[0] + 4 * b[0] * b[1]

    for exact in (False, True):
        m = optimize.minimize_within(size, [1, 1], low=0, high=[None, 3], conditions=[(sheet, None, 12)], exact=exact)
        near(m.x, [2**0.5] * 2, 1e-6)
        m = optimize.minimize_within(lambda p: (p[0] - 2) ** 2 + p[1] ** 2, [0, 0], linear=[([1, 1], 1, 1)], exact=exact)
        near(m.x, [1.5, -0.5], 1e-7)
    given = optimize.minimize_within(
        size, [1, 1], low=0, slope=lambda b: [-2 * b[0] * b[1], -b[0] * b[0]], conditions=[(sheet, None, 12, lambda b: [4 * b[0] + 4 * b[1], 4 * b[0]])]
    )
    near(given.x, [2**0.5] * 2, 1e-8)
    m = optimize.minimize_within(lambda p: abs(p[0] - 2) + abs(p[1]), [0, 1], high=1, method="simplex")
    assert m.x[0] == 1.0 and abs(m.x[1]) < 1e-6
    with pytest.raises(num.NumError, match="the low limit of unknown 0"):
        optimize.minimize_within(size, [0, 0], low=[3, 0], linear=[([1, 1], 0, 2)])
    valley = lambda p: (1 - p[0]) ** 2 + 100 * (p[1] - p[0] ** 2) ** 2  # noqa: E731
    exact = optimize.minimize(valley, [-1.2, 1], exact=True)
    near(exact.x, [1, 1], 1e-8)
    assert exact.calls < optimize.minimize(valley, [-1.2, 1]).calls


def test_equations():
    tea = ode.solve(lambda t, y: [-0.1 * (y[0] - 20)], 0, 30, [90])
    near(tea.at(10), [20 + 70 * math.exp(-1)], 1e-8)
    near(tea.at([0, 10, 30]), [[20 + 70 * math.exp(-t / 10)] for t in (0, 10, 30)], 1e-8)
    near(tea.end, tea.at(30), 0)
    assert tea.end_time == 30 and not tea.stopped and not tea.stiff and tea.calls > 12 and tea.events == []
    assert tea.values.shape == (tea.times.size, 1) and tea.values[0].tolist() == [90.0]
    assert "1 values" in repr(tea)
    # events
    ball = ode.solve(
        lambda t, y: [y[1], -9.81 - 0.01 * y[1] * abs(y[1])], 0, 60, [0, 20], events=[ode.Event(lambda t, y: y[0], "falling", stops=True), lambda t, y: y[1]]
    )
    assert ball.stopped and abs(ball.end_time - 3.735) < 1e-3 and abs(ball.end[0]) < 1e-9
    top, landing = ball.events
    assert (top.event, landing.event) == (1, 0) and abs(top.values[0] - 17.1) < 1e-3 and landing.time == ball.end_time
    # arrays: heat along a wall, and backward in time
    def wall(t, y):
        assert y.shape == (4, 5)
        out = num.zeros((4, 5))
        out[1:-1] = y[:-2] + y[2:] - 2 * y[1:-1]
        return out

    start = num.array([[0.0] * 5, [1.0] * 5, [2.0] * 5, [0.0] * 5])
    warm = ode.solve(wall, 0, 2, start)
    assert warm.end.shape == (4, 5) and warm.at([0, 1]).shape == (2, 4, 5) and warm.values.shape[1:] == (4, 5)
    near(ode.solve(wall, 2, 0, warm.end).end + 1, start + 1, 1e-6)


def test_stiff_equations():
    def reaction(t, y):
        slow, back, fast = 0.04 * y[0], 1e4 * y[1] * y[2], 3e7 * y[1] * y[1]
        return [back - slow, slow - back - fast, fast]

    def slopes(t, y):
        return [[-0.04, 1e4 * y[2], 1e4 * y[1]], [0.04, -1e4 * y[2] - 6e7 * y[1], -1e4 * y[1]], [0, 6e7 * y[1], 0]]

    want = [0.7158270688, 9.185534765e-6, 0.2841637457]
    for how in ({}, {"exact": True}, {"slope": slopes}, {"method": "stiff", "slope": slopes}):
        r = ode.solve(reaction, 0, 40, [1, 0, 0], least=1e-14, **how)
        near(r.end, want, 1e-6)
        assert r.stiff
    a = num.array([[-1000.0, 1.0], [0.0, -0.5]])
    r = ode.solve(lambda t, y: a @ y, 0, 5, num.ones(2), method="stiff", exact=True)
    near(r.end[1], math.exp(-2.5), 1e-7)
    with pytest.raises(num.NumError, match="stiff"):
        ode.solve(reaction, 0, 4000, [1, 0, 0], method="steps", max_steps=50)


def test_motion():
    def pull(t, p):
        far = (p * p).sum() ** 0.5
        return p / -(far**3)

    path = ode.motion(pull, 0, 20 * math.pi, num.array([0.5, 0.0]), num.array([0.0, 3**0.5]), 1500, keep=500)
    assert path.times.size == 4 and path.places.shape == path.speeds.shape == (4, 2)
    for p, v in zip(path.places, path.speeds):
        assert abs((v * v).sum() / 2 - 1 / (p * p).sum() ** 0.5 + 0.5) < 1e-5
    swing = ode.motion(lambda t, p: [-p[0]], 0, math.pi, [1], [0], 50)
    near(swing.places[-1], [-1], 1e-9)


class Stop(Exception):
    pass


def stop(*_):
    raise Stop


def test_exceptions_and_what_cannot_be():
    ones = lambda *a: [1.0]  # noqa: E731
    for call in (
        lambda: optimize.fit(stop, [1, 2], [1, 2], [1]),
        lambda: optimize.fit(stop, [1, 2], [1, 2], [1], exact=True),
        lambda: optimize.fit(lambda x, a: a * x, [1, 2], [1, 2], [0.5], slope=stop),
        lambda: optimize.least_squares(stop, [1]),
        lambda: optimize.root_system(stop, [1], exact=True),
        lambda: optimize.minimize(stop, [1], exact=True),
        lambda: optimize.minimize_within(stop, [1]),
        lambda: optimize.minimize_within(lambda p: p[0], [1], low=0, conditions=[(stop, 0, 1)]),
        lambda: ode.solve(stop, 0, 1, [1]),
        lambda: ode.solve(ones, 0, 1, [1], events=[stop]),
        lambda: ode.solve(ones, 0, 1, [1], method="stiff", slope=stop),
        lambda: ode.solve(ones, 0, 1, [1], method="stiff", exact=True, events=[stop]),
        lambda: ode.motion(stop, 0, 1, [1], [1], 5),
    ):
        with pytest.raises(Stop):
            call()
    for call in (
        lambda: optimize.fit(lambda x, a: [1.0, 2.0, 3.0], [1, 2], [1, 2], [1]),
        lambda: optimize.fit(lambda x, a: a * x, [1, 2], [1, math.nan], [1]),
        lambda: optimize.fit(lambda x, a: a * x, [1, 2], [1, 2], [1], low=[0, 0]),
        lambda: optimize.fit(lambda x, a: a * x, [1, 2], [1, 2], [1], noise=[1, 2, 3]),
        lambda: optimize.fit(lambda x, a: a * x, [1, 2], [1, 2], [1], outliers="drop"),
        lambda: optimize.fit(lambda x, a: a * x, [1, 2], [1, 2], [1], exact=True, slope=stop),
        lambda: optimize.minimize_within(lambda p: p[0], [1], linear=[([1, 1], 0, 1)]),
        lambda: optimize.minimize(lambda p: p[0], [1], tolerance=-1),
        lambda: ode.solve(ones, 0, 1, [1, 2]),
        lambda: ode.solve(ones, 0, 1, [1], method="best"),
        lambda: ode.solve(ones, 0, 1, [1], within=0),
        lambda: ode.solve(ones, 0, 1, [1], events=[ode.Event(ones, "up")]),
        lambda: ode.motion(ones, 0, 1, [1], [1, 2], 5),
        lambda: ode.motion(ones, 0, 1, [1], [1], 0),
    ):
        with pytest.raises((ValueError, num.NumError)):
            call()
    with pytest.raises(num.NumError):
        ode.solve(lambda t, y: [y[0] ** 2], 0, 2, [1])  # (without end at 1)
    with pytest.raises(num.NumError):
        ode.solve(ones, 0, 1, [1]).at(2)
    with pytest.raises(TypeError):
        ode.Solution()


def test_nothing_stays_alive():
    gc.collect()
    before = ode.Solution.live_handles(), num.Array.live_handles()
    test_fitting(), test_equations(), test_motion(), test_exceptions_and_what_cannot_be()
    gc.collect()
    assert (ode.Solution.live_handles(), num.Array.live_handles()) == before


def test_beside_scipy():
    np, sp = pytest.importorskip("numpy"), pytest.importorskip("scipy.optimize")
    integrate = pytest.importorskip("scipy.integrate")
    x = np.linspace(0, 4, 50)
    y = 2.5 * np.exp(-1.3 * x) + 0.5 + 0.05 * np.sin(37 * x)
    f = optimize.fit(lambda x, a, b, c: a * num.exp(-b * x) + c, x, y, [1, 1, 1], exact=True)
    p, c = sp.curve_fit(lambda x, a, b, c: a * np.exp(-b * x) + c, x, y, [1, 1, 1], ftol=1e-15, xtol=1e-15)
    near(f.x, p, 1e-7)
    near(f.covariance, c, 1e-5)
    want = integrate.solve_ivp(lambda t, y: [y[1], (1 - y[0] ** 2) * y[1] - y[0]], (0, 20), [2, 0], method="DOP853", rtol=1e-12, atol=1e-12)
    near(ode.solve(lambda t, y: [y[1], (1 - y[0] ** 2) * y[1] - y[0]], 0, 20, [2, 0], within=1e-11, least=1e-11).end, want.y[:, -1], 1e-7)

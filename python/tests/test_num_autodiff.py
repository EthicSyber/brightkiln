"""Exact slopes in Python (`num.autodiff`, 0.40), beside differences of the function's values."""
import gc
import math

import pytest

from brightkiln import num
from brightkiln.num import autodiff


def near(a, b, off=1e-6):
    a, b = num.array(a, "float64"), num.array(b, "float64")
    assert a.shape == b.shape, (a.shape, b.shape)
    worst = (abs(a - b) / (abs(b) + 1.0)).max() if a.size else 0.0
    assert worst <= off, (a, b)


def differences(f, x, h=1e-5):
    """How much `f` changes with each element of an array."""
    x, rows = num.array(x, "float64"), []
    for k in range(x.size):
        move = num.zeros(x.size)
        move[k] = h
        move = move.reshape(x.shape)
        rows.append(num.array((num.array(f(x + move)) - num.array(f(x - move))) / (2 * h)).flatten())
    return num.stack(rows, 1)


def check(f, x):
    """All three ways beside differences."""
    x = num.array(x, "float64")
    value, slopes = autodiff.jacobian(f, x)
    near(value, f(x), 1e-14)
    near(slopes.reshape(-1, x.size), differences(f, x))

    def total(x):
        y = f(x)
        return (y * y).sum() if y.shape else y * y

    def plain(x):
        y = num.array(f(x))
        return (y * y).sum()

    value, slopes = autodiff.gradient(total, x)
    near(value, plain(x), 1e-14)
    near(slopes.flatten(), differences(plain, x).flatten(), 1e-5)
    value, again, bends = autodiff.hessian(total, x)
    near(again, slopes, 1e-12)
    near(bends.reshape(x.size, x.size), differences(lambda x: autodiff.gradient(total, x)[1], x), 1e-5)
    near(bends.reshape(x.size, x.size), bends.reshape(x.size, x.size).T, 1e-12)


def test_what_the_documentation_shows():
    def far(p):
        return sum((p[0] + p[1] * x - y) ** 2 for x, y in [(0, 1), (1, 3), (2, 4)])

    value, slopes = autodiff.gradient(far, [1.0, 1.0])
    exact = [sum(2 * (1 + x - y) for x, y in [(0, 1), (1, 3), (2, 4)]), sum(2 * (1 + x - y) * x for x, y in [(0, 1), (1, 3), (2, 4)])]
    assert (value, slopes) == (2.0, exact) == (2.0, [-4.0, -6.0])
    assert autodiff.slope(lambda x: x**3, 2.0) == (8.0, 12.0)


@pytest.mark.parametrize("name", sorted(autodiff._SLOPES))
def test_functions(name):
    f, x = getattr(num, name), [1.3, 2.2, 3.7] if name == "acosh" else [0.31, 0.52, 0.77]
    check(f, x)
    for v in x:
        value, slope = autodiff.slope(f, v)
        near(value, f(v), 0.0)
        near(slope, (f(v + 1e-5) - f(v - 1e-5)) / 2e-5)


@pytest.mark.parametrize("name", sorted(autodiff._SLOPES_2))
def test_functions_of_two(name):
    f = getattr(num, name)
    check(lambda x: f(x[:3], x[3:]), [0.3, 1.2, 2.5, 1.7, 0.4, 0.9])
    check(lambda x: f(x, 1.5), [0.3, 1.2, 2.5])
    check(lambda x: f(1.5, x), [0.3, 1.2, 2.5])


SQUARE = num.array([[1.0, 2.0, -1.0], [0.5, 3.0, 2.0], [4.0, 0.1, 1.0]])
SHAPES = {
    "operators": lambda x: (2 - x) * (x + 1) / (x * x + 2) - -x,
    "matched": lambda x: x * x[0] + x[:, :1] * 2.0,
    "powers": lambda x: x**2 + x**-1.5 + 2**x + x**x,
    "part": lambda x: x[1],
    "one": lambda x: x[1, 2],
    "backwards": lambda x: x[:, ::-1] * x,
    "rows": lambda x: x[num.array([0, 1, 1, 0, 1])] ** 2,
    "mask": lambda x: x[num.array([[True, False, True], [False, True, True]])] ** 2,
    "sum": lambda x: x.sum(0) * x,
    "sums": lambda x: (x * x).sum(1),
    "sum of all": lambda x: (x * x).sum(),
    "mean": lambda x: x - x.mean(),
    "mean of a line": lambda x: x.mean(1) ** 2,
    "transposed": lambda x: x.T @ x,
    "axes": lambda x: x.transpose(1, 0) * x.reshape(3, 2),
    "matrix": lambda x: x @ SQUARE @ x.T,
    "left list": lambda x: num.array([1.0, -2.0]) @ x,
    "right list": lambda x: x @ num.array([1.0, -2.0, 0.5]),
    "two lists": lambda x: x[0] @ x[1],
    "list and matrix": lambda x: x[0] @ x.T,
    "matrix and list": lambda x: x @ x[1],
    "plain and var": lambda x: SQUARE @ x[1],
    "sparse": lambda x: num.sparse.array(SQUARE) @ x[0],
    "clip": lambda x: x.clip(0.6, 1.5) * x,
    "abs": lambda x: abs(x - 1.0) * x,
    "where": lambda x: num.where(x > 1.0, x * x, 2.0 * x),
    "where of one": lambda x: num.where(x > 1.0, 3.0, x),
    "concat": lambda x: num.concat([x, x * x, num.ones((1, 3))]),
    "concat across": lambda x: num.concat([x, x[:, :1]], 1) ** 2,
    "stack": lambda x: num.stack([x, 2.0 * x * x], -1),
    "broadcast": lambda x: x[:, 1:2] * num.array([1.0, 2.0, 3.0]) * x[0],
}


@pytest.mark.parametrize("name", list(SHAPES))
def test_arrays(name):
    check(SHAPES[name], [[0.4, 1.1, 2.1], [1.7, 0.7, 0.9]])


def test_lists_numbers_and_arrays():
    f = lambda p: p[0] ** 2 * num.sin(p[1])  # noqa: E731
    value, slopes = autodiff.gradient(f, [2.0, 0.5])
    assert isinstance(slopes, list) and all(isinstance(s, float) for s in slopes)
    near(slopes, [4 * math.sin(0.5), 4 * math.cos(0.5)], 1e-15)
    value, slopes, bends = autodiff.hessian(f, [2.0, 0.5])
    near(slopes, [4 * math.sin(0.5), 4 * math.cos(0.5)], 1e-15)
    near(bends, [[2 * math.sin(0.5), 4 * math.cos(0.5)], [4 * math.cos(0.5), -4 * math.sin(0.5)]], 1e-14)
    value, slopes = autodiff.jacobian(lambda p: [p[0] * p[1], p[0], 7.0], [2.0, 0.5])
    assert value.tolist() == [1.0, 2.0, 7.0] and slopes.tolist() == [[0.5, 2.0], [1.0, 0.0], [0.0, 0.0]]
    value, slopes = autodiff.jacobian(lambda p: [p[0] * p[1] * p[2]], [2.0, 0.5, 3.0])
    assert value.tolist() == [3.0] and slopes.tolist() == [[1.5, 6.0, 1.0]]
    assert autodiff.hessian(lambda x: x**3, 2.0) == (8.0, 12.0, 12.0)
    assert autodiff.jacobian(lambda x: x**3, 2.0) == (8.0, 12.0)
    # a function that does not ask for its unknowns
    assert autodiff.gradient(lambda p: 3, [1.0, 2.0]) == (3.0, [0.0, 0.0])
    assert autodiff.gradient(lambda x: 3, num.ones(2))[1].tolist() == [0.0, 0.0]
    assert autodiff.jacobian(lambda x: [3, 4], num.ones(2))[1].tolist() == [[0.0, 0.0], [0.0, 0.0]]
    assert autodiff.gradient(lambda p: p[0], [1.0, 2.0]) == (1.0, [1.0, 0.0])


def test_a_third_slope():
    third = autodiff.slope(lambda a: autodiff.slope(lambda b: autodiff.slope(lambda c: num.exp(2 * c) * a, b)[1], a)[1], 0.3)
    near(third[0], 4 * math.exp(0.6) * 0.3, 1e-14)
    near(third[1], 4 * math.exp(0.6) + 8 * math.exp(0.6) * 0.3, 1e-14)
    # an unknown of the outer one inside the inner one
    near(autodiff.slope(lambda a: autodiff.slope(lambda b: a * b * b, a)[1], 3.0), [18.0, 12.0], 1e-15)


def test_edges():
    assert autodiff.gradient(lambda x: x * 0.0 + num.where(x > 0, num.sqrt(num.where(x > 0, x, 1.0)), 0.0), 0.0) == (0.0, 0.0)
    assert autodiff.slope(lambda x: num.hypot(x, 0.0), 0.0) == (0.0, 0.0)
    assert autodiff.slope(abs, 0.0) == (0.0, 0.0)
    assert autodiff.slope(lambda x: x**2, 0.0) == (0.0, 0.0)
    assert autodiff.slope(lambda x: x**1, 0.0) == (0.0, 1.0)
    assert autodiff.slope(lambda x: 0 * num.sqrt(x), 0.0) == (0.0, 0.0)
    v, s = autodiff.gradient(lambda x: (x**2).sum() + (x**0).sum(), num.zeros(3))
    assert v == 3.0 and s.tolist() == [0.0] * 3
    # comparisons, and loops that go by the value
    def newton(a):
        x = a
        for _ in range(100):
            if abs(x * x - a) < 1e-15:
                break
            x = (x + a / x) / 2
        return x

    near(autodiff.slope(newton, 2.0), [2**0.5, 0.5 / 2**0.5], 1e-14)
    assert max(autodiff._Unknowns([1.0, 3.0, 2.0]).vars).value == 3.0


def test_known_steps():
    def own(x):
        v = x.value
        return x.known(v**3, 3 * v**2) * 2

    assert autodiff.slope(own, 2.0) == (16.0, 24.0)
    assert autodiff.gradient(lambda x: own(x).sum(), num.array([1.0, 2.0]))[1].tolist() == [6.0, 24.0]


def test_what_cannot_be():
    with pytest.raises(ValueError, match="jacobian"):
        autodiff.gradient(lambda x: x, num.ones(2))
    with pytest.raises(TypeError, match="no slope"):
        autodiff.gradient(lambda x: num.gamma(x), 2.0)
    with pytest.raises(TypeError):
        autodiff.gradient(lambda x: math.sin(x), 2.0)  # (it would lose the slope)
    with pytest.raises(TypeError, match="num.array"):
        autodiff.gradient(lambda x: x[0][0], [[1.0, 2.0]])
    with pytest.raises(TypeError, match="made by"):
        autodiff.Var(1.0)
    with pytest.raises(TypeError, match="complex"):
        autodiff.gradient(lambda x: x * num.array([1j]), 1.0)
    with pytest.raises(TypeError):
        autodiff.gradient(lambda x: x + "a", 1.0)
    with pytest.raises(ZeroDivisionError):
        autodiff.gradient(lambda x: x / 0 if False else 1 / 0, 1.0)


def test_numpy_arrays():
    np = pytest.importorskip("numpy")
    a = np.array([1.0, 2.0, 3.0])
    value, slopes = autodiff.gradient(lambda x: (a * x * x + x * a).sum(), a)
    near(value, 36.0 + 14.0, 1e-15)
    near(slopes, 2 * a * a + a, 1e-15)
    near(autodiff.gradient(lambda x: a @ x, a)[1], a, 0.0)


def test_nothing_waits_for_the_garbage_collector():
    gc.collect()
    gc.disable()
    try:
        before = num.Array.live_handles()
        for x in (num.ones((3, 3)), [1.0, 2.0]):
            autodiff.gradient(lambda x: (x @ x).sum() if isinstance(x, autodiff.Var) else x[0] * x[1], x)
        autodiff.hessian(lambda x: (x * x * x).sum(), num.ones(4))
        del x
        assert num.Array.live_handles() == before
    finally:
        gc.enable()

"""Where a function is 0, and where it is least (0.39), as `num.optimize` (Rust's ``num::optimize``).

    from brightkiln import num

    num.optimize.root(lambda x: num.cos(x) - x, 0, 1).x                 # 0.7390851332151607
    num.optimize.minimize(lambda p: (p[0] - 3) ** 2 + p[1] ** 2, [0, 0]).x
    num.roots([1, -3, 2])                                               # all roots of a polynomial

A search that finds nothing is a `num.NumError` with the reason, not a number that looks like a result. An exception in your function ends the search, and comes out as it is.
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import CFUNCTYPE, POINTER, Structure, c_double, c_int32, c_size_t, c_uint32

from .num import _L, _P, _check, _index, _sign

_PD = POINTER(c_double)
_FUNCTION = CFUNCTYPE(c_double, c_double, _P)
_SLOPE = CFUNCTYPE(c_double, c_double, _PD, _P)
_MANY = CFUNCTYPE(c_double, _PD, c_size_t, _PD, _P)
_SYSTEM = CFUNCTYPE(None, _PD, c_size_t, _PD, _P)
_NAN = float("nan")


class _CFound(Structure):
    _fields_ = [("x", c_double), ("value", c_double), ("calls", c_size_t)]


class _CSearch(Structure):
    _fields_ = [("how", c_uint32), ("tolerance", c_double), ("most_calls", c_size_t)]


_FOUND, _PS = POINTER(_CFound), POINTER(c_size_t)
_sign({
    "bk_root": [_FUNCTION, _P, c_double, c_double, _FOUND],
    "bk_root_near": [_FUNCTION, _P, c_double, _FOUND],
    "bk_root_newton": [_SLOPE, _P, c_double, _FOUND],
    "bk_root_system": [_SYSTEM, _P, _PD, c_size_t, _PD, _PS],
    "bk_minimize_between": [_FUNCTION, _P, c_double, c_double, _FOUND],
    "bk_minimize_near": [_FUNCTION, _P, c_double, _FOUND],
    "bk_minimize": [_MANY, _P, c_int32, _PD, c_size_t, POINTER(_CSearch), _PD, _PS],
})

Found = _namedtuple("Found", "x value calls")
Found.__doc__ = """What a search found: the place (a number, or a list of them), what the function gives there, and how often it was asked."""


class _Asked:
    """Runs a call that asks Python functions: an exception in one makes it give NaN from then on, which ends the call, and is raised when that is over."""

    def __init__(self):
        self.error = None

    def guard(self, kind, f, failed=_NAN):
        def asked(*args):
            if self.error is None:
                try:
                    return f(*args)
                except BaseException as e:  # (KeyboardInterrupt too)
                    self.error = e
            return failed

        return kind(asked)

    def run(self, fn, *args):
        code = fn(*args)
        if self.error is not None:
            error, self.error = self.error, None
            try:
                raise error
            finally:
                del error  # (no ring of the exception and this frame)
        _check(code)


def _function(asked, f):
    if not callable(f):
        raise TypeError(f"a function is needed, not {type(f).__name__}")
    return asked.guard(_FUNCTION, lambda x, _: float(f(x)))


def _one(fn, f, *places):
    asked, r = _Asked(), _CFound()
    asked.run(fn, _function(asked, f), None, *places, ctypes.byref(r))
    return Found(r.x, r.value, r.calls)


def root(f, low, high):
    """A place where `f` is 0 between `low` and `high`, where its signs have to differ, as exactly as a float can say it."""
    return _one(_L.bk_root, f, low, high)


def root_near(f, start):
    """A place where `f` is 0, starting at `start`: looks further and further out to both sides until the sign changes. It does not see a root at which the function only touches 0."""
    return _one(_L.bk_root_near, f, start)


def root_newton(f, slope, start):
    """A place where `f` is 0 by Newton's method, with the function that gives its slope: quickest near a root, but from far away it can lead nowhere, which is an error."""
    asked, r = _Asked(), _CFound()
    if not callable(f) or not callable(slope):
        raise TypeError("f and slope must be functions")

    def both(x, out, _):
        value = float(f(x))
        out[0] = float(slope(x))
        return value

    asked.run(_L.bk_root_newton, asked.guard(_SLOPE, both), None, start, ctypes.byref(r))
    return Found(r.x, r.value, r.calls)


def _start(start):
    start = [float(v) for v in ([start] if isinstance(start, (int, float)) else start)]
    return (c_double * len(start))(*start), len(start)


def _write(values, n, out, what):
    values = [float(v) for v in values]
    if len(values) != n:
        raise ValueError(f"{n} {what} are needed, one for each unknown, not {len(values)}")
    for i, v in enumerate(values):
        out[i] = v


def root_system(f, start):
    """A place where as many functions as there are unknowns are all 0, starting at `start`. `f` gets the place, a list of floats, and gives a list of the functions' values."""
    if not callable(f):
        raise TypeError(f"a function is needed, not {type(f).__name__}")
    asked, (x, n), calls = _Asked(), _start(start), c_size_t()
    values = (c_double * n)()

    def ask(x, n, out, _):
        if asked.error is None:
            try:
                return _write(f(x[:n]), n, out, "values")
            except BaseException as e:
                asked.error = e
        _write([_NAN] * n, n, out, "values")

    asked.run(_L.bk_root_system, _SYSTEM(ask), None, x, n, values, ctypes.byref(calls))
    return Found(list(x), list(values), calls.value)


def minimize_between(f, low, high):
    """The least value of `f` between two places, to about seven digits of the place. If there are several hollows, the bottom of one of them. For the greatest value, give the function a
    minus sign."""
    return _one(_L.bk_minimize_between, f, low, high)


def minimize_near(f, start):
    """A place where `f` is less than around it, starting at `start`: goes down until it goes up again. An error if it goes down without end."""
    return _one(_L.bk_minimize_near, f, start)


def minimize(f, start, slope=None, method="slopes", tolerance=None, max_calls=None):
    """A place where a function of several numbers is less than around it, starting at `start`. `f` gets the place as a list of floats. `slope`, if there is one, gets the same and gives a list
    of how much `f` changes with each unknown, which makes for fewer calls and more digits.

    `method` is ``"slopes"`` (BFGS) for smooth functions or ``"simplex"`` (Nelder and Mead) for those with edges. It ends when it expects to get no lower than by the part `tolerance` of the value
    (1e-14), and gives up after `max_calls` (5,000 for each unknown)."""
    if not callable(f) or slope is not None and not callable(slope):
        raise TypeError("f and slope must be functions")
    if method not in ("slopes", "simplex"):
        raise ValueError(f"method must be 'slopes' or 'simplex', not {method!r}")
    if tolerance is not None and not tolerance > 0:
        raise ValueError(f"tolerance must be more than 0, not {tolerance}")
    most = 0 if max_calls is None else _index(max_calls, "max_calls")
    if most < 0 or max_calls == 0:
        raise ValueError("max_calls must be more than 0")
    asked, (x, n) = _Asked(), _start(start)
    value, calls = c_double(), c_size_t()

    def ask(x, n, out, _):
        place = x[:n]
        v = float(f(place))
        if out:
            _write(slope(place), n, out, "slopes")
        return v

    search = _CSearch(method == "simplex", tolerance or 0.0, most)
    asked.run(_L.bk_minimize, asked.guard(_MANY, ask), None, slope is not None, x, n, ctypes.byref(search), ctypes.byref(value), ctypes.byref(calls))
    return Found(list(x), value.value, calls.value)

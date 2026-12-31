"""Integrals (0.39), as `num.integrate`: of functions, and of values that were measured (Rust's ``num::integrate``).

    from brightkiln import num

    num.integrate.quad(lambda x: num.exp(-x * x), float("-inf"), float("inf")).value    # the root of pi
    num.integrate.simpson([0.0, 1.0, 4.0, 9.0, 16.0], [0.0, 1.0, 2.0, 3.0, 4.0])
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import CFUNCTYPE, POINTER, Structure, c_double, c_size_t

from ._num_optimize import _FUNCTION, _NAN, _Asked, _function
from .num import _A, _I, _L, _P, _PP, _index, _new, _operand, _sign, arange

_FUNCTION2 = CFUNCTYPE(c_double, c_double, c_double, _P)
_SIDES = CFUNCTYPE(None, c_double, POINTER(c_double), POINTER(c_double), _P)


class _CIntegral(Structure):
    _fields_ = [("value", c_double), ("error", c_double), ("calls", c_size_t)]


_sign({
    "bk_quad": [_FUNCTION, _P, c_double, c_double, c_double, POINTER(_CIntegral)],
    "bk_quad_2": [_FUNCTION2, _SIDES, _P, c_double, c_double, POINTER(_CIntegral)],
    "bk_integrate_trapezoid": [_A, _A, _I, _PP],
    "bk_integrate_simpson": [_A, _A, _I, _PP],
    "bk_integrate_running": [_A, _A, _PP],
})

Integral = _namedtuple("Integral", "value error calls")
Integral.__doc__ = "An integral, about how far off it can be, and how often the function was asked."


def quad(f, low, high, within=None):
    """The integral of `f` from `low` to `high`, either of which can be infinite, to about 11 digits, or to `within` of the function's size (from 1e-14 to 0.1). The function can be infinite at the
    ends, where it is not asked. A result that is not that exact is a `num.NumError`."""
    if within is not None and not within > 0:
        raise ValueError(f"within must be more than 0, not {within}")
    asked, r = _Asked(), _CIntegral()
    asked.run(_L.bk_quad, _function(asked, f), None, low, high, within or 0.0, ctypes.byref(r))
    return Integral(r.value, r.error, r.calls)


def quad_2(f, low, high, sides):
    """The integral of ``f(x, y)`` over a region: `x` from `low` to `high`, and `y` between two numbers, or between the two that the function `sides` gives for each `x`."""
    if not callable(f):
        raise TypeError(f"a function is needed, not {type(f).__name__}")
    if not callable(sides):
        fixed = tuple(sides)
        sides = lambda x: fixed  # noqa: E731
    asked, r = _Asked(), _CIntegral()

    def ends(x, first, last, _):
        try:
            if asked.error is not None:
                raise asked.error
            a, b = map(float, sides(x))
        except BaseException as e:
            asked.error = e
            a = b = _NAN
        first[0], last[0] = a, b

    whole = asked.guard(_FUNCTION2, lambda x, y, _: float(f(x, y)))
    asked.run(_L.bk_quad_2, whole, _SIDES(ends), None, low, high, ctypes.byref(r))
    return Integral(r.value, r.error, r.calls)


def _places(y, x, dx, axis):
    y = _operand(y)
    if x is None:
        shape = y.shape
        if not -len(shape) <= axis < len(shape):
            raise ValueError(f"there is no axis {axis} in the shape {shape}")
        return y, arange(shape[axis]) * float(dx)
    return y, _operand(x)


def _along(fn, y, x, dx, axis):
    y, x = _places(y, x, dx, _index(axis, "axis"))
    r = _new(fn, y, x, axis)
    return r if r.shape else r.item()


def trapezoid(y, x=None, dx=1.0, axis=-1):
    """The area under values measured at the places `x`, or `dx` apart, with straight lines between them: for each line along an axis, or one number for a list."""
    return _along(_L.bk_integrate_trapezoid, y, x, dx, axis)


def simpson(y, x=None, dx=1.0, axis=-1):
    """The same with parabolas through three values at a time (Simpson's rule), which is far more exact for smooth curves."""
    return _along(_L.bk_integrate_simpson, y, x, dx, axis)


def running_trapezoid(y, x=None, dx=1.0):
    """The area under the straight lines between a list of values, from the first place up to each one: 0, and then more and more."""
    return _new(_L.bk_integrate_running, *_places(y, x, dx, 0))

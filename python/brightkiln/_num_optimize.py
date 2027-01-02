"""Where a function is 0, where it is least, and the nearest curve through measured values (0.39, 0.40), as `num.optimize` (Rust's ``num::optimize``).

    from brightkiln import num

    num.optimize.root(lambda x: num.cos(x) - x, 0, 1).x                 # 0.7390851332151607
    num.optimize.minimize(lambda p: (p[0] - 3) ** 2 + p[1] ** 2, [0, 0]).x
    num.roots([1, -3, 2])                                               # all roots of a polynomial
    num.optimize.fit(lambda t, a, k: a * num.exp(-k * t), times, temperatures, start=[500, 0.05])

A search that finds nothing is a `num.NumError` with the reason, not a number that looks like a result. An exception in your function ends the search, and comes out as it is.
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import CFUNCTYPE, POINTER, Structure, c_double, c_int32, c_size_t, c_uint32

from . import _num_autodiff as _autodiff
from . import num as _num
from .num import _FLOAT64, _L, _P, Array, _check, _index, _new, _operand, _sign, _sizes

_PD = POINTER(c_double)
_FUNCTION = CFUNCTYPE(c_double, c_double, _P)
_SLOPE = CFUNCTYPE(c_double, c_double, _PD, _P)
_MANY = CFUNCTYPE(c_double, _PD, c_size_t, _PD, _P)
_SYSTEM = CFUNCTYPE(None, _PD, c_size_t, _PD, _P)
_NUMBERS = CFUNCTYPE(None, _PD, c_size_t, _PD, c_size_t, _PD, _P)
_NAN, _INF = float("nan"), float("inf")


class _CFound(Structure):
    _fields_ = [("x", c_double), ("value", c_double), ("calls", c_size_t)]


class _CSearch(Structure):
    _fields_ = [("how", c_uint32), ("tolerance", c_double), ("most_calls", c_size_t)]


class _CFitting(Structure):
    _fields_ = [
        ("low", _P), ("high", _P), ("noise", _P), ("noise_is_known", c_int32), ("outliers", c_uint32), ("outlier_size", c_double), ("tolerance", c_double), ("most_calls", c_size_t),
    ]


class _CFit(Structure):
    _fields_ = [("errors", _P), ("covariance", _P), ("residuals", _P), ("weights", _P), ("squares", c_double), ("deviation", c_double), ("calls", c_size_t)]


class _CLinear(Structure):
    _fields_ = [("by", _PD), ("low", c_double), ("high", c_double)]


class _CCondition(Structure):
    _fields_ = [("f", _MANY), ("user", _P), ("with_slope", c_int32), ("low", c_double), ("high", c_double)]


class _CLimits(Structure):
    _fields_ = [("low", _P), ("high", _P), ("linear", POINTER(_CLinear)), ("n_linear", c_size_t), ("conditions", POINTER(_CCondition)), ("n_conditions", c_size_t)]


_FOUND, _PS = POINTER(_CFound), POINTER(c_size_t)
_sign({
    "bk_root": [_FUNCTION, _P, c_double, c_double, _FOUND],
    "bk_root_near": [_FUNCTION, _P, c_double, _FOUND],
    "bk_root_newton": [_SLOPE, _P, c_double, _FOUND],
    "bk_root_system": [_SYSTEM, _P, _PD, c_size_t, _PD, _PS],
    "bk_root_system_slopes": [_NUMBERS, _P, _PD, c_size_t, _PD, _PS],
    "bk_least_squares": [_NUMBERS, _P, c_int32, c_size_t, _PD, c_size_t, POINTER(_CFitting), POINTER(_CFit)],
    "bk_minimize_within": [_MANY, _P, c_int32, _PD, c_size_t, POINTER(_CLimits), POINTER(_CSearch), _PD, _PS],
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


def _lay(values, shape, out, what):
    """Writes numbers in some shape to C's memory."""
    n = 1
    for k in shape:
        n *= k
    if isinstance(values, (list, tuple)) and len(shape) == 1 and all(isinstance(v, (int, float)) for v in values):
        return _write(values, n, out, what)
    a = _operand(values)
    if a.dtype.startswith("complex"):
        raise TypeError(f"the {what} are complex numbers")
    a = a if a.dtype == "float64" else a.astype("float64")
    if a.shape != shape:
        raise ValueError(f"the {what} have the shape {a.shape}, and {shape} is needed")
    if n:
        _check(_L.bk_array_read(a, ctypes.cast(out, _P), 8 * n))


def _seen(p, shape):
    """An array of numbers in C's memory."""
    n, ndim = _sizes(shape)
    return _new(_L.bk_array_new, _FLOAT64, n, ndim, ctypes.cast(p, _P))


def _numbers(asked, n, m, both):
    """A function of `n` numbers that gives `m`, as C calls it. `both` gets the place and whether the slopes are wanted, and gives the numbers and the slopes."""
    def ask(x, _n, out, _m, slopes, _):
        if asked.error is None:
            try:
                values, table = both(x[:n], bool(slopes))
                _lay(values, (m,), out, "values")
                if slopes:
                    _lay(table, (m, n), slopes, "slopes")
                return
            except BaseException as e:
                asked.error = e
        ctypes.memset(out, 255, 8 * m)  # (a NaN)

    return _NUMBERS(ask)


def _slopes_of(slope, exact):
    """Checks that there is one way to the slopes at most, and says if there is one."""
    if slope is not None and not callable(slope):
        raise TypeError("the slopes come from a function")
    if slope is not None and exact:
        raise ValueError("either give the slopes or have them worked out exactly, not both")
    return slope is not None or bool(exact)


def root_system(f, start, slope=None, exact=False):
    """A place where as many functions as there are unknowns are all 0, starting at `start`. `f` gets the place, a list of floats, and gives a list of the functions' values.

    The slopes come from small differences. ``exact=True`` has them worked out by `num.autodiff`, for an `f` that it can follow; or `slope` gives them, a row for each function. Both make for fewer
    calls, and get there where small differences drown in rounding."""
    if not callable(f):
        raise TypeError(f"a function is needed, not {type(f).__name__}")
    with_slopes = _slopes_of(slope, exact)
    asked, (x, n), calls = _Asked(), _start(start), c_size_t()
    values = (c_double * n)()
    if with_slopes:
        def both(p, _):
            return _autodiff.jacobian(f, p) if exact else (f(p), slope(p))

        asked.run(_L.bk_root_system_slopes, _numbers(asked, n, n, both), None, x, n, values, ctypes.byref(calls))
        return Found(list(x), list(values), calls.value)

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


def _search(method, tolerance, max_calls):
    if method not in ("slopes", "simplex"):
        raise ValueError(f"method must be 'slopes' or 'simplex', not {method!r}")
    return _CSearch(method == "simplex", *_ends(tolerance, max_calls))


def _ends(tolerance, max_calls):
    """When a search ends, as C has it: 0 is the usual."""
    if tolerance is not None and not tolerance > 0:
        raise ValueError(f"tolerance must be more than 0, not {tolerance}")
    most = 0 if max_calls is None else _index(max_calls, "max_calls")
    if most < 0 or max_calls == 0:
        raise ValueError("max_calls must be more than 0")
    return tolerance or 0.0, most


def _with_slope(asked, f, slope, exact):
    """A function of several numbers as C calls it, with its slope if that is wanted."""
    def ask(x, n, out, _):
        place = x[:n]
        if not out:
            return float(f(place))
        if exact:
            v, slopes = _autodiff.gradient(f, place)
            _write(slopes, n, out, "slopes")
            return v
        v = float(f(place))
        _write(slope(place), n, out, "slopes")
        return v

    return asked.guard(_MANY, ask)


def minimize(f, start, slope=None, method="slopes", tolerance=None, max_calls=None, exact=False):
    """A place where a function of several numbers is less than around it, starting at `start`. `f` gets the place as a list of floats. `slope`, if there is one, gets the same and gives a list
    of how much `f` changes with each unknown, which makes for fewer calls and more digits; ``exact=True`` has that worked out by `num.autodiff`, for an `f` that it can follow.

    `method` is ``"slopes"`` (BFGS) for smooth functions or ``"simplex"`` (Nelder and Mead) for those with edges. It ends when it expects to get no lower than by the part `tolerance` of the value
    (1e-14), and gives up after `max_calls` (5,000 for each unknown)."""
    if not callable(f) or slope is not None and not callable(slope):
        raise TypeError("f and slope must be functions")
    with_slope, search = _slopes_of(slope, exact), _search(method, tolerance, max_calls)
    asked, (x, n) = _Asked(), _start(start)
    value, calls = c_double(), c_size_t()
    asked.run(_L.bk_minimize, _with_slope(asked, f, slope, exact), None, with_slope, x, n, ctypes.byref(search), ctypes.byref(value), ctypes.byref(calls))
    return Found(list(x), value.value, calls.value)


def _limits(values, n, none, what):
    """A limit for each unknown, with None for one that has none."""
    if values is None:
        return None
    values = [none if v is None else float(v) for v in ([values] * n if isinstance(values, (int, float)) else values)]
    if len(values) != n:
        raise ValueError(f"{n} {what} limits are needed, one for each unknown, not {len(values)}")
    return (c_double * n)(*values)


def _range(low, high):
    return -_INF if low is None else float(low), _INF if high is None else float(high)


def minimize_within(f, start, low=None, high=None, linear=(), conditions=(), slope=None, exact=False, method="slopes", tolerance=None, max_calls=None):
    """`minimize` within limits: a place where a function of several numbers is less than around it, among those that are allowed. `start` may be outside.

    `low` and `high` are the least and the most that each unknown may be: a list, in which None is no limit, or one number for all. The function is never asked outside these. `linear` has conditions on sums: each
    ``(by, low, high)``, where the unknowns, each times its number in `by`, add up to something from `low` to `high`. `conditions` has any others: each ``(g, low, high)``, where ``g(place)`` is to be in
    that range. For one that is to be exactly something, both ends are the same; None is no limit on that side.

    >>> # the largest box with a square bottom from 12 of sheet metal, no taller than 3
    >>> num.optimize.minimize_within(lambda b: -b[0] * b[0] * b[1], [1, 1], low=0, high=[None, 3],
    ...     conditions=[(lambda b: 2 * b[0] * b[0] + 4 * b[0] * b[1], None, 12)]).x
    [1.414..., 1.414...]

    Limits that leave no place at all are a `num.NumError` that says which ones are against each other. ``exact=True`` has the slopes of `f` and the conditions worked out by `num.autodiff`; or `slope` gives
    that of `f`, and a fourth thing in a condition that of ``g``. ``"simplex"`` copes with `low` and `high` only."""
    if not callable(f):
        raise TypeError(f"a function is needed, not {type(f).__name__}")
    with_slope, search = _slopes_of(slope, exact), _search(method, tolerance, max_calls)
    asked, (x, n) = _Asked(), _start(start)
    value, calls = c_double(), c_size_t()
    rows, others, keep = [], [], []
    for by, least, most in linear:
        by = [float(b) for b in by]
        if len(by) != n:
            raise ValueError(f"a linear condition needs {n} numbers, one for each unknown, not {len(by)}")
        keep.append((c_double * n)(*by))
        rows.append(_CLinear(keep[-1], *_range(least, most)))
    for g, least, most, *own in conditions:
        own = own[0] if own else None
        if not callable(g):
            raise TypeError(f"a condition is a function, not {type(g).__name__}")
        known = _slopes_of(own, exact and own is None)
        others.append(_CCondition(_with_slope(asked, g, own, exact and own is None), None, known, *_range(least, most)))
    low, high = _limits(low, n, -_INF, "low"), _limits(high, n, _INF, "high")
    rows, others = (_CLinear * len(rows))(*rows), (_CCondition * len(others))(*others)
    limits = _CLimits(_at(low), _at(high), rows, len(rows), others, len(others))
    asked.run(
        _L.bk_minimize_within, _with_slope(asked, f, slope, exact), None, with_slope, x, n, ctypes.byref(limits), ctypes.byref(search), ctypes.byref(value), ctypes.byref(calls)
    )
    return Found(list(x), value.value, calls.value)


def _at(numbers):
    return None if numbers is None else ctypes.cast(numbers, _P)


# ------------------------------------------------------------------ the nearest curve

Fit = _namedtuple("Fit", "x errors covariance residuals weights squares deviation calls")
Fit.__doc__ = """What `num.optimize.fit` found.

- `x`: the parameters, a list.
- `errors`: how uncertain each is (its standard deviation). 0 for one that ended at a limit, infinite for one that the values do not settle.
- `covariance`: the squares of `errors` on the diagonal, and beside it how the uncertainties go together.
- `residuals`: how far each value is off, the measured one less the curve's, over its noise if that is given.
- `weights`: how much each value counted, from 0 to 1: below 1 only for outliers.
- `squares`: the sum of the squares of `residuals`, each by its weight.
- `deviation`: the size of the noise that `residuals` show.
- `calls`: how often the whole curve was asked for."""


def _nearest(asked, m, both, with_slopes, start, low, high, noise, noise_is_known, outliers, outlier_size, tolerance, max_calls, shape):
    (x, n), fit = _start(start), _CFit()
    if outliers not in (None, "soften", "ignore"):
        raise ValueError(f"outliers must be None, 'soften' or 'ignore', not {outliers!r}")
    low, high = _limits(low, n, -_INF, "low"), _limits(high, n, _INF, "high")
    if noise is not None:
        given = _operand(noise)
        if given.shape not in ((), shape):
            raise ValueError(f"the noise has the shape {given.shape}, and the values {shape}")
        noise = (c_double * m)()
        _lay((given.astype("float64") * _num.ones(shape)).flatten(), (m,), noise, "noise")
    how = _CFitting(
        _at(low), _at(high), _at(noise), bool(noise_is_known), (None, "soften", "ignore").index(outliers), 0.0 if outlier_size is None else outlier_size, *_ends(tolerance, max_calls)
    )
    asked.run(_L.bk_least_squares, _numbers(asked, n, m, both), None, with_slopes, m, x, n, ctypes.byref(how), ctypes.byref(fit))
    errors, covariance, residuals, weights = (Array._of(_P(h)) for h in (fit.errors, fit.covariance, fit.residuals, fit.weights))
    return Fit(list(x), errors.tolist(), covariance, residuals.reshape(shape), weights.reshape(shape), fit.squares, fit.deviation, fit.calls)


def fit(
    model, x, y, start, low=None, high=None, noise=None, noise_is_known=False, outliers=None, outlier_size=None, slope=None, exact=False, tolerance=None, max_calls=None,
):
    """Finds the parameters for which a curve (or any model) comes nearest to measured values, and how sure each of them is.

    ``model(x, a, b, ...)`` gets all of `x` at once and the parameters, and gives all the values, which are to be `y`. `x` is an array, or a tuple of arrays for a model that depends on several things. The search
    begins at the parameters in `start`, and for a bent model it can matter where that is: take a rough guess of the right size.

    >>> times, heat = [0, 5, 10, 15, 20, 25, 30], [902, 548, 331, 200, 123, 73, 46]
    >>> cooling = num.optimize.fit(lambda t, a, k: a * num.exp(-k * t), times, heat, start=[500, 0.05])
    >>> cooling.x, cooling.errors
    ([902.3..., 0.1001...], [1.03..., 0.0002...])

    - `low`, `high`: the least and the most that each parameter may be: a list, in which None is no limit, or one number for all. The model is never asked outside these.
    - `noise`: how uncertain each value is (its standard deviation), or one number for all. Only how they compare matters, unless ``noise_is_known=True`` says that they are in the units of the values.
    - `outliers`: what happens with values far from the curve: None, they count as all do; ``"soften"``, they pull much less; ``"ignore"``, they do not count at all. `outlier_size` is how far that is, in the units of
      the values (or of `noise`); without it, it is worked out from the spread of most of them.
    - ``exact=True`` has the slopes worked out by `num.autodiff`, if the model is made of the functions of `num`, which makes for fewer calls and more digits. Or `slope`, with the arguments of `model`, gives
      them: a list with an array for each parameter.

    It gives a `Fit`. The search ends when the next step would be smaller than the part `tolerance` (1e-8) of the parameters' uncertainty, and gives up after `max_calls` calls."""
    if not callable(model):
        raise TypeError(f"the model is a function, not {type(model).__name__}")
    with_slopes = _slopes_of(slope, exact)
    x = tuple(_operand(a) for a in x) if isinstance(x, tuple) else _operand(x)
    y = _operand(y).astype("float64")
    shape, m = y.shape, y.size
    if y.size and not _num.isfinite(y).all():
        raise ValueError("some of the values are not finite")

    def off(p):
        r = y - model(x, *p)
        if r.shape != shape:
            raise ValueError(f"the model gives values for the shape {r.shape}, and there are {shape}")
        return r.reshape(-1)

    def both(p, wanted):
        if exact and wanted:
            return _autodiff.jacobian(off, p)
        table = None
        if wanted:
            columns = list(slope(x, *p))
            if len(columns) != len(p):
                raise ValueError(f"{len(p)} slopes are needed, one for each parameter, not {len(columns)}")
            table = -_num.stack([(_operand(c).astype("float64") * _num.ones(shape)).reshape(-1) for c in columns], 1)
        return off(p), table

    return _nearest(_Asked(), m, both, with_slopes, start, low, high, noise, noise_is_known, outliers, outlier_size, tolerance, max_calls, shape)


def least_squares(
    f, start, low=None, high=None, noise=None, noise_is_known=False, outliers=None, outlier_size=None, slope=None, exact=False, tolerance=None, max_calls=None,
):
    """Finds where the squares of some numbers have the least sum: ``f(place)`` gives the numbers, a list or an array, which say how far something is off. It is what `fit` does, for what is not a curve: placing a
    camera so that points land where they were seen, or joints so that a hand is where it should be.

    >>> # an arm of two bars, 3 and 2 long: the angles that bring its end to (1, 4)
    >>> num.optimize.least_squares(lambda a: [3 * num.cos(a[0]) + 2 * num.cos(a[0] + a[1]) - 1,
    ...     3 * num.sin(a[0]) + 2 * num.sin(a[0] + a[1]) - 4], [0.5, 0.5]).x

    The arguments are those of `fit`, and it gives a `Fit`. `slope` gets the place and gives a table with a row for each number and a column for each unknown."""
    if not callable(f):
        raise TypeError(f"a function is needed, not {type(f).__name__}")
    with_slopes = _slopes_of(slope, exact)
    x, n = _start(start)
    edges = [_limits(low, n, -_INF, "low"), _limits(high, n, _INF, "high")]
    inside = [min(max(v, edges[0][i] if edges[0] else v), edges[1][i] if edges[1] else v) for i, v in enumerate(x)]
    # (asked once to see how many numbers there are)
    shape = _operand(f(inside)).shape
    if len(shape) != 1:
        raise ValueError(f"the function gives a list of numbers, not an array of shape {shape}")

    def both(p, wanted):
        if exact and wanted:
            return _autodiff.jacobian(f, p)
        return f(p), slope(p) if wanted else None

    r = _nearest(_Asked(), shape[0], both, with_slopes, start, low, high, noise, noise_is_known, outliers, outlier_size, tolerance, max_calls, shape)
    return r._replace(calls=r.calls + 1)

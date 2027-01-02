"""Differential equations (0.40), as `num.ode`: where things go whose change is known (Rust's ``num::ode``).

    from brightkiln import num

    # a cup of tea cools down: by a tenth of what it is above the room's 20 degrees, each minute
    tea = num.ode.solve(lambda t, y: [-0.1 * (y[0] - 20)], 0, 30, [90])
    tea.at(10)                                                          # [45.75...]

Equations with higher slopes are written as more values: for ``x'' = -x``, ``y[0]`` is the place and ``y[1]`` the speed, whose changes are ``y[1]`` and ``-y[0]``.
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import CFUNCTYPE, POINTER, Structure, c_double, c_int32, c_size_t, c_uint32, c_void_p

from . import _num_autodiff as _autodiff
from ._num_optimize import _PD, _PS, _Asked, _lay, _seen, _slopes_of
from .num import _L, _P, _PP, Array, _check, _index, _new, _operand, _several, _sign

_CHANGE = CFUNCTYPE(None, c_double, _PD, c_size_t, _PD, _P)
_NUMBER = CFUNCTYPE(c_double, c_double, _PD, c_size_t, _P)
_METHODS, _WAYS = (None, "steps", "stiff"), (None, "rising", "falling")


class _CEvent(Structure):
    _fields_ = [("of", _NUMBER), ("user", _P), ("way", c_uint32), ("stops", c_int32)]


class _CSolving(Structure):
    _fields_ = [
        ("method", c_uint32), ("within", c_double), ("least", c_double), ("longest", c_double), ("most_steps", c_size_t), ("events", POINTER(_CEvent)), ("n_events", c_size_t), ("slopes", _CHANGE),
    ]


class _CInfo(Structure):
    _fields_ = [("values", c_size_t), ("times", c_size_t), ("events", c_size_t), ("stopped", c_int32), ("stiff", c_int32), ("calls", c_size_t), ("end", c_double)]


_sign({
    "bk_ode_solve": [_CHANGE, _P, c_double, c_double, _PD, c_size_t, POINTER(_CSolving), _PP],
    "bk_solution_free": [_P],
    "bk_solution_info": [_P, POINTER(_CInfo)],
    "bk_solution_steps": [_P, _PP, _PP],
    "bk_solution_event": [_P, c_size_t, _PS, _PD, _PD],
    "bk_solution_at": [_P, c_double, _PD],
    "bk_solution_at_all": [_P, _PD, c_size_t, _PP],
    "bk_motion": [_CHANGE, _P, c_double, c_double, _PD, _PD, c_size_t, c_size_t, c_size_t, _PP, _PP, _PP],
})

Event = _namedtuple("Event", "of way stops", defaults=(None, False))
Event.__doc__ = """Something that happens when a number goes through 0: ``of(t, y)`` gives the number. `way` is None for any change of its sign, ``"rising"`` for one from below 0 to above it, or
``"falling"``. With `stops`, the solution ends there."""

Happened = _namedtuple("Happened", "event time values")
Happened.__doc__ = """An event that happened: which of the events, by its place in the list, when, and the values then."""

Motion = _namedtuple("Motion", "times places speeds")
Motion.__doc__ = """What `num.ode.motion` found: the times, and where things were and how quickly they moved, each an array with its first axis along the times."""


class _Values:
    """The values as a function gets them, and as it gives them: lists of floats, or arrays in the shape of `start` if that was one."""

    def __init__(self, start):
        self.array = isinstance(start, Array) or hasattr(start, "shape")
        a = _operand(start).astype("float64")
        if not self.array and a.ndim > 1:
            raise TypeError("start is a list of numbers or an array (num.array makes one of lists in lists)")
        self.shape = a.shape if self.array else (a.size,)
        self.n = a.size
        self.start = (c_double * self.n)()
        _lay(a.reshape(self.shape), self.shape, self.start, "values")

    def get(self, p):
        return _seen(p, self.shape) if self.array else p[:self.n]

    def change(self, asked, f):
        """`f` as C calls it."""
        def ask(t, y, _n, out, _):
            if asked.error is None:
                try:
                    return _lay(f(t, self.get(y)), self.shape, out, "changes")
                except BaseException as e:
                    asked.error = e
            ctypes.memset(out, 255, 8 * self.n)  # (NaNs)

        return _CHANGE(ask)


class Solution:
    """What `num.ode.solve` found: the values at every time from the start to the end."""

    def __init__(self):
        raise TypeError("num.ode.solve makes these")

    @classmethod
    def _of(cls, h, values):
        self = object.__new__(cls)
        self._h, self._values = h, values
        return self

    def __del__(self, _free=_L.bk_solution_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    def _info(self):
        i = _CInfo()
        _check(_L.bk_solution_info(self._h, ctypes.byref(i)))
        return i

    def _steps(self):
        return _several(2, _L.bk_solution_steps, self._h)

    @property
    def times(self):
        """The times of its steps, from the start to the end."""
        return self._steps()[0]

    @property
    def values(self):
        """The values at each of `times`: an array with its first axis along them."""
        times, values = self._steps()
        return values.reshape(times.size, *self._values.shape)

    @property
    def end(self):
        """The values at the end."""
        return self.at(self._info().end)

    @property
    def end_time(self):
        """When it ends: where it was to go, or where an event stopped it."""
        return self._info().end

    @property
    def stopped(self):
        """Whether an event ended it before its time."""
        return bool(self._info().stopped)

    @property
    def stiff(self):
        """Whether the equations turned out to be stiff, so that it went on by that method, or was told to."""
        return bool(self._info().stiff)

    @property
    def calls(self):
        """How often the function was asked."""
        return self._info().calls

    @property
    def events(self):
        """What happened on the way, in order: a list of `Happened`."""
        out = []
        for i in range(self._info().events):
            which, time, values = c_size_t(), c_double(), (c_double * self._values.n)()
            _check(_L.bk_solution_event(self._h, i, ctypes.byref(which), ctypes.byref(time), values))
            out.append(Happened(which.value, time.value, self._values.get(values)))
        return out

    def at(self, time):
        """The values at any time from the start to the end, nearly as exact as at the steps. For a list or an array of times, an array with its first axis along them."""
        if not isinstance(time, (int, float)) and (isinstance(time, (list, tuple, range)) or getattr(time, "shape", ())):
            times = _operand(time).astype("float64").reshape(-1)
            n = times.size
            places = (c_double * n)()
            _lay(times, (n,), places, "times")
            return _new(_L.bk_solution_at_all, self._h, places, n).reshape(n, *self._values.shape)
        values = (c_double * self._values.n)()
        _check(_L.bk_solution_at(self._h, float(time), values))
        return self._values.get(values)

    @staticmethod
    def live_handles():
        """How many solutions are alive."""
        return _L.bk_solution_live_handles()

    def __repr__(self):
        i = self._info()
        return f"<solution with {i.values} values in {i.times - 1} steps, to {i.end}>"


def solve(f, start_time, end_time, start, events=(), method=None, within=None, least=None, longest=None, max_steps=None, slope=None, exact=False):
    """Follows values from one time to another, which may be earlier, given how quickly each changes: ``f(t, y)`` gives the changes at the time `t`, where the values are `y`. It chooses its steps by how exact the result is
    to be.

    `start` has the values at the start. If it is a list, `f` gets lists of floats and gives lists; if it is an array of any shape, `f` gets and gives arrays like it, which is quicker for many values.

    >>> # a ball thrown up at 20 m/s, with the drag of the air: when does it land?
    >>> ball = num.ode.solve(lambda t, y: [y[1], -9.81 - 0.01 * y[1] * abs(y[1])], 0, 60, [0, 20],
    ...     events=[num.ode.Event(lambda t, y: y[0], "falling", stops=True)])
    >>> ball.end_time
    3.73...

    - `events`: what to look out for, each an `Event` or a function like its `of`. One is found if its number has another sign at the end of a step than at its start, or at one of nine places between. A
      number that is 0 at the start has not happened yet: to go on from a landing, start there with the new speed.
    - `method`: None chooses: ``"steps"`` (Dormand and Prince's method of order 8), and from where the equations turn out to be stiff, ``"stiff"`` (Radau's of order 5), which is for those where something would settle very
      quickly beside what is of interest.
    - `within`: how exact each step is, as a part of each value (1e-8); mistakes smaller than `least` (1e-10) do not matter. The mistakes of the steps add up, so the end can be off by more.
    - `longest`: the longest step. It matters if the function has something short in it that a long step could miss.
    - ``exact=True``, for stiff equations, has the slopes worked out by `num.autodiff`, for an `f` that it can follow; or ``slope(t, y)`` gives them, a row for each change. They come from small differences otherwise.

    Values that grow beyond all numbers at some time are a `num.NumError` that says when that was, and so is giving up after `max_steps` (100,000)."""
    if not callable(f):
        raise TypeError(f"a function is needed, not {type(f).__name__}")
    if method not in _METHODS:
        raise ValueError(f"method must be None, 'steps' or 'stiff', not {method!r}")
    with_slopes = _slopes_of(slope, exact)
    for name, v in (("within", within), ("least", least), ("longest", longest)):
        if v is not None and not v > 0:
            raise ValueError(f"{name} must be more than 0, not {v}")
    most = 0 if max_steps is None else _index(max_steps, "max_steps")
    if most < 0 or max_steps == 0:
        raise ValueError("max_steps must be more than 0")
    asked, values = _Asked(), _Values(start)

    def event(e):
        e = e if isinstance(e, Event) else Event(e)
        if not callable(e.of):
            raise TypeError(f"an event is a function, not {type(e.of).__name__}")
        if e.way not in _WAYS:
            raise ValueError(f"the way of an event must be None, 'rising' or 'falling', not {e.way!r}")
        return _CEvent(asked.guard(_NUMBER, lambda t, y, _n, _: float(e.of(t, values.get(y)))), None, _WAYS.index(e.way), bool(e.stops))

    def slopes(t, y, _n, out, _):
        if asked.error is None:
            try:
                y = values.get(y)
                table = _autodiff.jacobian(lambda y: f(t, y), y)[1] if exact else _operand(slope(t, y))
                return _lay(table.reshape(values.n, values.n), (values.n, values.n), out, "slopes")
            except BaseException as e:
                asked.error = e
        ctypes.memset(out, 255, 8 * values.n * values.n)

    all_ = [event(e) for e in events]
    all_ = (_CEvent * len(all_))(*all_)
    how = _CSolving(_METHODS.index(method), within or 0.0, least or 0.0, longest or 0.0, most, all_, len(all_), _CHANGE(slopes) if with_slopes else _CHANGE())
    h = c_void_p()
    try:
        asked.run(_L.bk_ode_solve, values.change(asked, f), None, start_time, end_time, values.start, values.n, ctypes.byref(how), ctypes.byref(h))
    except BaseException:
        _L.bk_solution_free(h)
        raise
    return Solution._of(h, values)


def motion(force, start_time, end_time, places, speeds, steps, keep=1):
    """Follows things that are pushed about by forces that depend on where they are, and on the time if they like, but not on how quickly they move: planets, springs, a pendulum without friction.
    ``force(t, places)`` gives the push on each place (its acceleration). `places` and `speeds` are lists, or arrays of one shape, and `force` gets and gives the same.

    Such things keep their energy, and so does this: over a million rounds of a planet it is off by as little as over one, where the small mistakes of `solve` would add up. For that the steps are all of one
    length, `steps` of them, with nine calls each; some 30 for the quickest round or swing are enough for five digits, and twice as many for 64 times less off. `keep` says how many steps lie between two rows
    of the result; the end is always there."""
    if not callable(force):
        raise TypeError(f"a function is needed, not {type(force).__name__}")
    steps, keep = _index(steps, "steps"), _index(keep, "keep")
    if steps < 1 or keep < 1:
        raise ValueError("steps and keep must be more than 0")
    asked, x, v = _Asked(), _Values(places), _Values(speeds)
    if x.shape != v.shape:
        raise ValueError(f"places of the shape {x.shape} with speeds of {v.shape}")
    h = [c_void_p() for _ in range(3)]
    try:
        asked.run(_L.bk_motion, x.change(asked, force), None, start_time, end_time, x.start, v.start, x.n, steps, keep, *map(ctypes.byref, h))
    finally:
        times, where, quick = (Array._of(a) if a else None for a in h)
    return Motion(times, where.reshape(times.size, *x.shape), quick.reshape(times.size, *x.shape))

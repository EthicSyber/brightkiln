"""Exact slopes of functions written as ordinary Python (0.40), as `num.autodiff` (Rust's ``num::autodiff``).

    from brightkiln import num

    def far(p):                                   # how far three points are from a line, squared and summed up
        return sum((p[0] + p[1] * x - y) ** 2 for x, y in [(0, 1), (1, 3), (2, 4)])

    value, slopes = num.autodiff.gradient(far, [1.0, 1.0])    # slopes: [-4.0, -6.0]

Every step that the function takes is written down and read backwards, so the slopes are as exact as the values, and a thousand of them cost little more than one. The function gets `Var` objects, which count like
numbers and arrays: with the operators, with `num.sin`, `num.exp` and the others of `num` (not with those of `math`), and in whole arrays if `x` is one, which is much quicker than number by number.
"""
import itertools as _itertools

from . import num as _num
from .num import Array, _operand, array as _array, full as _full, ones as _ones, zeros as _zeros

_TAPES = _itertools.count()
_LN_2, _LN_10, _TWO_BY_ROOT_PI = 0.6931471805599453, 2.302585092994046, 1.1283791670955126
_PI = 3.141592653589793


class _Tape:
    """The steps of a calculation, in order. One that is begun later stands above those before: in a slope of slopes, its numbers hold numbers of the other."""

    __slots__ = ("level", "steps")

    def __init__(self):
        self.level, self.steps = next(_TAPES), []


class Var:
    """A number or an array whose every step is written down, as the functions given to `num.autodiff` get them. Comparisons go by the value."""

    __slots__ = ("value", "_tape", "_at", "_from")
    __hash__ = None
    __array_ufunc__ = None

    def __init__(self, value, _tape=None, _from=()):
        if _tape is None:
            raise TypeError("a Var is made by num.autodiff.gradient and the others there")
        self.value, self._tape, self._from, self._at = value, _tape, _from, len(_tape.steps)
        _tape.steps.append(self)

    @property
    def shape(self):
        """The length of each axis; ``()`` for a number."""
        return _shape(self.value)

    @property
    def ndim(self):
        """The number of axes."""
        return len(self.shape)

    @property
    def size(self):
        """The number of elements."""
        return _num._math.prod(self.shape)

    def known(self, value, slope):
        """The result of a function of your own, whose value and slope at this number (or at each element) you know."""
        return _made(self._tape, _plain(value), ((self, _plain(slope)),))

    # ---- element by element

    def __add__(self, o):
        return _two(o, lambda: _step(_ADD, self, o))

    def __radd__(self, o):
        return _two(o, lambda: _step(_ADD, o, self))

    def __sub__(self, o):
        return _two(o, lambda: _step(_SUB, self, o))

    def __rsub__(self, o):
        return _two(o, lambda: _step(_SUB, o, self))

    def __mul__(self, o):
        return _two(o, lambda: _step(_MUL, self, o))

    def __rmul__(self, o):
        return _two(o, lambda: _step(_MUL, o, self))

    def __truediv__(self, o):
        return _two(o, lambda: _step(_DIV, self, o))

    def __rtruediv__(self, o):
        return _two(o, lambda: _step(_DIV, o, self))

    def __pow__(self, o):
        return _two(o, lambda: _step(_POW, self, o))

    def __rpow__(self, o):
        return _two(o, lambda: _step(_POW, o, self))

    def __neg__(self):
        return _step(_NEG, self)

    def __pos__(self):
        return self

    def __abs__(self):
        return _step(_ABS, self)

    def __eq__(self, o):
        return _bare(self) == _bare(o)

    def __ne__(self, o):
        return _bare(self) != _bare(o)

    def __lt__(self, o):
        return _bare(self) < _bare(o)

    def __le__(self, o):
        return _bare(self) <= _bare(o)

    def __gt__(self, o):
        return _bare(self) > _bare(o)

    def __ge__(self, o):
        return _bare(self) >= _bare(o)

    def __bool__(self):
        return bool(_bare(self))

    def clip(self, low=None, high=None):
        """The elements moved into the range from `low` to `high`; None is no end."""
        a = self if low is None else _step(_MAXIMUM, self, low)
        return a if high is None else _step(_MINIMUM, a, high)

    # ---- whole arrays

    def __len__(self):
        if not self.shape:
            raise TypeError("a number has no length")
        return self.shape[0]

    def __iter__(self):
        return (self[i] for i in range(len(self)))

    def __getitem__(self, key):
        if not self.shape:
            raise TypeError("a number has no parts")
        shape = self.shape
        return _straight(self, lambda v: v[key], lambda g: _put(g, key, shape))

    def sum(self, axis=None):
        """The sum of all elements, or of each line along an axis."""
        shape = self.shape
        if not shape:
            return self
        return _straight(self, lambda v: v.sum(axis), lambda g: _spread(_kept(g, shape, axis), shape))

    def mean(self, axis=None):
        """The mean."""
        shape = self.shape
        n = _num._math.prod(shape) if axis is None else shape[axis]
        return self.sum(axis) / n

    def reshape(self, *shape):
        """The same elements in another shape."""
        before = self.shape
        return _straight(self, lambda v: _reshaped(v, *shape), lambda g: _reshaped(g, before))

    def flatten(self):
        """The elements in one dimension."""
        return self.reshape(-1)

    def transpose(self, *axes):
        """The axes in another order; without them, in the opposite order."""
        if len(axes) == 1 and not hasattr(axes[0], "__index__"):
            axes = tuple(axes[0])
        back = sorted(range(len(axes)), key=[a % len(axes) for a in axes].__getitem__)
        return _straight(self, lambda v: v.transpose(*axes), lambda g: g.transpose(*back))

    @property
    def T(self):
        """The array with its axes in the opposite order."""
        return self.transpose()

    def __matmul__(self, o):
        return _matmul(self, o)

    def __rmatmul__(self, o):
        return _matmul(o, self)

    def __repr__(self):
        return f"Var({self.value!r})"


def _shape(v):
    return v.shape if isinstance(v, (Array, Var)) else ()


def _bare(v):
    """The value, through all tapes."""
    while isinstance(v, Var):
        v = v.value
    return v


def _plain(v):
    """A value as it is kept: a float, an `Array` with axes, or a `Var` of a tape below."""
    if isinstance(v, (float, Var)):
        return v
    if isinstance(v, (bool, int)):
        return float(v)
    a = _operand(v)
    if a.dtype.startswith("complex"):
        raise TypeError("slopes are of real numbers, not of complex ones")
    if not a.dtype.startswith("float"):
        a = a.astype("float64")
    return a if a.ndim else a.item()


def _two(o, call):
    if isinstance(o, (Var, int, float, Array, list, tuple)) or hasattr(o, "__array_interface__") or hasattr(o, "__float__"):
        return call()
    return NotImplemented


def _made(tape, value, inputs):
    """A step whose result changes with each input by a number of its own, element by element."""
    shape, steps = _shape(value), []
    for x, by in inputs:
        steps.append((x, _back(by, x.shape), _ahead(by, shape)))
    return Var(value, tape, steps)


def _back(by, shape):
    return lambda g: _fit(_times(g, by), shape)


def _ahead(by, shape):
    return lambda t: _spread(_times(t, by), shape)


def _times(g, by):
    """The product, but 0 where one of the two is 0, whatever the other is: what does not matter does not matter times infinity either."""
    if isinstance(by, float) and by == 1.0:
        return g
    r = g * by
    a = _bare(r)
    if isinstance(a, float):
        return r if a - a == 0.0 or _bare(g) != 0.0 and _bare(by) != 0.0 else 0.0
    if _num.isfinite(a).all():
        return r
    nothing = (_num._operand(_bare(g)) == 0.0) | (_num._operand(_bare(by)) == 0.0)
    return _where(nothing, 0.0, r)


def _fit(g, shape):
    """A slope of a result summed up over the axes along which a smaller input was matched to it."""
    now = _shape(g)
    if now == shape:
        return g
    if not shape:
        return g.sum()
    more = len(now) - len(shape)
    if more < 0:
        return _spread(g, shape)
    axes = [*range(more), *(more + i for i, n in enumerate(shape) if n == 1 and now[more + i] != 1)]
    for a in reversed(axes):
        g = g.sum(a)
    return _reshaped(g, shape)


def _spread(v, shape):
    """A value matched to a larger shape."""
    if _shape(v) == shape:
        return v
    return v * _ones(shape)


def _kept(g, shape, axis):
    """What a sum along an axis gave, with an axis of length 1 in its place."""
    if axis is None:
        return g
    return _reshaped(g, tuple(1 if i == axis % len(shape) else n for i, n in enumerate(shape)))


def _reshaped(v, *shape):
    if isinstance(v, (Array, Var)):
        v = v.reshape(*shape)
        return v if isinstance(v, Var) or v.ndim else v.item()
    shape = shape[0] if len(shape) == 1 and not hasattr(shape[0], "__index__") else shape
    return v * _ones(tuple(abs(n) for n in shape)) if len(shape) else v


def _top(args):
    top = None
    for a in args:
        if isinstance(a, Var) and (top is None or a._tape.level > top.level):
            top = a._tape
    return top


def _step(rule, *args):
    """A function of numbers or arrays, element by element. `rule` has its value and, for each argument, how much the value changes with it."""
    tape = _top(args)
    if tape is None:
        return _plain(rule[0](*args))
    inner = [a.value if isinstance(a, Var) and a._tape is tape else _plain(a) for a in args]
    # (again, if it is of a tape below)
    y = _plain(rule[0](*inner)) if _top(inner) is None else _step(rule, *inner)
    return _made(tape, y, [(a, _plain(by(*inner, y))) for a, by in zip(args, rule[1:]) if isinstance(a, Var) and a._tape is tape])


def _straight(x, forward, back):
    """A step that only moves numbers and adds them up: its slopes go the same way."""
    def kept(v):
        v = forward(v)
        return v if isinstance(v, Var) else _plain(v)

    return Var(kept(x.value), x._tape, ((x, back, kept),))


def _put(g, key, shape):
    """An array of zeros with `g` at a place; where the key names a place twice, both are added up."""
    if isinstance(g, Var):
        return Var(_put(g.value, key, shape), g._tape, ((g, lambda h: h[key], lambda t: _put(t, key, shape)),))
    try:
        mask = key.dtype == "bool" if isinstance(key, Array) else isinstance(key, list) and any(isinstance(k, bool) for k in key)
        if not (mask or isinstance(key, (list, Array))):
            out = _zeros(shape)
            out[key] = g
            return out
    except AttributeError:
        pass
    # (which place of the whole each element came from)
    n = _num._math.prod(shape)
    places = _num.arange(n).reshape(shape)[key].flatten()
    values = _num.broadcast_to(_operand(g), places.shape) if not _shape(g) else g.flatten()
    return _num.sparse.triplets(values, _zeros(places.size, "int64"), places, (1, n)).toarray().reshape(shape)


def _pow(a, b):
    return _num.pow(a, b) if isinstance(a, float) and isinstance(b, float) else a**b


def _power_x(a, b, y):
    if isinstance(b, float):
        return 0.0 if b == 0.0 else b * _pow(a, b - 1.0)
    return b * _step(_POW, a, b - 1.0)


def _power_y(a, b, y):
    bare = _bare(a)
    if isinstance(bare, float):
        return y * _num.log(a) if bare > 0.0 else 0.0
    good = bare > 0.0
    return _where(good, y * _num.log(_where(good, a, 1.0)), 0.0)


def _over(a, b):
    """A quotient that is 0 where the divisor is."""
    bare = _bare(b)
    if isinstance(bare, float):
        return 0.0 if bare == 0.0 else a / b
    return _where(bare == 0.0, 0.0, a / _where(bare == 0.0, 1.0, b))


def _sign(x):
    bare = _bare(x)
    if isinstance(bare, float):
        return float(bare > 0) - float(bare < 0)
    return (bare > 0).astype("float64") - (bare < 0).astype("float64")


def _if(mask):
    return float(mask) if isinstance(mask, bool) else mask.astype("float64")


def _by(a, b):
    """A quotient as floating point has it, without Python's exception for a divisor of 0."""
    if isinstance(a, Var) or isinstance(b, Var):
        return _step(_BY, a, b)
    if isinstance(a, float) and isinstance(b, float) and b == 0.0:
        return (_operand([a]) / b)[0]
    return a / b


def _less_square(x):
    return (1.0 - x) * (1.0 + x)


_ADD = (lambda a, b: a + b, lambda a, b, y: 1.0, lambda a, b, y: 1.0)
_SUB = (lambda a, b: a - b, lambda a, b, y: 1.0, lambda a, b, y: -1.0)
_MUL = (lambda a, b: a * b, lambda a, b, y: b, lambda a, b, y: a)
_DIV = (lambda a, b: a / b, lambda a, b, y: _by(1.0, b), lambda a, b, y: _by(-y, b))
_POW = (_pow, _power_x, _power_y)
_BY = (lambda a, b: _by(a, b), *_DIV[1:])
_NEG = (lambda a: -a, lambda a, y: -1.0)
_ABS = (abs, lambda a, y: _sign(a))
_MINIMUM = (lambda a, b: _num.minimum(a, b), lambda a, b, y: _if(_bare(a) <= _bare(b)), lambda a, b, y: _if(_bare(a) > _bare(b)))
_MAXIMUM = (lambda a, b: _num.maximum(a, b), lambda a, b, y: _if(_bare(a) >= _bare(b)), lambda a, b, y: _if(_bare(a) < _bare(b)))

# the functions of `num` that have a slope here, by their names there
_SLOPES = {
    "sqrt": lambda x, y: _by(0.5, y),
    "cbrt": lambda x, y: _by(1.0, y * y * 3.0),
    "exp": lambda x, y: y,
    "exp2": lambda x, y: y * _LN_2,
    "exp10": lambda x, y: y * _LN_10,
    "expm1": lambda x, y: _num.exp(x),
    "log": lambda x, y: _by(1.0, x),
    "log2": lambda x, y: _by(1.0 / _LN_2, x),
    "log10": lambda x, y: _by(1.0 / _LN_10, x),
    "log1p": lambda x, y: _by(1.0, x + 1.0),
    "sin": lambda x, y: _num.cos(x),
    "cos": lambda x, y: -_num.sin(x),
    "tan": lambda x, y: y * y + 1.0,
    "sin_pi": lambda x, y: _num.cos_pi(x) * _PI,
    "cos_pi": lambda x, y: _num.sin_pi(x) * -_PI,
    "asin": lambda x, y: _by(1.0, _num.sqrt(_less_square(x))),
    "acos": lambda x, y: _by(-1.0, _num.sqrt(_less_square(x))),
    "atan": lambda x, y: _by(1.0, x * x + 1.0),
    "sinh": lambda x, y: _num.cosh(x),
    "cosh": lambda x, y: _num.sinh(x),
    "tanh": lambda x, y: _by(1.0, _num.cosh(x)) ** 2.0,
    "asinh": lambda x, y: _by(1.0, _num.hypot(x, 1.0)),
    "acosh": lambda x, y: _by(1.0, _num.sqrt(x - 1.0) * _num.sqrt(x + 1.0)),
    "atanh": lambda x, y: _by(1.0, _less_square(x)),
    "erf": lambda x, y: _num.exp(-x * x) * _TWO_BY_ROOT_PI,
    "erfc": lambda x, y: _num.exp(-x * x) * -_TWO_BY_ROOT_PI,
    "floor": lambda x, y: 0.0,
    "ceil": lambda x, y: 0.0,
    "trunc": lambda x, y: 0.0,
}
_SLOPES_2 = {
    "pow": (_power_x, _power_y),
    "hypot": (lambda a, b, y: _over(a, y), lambda a, b, y: _over(b, y)),
    "atan2": (lambda a, b, y: _over(_over(b, _num.hypot(a, b)), _num.hypot(a, b)), lambda a, b, y: -_over(_over(a, _num.hypot(a, b)), _num.hypot(a, b))),
    "minimum": _MINIMUM[1:],
    "maximum": _MAXIMUM[1:],
}


def _call(f, name, *args):
    """What a function of `num` does when one of its arguments is a `Var`."""
    rules = (_SLOPES[name],) if name in _SLOPES else _SLOPES_2.get(name)
    if rules is None:
        raise TypeError(f"num.{name} has no slope here: work its value and slope out, and say them with Var.known")
    return _step((f, *rules), *args)


def _where(mask, yes, no):
    """`num.where` for a `Var`."""
    mask = _bare(mask)
    if not isinstance(mask, bool):
        mask = _operand(mask)
    pick = _if(mask)

    def choose(a, b):
        if isinstance(mask, bool):
            return a if mask else b
        return _num.where(mask, a, b)

    return _step((choose, lambda a, b, y: pick, lambda a, b, y: 1.0 - pick), yes, no)


def _matmul(a, b):
    tape = _top((a, b))
    if tape is None:
        return _plain(_num.matmul(a, b))
    (x, fx), (z, fz) = ((v.value, v) if isinstance(v, Var) and v._tape is tape else (v if isinstance(v, (Var, _num.sparse.Sparse)) else _plain(v), None) for v in (a, b))
    m, n = len(x.shape), len(z.shape)
    if not m or not n or m > 2 or n > 2:
        raise ValueError("slopes go through the product of matrices and lists, not of stacks of them")
    y = x @ z if isinstance(x, _num.sparse.Sparse) or isinstance(z, _num.sparse.Sparse) else _matmul(x, z)
    steps = []
    if fx is not None:
        # for a list on the left, a row; for one on the right, a column
        def back(g):
            if m == 1:
                return g * z if n == 1 else z @ g
            return _column(g) @ _row(z) if n == 1 else g @ z.T

        steps.append((fx, back, lambda t: t @ z))
    if fz is not None:
        def back_right(g):
            if n == 1:
                return g * x if m == 1 else x.T @ g
            return _column(x) @ _row(g) if m == 1 else x.T @ g

        steps.append((fz, back_right, lambda t: x @ t))
    return Var(y if isinstance(y, Var) else _plain(y), tape, steps)


def _column(v):
    return v.reshape(-1, 1)


def _row(v):
    return v.reshape(1, -1)


def _joined(f, arrays, axis):
    """`num.concat` and `num.stack` with a `Var` among the arrays."""
    arrays = [a if isinstance(a, Var) else _plain(a) for a in arrays]
    tape = _top(arrays)
    inner = [a.value if isinstance(a, Var) and a._tape is tape else a for a in arrays]
    y = f([_reshaped(a, ()) if not _shape(a) else a for a in inner], axis)
    ndim, at, steps = len(y.shape), 0, []
    axis %= ndim
    shapes = [_shape(a) for a in inner]
    for i, a in enumerate(arrays):
        if f is _num.stack:
            key = (slice(None),) * axis + (i,)
        else:
            key = (slice(None),) * axis + (slice(at, at + shapes[i][axis]),)
            at += shapes[i][axis]
        if isinstance(a, Var) and a._tape is tape:
            steps.append((a, lambda g, key=key: g[key], lambda t, key=key, shape=y.shape: _put(t, key, shape)))
    return Var(y if isinstance(y, Var) else _plain(y), tape, steps)


# ------------------------------------------------------------------ the slopes

def _backward(tape, y, seed):
    """How much a result changes with every number on the tape."""
    slopes = [None] * (y._at + 1)
    slopes[y._at] = seed
    for i in range(y._at, -1, -1):
        g = slopes[i]
        if g is None:
            continue
        for x, back, _ in tape.steps[i]._from:
            more = back(g)
            slopes[x._at] = more if slopes[x._at] is None else slopes[x._at] + more
    return slopes


def _forward(tape, last, seeds):
    """How much a result changes if the unknowns do, by the same steps read from the beginning."""
    moves = [None] * (last + 1)
    for at, seed in seeds:
        moves[at] = seed
    for i in range(last + 1):
        for x, _, ahead in tape.steps[i]._from:
            if moves[x._at] is not None:
                more = ahead(moves[x._at])
                moves[i] = more if moves[i] is None else moves[i] + more
    return moves[last]


class _Unknowns:
    """The unknowns as the function gets them: a list of numbers, one number or one array."""

    def __init__(self, x):
        self.tape = _Tape()
        self.many = isinstance(x, (list, tuple))
        self.vars = [Var(_plain(v), self.tape) for v in (x if self.many else [x])]
        if self.many and any(v.shape for v in self.vars):
            raise TypeError("x is a number, a list of numbers or an array (num.array makes one of lists in lists)")
        self.shape = (len(self.vars),) if self.many else self.vars[0].shape
        self.size = _num._math.prod(self.shape)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.tape.steps.clear()  # (numbers hold their tape, and it holds them: without this, they would stay until Python looks for rings)

    def ask(self, f):
        y = f(list(self.vars) if self.many else self.vars[0])
        if isinstance(y, (list, tuple)):
            y = _num.stack(y) if y else _zeros(0)
        return y

    def of(self, y, seed):
        """The slopes of a number, in the shape of the unknowns."""
        if not isinstance(y, Var) or y._tape is not self.tape:
            slopes = []
        else:
            slopes = _backward(self.tape, y, seed)
        all_ = [slopes[v._at] if v._at < len(slopes) else None for v in self.vars]
        all_ = [(0.0 if not v.shape else _zeros(v.shape)) if s is None else s for s, v in zip(all_, self.vars)]
        return all_ if self.many else all_[0]

    def along(self, y, k):
        """How much everything changes with unknown number `k`."""
        if self.many:
            return _forward(self.tape, y._at, [(self.vars[k]._at, 1.0)])
        seed = 1.0
        if self.shape:
            seed = _zeros(self.size)
            seed[k] = 1.0
            seed = seed.reshape(self.shape)
        return _forward(self.tape, y._at, [(self.vars[0]._at, seed)])


def _inner(y, tape):
    return y.value if isinstance(y, Var) and y._tape is tape else y if isinstance(y, Var) else _plain(y)


def slope(f, x):
    """The value of a function of one number at `x`, and its slope there.

    >>> num.autodiff.slope(lambda x: x ** 3, 2.0)
    (8.0, 12.0)"""
    return gradient(f, x)


def gradient(f, x):
    """The value of a function at `x`, and how much it changes with each unknown.

    `x` is a list of numbers, for which `f` gets a list of `Var`, or an array (or one number), for which it gets one `Var` with its shape. The slopes come in the same form. `f` gives one number."""
    with _Unknowns(x) as u:
        y = u.ask(f)
        if _shape(y):
            raise ValueError(f"the function gives an array of shape {_shape(y)}, and a gradient is of one number: sum it up, or take num.autodiff.jacobian")
        return _inner(y, u.tape), u.of(y, 1.0)


def jacobian(f, x):
    """The values of a function that gives several numbers (a list or an array), and how much each of them changes with each unknown: an array with the axes of the values first, then those of `x`."""
    with _Unknowns(x) as u:
        y = u.ask(f)
        value, out = _inner(y, u.tape), _shape(y)
        n = _num._math.prod(out)
        if not isinstance(y, Var) or y._tape is not u.tape or not n or not u.size:
            return value, _zeros((*out, *u.shape)) if out or u.shape else 0.0
        if u.size <= n:
            columns = []
            for k in range(u.size):
                move = u.along(y, k)
                columns.append(_spread(0.0 if move is None else move, out))
            if not u.shape:
                return value, columns[0]
            return value, _reshaped(_num.stack(columns, len(out)), (*out, *u.shape))
        rows = []
        for k in range(n):
            seed = 1.0
            if out:
                seed = _zeros(n)
                seed[k] = 1.0
                seed = seed.reshape(out)
            row = u.of(y, seed)
            rows.append(_num.stack(row) if u.many else row)
        if not out:
            return value, rows[0]
        return value, _reshaped(_num.stack(rows), (*out, *u.shape))


def hessian(f, x):
    """The value of a function at `x`, its slopes, and how much each of them changes with each unknown, as an array: the bends of the function."""
    value = []

    def slopes(p):
        v, g = gradient(f, p)
        value.append(_bare(v))
        return g

    g, h = jacobian(slopes, x)
    return value[0], g.tolist() if isinstance(x, (list, tuple)) else g, h

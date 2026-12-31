"""Random numbers and smooth noise (0.39), as `num.random` (Rust's ``num::random`` and ``num::noise``). The generator is NumPy's PCG64: with the same seed it gives the same raw
numbers as ``numpy.random.default_rng``, and the same everything on every system. (The numbers of its distributions are not NumPy's, as they are made in another way.)

    from brightkiln import num

    rng = num.random.default_rng(42)
    rng.integers(1, 7, size=10)         # ten dice
    rng.normal(20.0, 2.0, size=(3, 4))
    hills = num.random.Noise(7, layers=5).grid((64, 64), step=1 / 16)
"""
import ctypes
import os as _os
from ctypes import POINTER, Structure, c_double, c_int64, c_size_t, c_uint32, c_uint64

from .num import _A, _L, _P, _PP, _PS, _check, _index, _lengths, _new, _operand, _sign, _sizes, arange


class _Dist(Structure):
    _fields_ = [("kind", c_uint32), ("a", c_double), ("b", c_double)]


class _CNoise(Structure):
    _fields_ = [("seed", c_uint64), ("layers", c_uint32), ("finer", c_double), ("weaker", c_double)]


_PD, _PU64 = POINTER(c_double), POINTER(c_uint64)
_sign({
    "bk_random_new": [c_uint64, _PP],
    "bk_random_stream": [c_uint64, c_uint32, _PP],
    "bk_random_from_state": [_PU64, _PP],
    "bk_random_state": [_P, _PU64],
    "bk_random_free": [_P],
    "bk_random_bits": [_P, _PU64],
    "bk_random_fraction": [_P, _PD],
    "bk_random_draw": [_P, POINTER(_Dist), _PD],
    "bk_random_array": [_P, _PS, c_size_t, POINTER(_Dist), _PP],
    "bk_random_integers": [_P, _PS, c_size_t, c_int64, c_int64, _PP],
    "bk_random_sample": [_P, c_size_t, c_size_t, _PP],
    "bk_random_weighted": [_P, _A, c_size_t, _PP],
    "bk_noise_at": [POINTER(_CNoise), _PD, c_size_t, _PD],
    "bk_noise_grid": [POINTER(_CNoise), _PS, c_size_t, _PD, c_double, _PP],
})
_L.bk_random_live_handles.restype, _L.bk_random_live_handles.argtypes = c_size_t, []


def _seed(seed):
    seed = _index(seed, "a seed") if not isinstance(seed, int) or isinstance(seed, bool) else seed
    if not 0 <= seed < 2**64:
        raise ValueError(f"a seed is a whole number from 0 up to but not including 2**64, not {seed}")
    return seed


def live_handles():
    """How many generators and running statistics are alive, for finding leaks."""
    return _L.bk_random_live_handles()


class Generator:
    """Random numbers from a seed; without one, from the system's own random numbers. With a `stream`, one of many generators from one seed, each with numbers of its own:
    one for each thread, say. (It is ``SeedSequence(seed).spawn(n)[stream]`` in NumPy.)

    Where a method has a `size`, None gives one number and a length or a shape an `num.Array`."""

    __slots__ = ("_h", "__weakref__")

    def __init__(self, seed=None, stream=None):
        seed = int.from_bytes(_os.urandom(8), "little") if seed is None else _seed(seed)
        self._h = h = ctypes.c_void_p()
        if stream is None:
            _check(_L.bk_random_new(seed, ctypes.byref(h)))
        else:
            stream = _index(stream, "a stream")
            if not 0 <= stream < 2**32:
                raise ValueError(f"a stream is a whole number from 0 up to but not including 2**32, not {stream}")
            _check(_L.bk_random_stream(seed, stream, ctypes.byref(h)))

    def __del__(self, _free=_L.bk_random_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    @property
    def state(self):
        """Four whole numbers that say where the generator is; `from_state` goes on from there."""
        s = (c_uint64 * 4)()
        _check(_L.bk_random_state(self._h, s))
        return tuple(s)

    @classmethod
    def from_state(cls, state):
        """The generator that `state` was taken from."""
        state = [_seed(v) for v in state]
        if len(state) != 4:
            raise ValueError("a state is four numbers")
        g = object.__new__(cls)
        g._h = h = ctypes.c_void_p()
        _check(_L.bk_random_from_state((c_uint64 * 4)(*state), ctypes.byref(h)))
        return g

    def __reduce__(self):
        return Generator.from_state, (self.state,)

    def __copy__(self):
        return Generator.from_state(self.state)

    def __deepcopy__(self, memo):
        return Generator.from_state(self.state)

    def bits(self):
        """The next 64 random bits, as a whole number."""
        v = c_uint64()
        _check(_L.bk_random_bits(self._h, ctypes.byref(v)))
        return v.value

    def draw(self, distribution, size=None):
        """Numbers of a distribution of `num.stats`, such as ``num.stats.gamma(2.0)``; whole ones are of ``int64``."""
        d = distribution._d
        if size is None:
            v = c_double()
            _check(_L.bk_random_draw(self._h, d, ctypes.byref(v)))
            return int(v.value) if distribution.discrete else v.value
        a = _new(_L.bk_random_array, self._h, *_sizes(size), d)
        return a.astype("int64") if distribution.discrete else a

    def random(self, size=None):
        """Numbers from 0 up to but not including 1."""
        if size is None:
            v = c_double()
            _check(_L.bk_random_fraction(self._h, ctypes.byref(v)))
            return v.value
        return self._of(1, 0.0, 1.0, size)

    def _of(self, kind, a, b, size):
        d = _Dist(kind, a, b)
        if size is None:
            v = c_double()
            _check(_L.bk_random_draw(self._h, d, ctypes.byref(v)))
            return int(v.value) if kind > 7 else v.value
        r = _new(_L.bk_random_array, self._h, *_sizes(size), d)
        return r.astype("int64") if kind > 7 else r

    def integers(self, low, high=None, size=None):
        """Whole numbers from `low` up to but not including `high`; ``integers(6)`` is from 0 to 5."""
        if high is None:
            low, high = 0, low
        shape, n = _sizes(() if size is None else size)
        a = _new(_L.bk_random_integers, self._h, shape, n, _index(low, "low"), _index(high, "high"))
        return a.item() if size is None else a

    def uniform(self, low=0.0, high=1.0, size=None):
        """Every number from `low` to `high`, each as likely as the others."""
        return self._of(1, low, high, size)

    def normal(self, mean=0.0, std=1.0, size=None):
        """The normal distribution."""
        return self._of(0, mean, std, size)

    def exponential(self, scale=1.0, size=None):
        """The time until something happens that can happen at any moment, `scale` on average."""
        return self._of(2, scale, 0.0, size)

    def gamma(self, shape, scale=1.0, size=None):
        """The gamma distribution."""
        return self._of(3, shape, scale, size)

    def beta(self, a, b, size=None):
        """The beta distribution, of numbers from 0 to 1."""
        return self._of(4, a, b, size)

    def binomial(self, n, p, size=None):
        """How many of `n` tries succeed if each does with the chance `p`."""
        return self._of(8, n, p, size)

    def poisson(self, mean=1.0, size=None):
        """How often something happens in a time in which it does so `mean` times on average."""
        return self._of(9, mean, 0.0, size)

    def permutation(self, x):
        """The numbers from 0 to ``x - 1`` in a random order, or the parts of an array along its first axis in one."""
        if hasattr(x, "__index__"):
            n, = _lengths(x)
            return _new(_L.bk_random_sample, self._h, n, n)
        x = _operand(x)
        n = len(x)
        return x.take(_new(_L.bk_random_sample, self._h, n, n))

    def choice(self, a, size=None, replace=True, p=None):
        """Parts of an array along its first axis (or, for a whole number, of ``arange(a)``) by chance: one, or a list of `size`. With ``replace=False`` none twice. `p` has
        a weight for each, which need not add up to 1."""
        if hasattr(a, "__index__"):
            n, = _lengths(a)
            a = None
        else:
            a = _operand(a)
            n = len(a)
        count = 1 if size is None else _index(size, "size")
        if count < 0:
            raise ValueError(f"size is negative: {count}")
        if p is not None:
            if not replace:
                raise ValueError("weights are for replace=True only")
            p = _operand(p)
            if p.shape != (n,):
                raise ValueError(f"{n} weights are needed, not the shape {p.shape}")
            places = _new(_L.bk_random_weighted, self._h, p, count)
        elif replace:
            places = self.integers(0, n, count) if count else arange(0)
        else:
            places = _new(_L.bk_random_sample, self._h, n, count)
        if size is None:
            i = places[0]
            return i if a is None else a[i]
        return places if a is None else a.take(places)


def default_rng(seed=None):
    """A `Generator` from a seed, or without one from the system's own random numbers."""
    return Generator(seed)


class Noise:
    """Smooth noise of one seed (Perlin's, with a gradient for each whole place): the same on every system, for landscapes, clouds and slow changes.

    `layers` of it, 1 to 32, are added up, each `finer` times as fine as the one before (from 1 to 16) and `weaker` times as strong (over 0 and up to 1)."""

    __slots__ = ("_n",)

    def __init__(self, seed, layers=1, finer=2.0, weaker=0.5):
        layers, = _lengths(layers)
        if not 0.0 < weaker <= 1.0 or not 1.0 <= finer <= 16.0 or layers > 32:
            raise ValueError(f"noise has 1 to 32 layers, each 1 to 16 times as fine and 0 to 1 times as strong, not {layers}, {finer} and {weaker}")
        self._n = _CNoise(_seed(seed), layers, finer, weaker)
        self(0.0)  # (so that what cannot be is an error here)

    def __call__(self, *place):
        """The noise at a place in 1 to 3 dimensions, from -1 to 1. With one layer it is 0 at whole places."""
        v = c_double()
        _check(_L.bk_noise_at(self._n, (c_double * len(place))(*place), len(place), ctypes.byref(v)))
        return v.value

    def grid(self, shape, start=None, step=1 / 16):
        """An array of noise in 1 to 3 dimensions: the first element is at the place `start` (0 along each axis, if None), each next one `step` further along its axis. The last axis is
        `x`, the one before it `y`: element ``[i, j]`` is ``noise(start[1] + j * step, start[0] + i * step)``."""
        shape, n = _sizes(shape)
        if start is not None:
            start = [start] if n == 1 and isinstance(start, (int, float)) else list(start)
            if len(start) != n:
                raise ValueError(f"the start has {len(start)} numbers for {n} axes")
            start = (c_double * n)(*start)
        return _new(_L.bk_noise_grid, self._n, shape, n, start, step)

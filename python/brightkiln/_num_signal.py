"""Numbers taken at regular times (0.40), as `num.signal`: filters, spectra, peaks, smoothing, and following something by measurements (Rust's ``num::signal``).

    from brightkiln import num

    slow = num.signal.Filter.butterworth(4, below=10, rate=250)
    clean = slow.apply_both(heart)
    beats = num.signal.peaks(clean, height=0.5).index

Frequencies are in the units of `rate`, which is how many numbers there are to one unit of time: with 44,100 numbers a second they are in hertz. An array of several dimensions holds a signal in each of its last lines, where nothing else is
said.
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_double, c_int32, c_size_t, c_uint32, c_void_p

from .num import _A, _L, _P, _PP, _check, _index, _new, _operand, _several, _sign

_PD = POINTER(c_double)


class _CTaper(Structure):
    _fields_ = [("kind", c_uint32), ("number", c_double)]


class _CPieces(Structure):
    _fields_ = [("length", c_size_t), ("step", c_size_t), ("taper", _CTaper)]


_sign({
    "bk_signal_taper": [c_uint32, c_double, c_size_t, c_int32, _PP],
    "bk_filter_new": [c_uint32, c_size_t, c_double, c_uint32, c_double, c_double, c_double, _PP],
    "bk_filter_notch": [c_double, c_double, c_double, _PP],
    "bk_filter_weights": [c_size_t, c_uint32, c_double, c_double, c_double, POINTER(_CTaper), _PP],
    "bk_filter_ratio": [_PD, c_size_t, _PD, c_size_t, _PP],
    "bk_filter_from_sections": [_PD, c_size_t, _PP],
    "bk_filter_free": [_P],
    "bk_filter_parts": [_P, _PP, _PP, _PP, POINTER(c_int32)],
    "bk_filter_response": [_P, _A, c_double, _PP],
    "bk_filter_apply": [_P, _A, c_int32, _PP],
    "bk_running_filter_new": [_P, _PP],
    "bk_running_filter_free": [_P],
    "bk_running_filter_push": [_P, _PD, c_size_t, _PD],
    "bk_running_filter_settle": [_P, c_double],
    "bk_signal_power_spectrum": [_A, c_double, POINTER(_CPieces), _PP, _PP],
    "bk_signal_spectrogram": [_A, c_double, POINTER(_CPieces), _PP, _PP, _PP],
    "bk_signal_stft": [_A, POINTER(_CPieces), _PP],
    "bk_signal_istft": [_A, POINTER(_CPieces), c_size_t, _PP],
    "bk_signal_peaks": [_A, c_double, c_double, c_double, c_size_t, _PP, _PP],
    "bk_signal_smooth": [_A, c_size_t, c_size_t, c_size_t, c_double, _PP],
    "bk_kalman_new": [_A, _A, _A, _A, _PP],
    "bk_kalman_motion": [c_size_t, c_double, c_double, c_double, _PP],
    "bk_kalman_clone": [_P, _PP],
    "bk_kalman_free": [_P],
    "bk_kalman_start": [_P, _PD, c_size_t, _A],
    "bk_kalman_predict": [_P],
    "bk_kalman_update": [_P, _PD, c_size_t],
    "bk_kalman_state": [_P, _PP, _PP, _PD],
    "bk_kalman_follow": [_P, _A, c_int32, _PP, _PP, _PD],
})
_L.bk_signal_live_handles.restype, _L.bk_signal_live_handles.argtypes = c_size_t, []

WINDOWS = ("hann", "rectangle", "hamming", "blackman", "blackman-harris", "flat-top", "kaiser", "gauss", "tukey", "hiding")
_WITH_NUMBER = ("kaiser", "gauss", "tukey", "hiding")


def live_handles():
    """How many filters are alive, for finding leaks."""
    return _L.bk_signal_live_handles()


def _count(v, what):
    v = _index(v, what)
    if v < 0:
        raise ValueError(f"{what} is negative: {v}")
    return v


def _taper(window):
    name, number = (window, None) if isinstance(window, str) else window
    if name not in WINDOWS:
        raise ValueError(f"a window is one of {', '.join(map(repr, WINDOWS))}, not {name!r}")
    if (name in _WITH_NUMBER) != (number is not None):
        raise ValueError(f"the window {name!r} needs a number: ({name!r}, number)" if number is None else f"the window {name!r} takes no number")
    return _CTaper(WINDOWS.index(name), 0.0 if number is None else float(number))


def _doubles(values):
    values = [float(v) for v in (values.tolist() if hasattr(values, "tolist") else values)]
    return (c_double * len(values))(*values), len(values)


def window(window, n, periodic=False):
    """The `n` numbers of a window, which fades the ends of a piece of a signal, so that cutting it out does not look like a jump.

    `window` is a name: ``"hann"``, which is good for most things, ``"rectangle"``, ``"hamming"``, ``"blackman"``, ``"blackman-harris"`` or ``"flat-top"``; or a name with a number: ``("kaiser", strength)``, ``("gauss", deviation)``,
    ``("tukey", part)`` or ``("hiding", decibels)``, which is a Kaiser window that is strong enough to hide what is so much weaker. With `periodic`, they are the first `n` of a window for ``n + 1``, as pieces need it."""
    w = _taper(window)
    return _new(_L.bk_signal_taper, w.kind, w.number, _count(n, "n"), bool(periodic))


def _band(below, above, between, without):
    given = [(i, v) for i, v in enumerate((below, above, between, without)) if v is not None]
    if len(given) != 1:
        raise TypeError("say which frequencies come through, with one of below=, above=, between=(low, high) and without=(low, high)")
    (kind, v), = given
    low, high = v if kind > 1 else (v, v)
    return kind, float(low), float(high)


class Filter:
    """A filter lets some frequencies of a signal through and holds back others. `butterworth` is good for most things; `chebyshev` and `chebyshev_stop` cut more sharply, at the price of ripples; `weights` delays all frequencies by the same
    time; `notch` takes out one frequency, such as the hum of the mains.

    >>> slow = num.signal.Filter.butterworth(2, below=5, rate=100)
    >>> abs(slow.response([5, 40], 100)).round(4).tolist()
    [0.7071, 0.0042]

    What comes through is said by one of `below`, `above`, ``between=(low, high)`` and ``without=(low, high)``. A higher `order`, 1 to 50, cuts more sharply and rings longer. A filter never changes, and can be used for any number of signals."""

    __slots__ = ("_h", "__weakref__")

    def __init__(self):
        raise TypeError("filters are made with Filter.butterworth and the like")

    @classmethod
    def _made(cls, fn, *args):
        f = object.__new__(cls)
        f._h = c_void_p()
        _check(fn(*args, ctypes.byref(f._h)))
        return f

    def __del__(self, _free=_L.bk_filter_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    @classmethod
    def butterworth(cls, order, *, below=None, above=None, between=None, without=None, rate):
        """The one that is flattest in its band. At the edges half of the power comes through (3 dB less)."""
        return cls._made(_L.bk_filter_new, 0, _count(order, "order"), 0.0, *_band(below, above, between, without), rate)

    @classmethod
    def chebyshev(cls, order, ripple, *, below=None, above=None, between=None, without=None, rate):
        """One that cuts more sharply, with ripples of so many decibels in its band, such as 1 or 0.1 (Chebyshev's first kind). The edge is where it goes below the ripples."""
        return cls._made(_L.bk_filter_new, 1, _count(order, "order"), ripple, *_band(below, above, between, without), rate)

    @classmethod
    def chebyshev_stop(cls, order, hold, *, below=None, above=None, between=None, without=None, rate):
        """One that is flat in its band, and holds back the rest by at least so many decibels, such as 40 or 60 (Chebyshev's second kind). The edge is where that is reached."""
        return cls._made(_L.bk_filter_new, 2, _count(order, "order"), hold, *_band(below, above, between, without), rate)

    @classmethod
    def notch(cls, frequency, quality=30.0, *, rate):
        """Takes out one frequency; `quality` is that frequency divided by the width of what goes with it."""
        return cls._made(_L.bk_filter_notch, frequency, quality, rate)

    @classmethod
    def weights(cls, many, *, below=None, above=None, between=None, without=None, rate, window="hamming"):
        """One that weighs the last `many` numbers, and nothing else (an FIR filter). Every frequency is late by the same ``(many - 1) / 2`` numbers, so the signal keeps its shape. The `window` says how well it holds back, as in `num.signal.window`."""
        return cls._made(_L.bk_filter_weights, _count(many, "many"), *_band(below, above, between, without), rate, ctypes.byref(_taper(window)))

    @classmethod
    def ratio(cls, b, a=(1.0,)):
        """From coefficients, as SciPy's ``b, a``: ``a[0] y[n] = b[0] x[n] + b[1] x[n-1] + ... - a[1] y[n-1] - ...``."""
        return cls._made(_L.bk_filter_ratio, *_doubles(b), *_doubles(a))

    @classmethod
    def from_sections(cls, sections):
        """From sections one after the other, as SciPy's ``sos``: a row of ``b0, b1, b2, a0, a1, a2`` for each."""
        s = _operand(sections)
        if s.ndim != 2 or s.shape[1] != 6:
            raise ValueError(f"sections are rows of 6 numbers, not an array of shape {s.shape}")
        return cls._made(_L.bk_filter_from_sections, _doubles(s.reshape(-1))[0], s.shape[0])

    def _parts(self):
        stable = c_int32()
        return (*_several(3, _L.bk_filter_parts, self._h, after=(ctypes.byref(stable),)), bool(stable.value))

    @property
    def sections(self):
        """Its sections, a row of ``b0, b1, b2, 1, a1, a2`` for each; None for one from weights or coefficients."""
        s = self._parts()[0]
        return s if s.size else None

    @property
    def coefficients(self):
        """The coefficients ``(b, a)`` of a filter from weights or coefficients; None for one in sections."""
        _, b, a, _ = self._parts()
        return (b, a) if b.size else None

    @property
    def is_stable(self):
        """Whether it comes to rest. One that does not grows without end, whatever goes in."""
        return self._parts()[3]

    def response(self, frequencies, rate):
        """What comes out for waves of these frequencies, as complex numbers: ``abs(...)`` is how much of each."""
        return _new(_L.bk_filter_response, self._h, _operand(frequencies), rate)

    def apply(self, x):
        """The signal as it comes out, each number from those before it. Filters are late; `apply_both` is not."""
        return _new(_L.bk_filter_apply, self._h, _operand(x), False)

    def apply_both(self, x):
        """Goes over the signal forwards and then backwards, so that nothing is late, for signals that are there as a whole (SciPy's ``filtfilt``). Frequencies are held back twice as much, in decibels."""
        return _new(_L.bk_filter_apply, self._h, _operand(x), True)

    def run(self, settled=0.0):
        """The filter at work on a signal that comes in bit by bit, as a `RunningFilter`. With `settled`, as if the signal had been that number forever, so that it does not start with a jump."""
        r = object.__new__(RunningFilter)
        r._h = c_void_p()
        _check(_L.bk_running_filter_new(self._h, ctypes.byref(r._h)))
        r.settle(settled)
        return r


class RunningFilter:
    """A `Filter` that remembers what came before, made by `Filter.run`."""

    __slots__ = ("_h", "__weakref__")

    def __init__(self):
        raise TypeError("Filter.run makes these")

    def __del__(self, _free=_L.bk_running_filter_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    def push(self, x):
        """Takes the next number in, and gives the next one out; for a list or an array of them, an array."""
        if isinstance(x, (int, float)):
            v = c_double(x)
            _check(_L.bk_running_filter_push(self._h, ctypes.byref(v), 1, ctypes.byref(v)))
            return v.value
        x = _operand(x)
        v, n = _doubles(x.reshape(-1))
        _check(_L.bk_running_filter_push(self._h, v, n, v))
        return _operand(v[:]).reshape(x.shape) if n else _operand(x).astype("float64")

    def settle(self, x):
        """As if the signal had been this number forever."""
        x = float(x)
        if x != x:
            raise ValueError("a filter cannot settle on NaN")
        _check(_L.bk_running_filter_settle(self._h, x))

    def clear(self):
        """Forgets what came before."""
        _check(_L.bk_running_filter_settle(self._h, float("nan")))


def _pieces(length, step, window):
    length = _count(length, "length")
    step = max(length // 2, 1) if step is None else _count(step, "step")
    if step < 1:
        raise ValueError("step must be more than 0")
    return ctypes.byref(_CPieces(length, step, _taper(window)))


PowerSpectrum = _namedtuple("PowerSpectrum", "frequencies power")
PowerSpectrum.__doc__ = "How strong each frequency is, from `power_spectrum`: the frequencies, from 0 to half of the rate, and the power for each unit of frequency."

Spectrogram = _namedtuple("Spectrogram", "frequencies times power")
Spectrogram.__doc__ = "How strong each frequency is at each time, from `spectrogram`: the frequencies, the times of the middles of the pieces, and the power, with a row for each frequency and a column for each time."


def power_spectrum(x, rate, length=256, *, step=None, window="hann"):
    """How strong each frequency of a signal is, as the mean over pieces of it, which takes the noise out (SciPy's ``welch``). Longer pieces show finer steps of frequency, and more of them less noise. Each begins `step` numbers after the
    one before, or in its middle."""
    return PowerSpectrum(*_several(2, _L.bk_signal_power_spectrum, _operand(x), rate, _pieces(length, step, window)))


def spectrogram(x, rate, length=256, *, step=None, window="hann"):
    """How strong each frequency is over time. Long pieces tell near frequencies apart, short ones tell when something happened.

    >>> s = num.signal.spectrogram(song, 44100, 1024)
    >>> num.Chart().heat_map(num.log10(s.power + 1e-12), extent=(0, s.times[-1], 0, 22050))"""
    return Spectrogram(*_several(3, _L.bk_signal_spectrogram, _operand(x), rate, _pieces(length, step, window)))


def stft(x, length=256, *, step=None, window="hann"):
    """The Fourier transforms of the pieces of a signal, a row for each frequency and a column for each piece, to be changed and put together again by `istft`. Piece `k` has its middle at number ``k * step``."""
    return _new(_L.bk_signal_stft, _operand(x), _pieces(length, step, window))


def istft(transforms, n, length=256, *, step=None, window="hann"):
    """The signal of `n` numbers whose `stft`, with the same pieces, is nearest to this one; if nothing was changed in it, the signal that it was made of."""
    return _new(_L.bk_signal_istft, _operand(transforms), _pieces(length, step, window), _count(n, "n"))


Peaks = _namedtuple("Peaks", "index height prominence width left right")
Peaks.__doc__ = """The peaks of a signal, from `peaks`: an array for each of these. `index` is where they are, `height` the numbers there, and `prominence` how far each stands out: the way down that leads from it to anything higher, or to the
end. `width` is how wide it is half of that below its top, from `left` to `right`."""


def peaks(x, *, height=None, prominence=None, width=None, distance=0):
    """Finds the `Peaks` of a signal: numbers that are larger than those on both sides. Only those at least as high, as prominent and as wide as is said, and not nearer to each other than `distance`, where the highest stays.

    >>> num.signal.peaks([0, 3, 1, 1.5, 1, 7, 7, 7, 2, 4]).index.tolist()
    [1, 3, 6]

    Peaks of a noisy signal are found by their prominence rather than by their height; or `smooth` it first."""
    asked = [float("nan") if v is None else float(v) for v in (height, prominence, width)]
    for v, name in zip((height, prominence, width), ("height", "prominence", "width")):
        if v is not None and v != v:
            raise ValueError(f"{name} is NaN")
    which, rows = _several(2, _L.bk_signal_peaks, _operand(x), *asked, _count(distance, "distance"))
    return Peaks(which, *(rows[:, i] for i in range(5)))


def smooth(x, window, degree=2, *, derivative=0, spacing=1.0):
    """Smooths a signal without flattening its peaks: each number is that of the polynomial of a degree that comes nearest to the `window` numbers around it, which is an odd number (Savitzky and Golay's way). With `derivative` 1 it is the
    slope of a noisy signal, with 2 how much it bends, and so on, for numbers that are `spacing` apart."""
    return _new(_L.bk_signal_smooth, _operand(x), _count(window, "window"), _count(degree, "degree"), _count(derivative, "derivative"), spacing)


Track = _namedtuple("Track", "states spreads likelihood")
Track.__doc__ = """What a `Kalman` made of measurements: the state at each, in rows, how sure each is, as covariance matrices, and the logarithm of how likely the measurements are, for finding the best drift and noise: the larger, the better."""


class Kalman:
    """Follows something that moves, or changes, by noisy measurements: where it is and how fast it goes, and how sure that is.

    >>> k = num.signal.Kalman.motion(1, 1.0, 0.1, 0.5)
    >>> track = k.smooth([0.1, 2.3, 3.8, 6.2, float("nan"), 9.9])   # once it was not seen
    >>> track.states[4].round().tolist()                            # where it was then, and how fast it went
    [8.0, 2.0]

    `motion` is for things that move. For any other model, with `n` numbers in a state and `m` in a measurement: the next state is `step` (`n` by `n`) times the last one, and a measurement is `sees` (`m` by `n`) times the state; `drift` (`n` by
    `n`) says how much a state changes by itself, and `noise` (`m` by `m`) how far measurements are off, both as covariances."""

    __slots__ = ("_h", "__weakref__")

    def __init__(self, step, sees, drift, noise):
        self._h = c_void_p()
        _check(_L.bk_kalman_new(_operand(step), _operand(sees), _operand(drift), _operand(noise), ctypes.byref(self._h)))

    def __del__(self, _free=_L.bk_kalman_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    @classmethod
    def _made(cls, fn, *args):
        k = object.__new__(cls)
        k._h = c_void_p()
        _check(fn(*args, ctypes.byref(k._h)))
        return k

    @classmethod
    def motion(cls, dims, time, drift, noise):
        """For something that moves in `dims` directions, at a speed that changes slowly, and whose place is measured every `time`. A state has the place and then the speed for each direction: ``x, vx, y, vy``. `drift` is how much the speed
        changes in a unit of time, and `noise` how far measurements are off, as standard deviations."""
        return cls._made(_L.bk_kalman_motion, _count(dims, "dims"), time, drift, noise)

    def copy(self):
        """A copy, which goes on from the same place."""
        return self._made(_L.bk_kalman_clone, self._h)

    __copy__ = copy

    def __deepcopy__(self, memo):
        return self.copy()

    def start(self, state, spread):
        """Begins at a state, with how sure it is, as a covariance matrix. Otherwise nothing is known at the beginning."""
        _check(_L.bk_kalman_start(self._h, *_doubles(state), _operand(spread)))

    def predict(self):
        """Moves on by one step, as far as that is known without a measurement."""
        _check(_L.bk_kalman_predict(self._h))

    def update(self, seen):
        """Takes a measurement in: a list of numbers, or one. NaN stands for what was not seen."""
        _check(_L.bk_kalman_update(self._h, *_doubles([seen] if isinstance(seen, (int, float)) else seen)))

    def _now(self):
        v = c_double()
        return (*_several(2, _L.bk_kalman_state, self._h, after=(ctypes.byref(v),)), v.value)

    @property
    def state(self):
        """The state as it is known now."""
        return self._now()[0]

    @property
    def spread(self):
        """How sure the state is, as a covariance matrix: the squares of the standard deviations are on its diagonal."""
        return self._now()[1]

    @property
    def likelihood(self):
        """The logarithm of how likely the measurements so far were."""
        return self._now()[2]

    def _all(self, seen, back):
        v = c_double()
        return Track(*_several(2, _L.bk_kalman_follow, self._h, _operand(seen), back, after=(ctypes.byref(v),)), v.value)

    def follow(self, seen):
        """The states at all measurements, one in each row of `seen`, as a `Track`; each is from those up to it. It begins at the present state, and the filter itself stays as it is."""
        return self._all(seen, False)

    def smooth(self, seen):
        """As `follow`, but each state is from all measurements, those after it too."""
        return self._all(seen, True)

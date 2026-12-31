"""Fourier transforms (0.39), as `num.fft`: of any length, along one axis or several, by the names of `numpy.fft` (Rust's ``num::fft``). ``float32`` and ``complex64`` stay
that exact; all other types are worked out as ``float64``. There is no ``norm``: a transform the other way divides by the length.

    from brightkiln import num

    wave = num.sin_pi(2 * 5 * num.arange(64) / 64)      # five waves
    print(abs(num.fft.rfft(wave)).argmax())             # 5
"""
from ctypes import c_double, c_int32, c_size_t, c_uint32

from .num import _A, _I, _L, _PI, _PP, _PS, _index, _int64s, _lengths, _new, _operand, _sign, _sizes

_sign({
    "bk_fft_axis": [c_uint32, _A, c_size_t, _I, _PP],
    "bk_fft_axes": [c_uint32, _A, _PS, _PI, c_size_t, _PP],
    "bk_fft_freq": [c_size_t, c_double, c_int32, _PP],
    "bk_fft_shift": [_A, _PI, c_size_t, c_int32, _PP],
})
_L.bk_fft_fast_length.restype, _L.bk_fft_fast_length.argtypes = c_size_t, [c_size_t]


def _line(kind, a, n, axis):
    if n is None:
        n = 0
    else:
        n, = _lengths(n)
        if n == 0:
            raise ValueError("a transform of no numbers")
    return _new(_L.bk_fft_axis, kind, _operand(a), n, _index(axis, "axis"))


def _box(kind, a, s, axes):
    count = None
    if axes is not None:
        axes, count = _int64s((axes,) if hasattr(axes, "__index__") else axes, "an axis")
    if s is not None:
        s, n = _sizes(s)
        if count not in (None, n):
            raise ValueError(f"{n} lengths for {count} axes")
        count = n
    return _new(_L.bk_fft_axes, kind, _operand(a), s, axes, count or 0)


def fft(a, n=None, axis=-1):
    """The Fourier transform along an axis: ``sum(x[j] * exp(-2j * pi * j * k / n))`` for each `k`. With an `n`, the first `n` numbers of each line are taken, or zeros are added
    at its end."""
    return _line(0, a, n, axis)


def ifft(a, n=None, axis=-1):
    """The way back from `fft`."""
    return _line(1, a, n, axis)


def rfft(a, n=None, axis=-1):
    """The transform of real numbers, without the half that mirrors the other: the first ``n // 2 + 1`` results of `fft`."""
    return _line(2, a, n, axis)


def irfft(a, n=None, axis=-1):
    """The way back from `rfft`, to `n` real numbers: ``2 * (m - 1)`` from `m`, if `n` is not given."""
    return _line(3, a, n, axis)


def fftn(a, s=None, axes=None):
    """The transform along several axes, one after the other: all of them, if `axes` is None. `s` has the length for each, as `n` in `fft`."""
    return _box(0, a, s, axes)


def ifftn(a, s=None, axes=None):
    """The way back from `fftn`."""
    return _box(1, a, s, axes)


def rfftn(a, s=None, axes=None):
    """The transform of real numbers along several axes: `rfft` along the last of them, then `fft` along the others."""
    return _box(2, a, s, axes)


def irfftn(a, s=None, axes=None):
    """The way back from `rfftn`. `s` has the lengths of the result; without it, that of the last axis is ``2 * (m - 1)``."""
    return _box(3, a, s, axes)


def fft2(a, s=None, axes=(-2, -1)):
    """The transform along two axes, the last two: of a picture."""
    return _box(0, a, s, axes)


def ifft2(a, s=None, axes=(-2, -1)):
    """The way back from `fft2`."""
    return _box(1, a, s, axes)


def fftfreq(n, d=1.0):
    """The frequency of each result of `fft`, for samples `d` apart: from 0 up, then the negative ones from the lowest up."""
    return _new(_L.bk_fft_freq, *_lengths(n), d, 0)


def rfftfreq(n, d=1.0):
    """The frequency of each result of `rfft` of `n` numbers."""
    return _new(_L.bk_fft_freq, *_lengths(n), d, 1)


def _shift(a, axes, back):
    axes, n = (None, 0) if axes is None else _int64s((axes,) if hasattr(axes, "__index__") else axes, "an axis")
    return _new(_L.bk_fft_shift, _operand(a), axes, n, back)


def fftshift(a, axes=None):
    """Puts the frequency 0, which `fft` has first, in the middle of the axes."""
    return _shift(a, axes, 0)


def ifftshift(a, axes=None):
    """The way back from `fftshift`."""
    return _shift(a, axes, 1)


def fast_length(n):
    """A length of `n` or a little more that transforms quickly (SciPy's ``next_fast_len``)."""
    return _L.bk_fft_fast_length(*_lengths(n))

"""Numerics (0.39): the basic functions, with the same bits on every system, arrays of numbers in any number of dimensions, and NumPy's
files; and in `num.linalg`, `num.fft`, `num.random`, `num.stats`, `num.optimize`, `num.integrate`, `num.interpolate`, `num.ode`, `num.sparse` and `num.autodiff` what their names say. A thin
layer over the C calls (Rust's ``brightkiln::num``); NumPy is not needed, and what both have goes by NumPy's names and rules.

    from brightkiln import num

    table = num.array([[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]])
    off = table - table.mean(axis=0)            # from each row
    print(off[1])                               # [1.5 1.5 1.5]
    print(num.sin(num.linspace(0, 1, 3)))
    num.save("off.npy", off)                    # and numpy.load reads it

Three things differ from NumPy. An array is a value: ``b = a[0]`` costs next to nothing, but a change to ``b`` never shows in ``a``
(``a[0] = b`` puts it back). A whole number that does not fit its type is an error, never a wrong result; `wrapping_add` and its like
wrap. And a float is not cut off silently to go into an array of whole numbers: `Array.astype` does it.

``numpy.asarray(a)`` makes a NumPy array of an `Array`, and `array` an `Array` of a NumPy one, or of anything else with the buffer protocol.
"""
import array as _array
import ctypes
import math as _math
import operator as _operator
from collections.abc import Mapping as _Mapping
from ctypes import POINTER, Structure, c_char_p, c_double, c_int32, c_int64, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p
from numbers import Complex as _Complex
from numbers import Real as _Real

from . import _KINDS, BrightkilnError, _L, _last_error
from ._paths import fspath as _fspath

_P, _S, _U, _I, _D, _B = c_void_p, c_size_t, c_uint32, c_int64, c_double, c_char_p
_PP, _PS, _PI = POINTER(c_void_p), POINTER(c_size_t), POINTER(c_int64)


class _Info(Structure):
    _fields_ = [("dtype", c_uint32), ("ndim", c_uint32), ("len", c_size_t), ("element_size", c_size_t), ("shape", c_size_t * 64)]


class _Slice(Structure):
    _fields_ = [("kind", c_uint32), ("start", c_int64), ("stop", c_int64), ("step", c_int64)]


class _A:
    """An `Array` as an argument. (The call holds the array itself, so one that nothing else holds is not freed before it is used.)"""

    @staticmethod
    def from_param(a):
        return c_void_p(a._h.value)


def _sign(calls):
    """Says what the calls take; all give a status."""
    for n, a in calls.items():
        getattr(_L, n).restype, getattr(_L, n).argtypes = c_int32, a


_BYTES = [POINTER(POINTER(c_uint8)), _PS]
_sign({
    "bk_array_new": [_U, _PS, _S, _P, _PP],
    "bk_array_full": [_U, _PS, _S, _P, _PP],
    "bk_array_arange": [_U, _P, _P, _P, _PP],
    "bk_array_linspace": [_U, _D, _D, _S, _PP],
    "bk_array_eye": [_U, _S, _PP],
    "bk_array_clone": [_A, _PP],
    "bk_array_cast": [_A, _U, c_int32, _PP],
    "bk_array_free": [_P],
    "bk_array_info": [_A, POINTER(_Info)],
    "bk_array_read": [_A, _P, _S],
    "bk_array_text": [_A, _P, _S, _PS],
    "bk_array_same": [_A, _A],
    "bk_array_binary": [_U, _A, _A, _PP],
    "bk_array_unary": [_U, _A, _PP],
    "bk_array_reduce": [_U, _A, _PI, _S, _PP],
    "bk_array_running": [_A, c_int32, _I, _PP],
    "bk_array_sort": [_A, _I, _PP],
    "bk_array_argsort": [_A, _I, _PP],
    "bk_array_unique": [_A, _PP, _PP],
    "bk_array_search_sorted": [_A, _A, c_int32, _PP],
    "bk_array_close": [_A, _A, _D, _D, _PP],
    "bk_array_reshape": [_A, _PI, _S, _PP],
    "bk_array_permute": [_A, _PI, _S, _PP],
    "bk_array_swap_axes": [_A, _I, _I, _PP],
    "bk_array_flip": [_A, _I, _PP],
    "bk_array_roll": [_A, _I, _I, _PP],
    "bk_array_insert_axis": [_A, _I, _PP],
    "bk_array_remove_axis": [_A, _PI, _PP],
    "bk_array_broadcast_to": [_A, _PS, _S, _PP],
    "bk_array_diagonal": [_A, _I, _PP],
    "bk_array_concat": [_PP, _S, _I, _PP],
    "bk_array_stack": [_PP, _S, _I, _PP],
    "bk_array_slice": [_A, POINTER(_Slice), _S, _PP],
    "bk_array_assign": [_A, POINTER(_Slice), _S, _A],
    "bk_array_take": [_A, _A, _I, _PP],
    "bk_array_select": [_A, _A, _PP],
    "bk_array_assign_where": [_A, _A, _A],
    "bk_array_choose": [_A, _A, _A, _PP],
    "bk_array_places": [_A, _PP],
    "bk_npy_read": [_B, _S, _PP],
    "bk_npy_load": [_B, _S, _PP],
    "bk_npy_write": [_A, *_BYTES],
    "bk_npy_save": [_A, _B, _S],
    "bk_npz_open": [_B, _S, c_uint64, _PP],
    "bk_npz_from_bytes": [_B, _S, c_uint64, _PP],
    "bk_npz_count": [_P, _PS],
    "bk_npz_name": [_P, _S, _P, _S, _PS],
    "bk_npz_read": [_P, _B, _S, _PP],
    "bk_npz_free": [_P],
    "bk_npz_write": [POINTER(c_char_p), _PP, _S, c_int32, *_BYTES],
    "bk_npz_save": [_B, _S, POINTER(c_char_p), _PP, _S, c_int32],
    "bk_array_matmul": [_A, _A, _PP],
    "bk_array_outer": [_A, _A, _PP],
    "bk_array_trace": [_A, _PP],
    "bk_array_convolve": [_A, _A, _U, _PP],
    "bk_array_correlate": [_A, _A, _U, _PP],
    "bk_stats_quantile": [_A, _D, _PI, _PP],
    "bk_stats_histogram": [_A, _P, _S, POINTER(c_double), _PP, _PP],
    "bk_root_polynomial": [_A, _PP],
    "bk_interp": [_A, _A, _A, _PP],
})
for _n in ("bk_array_live_handles", "bk_npz_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []

# the types by number: NumPy's name, the `array` module's letter for one part, how many parts, the kind (0 bool, 1 whole, 2 real, 3 complex)
_DTYPES = [
    ("bool", "B", 1, 0),
    ("int8", "b", 1, 1),
    ("int16", "h", 1, 1),
    ("int32", "i", 1, 1),
    ("int64", "q", 1, 1),
    ("uint8", "B", 1, 1),
    ("uint16", "H", 1, 1),
    ("uint32", "I", 1, 1),
    ("uint64", "Q", 1, 1),
    ("float32", "f", 1, 2),
    ("float64", "d", 1, 2),
    ("complex64", "f", 2, 3),
    ("complex128", "d", 2, 3),
]
_BOOL, _INT64, _UINT64, _FLOAT32, _FLOAT64, _COMPLEX64, _COMPLEX128 = 0, 4, 8, 9, 10, 11, 12
_NAMES = {d[0]: i for i, d in enumerate(_DTYPES)}
_PYTHON = {bool: _BOOL, int: _INT64, float: _FLOAT64, complex: _COMPLEX128}

_BINARY = {n: i for i, n in enumerate(
    "add sub mul div floor_div rem pow minimum maximum equal not_equal less less_equal greater greater_equal and or xor "
    "wrapping_add wrapping_sub wrapping_mul hypot atan2 beta ln_beta gamma_p gamma_q".split())}
_UNARY = {n: 100 + i for i, n in enumerate(
    "neg abs not is_nan is_finite re im angle conj floor ceil trunc round sqrt exp exp2 exp10 exp_m1 ln log2 log10 ln_1p cbrt sin "
    "cos tan sin_pi cos_pi atan asin acos sinh cosh tanh asinh acosh atanh erf erfc gamma ln_gamma".split())}
_REDUCE = {n: 200 + i for i, n in enumerate("sum product mean var std min max argmin argmax any all count".split())}


class NumError(BrightkilnError, ValueError):
    """What cannot be worked out, or a file that cannot be read. ``kind`` is ``"invalid"`` (shapes that do not match, a place that is not there, a
    division of whole numbers by 0), ``"limit"`` (a whole number that does not fit its type, or no memory), ``"decode"`` (a damaged file) or
    ``"unsupported"`` (a file with things that are not read here)."""

    def __init__(self, message, kind="invalid"):
        super().__init__(message)
        self.kind = kind


def _check(code):
    if code >= 0:
        return code
    kind, message = _KINDS.get(code, "invalid"), _last_error()
    if kind == "io":
        raise OSError(message)
    raise NumError(message, kind)


def _dtype(d):
    """The number of a type, given by its name, a Python type or NumPy's."""
    if isinstance(d, str):
        name = d
    elif isinstance(d, type) and d in _PYTHON:
        return _PYTHON[d]
    else:
        name = getattr(d, "name", None) or getattr(d, "__name__", None)
    if name not in _NAMES:
        raise ValueError(f"dtype must be one of {', '.join(_NAMES)}, not {d!r}")
    return _NAMES[name]


def _index(v, what):
    if isinstance(v, bool):
        raise TypeError(f"{what} must be a whole number, not a bool")
    try:
        v = _operator.index(v)
    except TypeError:
        raise TypeError(f"{what} must be a whole number, not {type(v).__name__}") from None
    if not -(2**63) <= v < 2**63:
        raise ValueError(f"{what} is too large: {v}")
    return v


def _lengths(shape):
    """A shape as a list: one whole number, or several."""
    if hasattr(shape, "__index__"):
        shape = (shape,)
    shape = [_index(n, "a length") for n in shape]
    if any(n < 0 for n in shape):
        raise ValueError(f"a length is negative: {tuple(shape)}")
    return shape


def _sizes(shape):
    shape = _lengths(shape)
    return (c_size_t * len(shape))(*shape), len(shape)


def _int64s(values, what):
    values = [_index(v, what) for v in values]
    return (c_int64 * len(values))(*values), len(values)


def _new(fn, *args):
    """The array that a C call makes."""
    h = c_void_p()
    _check(fn(*args, ctypes.byref(h)))
    return Array._of(h)


def _several(n, fn, *args, after=()):
    """The `n` arrays that a C call makes, whose places for them come after `args` and before `after`."""
    h = [c_void_p() for _ in range(n)]
    _check(fn(*args, *map(ctypes.byref, h), *after))
    return [Array._of(v) for v in h]


def _pack(values, dtype):
    """Numbers as the bytes of a type."""
    _, letter, parts, kind = _DTYPES[dtype]
    if parts == 2:
        values = [p for v in map(complex, values) for p in (v.real, v.imag)]
    elif kind == 2:
        values = [float(v) for v in values]
    elif kind == 1:
        for v in values:
            if not hasattr(v, "__index__"):
                raise TypeError(f"{v!r} does not go into an array of {_DTYPES[dtype][0]}")
        values = [_operator.index(v) for v in values]
    else:
        values = [bool(v) for v in values]
    try:
        return _array.array(letter, values).tobytes()
    except OverflowError:
        raise OverflowError(f"a number does not fit in {_DTYPES[dtype][0]}") from None


def _from_bytes(dtype, shape, data):
    n, ndim = _sizes(shape)
    return _new(_L.bk_array_new, dtype, n, ndim, ctypes.cast(c_char_p(bytes(data) or b"\0" * 16), c_void_p))


def _kind_of(v):
    """The kind of one number, or None if it is none."""
    if isinstance(v, bool) or type(v).__name__ in ("bool", "bool_"):
        return 0
    if hasattr(v, "__index__"):
        return 1
    if isinstance(v, _Complex) and not isinstance(v, _Real):
        return 3  # (first, because NumPy's have a `__float__` that loses the imaginary part, and Python 3.9's one that raises)
    if isinstance(v, float) or hasattr(v, "__float__"):
        return 2
    return 3 if hasattr(v, "__complex__") else None


def _guess(values):
    """The type for a list of numbers."""
    kinds = set()
    for v in values:
        k = _kind_of(v)
        if k is None:
            raise TypeError(f"an array holds numbers, not {type(v).__name__}")
        kinds.add(k)
    k = max(kinds, default=2)
    if k != 1:
        return (_BOOL, None, _FLOAT64, _COMPLEX128)[k]
    if max(map(_operator.index, values)) < 2**63:
        return _INT64
    return _UINT64


def _buffered(v):
    try:
        return memoryview(v)
    except (TypeError, ValueError, BufferError):
        return None


def _from_buffer(m):
    f = m.format.lstrip("@=")
    if f[:1] in "<>!" and f[:1]:
        import sys

        if (f[0] == "<") != (sys.byteorder == "little") and m.itemsize > 1:
            raise ValueError("the numbers have their bytes in the other order (numpy: a.astype(a.dtype.newbyteorder('=')))")
        f = f[1:]
    size = m.itemsize
    if f == "?":
        name = "bool"
    elif f and f in "bhilqn":
        name = f"int{size * 8}"
    elif f and f in "BHILQN":
        name = f"uint{size * 8}"
    elif f in ("f", "d"):
        name = f"float{size * 8}"
    elif f in ("Zf", "Zd"):
        name = f"complex{size * 8}"
    else:
        raise TypeError(f"elements of the format {m.format!r} are not read here")
    return _from_bytes(_NAMES[name], m.shape, m.tobytes())


def _flat(data, depth, shape, out):
    """The numbers of lists in lists, in order; every list at one depth is as long as the others."""
    if isinstance(data, (list, tuple, range)):
        if depth == len(shape):
            if out:
                raise ValueError("some places have a list and others a number")
            shape.append(len(data))
        elif shape[depth] != len(data):
            raise ValueError(f"lists of different lengths: {shape[depth]} and {len(data)}")
        for v in data:
            _flat(v, depth + 1, shape, out)
    else:
        if depth != len(shape):
            raise ValueError("some places have a list and others a number")
        out.append(data)


def array(data, dtype=None):
    """An array of numbers: from a number, lists in lists, another array, or anything with the buffer protocol, as NumPy's arrays, ``bytes`` and
    ``array.array`` have. ``dtype`` is a type by NumPy's name; else booleans give ``"bool"``, whole numbers ``"int64"``, floats ``"float64"`` and
    complex numbers ``"complex128"``."""
    want = None if dtype is None else _dtype(dtype)
    if isinstance(data, Array):
        return data.copy() if want is None else data.astype(_DTYPES[want][0])
    if not isinstance(data, (list, tuple, range)) and _kind_of(data) is None or hasattr(data, "shape"):
        m = _buffered(data)
        if m is None:
            raise TypeError(f"no array can be made of {type(data).__name__}")
        a = _from_buffer(m)
        return a if want is None else a.astype(_DTYPES[want][0])
    if isinstance(data, (list, tuple)) and any(isinstance(v, Array) or getattr(v, "shape", ()) for v in data):
        a = stack([array(v) for v in data])
        return a if want is None else a.astype(_DTYPES[want][0])
    shape, out = [], []
    _flat(data, 0, shape, out)
    want = _guess(out) if want is None else want
    return _from_bytes(want, shape, _pack(out, want))


def _operand(v, like=None, any_size=False):
    """The other side of an operation. A plain number takes the array's type if that has its kind of number, as in NumPy 2."""
    if isinstance(v, Array):
        return v
    kind = None if hasattr(v, "shape") or isinstance(v, (list, tuple, range)) else _kind_of(v)
    if kind is None or like is None:
        return array(v)
    of = like._info().dtype
    k = _DTYPES[of][3]
    if kind == 0:
        d = _BOOL
    elif kind == 1:
        d = of if k else _INT64
        if k == 1 and any_size:
            v = _operator.index(v)
            d = _INT64 if -(2**63) <= v < 2**63 else _UINT64 if 0 <= v < 2**64 else _FLOAT64
    elif kind == 2:
        d = of if k >= 2 else _FLOAT64
    else:
        d = _COMPLEX64 if of in (_FLOAT32, _COMPLEX64) else _COMPLEX128
    return _from_bytes(d, (), _pack([v], d))


def _binary(name, a, b):
    if not isinstance(a, Array):
        a = _operand(a, b if isinstance(b, Array) else None)
    b = _operand(b, a, any_size=9 <= _BINARY[name] < 15)
    return _new(_L.bk_array_binary, _BINARY[name], a, b)


def _unary(name, a):
    return _new(_L.bk_array_unary, _UNARY[name], a)


def _operator_of(name, swapped=False):
    def call(self, other):
        if not isinstance(other, (Array, list, tuple, range)) and _kind_of(other) is None and _buffered(other) is None:
            return NotImplemented
        return _binary(name, other, self) if swapped else _binary(name, self, other)

    return call


def _key(k):
    """One thing between the brackets as a `BkSlice`."""
    if k is None:
        return _Slice(3, 0, 0, 0)
    if k is Ellipsis:
        return _Slice(4, 0, 0, 0)
    if isinstance(k, slice):
        def place(v):
            if v is None:
                return -(2**63)
            return min(max(_operator.index(v), 1 - 2**63), 2**63 - 1)  # (past every end)

        step = 1 if k.step is None else place(k.step)
        return _Slice(2, place(k.start), place(k.stop), step)
    if isinstance(k, (Array, list)) or hasattr(k, "shape") and k.shape:
        raise TypeError("a list of places or a mask stands alone between the brackets; see also `Array.take`")
    return _Slice(1, _index(k, "a place"), 0, 0)


def _keys(key):
    key = key if isinstance(key, tuple) else (key,)
    return (_Slice * len(key))(*map(_key, key)), len(key)


def _chooser(key):
    """A mask or a list of places as an array, or None if the key is slices."""
    if isinstance(key, list) or hasattr(key, "shape") and key.shape:
        return array(key, "int64") if isinstance(key, list) and not key else _operand(key)
    return None


class Array:
    """Numbers of one type in any number of dimensions, made by `num.array`, `num.zeros` and the others there.

    ``+ - * / // % **``, comparisons, ``& | ^ ~`` and ``abs`` go element by element, and match shapes as NumPy does. ``a[1]``, ``a[:, -1]``,
    ``a[::2, None]`` and ``a[..., 0]`` are parts, ``a[a > 0]`` the elements where a mask is true, and ``a[[2, 0]]`` rows by their places; all of
    them can be assigned to but the last. A part shares memory with its array until one of the two is changed: a change to one never shows in the
    other."""

    __slots__ = ("_h", "__weakref__")
    __hash__ = None
    __array_ufunc__ = None  # (so that `ndarray + Array` asks `Array`)

    def __init__(self):
        raise TypeError("arrays are made with num.array, num.zeros and the like")

    @classmethod
    def _of(cls, h):
        a = object.__new__(cls)
        a._h = h
        return a

    def __del__(self, _free=_L.bk_array_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    @staticmethod
    def live_handles():
        """How many arrays are alive, for finding leaks."""
        return _L.bk_array_live_handles()

    def _info(self):
        i = _Info()
        _check(_L.bk_array_info(self, ctypes.byref(i)))
        return i

    @property
    def dtype(self):
        """The type of the elements by NumPy's name, such as ``"float64"``."""
        return _DTYPES[self._info().dtype][0]

    @property
    def shape(self):
        """The length of each axis."""
        i = self._info()
        return tuple(i.shape[: i.ndim])

    @property
    def ndim(self):
        """The number of axes."""
        return self._info().ndim

    @property
    def size(self):
        """The number of elements."""
        return self._info().len

    @property
    def T(self):
        """The array with its axes in the opposite order: rows become columns."""
        return self.transpose()

    @property
    def real(self):
        """The real parts."""
        return _unary("re", self)

    @property
    def imag(self):
        """The imaginary parts."""
        return _unary("im", self)

    # ---- in and out

    def _read(self, i):
        data = bytearray(i.len * i.element_size)
        if data:
            _check(_L.bk_array_read(self, ctypes.addressof(c_uint8.from_buffer(data)), len(data)))
        return data

    def tobytes(self):
        """The bytes of the elements in order."""
        return bytes(self._read(self._info()))

    @property
    def __array_interface__(self):
        """What NumPy makes its own array of, with a copy of the elements."""
        import sys

        i = self._info()
        letter = "b" if i.dtype == 0 else "ui"[i.dtype < 5] if i.dtype < 9 else "fc"[i.dtype > 10]
        order = "|" if i.element_size == 1 else "<" if sys.byteorder == "little" else ">"
        data = self._read(i) or bytearray(16)
        return {"version": 3, "shape": tuple(i.shape[: i.ndim]), "typestr": f"{order}{letter}{i.element_size}", "data": data}

    def _flat(self):
        i = self._info()
        _, letter, parts, kind = _DTYPES[i.dtype]
        v = _array.array(letter)
        v.frombytes(self._read(i))
        if parts == 2:
            return list(map(complex, v[::2], v[1::2]))
        return [x != 0 for x in v] if kind == 0 else v.tolist()

    def tolist(self):
        """The elements as Python numbers: lists in lists, or one number for no dimensions."""
        def nest(v, shape):
            if len(shape) < 2:
                return v
            n = _math.prod(shape[1:])
            return [nest(v[i * n:(i + 1) * n], shape[1:]) for i in range(shape[0])]

        shape, v = self.shape, self._flat()
        return nest(v, shape) if shape else v[0]

    def item(self):
        """The one element of an array that has one, as a Python number."""
        if self.size != 1:
            raise ValueError(f"an array of shape {self.shape} is not one number")
        return self._flat()[0]

    def __float__(self):
        return float(self.item())

    def __int__(self):
        return int(self.item())

    def __complex__(self):
        return complex(self.item())

    def __bool__(self):
        if self.size != 1:
            raise ValueError("an array of several elements is not true or false: use .any() or .all()")
        return bool(self.item())

    def __len__(self):
        shape = self.shape
        if not shape:
            raise TypeError("an array of no dimensions has no length")
        return shape[0]

    def __iter__(self):
        if len(self.shape) == 1:
            return iter(self._flat())
        return (self[i] for i in range(len(self)))

    def __contains__(self, v):
        return (self == v).any()

    def __str__(self):
        n = c_size_t()
        _check(_L.bk_array_text(self, None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(n.value)
        _check(_L.bk_array_text(self, buf, n.value, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8")

    def __repr__(self):
        return f"Array({str(self).replace(chr(10), chr(10) + ' ' * 6)}, dtype={self.dtype})"

    def copy(self):
        """A copy. It shares memory with the array until one of the two is changed."""
        return _new(_L.bk_array_clone, self)

    __copy__ = copy

    def __deepcopy__(self, memo):
        return self.copy()

    def __reduce__(self):
        return load, (npy_bytes(self),)

    def same(self, other):
        """Whether the two have the same type, shape and elements (NaN is equal to nothing)."""
        return bool(_check(_L.bk_array_same(self, array(other))))

    def astype(self, dtype, clamp=False):
        """The same numbers in another type. A fraction going into a whole number is cut off. A number that does not fit is a `NumError`, or, with
        ``clamp=True``, becomes the nearest that does (NaN: 0)."""
        return _new(_L.bk_array_cast, self, _dtype(dtype), bool(clamp))

    # ---- parts

    def __getitem__(self, key):
        try:
            by = _chooser(key)
            if by is None:
                k, n = _keys(key)
                a = _new(_L.bk_array_slice, self, k, n)
                whole = all(s.kind == 1 for s in k)
                return a.item() if whole and n and not a.shape else a
            if by.dtype == "bool":
                return _new(_L.bk_array_select, self, by)
            return self.take(by)
        except NumError as e:
            raise IndexError(str(e)) from None

    def __setitem__(self, key, value):
        by = _chooser(key)
        value = _operand(value, self)
        if by is None:
            k, n = _keys(key)
            _check(_L.bk_array_assign(self, k, n, value))
        elif by.dtype == "bool":
            _check(_L.bk_array_assign_where(self, by, value))
        else:
            raise TypeError("a list of places cannot be assigned to")

    def take(self, places, axis=0):
        """The parts at some places along an axis, in that order; a place can be there more than once, and negative ones count from the end."""
        places = places if isinstance(places, Array) else array(places, "int64")
        return _new(_L.bk_array_take, self, places, _index(axis, "axis"))

    def diagonal(self, k=0):
        """The numbers from the top left to the bottom right of a table, `k` columns to the right."""
        return _new(_L.bk_array_diagonal, self, _index(k, "k"))

    # ---- shapes

    def reshape(self, *shape):
        """The same elements in another shape, given as numbers or as a tuple. One length can be -1: it is worked out from the others."""
        if len(shape) == 1 and not hasattr(shape[0], "__index__"):
            shape = shape[0]
        return _new(_L.bk_array_reshape, self, *_int64s(shape, "a length"))

    def flatten(self):
        """The elements in one dimension."""
        return self.reshape(-1)

    def transpose(self, *axes):
        """The axes in another order, given as numbers or as a tuple; without them, in the opposite order."""
        if len(axes) == 1 and not hasattr(axes[0], "__index__"):
            axes = axes[0]
        if not axes:
            return _new(_L.bk_array_permute, self, None, 0)
        return _new(_L.bk_array_permute, self, *_int64s(axes, "an axis"))

    def swapaxes(self, a, b):
        """Two axes changed over."""
        return _new(_L.bk_array_swap_axes, self, _index(a, "an axis"), _index(b, "an axis"))

    def squeeze(self, axis=None):
        """An axis of length 1 taken out, or all of them."""
        return _new(_L.bk_array_remove_axis, self, _axis(axis))

    # ---- one number from many

    def _reduce(self, name, axis, ddof=0):
        a = _new(_L.bk_array_reduce, _REDUCE[name], self, _axis(axis), ddof)
        return a.item() if axis is None else a

    def sum(self, axis=None):
        """The sum of all elements, or of each line along an axis. Small whole numbers are added up as ``int64`` or ``uint64``."""
        return self._reduce("sum", axis)

    def prod(self, axis=None):
        """The product, likewise."""
        return self._reduce("product", axis)

    def mean(self, axis=None):
        """The mean."""
        return self._reduce("mean", axis)

    def var(self, axis=None, ddof=0):
        """The variance: the mean of the squared distances from the mean. The sum is divided by the number of elements less `ddof`: 1 if they are a
        sample of more."""
        return self._reduce("var", axis, *_lengths(ddof))

    def std(self, axis=None, ddof=0):
        """The standard deviation, the square root of `var`."""
        return self._reduce("std", axis, *_lengths(ddof))

    def min(self, axis=None):
        """The smallest; NaN if there is one."""
        return self._reduce("min", axis)

    def max(self, axis=None):
        """The largest; NaN if there is one."""
        return self._reduce("max", axis)

    def argmin(self, axis=None):
        """Where the first of the smallest is, counted through the whole array or along an axis."""
        return self._reduce("argmin", axis)

    def argmax(self, axis=None):
        """Where the first of the largest is."""
        return self._reduce("argmax", axis)

    def any(self, axis=None):
        """Is one of them true (not 0)?"""
        return self._reduce("any", axis)

    def all(self, axis=None):
        """Are all true?"""
        return self._reduce("all", axis)

    def cumsum(self, axis=None):
        """The sums so far along an axis, or through the whole array."""
        a, axis = (self.flatten(), 0) if axis is None else (self, axis)
        return _new(_L.bk_array_running, a, 0, _index(axis, "axis"))

    def cumprod(self, axis=None):
        """The products so far."""
        a, axis = (self.flatten(), 0) if axis is None else (self, axis)
        return _new(_L.bk_array_running, a, 1, _index(axis, "axis"))

    # ---- element by element

    def round(self):
        """The nearest whole numbers; halfway between two, the even one."""
        return _unary("round", self)

    def conj(self):
        """The conjugates."""
        return _unary("conj", self)

    def clip(self, low=None, high=None):
        """The elements moved into the range from `low` to `high`; None is no end."""
        a = self if low is None else _binary("maximum", self, low)
        return a.copy() if high is None else _binary("minimum", a, high)

    __add__, __radd__ = _operator_of("add"), _operator_of("add", True)
    __sub__, __rsub__ = _operator_of("sub"), _operator_of("sub", True)
    __mul__, __rmul__ = _operator_of("mul"), _operator_of("mul", True)
    __truediv__, __rtruediv__ = _operator_of("div"), _operator_of("div", True)
    __floordiv__, __rfloordiv__ = _operator_of("floor_div"), _operator_of("floor_div", True)
    __mod__, __rmod__ = _operator_of("rem"), _operator_of("rem", True)
    __pow__, __rpow__ = _operator_of("pow"), _operator_of("pow", True)
    __and__, __rand__ = _operator_of("and"), _operator_of("and", True)
    __or__, __ror__ = _operator_of("or"), _operator_of("or", True)
    __xor__, __rxor__ = _operator_of("xor"), _operator_of("xor", True)

    def __matmul__(self, other):
        if isinstance(other, (sparse.Sparse, autodiff.Var)):
            return NotImplemented
        return matmul(self, other)

    def __rmatmul__(self, other):
        return matmul(other, self)

    __eq__, __ne__ = _operator_of("equal"), _operator_of("not_equal")
    __lt__, __le__ = _operator_of("less"), _operator_of("less_equal")
    __gt__, __ge__ = _operator_of("greater"), _operator_of("greater_equal")

    def __neg__(self):
        return _unary("neg", self)

    def __pos__(self):
        return self.copy()

    def __abs__(self):
        return _unary("abs", self)

    def __invert__(self):
        return _unary("not", self)


def _axis(axis):
    return None if axis is None else ctypes.byref(c_int64(_index(axis, "axis")))


# ------------------------------------------------------------------ making arrays

def full(shape, value, dtype=None):
    """An array with one value everywhere. `shape` is a length or several."""
    d = _guess([value]) if dtype is None else _dtype(dtype)
    b = ctypes.create_string_buffer(_pack([value], d))
    return _new(_L.bk_array_full, d, *_sizes(shape), b)


def zeros(shape, dtype="float64"):
    """An array of zeros."""
    return _new(_L.bk_array_new, _dtype(dtype), *_sizes(shape), None)


def ones(shape, dtype="float64"):
    """An array of ones."""
    return full(shape, 1, dtype)


def eye(n, dtype="float64"):
    """A square table with ones from the top left to the bottom right and zeros elsewhere."""
    return _new(_L.bk_array_eye, _dtype(dtype), *_lengths(n))


def arange(start, stop=None, step=1, dtype=None):
    """The numbers from `start` up to but not including `stop`, `step` apart; ``arange(5)`` starts at 0. For floats, `linspace` says more
    surely how many there are."""
    if stop is None:
        start, stop = 0, start
    d = _guess([start, stop, step]) if dtype is None else _dtype(dtype)
    return _new(_L.bk_array_arange, d, *(ctypes.create_string_buffer(_pack([v], d)) for v in (start, stop, step)))


def linspace(start, stop, n=50, dtype="float64"):
    """`n` numbers evenly apart from `start` to `stop`, both included."""
    return _new(_L.bk_array_linspace, _dtype(dtype), start, stop, *_lengths(n))


def _all(arrays):
    arrays = [_operand(a) for a in arrays]
    return arrays, (c_void_p * len(arrays))(*(a._h for a in arrays)), len(arrays)


def concat(arrays, axis=0):
    """Arrays one after the other along an axis, in the type that has the numbers of all."""
    arrays = list(arrays)
    if any(isinstance(a, autodiff.Var) for a in arrays):
        return autodiff._joined(concat, arrays, axis)
    keep, p, n = _all(arrays)
    return _new(_L.bk_array_concat, p, n, _index(axis, "axis"))


def stack(arrays, axis=0):
    """Arrays of one shape side by side along a new axis."""
    arrays = list(arrays)
    if any(isinstance(a, autodiff.Var) for a in arrays):
        return autodiff._joined(stack, arrays, axis)
    keep, p, n = _all(arrays)
    return _new(_L.bk_array_stack, p, n, _index(axis, "axis"))


# ------------------------------------------------------------------ on arrays

def flip(a, axis=0):
    """The elements along an axis in the opposite order."""
    return _new(_L.bk_array_flip, _operand(a), _index(axis, "axis"))


def roll(a, by, axis=0):
    """The elements moved on by `by` places along an axis; those that leave at one end come in at the other."""
    return _new(_L.bk_array_roll, _operand(a), _index(by, "by"), _index(axis, "axis"))


def expand_dims(a, axis):
    """A new axis of length 1 before `axis` (-1: at the end)."""
    return _new(_L.bk_array_insert_axis, _operand(a), _index(axis, "axis"))


def broadcast_to(a, shape):
    """The array repeated to fill a larger shape."""
    return _new(_L.bk_array_broadcast_to, _operand(a), *_sizes(shape))


def sort(a, axis=-1):
    """The elements of each line along an axis in order; NaN comes last."""
    return _new(_L.bk_array_sort, _operand(a), _index(axis, "axis"))


def argsort(a, axis=-1):
    """The places that the elements along an axis come from when they are sorted; equal ones keep their order."""
    return _new(_L.bk_array_argsort, _operand(a), _index(axis, "axis"))


def unique(a, counts=False):
    """The different elements in order; with ``counts=True`` also how often each is there."""
    v, n = c_void_p(), c_void_p()
    _check(_L.bk_array_unique(_operand(a), ctypes.byref(v), ctypes.byref(n)))
    v, n = Array._of(v), Array._of(n)
    return (v, n) if counts else v


def searchsorted(a, values, side="left"):
    """Where each of `values` goes into the sorted list `a` to keep it sorted: before its equals, or after them with ``side="right"``. A
    number for a number."""
    if side not in ("left", "right"):
        raise ValueError(f"side must be 'left' or 'right', not {side!r}")
    a = _operand(a)
    r = _new(_L.bk_array_search_sorted, a, _operand(values, a, any_size=True), side == "right")
    return r if r.shape or isinstance(values, Array) else r.item()


def where(mask, yes, no):
    """`yes` where the mask is true, `no` elsewhere; the three shapes are matched as in any operation."""
    if any(isinstance(a, autodiff.Var) for a in (mask, yes, no)):
        return autodiff._where(mask, yes, no)
    if not isinstance(yes, Array):
        yes = _operand(yes, no if isinstance(no, Array) else None)
    no = _operand(no, yes)
    return _new(_L.bk_array_choose, _operand(mask), yes, no)


def nonzero(a):
    """The places of the elements that are true (not 0), in order: a row for each and a column for each axis (NumPy's ``argwhere``)."""
    return _new(_L.bk_array_places, _operand(a))


def count_nonzero(a, axis=None):
    """How many elements are true (not 0), of all or of each line along an axis."""
    return _operand(a)._reduce("count", axis)


def isclose(a, b, rtol=1e-5, atol=1e-8):
    """Where `a` is within ``atol + rtol * abs(b)`` of `b`; equal infinities are, NaN never is."""
    a = _operand(a)
    return _new(_L.bk_array_close, a, _operand(b, a), rtol, atol)


def allclose(a, b, rtol=1e-5, atol=1e-8):
    """Whether `isclose` is true everywhere."""
    return isclose(a, b, rtol, atol).all()


def _pairs(name, doc):
    def call(a, b):
        if isinstance(a, autodiff.Var) or isinstance(b, autodiff.Var):
            return autodiff._call(call, name, a, b)
        return _binary(name, a, b)

    call.__name__ = call.__qualname__ = name
    call.__doc__ = doc
    return call


minimum = _pairs("minimum", "The smaller of each two; NaN if one is.")
maximum = _pairs("maximum", "The larger of each two; NaN if one is.")
wrapping_add = _pairs("wrapping_add", "The sums of whole numbers, wrapped around where they do not fit.")
wrapping_sub = _pairs("wrapping_sub", "The differences, wrapped around.")
wrapping_mul = _pairs("wrapping_mul", "The products, wrapped around.")


def _function(name, own, doc):
    """A function of a number or of every element of an array."""
    plain = getattr(_L, "bk_num_" + own, None)
    if plain is not None:
        plain.restype, plain.argtypes = c_double, [c_double]

    def call(x):
        if plain is not None and isinstance(x, (int, float)):
            return plain(float(x))
        if isinstance(x, autodiff.Var):
            return autodiff._call(call, name, x)
        a = _unary(own, _operand(x))
        return a if isinstance(x, Array) or a.shape else a.item()

    call.__name__ = call.__qualname__ = name
    call.__doc__ = doc
    return call


sqrt = _function("sqrt", "sqrt", "The square root, of complex numbers too; NaN for a negative float.")
exp = _function("exp", "exp", "`e` to the power `x`, of complex numbers too.")
exp2 = _function("exp2", "exp2", "2 to the power `x`.")
exp10 = _function("exp10", "exp10", "10 to the power `x`.")
expm1 = _function("expm1", "exp_m1", "``exp(x) - 1``, with all its digits for small `x` too.")
log = _function("log", "ln", "The natural logarithm, of complex numbers too; NaN for a negative float, and -infinity for 0.")
log2 = _function("log2", "log2", "The logarithm to base 2.")
log10 = _function("log10", "log10", "The logarithm to base 10.")
log1p = _function("log1p", "ln_1p", "``log(1 + x)``, with all its digits for small `x` too.")
cbrt = _function("cbrt", "cbrt", "The cube root, of negative numbers too.")
sin = _function("sin", "sin", "The sine of an angle in radians.")
cos = _function("cos", "cos", "The cosine of an angle in radians.")
tan = _function("tan", "tan", "The tangent of an angle in radians.")
sin_pi = _function("sin_pi", "sin_pi", "The sine of `x` half turns: exactly 0 at whole numbers.")
cos_pi = _function("cos_pi", "cos_pi", "The cosine of `x` half turns.")
asin = _function("asin", "asin", "The angle whose sine is `x`.")
acos = _function("acos", "acos", "The angle whose cosine is `x`.")
atan = _function("atan", "atan", "The angle whose tangent is `x`.")
sinh = _function("sinh", "sinh", "The hyperbolic sine.")
cosh = _function("cosh", "cosh", "The hyperbolic cosine.")
tanh = _function("tanh", "tanh", "The hyperbolic tangent.")
asinh = _function("asinh", "asinh", "The number whose hyperbolic sine is `x`.")
acosh = _function("acosh", "acosh", "The number whose hyperbolic cosine is `x`.")
atanh = _function("atanh", "atanh", "The number whose hyperbolic tangent is `x`.")
erf = _function("erf", "erf", "The error function.")
erfc = _function("erfc", "erfc", "``1 - erf(x)``, with all its digits for large `x` too.")
gamma = _function("gamma", "gamma", "The gamma function: ``gamma(n + 1)`` is ``n!``.")
ln_gamma = _function("ln_gamma", "ln_gamma", "The natural logarithm of ``abs(gamma(x))``.")
floor = _function("floor", "floor", "The numbers rounded down; whole numbers stay as they are.")
ceil = _function("ceil", "ceil", "The numbers rounded up.")
trunc = _function("trunc", "trunc", "The numbers without their fractions.")
isnan = _function("isnan", "is_nan", "Where the numbers are NaN.")
isfinite = _function("isfinite", "is_finite", "Where the numbers are neither infinite nor NaN.")
angle = _function("angle", "angle", "The angle of complex numbers from the positive real axis.")


def _function2(name, doc):
    plain = getattr(_L, "bk_num_" + name)
    plain.restype, plain.argtypes = c_double, [c_double, c_double]

    def call(a, b):
        if isinstance(a, (int, float)) and isinstance(b, (int, float)):
            return plain(float(a), float(b))
        if isinstance(a, autodiff.Var) or isinstance(b, autodiff.Var):
            return autodiff._call(call, name, a, b)
        r = _binary(name, a, b)
        return r if isinstance(a, Array) or isinstance(b, Array) or r.shape else r.item()

    call.__name__ = call.__qualname__ = name
    call.__doc__ = doc
    return call


pow = _function2("pow", "`a` to the power `b`. For numbers the answer is a float; arrays of whole numbers give whole numbers, as ``**`` does.")
hypot = _function2("hypot", "The length of (a, b), without overflowing on the way.")
atan2 = _function2("atan2", "The angle of the point (b, a) from the positive x axis: `a` is y and `b` is x.")
beta = _function2("beta", "The beta function, ``gamma(a) gamma(b) / gamma(a + b)``.")
ln_beta = _function2("ln_beta", "The natural logarithm of `beta`.")
gamma_p = _function2("gamma_p", "The lower incomplete gamma function of `a` up to `b`, as a part of the whole, from 0 to 1.")
gamma_q = _function2("gamma_q", "``1 - gamma_p(a, b)``, with its digits when it is small.")

_L.bk_num_beta_inc.restype, _L.bk_num_beta_inc.argtypes = c_double, [c_double] * 3


def beta_inc(a, b, x):
    """The incomplete beta function of three numbers, as a part of the whole: from 0 to 1 as `x` goes from 0 to 1."""
    return _L.bk_num_beta_inc(a, b, x)


# ------------------------------------------------------------------ NumPy's files

def _take(fn, *args):
    p, n = POINTER(c_uint8)(), c_size_t()
    _check(fn(*args, ctypes.byref(p), ctypes.byref(n)))
    try:
        return ctypes.string_at(p, n.value) if n.value else b""
    finally:
        _L.bk_buffer_free(p, n.value)


class Npz(_Mapping):
    """An ``.npz`` file open for reading, made by `num.load`: a mapping of names to arrays, each read when it is asked for."""

    def __init__(self, h):
        self._h = h
        n = c_size_t()
        _check(_L.bk_npz_count(h, ctypes.byref(n)))
        self._names = [self._name(i) for i in range(n.value)]

    def _name(self, i):
        n = c_size_t()
        _check(_L.bk_npz_name(self._h, i, None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(n.value)
        _check(_L.bk_npz_name(self._h, i, buf, n.value, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8")

    def __getitem__(self, name):
        if name not in self._names:
            raise KeyError(name)
        b = name.encode("utf-8")
        return _new(_L.bk_npz_read, self._h, b, len(b))

    def __iter__(self):
        return iter(self._names)

    def __len__(self):
        return len(self._names)

    def __repr__(self):
        return f"Npz({', '.join(self._names)})"

    @staticmethod
    def live_handles():
        """How many files are open, for finding leaks."""
        return _L.bk_npz_live_handles()

    def close(self):
        """Closes the file; the arrays read from it stay."""
        h, self._h = getattr(self, "_h", None), None
        if h:
            _L.bk_npz_free(h)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    __del__ = close


def load(file, max_bytes=None):
    """Reads an ``.npy`` file, giving an `Array`, or an ``.npz`` file, giving an `Npz`; `file` is a path or the file's ``bytes``. Which it is says the file itself,
    not its name. Nothing in a file is ever run: files with Python objects are a `NumError` of kind ``"unsupported"``. `max_bytes` is the most
    that all reads from an ``.npz`` file may give (4 GiB, and 1 GiB for one array), as a small archive can hold a very large array."""
    most = 0 if max_bytes is None else _index(max_bytes, "max_bytes")
    if most < 0 or max_bytes == 0:
        raise ValueError("max_bytes must be more than 0")
    if isinstance(file, (bytes, bytearray, memoryview)):
        b = bytes(file)
        if not b.startswith(b"PK"):
            return _new(_L.bk_npy_read, b, len(b))
        fn = _L.bk_npz_from_bytes
    else:
        b = _fspath(file)
        with open(file, "rb") as f:
            start = f.read(2)
        if start != b"PK":
            return _new(_L.bk_npy_load, b, len(b))
        fn = _L.bk_npz_open
    h = c_void_p()
    _check(fn(b, len(b), most, ctypes.byref(h)))
    return Npz(h)


def save(path, a):
    """Writes an ``.npy`` file, over any that is there. The name is taken as it is: no ``.npy`` is added."""
    p = _fspath(path)
    _check(_L.bk_npy_save(_operand(a), p, len(p)))


def npy_bytes(a):
    """The bytes of an ``.npy`` file with this array."""
    return _take(_L.bk_npy_write, _operand(a))


def _named(arrays):
    names = []
    for n in arrays:
        if not isinstance(n, str) or "\0" in n:
            raise ValueError(f"an array's name must be a str without NUL characters, not {n!r}")
        names.append(n.encode("utf-8"))
    keep, p, n = _all(arrays.values())
    return keep, ((c_char_p * n)(*names), p, n)


def save_npz(path, arrays, compressed=False):
    """Writes an ``.npz`` file, over any that is there, from a mapping of names to arrays."""
    p = _fspath(path)
    keep, args = _named(arrays)
    _check(_L.bk_npz_save(p, len(p), *args, bool(compressed)))


def npz_bytes(arrays, compressed=False):
    """The bytes of an ``.npz`` file, from a mapping of names to arrays."""
    keep, args = _named(arrays)
    return _take(_L.bk_npz_write, *args, bool(compressed))


# ------------------------------------------------------------------ products, statistics and curves by NumPy's names

def matmul(a, b):
    """The matrix product, which ``a @ b`` is too: each row of `a` times each column of `b`, summed up. A list counts as one row in `a` and as one column in `b`, and two lists give one
    number. With more than two axes the last two are matrices, and the others are matched as in any operation."""
    if isinstance(a, autodiff.Var) or isinstance(b, autodiff.Var):
        return autodiff._matmul(a, b)
    a = _operand(a)
    r = _new(_L.bk_array_matmul, a, _operand(b))
    return r if r.shape else r.item()


def outer(a, b):
    """The product of each element of `a` with each of `b`: a table with a row for each element of `a`."""
    return _new(_L.bk_array_outer, _operand(a), _operand(b))


def trace(a):
    """The sum of the numbers from the top left to the bottom right of a matrix."""
    return _new(_L.bk_array_trace, _operand(a)).item()


def _overlap(fn, a, b, mode):
    if mode not in ("full", "same", "valid"):
        raise ValueError(f"mode must be 'full', 'same' or 'valid', not {mode!r}")
    return _new(fn, _operand(a), _operand(b), ("full", "same", "valid").index(mode))


def convolve(a, b, mode="full"):
    """The convolution of two arrays with as many axes: result `k` is the sum of ``a[j] * b[k - j]``. ``"full"`` is every place at which they overlap, ``"same"`` the middle of that, as
    large as `a`, and ``"valid"`` only where one lies wholly within the other. Large ones go through Fourier transforms, and whole numbers are exact still."""
    return _overlap(_L.bk_array_convolve, a, b, mode)


def correlate(a, b, mode="full"):
    """How alike two arrays are at each place of `b` along `a`: result `k` is the sum of ``a[j + k] * b[j]`` (for complex numbers, with `b`'s conjugates), from the first `k` at which they
    overlap. `mode` is as in `convolve`; NumPy's own is ``"valid"`` at first."""
    return _overlap(_L.bk_array_correlate, a, b, mode)


def quantile(a, q, axis=None):
    """The number that the part `q` of the elements, from 0 to 1, is under, of the whole array or of each line along an axis; in proportion between two elements. For several `q`, an
    array with one part for each. NaN if an element is."""
    a = _operand(a)
    if not isinstance(q, (int, float)):
        q = _operand(q)
        if q.ndim:
            parts = [quantile(a, float(p), axis) for p in q.flatten()]
            if not parts:
                raise ValueError("no quantiles are asked for")
            r = array(parts)
            return r.reshape(q.shape + r.shape[1:])
        q = float(q)
    r = _new(_L.bk_stats_quantile, a, q, _axis(axis))
    return r.item() if axis is None else r


def median(a, axis=None):
    """The number in the middle: as many elements are under it as over it."""
    return quantile(a, 0.5, axis)


def histogram(a, bins=10, range=None, density=False):
    """Counts how many elements fall into each of a row of bins: ``(counts, edges)``. `bins` is how many there are, all as wide, ``"auto"`` for as many as suit the numbers, or a list of the edges.
    `range`, two numbers, is where they begin and end; else that is the smallest and the largest element. A number at an edge is in the bin that begins there, and the last bin has
    its end too. With ``density=True`` the counts are divided so that the bars' areas add up to 1."""
    a, edges, count = _operand(a), None, 0
    if isinstance(bins, str):
        if bins != "auto":
            raise ValueError(f"bins must be a number, 'auto' or a list of edges, not {bins!r}")
        if range is not None:
            raise ValueError("a range needs a number of bins")
    elif hasattr(bins, "__index__"):
        count = _index(bins, "bins")
        if count < 1:
            raise ValueError(f"bins must be 1 or more, not {count}")
    else:
        edges = _operand(bins)
    if range is not None:
        low, high = range
        range = (c_double * 2)(low, high)
    counts, edges = _several(2, _L.bk_stats_histogram, a, None if edges is None else edges._h, count, range)
    if density:
        counts = counts / counts.sum() / (edges[1:] - edges[:-1])
    return counts, edges


def roots(coefficients):
    """All the roots of a polynomial, real and complex, from its coefficients, the one of the highest power first: ``roots([1, -3, 2])`` is 1 and 2, as complex numbers."""
    return _new(_L.bk_root_polynomial, _operand(coefficients))


def interp(x, xp, fp):
    """Values at the places `x`, on straight lines between the values `fp` at the places `xp`, which have to grow. Before the first place and after the last it is the value there."""
    r = _new(_L.bk_interp, _operand(x), _operand(xp), _operand(fp))
    return r if isinstance(x, Array) or r.shape else r.item()


del _n

from ._num_chart import Chart, ChartLayout  # noqa: E402
from . import _num_autodiff as autodiff  # noqa: E402 (they need what is above)
from . import _num_fft as fft  # noqa: E402
from . import _num_geometry as geometry  # noqa: E402
from . import _num_integrate as integrate  # noqa: E402
from . import _num_interpolate as interpolate  # noqa: E402
from . import _num_linalg as linalg  # noqa: E402
from . import _num_ode as ode  # noqa: E402
from . import _num_optimize as optimize  # noqa: E402
from . import _num_random as random  # noqa: E402
from . import _num_signal as signal  # noqa: E402
from . import _num_sparse as sparse  # noqa: E402
from . import _num_stats as stats  # noqa: E402
